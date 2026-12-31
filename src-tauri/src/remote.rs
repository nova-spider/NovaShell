//! 按需复用已验证的 SSH 连接。文件操作、隧道、tmux、外置编辑和监控均使用独立子通道。
pub(crate) mod batch;
pub(crate) mod docker;
pub(crate) mod edit;
mod monitor;
pub(crate) mod sync;
#[cfg(test)]
mod tests;
pub(crate) mod text;
pub(crate) mod tmux;
pub(crate) mod transfer;
pub(crate) mod tunnel;

use crate::native::{Native, Pin};
use russh::{client, ChannelMsg, ChannelStream};
use russh_sftp::{
    client::{error::Error as SftpError, RawSftpSession, SftpSession},
    protocol::{FileAttributes, StatusCode},
};
use serde::Serialize;
use std::{
    collections::HashMap,
    future::Future,
    ops::Deref,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tauri::{ipc::JavaScriptChannelId, State, Webview};
use tokio::{sync::Semaphore, time::timeout};
use tokio_util::sync::CancellationToken;

type Result<T> = std::result::Result<T, String>;
type Peer = (String, u16, String, String, String);
const MAX_POOLED_SFTP: usize = 2;
const MAX_CACHED_DIR_MODES: usize = 128;

fn sftp_config() -> russh_sftp::client::Config {
    russh_sftp::client::Config {
        max_packet_len: 262_144,
        max_concurrent_reads: 32,
        max_concurrent_writes: 32,
        max_write_packet_len: 131_072,
        request_timeout_secs: 30,
    }
}

pub(crate) fn is_sftp_transport_error(err: &SftpError) -> bool {
    !matches!(err, SftpError::Status(_))
}

pub(crate) struct PooledSftp<'a> {
    remote: &'a Remote,
    session: Option<Arc<SftpSession>>,
    healthy: bool,
    reused: bool,
}

impl<'a> PooledSftp<'a> {
    pub(crate) fn mark_healthy(&mut self) {
        self.healthy = true;
    }

    pub(crate) fn discard(&mut self) {
        self.healthy = false;
    }

    pub(crate) fn was_reused(&self) -> bool {
        self.reused
    }
}

impl Deref for PooledSftp<'_> {
    type Target = SftpSession;

    fn deref(&self) -> &Self::Target {
        self.session.as_ref().expect("pooled sftp active")
    }
}

impl Drop for PooledSftp<'_> {
    fn drop(&mut self) {
        if let Some(session) = self.session.take() {
            if self.healthy && !self.remote.stop.is_cancelled() && !self.remote.ssh.is_closed() {
                let mut pool = self.remote.sftp_pool.lock().unwrap();
                if pool.len() < MAX_POOLED_SFTP {
                    pool.push(session);
                }
            }
        }
    }
}

pub(crate) struct Remote {
    pub(crate) peer: Peer,
    pub(crate) resume_dir: PathBuf,
    pub(crate) ssh: Arc<client::Handle<Pin>>,
    pub(crate) hops: Vec<client::Handle<Pin>>,
    pub(crate) tunnels: tunnel::TunnelManager,
    pub(crate) stop: CancellationToken,
    transfers: Mutex<HashMap<String, CancellationToken>>,
    transfer_slots: Arc<Semaphore>,
    sftp_pool: Mutex<Vec<Arc<SftpSession>>>,
    list_sftp: tokio::sync::Mutex<Option<RawSftpSession>>,
    pub(crate) dir_modes: Mutex<HashMap<String, u32>>,
    pub(crate) monitor_cache: Mutex<Option<monitor::MonitorCache>>,
}

impl Remote {
    #[cfg(test)]
    pub(crate) fn new(ssh: client::Handle<Pin>, stop: CancellationToken) -> Self {
        Self::with_context(ssh, Vec::new(), Default::default(), stop)
    }

    pub(crate) fn with_context(
        ssh: client::Handle<Pin>,
        hops: Vec<client::Handle<Pin>>,
        remote_forwards: tunnel::RemoteForwardRegistry,
        stop: CancellationToken,
    ) -> Self {
        let tunnels = tunnel::TunnelManager::new(remote_forwards, stop.clone());
        Self {
            peer: Default::default(),
            resume_dir: PathBuf::from(crate::storage::config_info().dir).join("transfers"),
            ssh: Arc::new(ssh),
            hops,
            tunnels,
            stop,
            transfers: Mutex::new(HashMap::new()),
            transfer_slots: Arc::new(Semaphore::new(4)),
            sftp_pool: Mutex::new(Vec::new()),
            list_sftp: tokio::sync::Mutex::new(None),
            dir_modes: Mutex::new(HashMap::new()),
            monitor_cache: Mutex::new(None),
        }
    }

    pub(crate) fn clear_sftp_pool(&self) {
        self.sftp_pool.lock().unwrap().clear();
        if let Ok(mut guard) = self.list_sftp.try_lock() {
            *guard = None;
        }
    }

    pub(crate) fn cache_dir_mode(&self, dir: &str, mode: u32) {
        let mut modes = self.dir_modes.lock().unwrap();
        if modes.len() >= MAX_CACHED_DIR_MODES && !modes.contains_key(dir) {
            modes.clear();
        }
        modes.insert(dir.to_owned(), mode);
    }

    pub(crate) async fn ping_ms(&self) -> Result<u32> {
        if self.stop.is_cancelled() || self.ssh.is_closed() {
            self.clear_sftp_pool();
            return Err("会话已断开".into());
        }
        let started = Instant::now();
        let res = tokio::select! {
            biased;
            _ = self.stop.cancelled() => return Err("会话已关闭".into()),
            res = timeout(Duration::from_secs(4), self.ssh.send_ping()) => res,
        };
        match res {
            Ok(Ok(())) if !self.ssh.is_closed() => {
                Ok((started.elapsed().as_millis().min(u32::MAX as u128) as u32).max(1))
            }
            _ => {
                self.clear_sftp_pool();
                Err("SSH 连接无响应或已断开".into())
            }
        }
    }

    pub(crate) async fn run<T>(
        &self,
        seconds: u64,
        future: impl Future<Output = Result<T>>,
    ) -> Result<T> {
        tokio::select! {
            biased;
            _=self.stop.cancelled()=>Err("会话已关闭".into()),
            result=timeout(Duration::from_secs(seconds),future)=>result.map_err(|_|"服务器响应超时")?,
        }
    }

    async fn sftp_stream(&self) -> Result<ChannelStream<client::Msg>> {
        let mut channel = self
            .ssh
            .channel_open_session()
            .await
            .map_err(|_| "无法打开文件通道")?;
        channel
            .request_subsystem(true, "sftp")
            .await
            .map_err(|_| "无法请求 SFTP 服务")?;
        loop {
            match channel.wait().await {
                Some(ChannelMsg::Success) => return Ok(channel.into_stream()),
                Some(ChannelMsg::WindowAdjusted { .. }) => continue,
                _ => {
                    let _ = channel.close().await;
                    return Err("服务器未启用 SFTP 或当前用户无权使用".into());
                }
            }
        }
    }

    pub(crate) async fn sftp_fresh(&self) -> Result<PooledSftp<'_>> {
        let session = self
            .run(15, async {
                SftpSession::new_with_config(self.sftp_stream().await?, sftp_config())
                    .await
                    .map_err(sftp_error)
            })
            .await?;
        Ok(PooledSftp {
            remote: self,
            session: Some(Arc::new(session)),
            healthy: false,
            reused: false,
        })
    }

    pub(crate) async fn sftp(&self) -> Result<PooledSftp<'_>> {
        if self.stop.is_cancelled() || self.ssh.is_closed() {
            return Err("会话已关闭".into());
        }
        if let Some(session) = self.sftp_pool.lock().unwrap().pop() {
            return Ok(PooledSftp {
                remote: self,
                session: Some(session),
                healthy: false,
                reused: true,
            });
        }
        self.sftp_fresh().await
    }

    async fn list_with(sftp: &RawSftpSession, path: &str) -> std::result::Result<Directory, SftpError> {
        let path = sftp
            .realpath(path)
            .await?
            .files
            .into_iter()
            .next()
            .ok_or_else(|| SftpError::UnexpectedBehavior("服务器未返回目录路径".into()))?
            .filename;
        if validate_path(&path).is_err() || !path.starts_with('/') {
            return Err(SftpError::UnexpectedBehavior(
                "服务器返回的目录不是绝对路径".into(),
            ));
        }
        let handle = sftp.opendir(path.as_str()).await?.handle;
        let mut entries = Vec::new();
        loop {
            let batch = match sftp.readdir(handle.clone()).await {
                Ok(batch) if !batch.files.is_empty() => batch,
                Ok(_) => break,
                Err(SftpError::Status(s)) if s.status_code == StatusCode::Eof => break,
                Err(err) => {
                    let _ = sftp.close(handle).await;
                    return Err(err);
                }
            };
            for file in batch.files {
                if !valid_name(&file.filename) {
                    continue;
                }
                if entries.len() >= 20_000 {
                    let _ = sftp.close(handle).await;
                    return Err(SftpError::Limited(
                        "目录超过 20,000 项，请直接输入子目录路径".into(),
                    ));
                }
                let attrs = file.attrs;
                entries.push(Entry {
                    name: file.filename,
                    dir: attrs.is_dir(),
                    symlink: attrs.is_symlink(),
                    size: attrs.len(),
                    mtime: attrs.mtime.unwrap_or(0),
                    permissions: attrs
                        .permissions
                        .map(|_| attrs.permissions().to_string())
                        .unwrap_or_default(),
                });
            }
        }
        sftp.close(handle).await?;
        entries.sort_unstable_by(|a, b| b.dir.cmp(&a.dir).then_with(|| a.name.cmp(&b.name)));
        Ok(Directory { path, entries })
    }

    async fn list(&self, path: &str) -> Result<Directory> {
        validate_path(path)?;
        // 复用目录浏览专用 RawSftpSession，逐批读取并限制条目数，避免异常目录耗尽内存。
        let mut guard = self.list_sftp.lock().await;
        for attempt in 0..2 {
            let reused = guard.is_some();
            if guard.is_none() {
                let fresh = RawSftpSession::new_with_config(self.sftp_stream().await?, sftp_config());
                fresh.init().await.map_err(sftp_error)?;
                *guard = Some(fresh);
            }
            let sftp = guard.as_ref().unwrap();
            match Self::list_with(sftp, path).await {
                Ok(dir) => return Ok(dir),
                Err(SftpError::Limited(msg)) => return Err(msg),
                Err(err) if is_sftp_transport_error(&err) => {
                    *guard = None;
                    if reused && attempt == 0 {
                        continue;
                    }
                    return Err(sftp_error(err));
                }
                Err(err) => return Err(sftp_error(err)),
            }
        }
        Err("SFTP 请求失败，请检查服务器和网络".into())
    }

    async fn remove_entry(&self, dir: &str, name: &str, is_dir: bool) -> Result<()> {
        let target = child_path(dir, name)?;
        if target == "/" {
            return Err("禁止删除根目录 /".into());
        }
        let mut sftp = self.sftp().await?;
        let meta = match sftp.symlink_metadata(target.as_str()).await {
            Ok(meta) => meta,
            Err(err) if sftp.was_reused() && is_sftp_transport_error(&err) => {
                sftp.discard();
                sftp = self.sftp_fresh().await?;
                sftp.symlink_metadata(target.as_str())
                    .await
                    .map_err(sftp_error)?
            }
            Err(err) => return Err(sftp_error(err)),
        };
        if meta.is_symlink() || !meta.is_dir() {
            if is_dir && !meta.is_symlink() {
                sftp.mark_healthy();
                return Err("目标不是目录".into());
            }
            sftp.remove_file(target).await.map_err(sftp_error)?;
            sftp.mark_healthy();
            return Ok(());
        }
        // 迭代式深度优先删除非空目录，不跟随符号链接，并限制深度和条目数。
        const MAX_DEPTH: usize = 32;
        const MAX_ITEMS: usize = 10_000;
        let mut stack: Vec<(String, usize, bool)> = vec![(target, 0, false)];
        let mut visited = 0_usize;
        while let Some((current, depth, expanded)) = stack.pop() {
            if expanded {
                sftp.remove_dir(current).await.map_err(sftp_error)?;
                continue;
            }
            if depth > MAX_DEPTH {
                return Err("目录层级过深，已中止删除".into());
            }
            stack.push((current.clone(), depth, true));
            let entries = sftp.read_dir(current.as_str()).await.map_err(sftp_error)?;
            for entry in entries {
                let child_name = entry.file_name();
                if !valid_name(&child_name) {
                    continue;
                }
                visited += 1;
                if visited > MAX_ITEMS {
                    return Err("目录内条目超过 10,000 项，请在终端中操作".into());
                }
                let child = child_path(&current, &child_name)?;
                let attrs = entry.metadata();
                if !attrs.is_symlink() && attrs.is_dir() {
                    stack.push((child, depth + 1, false));
                } else {
                    sftp.remove_file(child).await.map_err(sftp_error)?;
                }
            }
        }
        sftp.mark_healthy();
        Ok(())
    }

    async fn chmod(&self, dir: &str, name: &str, mode: u32) -> Result<()> {
        if mode > 0o7777 {
            return Err("权限值必须在 0000 到 7777 之间".into());
        }
        let target = child_path(dir, name)?;
        let mut sftp = self.sftp().await?;
        let attrs = FileAttributes {
            permissions: Some(mode),
            ..Default::default()
        };
        let res = match sftp.set_metadata(target.clone(), attrs.clone()).await {
            Ok(()) => Ok(()),
            Err(err) if sftp.was_reused() && is_sftp_transport_error(&err) => {
                sftp.discard();
                sftp = self.sftp_fresh().await?;
                sftp.set_metadata(target, attrs).await.map_err(sftp_error)
            }
            Err(err) => Err(sftp_error(err)),
        };
        if res.is_ok() {
            sftp.mark_healthy();
        }
        res
    }
}

#[derive(Serialize)]
pub struct Directory {
    path: String,
    entries: Vec<Entry>,
}

#[derive(Serialize)]
struct Entry {
    name: String,
    dir: bool,
    symlink: bool,
    size: u64,
    mtime: u32,
    permissions: String,
}

fn sftp_error(error: SftpError) -> String {
    match error {
        SftpError::Timeout => "SFTP 操作超时",
        SftpError::Status(s) => match s.status_code {
            StatusCode::PermissionDenied => "权限不足",
            StatusCode::NoSuchFile => "远端文件或目录不存在",
            StatusCode::OpUnsupported => "服务器不支持此文件操作",
            StatusCode::ConnectionLost | StatusCode::NoConnection => "SFTP 连接已断开",
            _ => "文件操作失败，请检查路径、重名或可用空间",
        },
        _ => "SFTP 请求失败，请检查服务器和网络",
    }
    .into()
}
fn validate_path(path: &str) -> Result<()> {
    if path.is_empty() || path.len() > 4096 || path.chars().any(char::is_control) {
        return Err("无效的远端路径".into());
    }
    Ok(())
}
fn valid_name(name: &str) -> bool {
    !matches!(name, "" | "." | "..")
        && name.len() <= 255
        && !name.contains('/')
        && !name.chars().any(char::is_control)
}
fn child_path(dir: &str, name: &str) -> Result<String> {
    validate_path(dir)?;
    if !valid_name(name) {
        return Err("请输入单个文件名，不能含 /、控制符或超出 255 字节".into());
    }
    let joined = format!("{}/{}", dir.trim_end_matches('/'), name);
    validate_path(&joined)?;
    Ok(joined)
}
async fn ensure_available(sftp: &SftpSession, path: &str) -> Result<()> {
    // lstat 同时保护无效的符号链接，只有服务端明确告知不存在时才创建。
    match sftp.symlink_metadata(path).await {
        Ok(_) => Err("目标已存在，请更换名称".into()),
        Err(SftpError::Status(s)) if s.status_code == StatusCode::NoSuchFile => Ok(()),
        Err(err) => Err(sftp_error(err)),
    }
}

#[tauri::command]
pub async fn sftp_list(state: State<'_, Native>, id: String, path: String) -> Result<Directory> {
    let remote = state.remote(&id)?;
    remote.run(30, remote.list(&path)).await
}

#[tauri::command]
pub async fn sftp_mkdir(
    state: State<'_, Native>,
    id: String,
    path: String,
    name: String,
) -> Result<()> {
    let new_path = child_path(&path, &name)?;
    let remote = state.remote(&id)?;
    remote
        .run(20, async {
            let mut sftp = remote.sftp().await?;
            match sftp.create_dir(new_path.clone()).await {
                Ok(()) => {
                    sftp.mark_healthy();
                    Ok(())
                }
                Err(err) if sftp.was_reused() && is_sftp_transport_error(&err) => {
                    sftp.discard();
                    sftp = remote.sftp_fresh().await?;
                    sftp.create_dir(new_path).await.map_err(sftp_error)?;
                    sftp.mark_healthy();
                    Ok(())
                }
                Err(err) => Err(sftp_error(err)),
            }
        })
        .await
}

#[tauri::command]
pub async fn sftp_rename(
    state: State<'_, Native>,
    id: String,
    path: String,
    name: String,
    new_name: String,
) -> Result<()> {
    let source = child_path(&path, &name)?;
    let dest = child_path(&path, &new_name)?;
    let remote = state.remote(&id)?;
    remote
        .run(20, async {
            let mut sftp = remote.sftp().await?;
            if let Err(err) = ensure_available(&sftp, &dest).await {
                if sftp.was_reused() && err.starts_with("SFTP ") {
                    sftp.discard();
                    sftp = remote.sftp_fresh().await?;
                    ensure_available(&sftp, &dest).await?;
                } else {
                    return Err(err);
                }
            }
            sftp.rename(source, dest).await.map_err(sftp_error)?;
            sftp.mark_healthy();
            Ok(())
        })
        .await
}

#[tauri::command]
pub async fn sftp_delete(
    state: State<'_, Native>,
    id: String,
    path: String,
    name: String,
    dir: bool,
) -> Result<()> {
    let remote = state.remote(&id)?;
    remote.run(60, remote.remove_entry(&path, &name, dir)).await
}

#[tauri::command]
pub async fn sftp_chmod(
    state: State<'_, Native>,
    id: String,
    path: String,
    name: String,
    mode: u32,
) -> Result<()> {
    let remote = state.remote(&id)?;
    remote.run(20, remote.chmod(&path, &name, mode)).await
}

#[tauri::command]
pub async fn sftp_cancel(
    state: State<'_, Native>,
    id: String,
    task_id: Option<String>,
) -> Result<()> {
    let remote = state.remote(&id)?;
    let map = remote.transfers.lock().unwrap();
    if let Some(tid) = task_id {
        if let Some(token) = map.get(&tid) {
            token.cancel();
        }
    } else {
        for token in map.values() {
            token.cancel();
        }
    }
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferOutcome {
    pub name: String,
    pub local_path: Option<String>,
    pub size: u64,
    pub files: usize,
}

#[tauri::command]
pub async fn sftp_pick_upload(webview: Webview, folder: bool) -> Vec<String> {
    let dialog = rfd::AsyncFileDialog::new().set_parent(&webview.window());
    let paths = if folder {
        dialog.set_title("选择要递归上传的本地文件夹").pick_folder().await.into_iter().collect()
    } else {
        dialog.set_title("选择要上传的文件（支持多选）").pick_files().await.unwrap_or_default()
    };
    paths.iter().map(|f| f.path().to_string_lossy().into_owned()).collect()
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn sftp_upload_paths(
    state: State<'_, Native>,
    webview: Webview,
    id: String,
    path: String,
    paths: Vec<String>,
    overwrite: Option<bool>,
    web_assets: Option<bool>,
    task_id: Option<String>,
    progress: Option<JavaScriptChannelId>,
) -> Result<TransferOutcome> {
    validate_path(&path)?;
    if paths.is_empty() {
        return Err("没有可上传的文件或目录".into());
    }
    if paths.len() > 200 {
        return Err("单次最多上传 200 个项目".into());
    }
    let remote = state.remote(&id)?;
    let mut transfer = remote.start_transfer(task_id, progress.map(|p| p.channel_on(webview)))?;
    transfer.web_assets = web_assets.unwrap_or(false);
    transfer.upload_set(&path,paths.into_iter().map(PathBuf::from).collect(),overwrite.unwrap_or(false)).await
}

#[tauri::command]
pub async fn sftp_download(
    state: State<'_, Native>,
    webview: Webview,
    id: String,
    path: String,
    name: String,
    task_id: Option<String>,
    progress: Option<JavaScriptChannelId>,
) -> Result<Option<TransferOutcome>> {
    let source = child_path(&path, &name)?;
    let remote = state.remote(&id)?;
    let window = webview.window();
    let Some(dest) = rfd::AsyncFileDialog::new()
        .set_parent(&window)
        .set_title("保存下载文件")
        .set_file_name(transfer::suggested_filename(&name))
        .save_file()
        .await
    else {
        return Ok(None);
    };
    let transfer = remote.start_transfer(task_id, progress.map(|p| p.channel_on(webview)))?;
    // Native Windows save_file() dialog already confirms replacement when the file exists.
    let size = transfer.download_with_overwrite(&source, dest.path(), true).await?;
    Ok(Some(TransferOutcome {
        name,
        local_path: Some(dest.path().to_string_lossy().into_owned()),
        size,
        files: 1,
    }))
}

#[tauri::command]
pub async fn sftp_download_dir(
    state: State<'_, Native>,
    webview: Webview,
    id: String,
    path: String,
    name: String,
    names: Option<Vec<String>>,
    task_id: Option<String>,
    progress: Option<JavaScriptChannelId>,
) -> Result<Option<TransferOutcome>> {
    let source = child_path(&path, &name)?;
    let remote = state.remote(&id)?;
    let window = webview.window();
    let Some(dest_parent) = rfd::AsyncFileDialog::new()
        .set_parent(&window)
        .set_title("选择保存文件夹的本地目录")
        .pick_folder()
        .await
    else {
        return Ok(None);
    };
    let transfer = remote.start_transfer(task_id, progress.map(|p| p.channel_on(webview)))?;
    if let Some(names)=names {
        return transfer.download_set(&path,dest_parent.path(),names).await.map(Some);
    }
    let (saved_name, count, size) = transfer
        .download_directory(&source, dest_parent.path(), &name)
        .await?;
    let saved_dir = dest_parent.path().join(&saved_name);
    Ok(Some(TransferOutcome {
        name: format!("{saved_name}（{count} 个文件）"),
        local_path: Some(saved_dir.to_string_lossy().into_owned()),
        size,
        files: count,
    }))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FindHit {
    name: String,
    dir: String,
    path: String,
    is_dir: bool,
    size: u64,
}

fn wildcard_match(haystack: &str, pattern: &str) -> bool {
    let h = haystack.to_lowercase();
    let p = pattern.to_lowercase();
    if !p.contains('*') {
        return h.contains(&p);
    }
    let parts: Vec<&str> = p.split('*').filter(|s| !s.is_empty()).collect();
    let mut pos = 0;
    for part in parts {
        let Some(found) = h[pos..].find(part) else {
            return false;
        };
        pos += found + part.len();
    }
    true
}

#[tauri::command]
pub async fn sftp_find(
    state: State<'_, Native>,
    id: String,
    path: String,
    query: String,
) -> Result<Vec<FindHit>> {
    validate_path(&path)?;
    let needle = query.trim().to_owned();
    if needle.is_empty() || needle.len() > 128 {
        return Err("请输入 1-128 字符的搜索关键词".into());
    }
    let remote = state.remote(&id)?;
    remote
        .run(25, async {
            let sftp = remote.sftp().await?;
            let root = sftp.canonicalize(path.as_str()).await.map_err(sftp_error)?;
            let mut hits = Vec::new();
            let mut stack = vec![(root, 0_usize)];
            let mut visited = 0_usize;
            while let Some((cur, depth)) = stack.pop() {
                if depth > 8 || visited >= 2_000 || hits.len() >= 50 {
                    continue;
                }
                let Ok(entries) = sftp.read_dir(cur.as_str()).await else {
                    continue;
                };
                for entry in entries {
                    let name = entry.file_name();
                    if !valid_name(&name) {
                        continue;
                    }
                    visited += 1;
                    if visited > 2_000 {
                        break;
                    }
                    let attrs = entry.metadata();
                    if attrs.is_symlink() {
                        continue;
                    }
                    let Ok(full) = child_path(&cur, &name) else {
                        continue;
                    };
                    let is_dir = attrs.is_dir();
                    if wildcard_match(&name, &needle) {
                        hits.push(FindHit {
                            name,
                            dir: cur.clone(),
                            path: full.clone(),
                            is_dir,
                            size: attrs.size.unwrap_or(0),
                        });
                        if hits.len() >= 50 {
                            break;
                        }
                    }
                    if is_dir && depth < 8 {
                        stack.push((full, depth + 1));
                    }
                }
            }
            Ok(hits)
        })
        .await
}

#[tauri::command]
pub async fn kill_process(
    state: State<'_, Native>,
    id: String,
    pid: u32,
    force: Option<bool>,
) -> Result<()> {
    let remote = state.remote(&id)?;
    remote
        .run(10, remote.kill_process(pid, force.unwrap_or(false)))
        .await
}

#[tauri::command]
pub async fn list_services(state: State<'_, Native>, id: String) -> Result<Vec<monitor::ServiceInfo>> {
    let remote = state.remote(&id)?;
    remote.run(12, remote.list_services()).await
}

#[tauri::command]
pub async fn service_action(
    state: State<'_, Native>,
    id: String,
    unit: String,
    action: String,
) -> Result<String> {
    let remote = state.remote(&id)?;
    remote.run(20, remote.service_action(&unit, &action)).await
}

#[tauri::command]
pub async fn metrics(state: State<'_, Native>, id: String) -> Result<monitor::Metrics> {
    let remote = state.remote(&id)?;
    remote.run(12, remote.sample()).await
}

#[tauri::command]
pub async fn ssh_ping(state: State<'_, Native>, id: String) -> Result<u32> {
    let remote = state.remote(&id)?;
    remote.ping_ms().await
}

#[tauri::command]
pub async fn system_info(state: State<'_, Native>, id: String) -> Result<monitor::SystemInfo> {
    let remote = state.remote(&id)?;
    remote.run(10, remote.system_info()).await
}

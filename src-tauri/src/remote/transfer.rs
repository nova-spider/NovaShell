#[path = "resume.rs"]
pub(crate) mod resume;
use super::{child_path, sftp_error, valid_name, Remote, Result};
use russh_sftp::{
    client::SftpSession,
    protocol::{FileAttributes, OpenFlags, StatusCode},
};
use serde::Serialize;
use std::{
    future::Future,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tauri::ipc::Channel;
use tempfile::NamedTempFile;
use tokio::{
    fs::File,
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    time::timeout,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const MAX_TREE_DEPTH: usize = 32;
const MAX_TREE_FILES: usize = 5_000;
pub(super) const COPY_BUF_BYTES: usize = 512 * 1024;
const PIPE_BUF_BYTES: usize = 256 * 1024;
const PIPE_MIN_BYTES: u64 = 256 * 1024;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(80);

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub(in crate::remote) struct Progress {
    pub(in crate::remote) done: u64,
    pub(in crate::remote) total: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::remote) current_file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::remote) files_done: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::remote) files_total: Option<usize>,
}

// 只有本机文件选择器能提供读写路径。远端名称仅作为建议，不能带盘符、设备名或分隔符。
pub(super) fn suggested_filename(name: &str) -> &str {
    let base = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    if name
        .chars()
        .any(|c| !(c.is_alphanumeric() || " .-_()[]+".contains(c)))
        || name.ends_with([' ', '.'])
        || name.is_empty()
        || matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (base.starts_with("COM") || base.starts_with("LPT")) && base.chars().count() == 4
    {
        "download.bin"
    } else {
        name
    }
}

pub(super) struct Transfer<'a> {
    pub(super) web_assets: bool,
    remote: &'a Remote,
    task_id: String,
    stop: CancellationToken,
    progress: Option<Channel<Progress>>,
}

impl Remote {
    pub(super) fn start_transfer(
        &self,
        task_id: Option<String>,
        progress: Option<Channel<Progress>>,
    ) -> Result<Transfer<'_>> {
        let id = task_id
            .filter(|s| !s.is_empty() && s.len() <= 128)
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        let mut active = self.transfers.lock().unwrap();
        if active.len() >= 32 {
            return Err("传输队列已满，请等待部分任务完成".into());
        }
        if active.contains_key(&id) {
            return Err("重复的传输任务标识".into());
        }
        let stop = self.stop.child_token();
        active.insert(id.clone(), stop.clone());
        Ok(Transfer {
            web_assets: false,
            remote: self,
            task_id: id,
            stop,
            progress,
        })
    }
}

impl Drop for Transfer<'_> {
    fn drop(&mut self) {
        self.remote.transfers.lock().unwrap().remove(&self.task_id);
    }
}

pub(in crate::remote) struct LocalTree {
    pub(in crate::remote) dirs: Vec<String>,
    pub(in crate::remote) files: Vec<(PathBuf, String, u64)>,
}

pub(in crate::remote) async fn collect_local_tree(root: &Path) -> Result<LocalTree> {
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    let mut stack: Vec<(PathBuf, String, usize)> = vec![(root.to_path_buf(), String::new(), 0)];
    while let Some((current, rel, depth)) = stack.pop() {
        if depth > MAX_TREE_DEPTH {
            return Err("目录层级超过 32 层，已中止遍历".into());
        }
        let mut rd = tokio::fs::read_dir(&current)
            .await
            .map_err(|_| "无法读取本机目录")?;
        while let Some(entry) = rd.next_entry().await.map_err(|_| "读取本机目录失败")? {
            let entry_path = entry.path();
            let meta = tokio::fs::symlink_metadata(&entry_path)
                .await
                .map_err(|_| "无法读取本机文件元数据")?;
            if meta.file_type().is_symlink() {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if !valid_name(&name) {
                continue;
            }
            let next_rel = if rel.is_empty() {
                name
            } else {
                format!("{rel}/{name}")
            };
            if meta.is_dir() {
                dirs.push(next_rel.clone());
                stack.push((entry_path, next_rel, depth + 1));
            } else if meta.is_file() {
                if files.len() >= MAX_TREE_FILES {
                    return Err("目录内文件数超过 5,000 个，请压缩后上传".into());
                }
                let size = meta.len();
                files.push((entry_path, next_rel, size));
            }
        }
    }
    Ok(LocalTree { dirs, files })
}

pub(in crate::remote) async fn ensure_remote_dir(sftp: &SftpSession, path: &str) -> Result<()> {
    match sftp.symlink_metadata(path).await {
        Ok(meta) if meta.is_dir() => Ok(()),
        Ok(_) => Err(format!("远端路径 {path} 已存在且不是目录")),
        Err(russh_sftp::client::error::Error::Status(s))
            if s.status_code == StatusCode::NoSuchFile =>
        {
            sftp.create_dir(path).await.map_err(sftp_error)
        }
        Err(err) => Err(sftp_error(err)),
    }
}

impl Transfer<'_> {
    async fn cancellable<T>(&self, future: impl Future<Output = Result<T>>) -> Result<T> {
        tokio::select! {
            biased;
            _=self.stop.cancelled()=>Err("传输已取消".into()),
            result=future=>result,
        }
    }

    async fn acquire_slot(&self) -> Result<tokio::sync::OwnedSemaphorePermit> {
        self.cancellable(async {
            self.remote
                .transfer_slots
                .clone()
                .acquire_owned()
                .await
                .map_err(|_| "会话已关闭".to_owned())
        })
        .await
    }

    #[cfg(test)]
    pub(super) async fn upload(&self, dir: &str, source: &Path) -> Result<String> {
        self.upload_with_progress(dir, source, false, 0, None, None)
            .await
            .map(|(name, _)| name)
    }

    pub(super) async fn upload_with_progress(
        &self,
        dir: &str,
        source: &Path,
        overwrite: bool,
        base_done: u64,
        overall_total: Option<u64>,
        file_counts: Option<(usize, usize)>,
    ) -> Result<(String, u64)> {
        let name = source
            .file_name()
            .and_then(|f| f.to_str())
            .ok_or("无效文件名")?;
        let dest = child_path(dir, name)?;
        let size = self
            .single(
                source,
                &dest,
                true,
                overwrite,
                (base_done, overall_total, file_counts),
                None,
            )
            .await?;
        Ok((name.to_owned(), size))
    }

    #[cfg(test)]
    pub(super) async fn upload_directory(
        &self,
        remote_parent: &str,
        local_dir: &Path,
        overwrite: bool,
    ) -> Result<(String, usize, u64)> {
        let out = self
            .upload_set(remote_parent, vec![local_dir.to_path_buf()], overwrite)
            .await?;
        Ok((out.name, out.files, out.size))
    }

    #[cfg(test)]
    pub(super) async fn download(&self, source: &str, dest: &Path) -> Result<u64> {
        self.download_with_overwrite(source, dest, false).await
    }

    pub(super) async fn download_with_overwrite(
        &self,
        source: &str,
        dest: &Path,
        overwrite: bool,
    ) -> Result<u64> {
        self.single(dest, source, false, overwrite, (0, None, None), None)
            .await
    }

    pub(super) async fn download_directory(
        &self,
        remote_dir: &str,
        local_parent: &Path,
        dir_name: &str,
    ) -> Result<(String, usize, u64)> {
        let parent = remote_dir.rsplit_once('/').ok_or("目录路径无效")?.0;
        let out = self
            .download_set(
                if parent.is_empty() { "/" } else { parent },
                local_parent,
                vec![dir_name.into()],
            )
            .await?;
        Ok((out.name, out.files, out.size))
    }
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
async fn copy_file<R: AsyncRead + Unpin, W: AsyncWrite + Unpin>(
    reader: &mut R,
    writer: &mut W,
    file_total: u64,
    base_done: u64,
    overall_total: u64,
    current_file: Option<&str>,
    file_counts: Option<(usize, usize)>,
    progress: Option<&Channel<Progress>>,
) -> Result<()> {
    copy_file_stream(
        reader,
        writer,
        file_total,
        base_done,
        overall_total,
        current_file,
        file_counts,
        progress,
        true,
        None,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn copy_file_stream<R: AsyncRead + Unpin, W: AsyncWrite + Unpin>(
    reader: &mut R,
    writer: &mut W,
    file_total: u64,
    base_done: u64,
    overall_total: u64,
    current_file: Option<&str>,
    file_counts: Option<(usize, usize)>,
    progress: Option<&Channel<Progress>>,
    flush_writer: bool,
    on_delta: Option<&(dyn Fn(u64) + Send + Sync)>,
) -> Result<()> {
    let report = |done| {
        if on_delta.is_some() {
            return;
        }
        if let Some(channel) = progress {
            let _ = channel.send(Progress {
                done: base_done.saturating_add(done),
                total: overall_total,
                current_file: current_file.map(str::to_owned),
                files_done: file_counts.map(|(d, _)| d),
                files_total: file_counts.map(|(_, t)| t),
            });
        }
    };
    let mut done = 0;
    let mut last = Instant::now();
    let buf_len = (file_total.saturating_add(1) as usize).clamp(4096, COPY_BUF_BYTES);
    let mut buf = vec![0; buf_len];
    report(0);
    loop {
        let n = timeout(Duration::from_secs(30), reader.read(&mut buf))
            .await
            .map_err(|_| "读取超时")?
            .map_err(|_| "读取文件失败")?;
        if n == 0 {
            break;
        }
        if n as u64 > file_total - done {
            return Err("源文件已改变，传输中止".into());
        }
        timeout(Duration::from_secs(30), writer.write_all(&buf[..n]))
            .await
            .map_err(|_| "写入超时")?
            .map_err(|_| "写入失败，请检查权限和可用空间")?;
        done += n as u64;
        if let Some(cb) = on_delta {
            cb(n as u64);
        } else if last.elapsed() >= PROGRESS_INTERVAL {
            report(done);
            last = Instant::now();
        }
    }
    if done != file_total {
        return Err("传输不完整，请重试".into());
    }
    if flush_writer {
        timeout(Duration::from_secs(30), writer.flush())
            .await
            .map_err(|_| "写入超时")?
            .map_err(|_| "文件写入失败")?;
    }
    report(done);
    Ok(())
}

/// Zero-allocation double-buffered upload pipeline overlapping blocking local disk reads
/// with async SFTP writes using two recycled 256 KiB buffers (512 KiB peak RAM).
#[allow(clippy::too_many_arguments)]
pub(super) async fn upload_pipelined<W: AsyncWrite + Unpin>(
    local: std::fs::File,
    writer: &mut W,
    file_total: u64,
    base_done: u64,
    overall_total: u64,
    current_file: Option<&str>,
    file_counts: Option<(usize, usize)>,
    progress: Option<&Channel<Progress>>,
) -> (Result<()>, std::fs::File) {
    use std::io::Read;
    let (data_tx, mut data_rx) = tokio::sync::mpsc::channel::<Result<(Vec<u8>, usize)>>(2);
    let (free_tx, mut free_rx) = tokio::sync::mpsc::channel::<Vec<u8>>(2);
    let _ = free_tx.try_send(vec![0u8; PIPE_BUF_BYTES]);
    let _ = free_tx.try_send(vec![0u8; PIPE_BUF_BYTES]);

    let reader_task = tokio::task::spawn_blocking(move || {
        let mut file = local;
        while let Some(mut buf) = free_rx.blocking_recv() {
            let mut filled = 0usize;
            while filled < buf.len() {
                match file.read(&mut buf[filled..]) {
                    Ok(0) => break,
                    Ok(n) => filled += n,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => {
                        let _ = data_tx.blocking_send(Err("读取文件失败".into()));
                        return file;
                    }
                }
            }
            if filled == 0 {
                break;
            }
            if data_tx.blocking_send(Ok((buf, filled))).is_err() {
                break;
            }
        }
        file
    });

    let report = |done| {
        if let Some(channel) = progress {
            let _ = channel.send(Progress {
                done: base_done.saturating_add(done),
                total: overall_total,
                current_file: current_file.map(str::to_owned),
                files_done: file_counts.map(|(d, _)| d),
                files_total: file_counts.map(|(_, t)| t),
            });
        }
    };

    let mut done = 0u64;
    let mut last = Instant::now();
    report(0);
    let mut status: Result<()> = Ok(());
    while let Some(chunk) = data_rx.recv().await {
        match chunk {
            Ok((buf, n)) => {
                if n as u64 > file_total.saturating_sub(done) {
                    status = Err("源文件已改变，传输中止".into());
                    break;
                }
                match timeout(Duration::from_secs(30), writer.write_all(&buf[..n])).await {
                    Ok(Ok(())) => {}
                    Ok(Err(_)) => {
                        status = Err("写入失败，请检查权限和可用空间".into());
                        break;
                    }
                    Err(_) => {
                        status = Err("写入超时".into());
                        break;
                    }
                }
                done += n as u64;
                let _ = free_tx.try_send(buf);
                if last.elapsed() >= PROGRESS_INTERVAL {
                    report(done);
                    last = Instant::now();
                }
            }
            Err(e) => {
                status = Err(e);
                break;
            }
        }
    }
    drop(free_tx);
    drop(data_rx);
    let file = reader_task.await.expect("upload disk reader task");
    if status.is_ok() {
        if done != file_total {
            status = Err("传输不完整，请重试".into());
        } else {
            report(done);
        }
    }
    (status, file)
}

/// Zero-allocation double-buffered download pipeline overlapping async SFTP reads
/// with blocking local disk writes using two recycled 256 KiB buffers (512 KiB peak RAM).
#[allow(clippy::too_many_arguments)]
pub(super) async fn download_pipelined<R: AsyncRead + Unpin>(
    reader: &mut R,
    local: std::fs::File,
    file_total: u64,
    base_done: u64,
    overall_total: u64,
    current_file: Option<&str>,
    file_counts: Option<(usize, usize)>,
    progress: Option<&Channel<Progress>>,
) -> (Result<()>, std::fs::File) {
    use std::io::Write;
    let (data_tx, mut data_rx) = tokio::sync::mpsc::channel::<(Vec<u8>, usize)>(2);
    let (free_tx, mut free_rx) = tokio::sync::mpsc::channel::<Vec<u8>>(2);
    let _ = free_tx.try_send(vec![0u8; PIPE_BUF_BYTES]);
    let _ = free_tx.try_send(vec![0u8; PIPE_BUF_BYTES]);

    let writer_task = tokio::task::spawn_blocking(move || {
        let mut file = local;
        let mut write_err: Option<String> = None;
        while let Some((buf, n)) = data_rx.blocking_recv() {
            if write_err.is_none() {
                if file.write_all(&buf[..n]).is_err() {
                    write_err = Some("写入失败，请检查权限和可用空间".into());
                }
            }
            let _ = free_tx.blocking_send(buf);
            if write_err.is_some() {
                break;
            }
        }
        (write_err, file)
    });

    let report = |done| {
        if let Some(channel) = progress {
            let _ = channel.send(Progress {
                done: base_done.saturating_add(done),
                total: overall_total,
                current_file: current_file.map(str::to_owned),
                files_done: file_counts.map(|(d, _)| d),
                files_total: file_counts.map(|(_, t)| t),
            });
        }
    };

    let mut done = 0u64;
    let mut last = Instant::now();
    report(0);
    let mut status: Result<()> = Ok(());
    loop {
        let Some(mut buf) = free_rx.recv().await else {
            break;
        };
        let mut filled = 0usize;
        let mut eof = false;
        while filled < buf.len() {
            match timeout(Duration::from_secs(30), reader.read(&mut buf[filled..])).await {
                Ok(Ok(0)) => {
                    eof = true;
                    break;
                }
                Ok(Ok(n)) => {
                    if n as u64 > file_total.saturating_sub(done + filled as u64) {
                        status = Err("源文件已改变，传输中止".into());
                        eof = true;
                        break;
                    }
                    filled += n;
                    if done + filled as u64 == file_total {
                        break;
                    }
                }
                Ok(Err(_)) => {
                    status = Err("读取文件失败".into());
                    eof = true;
                    break;
                }
                Err(_) => {
                    status = Err("读取超时".into());
                    eof = true;
                    break;
                }
            }
        }
        if filled > 0 {
            done += filled as u64;
            if data_tx.send((buf, filled)).await.is_err() {
                break;
            }
            if last.elapsed() >= PROGRESS_INTERVAL {
                report(done);
                last = Instant::now();
            }
        }
        if eof || status.is_err() || done >= file_total {
            if status.is_ok() && !eof && done == file_total {
                let mut probe = [0u8; 1];
                match timeout(Duration::from_secs(30), reader.read(&mut probe)).await {
                    Ok(Ok(0)) => {}
                    Ok(Ok(_)) => status = Err("源文件已改变，传输中止".into()),
                    Ok(Err(_)) => status = Err("读取文件失败".into()),
                    Err(_) => status = Err("读取超时".into()),
                }
            }
            break;
        }
    }
    drop(data_tx);
    drop(free_rx);
    let (write_err, file) = writer_task.await.expect("download disk writer task");
    if let Some(err) = write_err {
        status = Err(err);
    } else if status.is_ok() {
        if done != file_total {
            status = Err("传输不完整，请重试".into());
        } else {
            report(done);
        }
    }
    (status, file)
}

pub(super) fn should_pipeline(bytes: u64, on_delta_present: bool) -> bool {
    !on_delta_present && bytes >= PIPE_MIN_BYTES
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_name_cannot_suggest_device_stream_or_path() {
        for name in [
            r"..\a",
            "C:foo",
            "NUL.txt",
            "com2",
            "aux",
            "Lpt¹.txt",
            "a:b",
            ".",
            "x/abc",
            "foo ",
        ] {
            assert_eq!(suggested_filename(name), "download.bin");
        }
        assert_eq!(suggested_filename("脚本 1.sh"), "脚本 1.sh");
    }

    #[tokio::test]
    async fn copy_rejects_short_or_growing_source() {
        let mut result = Vec::new();
        assert!(
            copy_file(&mut &b"hello"[..], &mut result, 6, 0, 6, None, None, None)
                .await
                .is_err()
        );
        assert!(
            copy_file(&mut &b"hello"[..], &mut result, 4, 0, 4, None, None, None)
                .await
                .is_err()
        );
        assert_eq!(result, b"hello");
    }

    #[tokio::test]
    async fn collect_local_tree_walks_nested_unicode_dirs() {
        let root = tempfile::tempdir().unwrap();
        let nested = root.path().join("子目录").join("deep");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(root.path().join("a.txt"), b"hello").unwrap();
        std::fs::write(nested.join("中文.log"), b"12345678").unwrap();

        let tree = collect_local_tree(root.path()).await.unwrap();
        assert_eq!(tree.files.len(), 2);
        assert_eq!(tree.files.iter().map(|f| f.2).sum::<u64>(), 13);
        assert!(tree.dirs.iter().any(|d| d == "子目录"));
        assert!(tree.dirs.iter().any(|d| d == "子目录/deep"));
    }
}

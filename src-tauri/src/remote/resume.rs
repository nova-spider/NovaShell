//! Durable SFTP jobs. Each active file resumes at its actual staging length.
use super::*;
#[path = "batch_transfer.rs"]
mod batch_transfer;
use crate::remote::{Native, Peer, TransferOutcome};
use serde::Deserialize;
use std::fs;
use tauri::{ipc::JavaScriptChannelId, State, Webview};
use tokio::io::{AsyncSeek, AsyncSeekExt, BufWriter, SeekFrom};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct Stamp {
    size: u64,
    modified: Option<u128>,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Job {
    #[serde(default)]
    web_assets: bool,
    #[serde(default)]
    server_mode: bool,
    key: String,
    peer: Peer,
    upload: bool,
    local: PathBuf,
    remote: String,
    source: Stamp,
    target: Option<Stamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    batch: Option<batch_transfer::Plan>,
    #[serde(skip)]
    completed: usize,
}

const MAX_RECORD_BYTES: u64 = 64 * 1024 * 1024;
pub(super) struct Record {
    job: Job,
    path: PathBuf,
    _lock: fs::File,
}

impl Job {
    fn part(&self) -> String {
        format!(".novashell-{}.part", self.key)
    }
    fn remote_part(&self) -> Result<String> {
        let (dir, _) = self.remote.rsplit_once('/').ok_or("无效远端路径")?;
        child_path(if dir.is_empty() { "/" } else { dir }, &self.part())
    }
    fn local_part(&self) -> PathBuf {
        self.local.with_file_name(self.part())
    }
    fn save(self, root: &Path) -> Result<Record> {
        fs::create_dir_all(root).map_err(|_| "无法创建续传目录")?;
        let path = root.join(format!("{}.json", self.key));
        let file = self.publish(&path)?;
        Ok(Record {
            job: self,
            path,
            _lock: file,
        })
    }
    fn publish(&self, path: &Path) -> Result<fs::File> {
        let root = path.parent().ok_or("续传路径无效")?;
        let temp = NamedTempFile::new_in(root).map_err(|_| "无法创建续传记录")?;
        let file = temp.as_file();
        file.try_lock().map_err(|_| "续传记录被占用")?;
        let data = serde_json::to_vec(&self).map_err(|_| "写入续传记录失败")?;
        std::io::Write::write_all(&mut &*file, &data).map_err(|_| "写入续传记录失败")?;
        if file.metadata().map_err(|_| "无法读取记录大小")?.len() > MAX_RECORD_BYTES {
            return Err("任务清单过大，请分批传输".into());
        }
        temp.persist_noclobber(path)
            .map_err(|_| "无法保存续传清单".into())
    }
}
impl Record {
    // Windows cannot replace an open locked manifest. Keep the selection locked
    // and publish its completed scan under a separate, immutable name.
    fn install(mut self, mut job: Job) -> Result<Self> {
        job.key = self.job.key.clone();
        job.publish(&self.path.with_extension("plan"))?;
        self.job = job;
        Ok(self)
    }
    fn load(remote: &Remote, key: &str) -> Result<Self> {
        if key.len() != 36 || !key.bytes().all(|c| c.is_ascii_hexdigit() || c == b'-') {
            return Err("无效的续传编号".into());
        }
        let path = remote.resume_dir.join(format!("{key}.json"));
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .map_err(|_| "续传记录不存在")?;
        file.try_lock().map_err(|_| "传输正在进行")?;
        let plan = match fs::File::open(path.with_extension("plan")) {
            Ok(plan) => Some(plan),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => return Err("无法读取任务清单".into()),
        };
        let input = plan.as_ref().unwrap_or(&file);
        if input.metadata().map_err(|_| "记录读取失败")?.len() > MAX_RECORD_BYTES {
            return Err("续传记录过大".into());
        }
        let mut job: Job = serde_json::from_reader(std::io::BufReader::new(input))
            .map_err(|_| "续传记录已损坏")?;
        if job.peer != remote.peer
            || job.key != key
            || !job.local.is_absolute()
            || !job.remote.starts_with('/')
        {
            return Err("续传记录与当前连接不匹配".into());
        }
        if let Some(plan) = &job.batch {
            job.completed = plan.read_position(&path)?;
        }
        Ok(Self {
            job,
            path,
            _lock: file,
        })
    }
    fn finish(self) -> Result<()> {
        fs::remove_file(&self.path).map_err(|_| "无法清除续传记录")?;
        if self.job.batch.is_some() {
            let _ = fs::remove_file(self.path.with_extension("index"));
            let _ = fs::remove_file(self.path.with_extension("plan"));
        }
        Ok(())
    }
}
fn pending(remote: &Remote) -> Vec<Job> {
    let mut jobs = Vec::new();
    if let Ok(entries) = fs::read_dir(&remote.resume_dir) {
        for entry in entries.flatten() {
            if let Some(key) = entry
                .file_name()
                .to_str()
                .and_then(|s| s.strip_suffix(".json"))
            {
                if let Ok(record) = Record::load(remote, key) {
                    jobs.push(record.job)
                }
            }
        }
    }
    jobs
}

fn local_stamp(meta: std::fs::Metadata) -> Result<Stamp> {
    if !meta.is_file() {
        return Err("仅支持普通文件，不能使用目录或符号链接".into());
    }
    Ok(Stamp {
        size: meta.len(),
        modified: meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos()),
    })
}
async fn local_info(path: &Path) -> Result<Option<Stamp>> {
    match tokio::fs::symlink_metadata(path).await {
        Ok(meta) => local_stamp(meta).map(Some),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err("无法访问本机文件".into()),
    }
}
fn remote_stamp(meta: FileAttributes) -> Result<Stamp> {
    if !meta.is_regular() {
        return Err("仅支持远端普通文件，不能使用目录或符号链接".into());
    }
    Ok(Stamp {
        size: meta.size.ok_or("远端文件大小未知")?,
        modified: meta.mtime.map(u128::from),
    })
}
async fn remote_info(sftp: &SftpSession, path: &str) -> Result<Option<Stamp>> {
    match sftp.symlink_metadata(path).await {
        Ok(meta) => remote_stamp(meta).map(Some),
        Err(russh_sftp::client::error::Error::Status(s))
            if s.status_code == StatusCode::NoSuchFile =>
        {
            Ok(None)
        }
        Err(e) => Err(sftp_error(e)),
    }
}

// Compare bounded windows so a reconnect does not download the entire prefix again.
async fn align<A: AsyncRead + AsyncSeek + Unpin, B: AsyncRead + AsyncSeek + Unpin>(
    a: &mut A,
    b: &mut B,
    offset: u64,
    total: u64,
) -> Result<()> {
    if offset > total {
        return Err("临时文件超过源文件长度，已拒绝续传".into());
    }
    let len = offset.min(65536);
    let mut x = vec![0; len as usize];
    let mut y = x.clone();
    let mut last = None;
    for pos in [0, (offset - len) / 2, offset - len] {
        if len == 0 || last == Some(pos) {
            continue;
        }
        last = Some(pos);
        a.seek(SeekFrom::Start(pos))
            .await
            .map_err(|_| "无法定位本机文件")?;
        b.seek(SeekFrom::Start(pos))
            .await
            .map_err(|_| "无法定位远端文件")?;
        a.read_exact(&mut x).await.map_err(|_| "无法读取本机断点")?;
        b.read_exact(&mut y).await.map_err(|_| "无法读取远端断点")?;
        if x != y {
            return Err("断点内容不匹配，已停止续传，请重新传输".into());
        }
    }
    a.seek(SeekFrom::Start(offset))
        .await
        .map_err(|_| "无法定位本机文件")?;
    b.seek(SeekFrom::Start(offset))
        .await
        .map_err(|_| "无法定位远端文件")?;
    Ok(())
}

fn private_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.split('/').any(|part| part.starts_with('.') && part != ".well-known")
        || matches!(lower.rsplit('/').next(), Some("id_rsa" | "id_ed25519" | "id_ecdsa" | "credentials"))
        || [".key", ".pem", ".p12", ".pfx", ".jks"].iter().any(|ext| lower.ends_with(ext))
}

async fn set_upload_mode(sftp: &SftpSession, path: &str, mode: u32) -> Result<()> {
    sftp.set_metadata(path, FileAttributes {
        permissions: Some(mode),
        ..Default::default()
    }).await.map_err(|e| format!("无法设置上传权限 {mode:o}：{path}，{}", sftp_error(e)))
}

type Group = (u64, Option<u64>, Option<(usize, usize)>);
impl Transfer<'_> {
    // SFTP does not report umask. Sample an empty sibling once per directory per SSH session.
    async fn new_file_mode(&self, sftp: &SftpSession, part: &str) -> u32 {
        let dir = part.rsplit_once('/').unwrap().0;
        if let Some(&mode) = self.remote.dir_modes.lock().unwrap().get(dir) {
            return mode;
        }
        let probe = format!("{dir}/.novashell-{}.mode", Uuid::new_v4());
        let flags = OpenFlags::CREATE | OpenFlags::WRITE | OpenFlags::EXCLUDE;
        let Ok(file) = sftp.open_with_flags(probe.as_str(), flags).await else {
            return 0o600;
        };
        let closed = file.close().await;
        let attrs = sftp.symlink_metadata(probe.as_str()).await;
        let removed = sftp.remove_file(probe.as_str()).await;
        let mode = match attrs {
            Ok(a) if closed.is_ok() && removed.is_ok() && a.is_regular() => {
                0o600 | (a.permissions.unwrap_or_default() & 0o044)
            }
            _ => 0o600,
        };
        self.remote.cache_dir_mode(dir, mode);
        mode
    }

    pub(super) async fn single(
        &self,
        local: &Path,
        remote: &str,
        upload: bool,
        overwrite: bool,
        group: Group,
        record: Option<Record>,
    ) -> Result<u64> {
        let _permit = self.acquire_slot().await?;
        self.cancellable(async {
            let mut sftp = self.remote.sftp().await?;
            let (l, r) = match tokio::try_join!(local_info(local), remote_info(&sftp, remote)) {
                Ok(pair) => pair,
                Err(err) if sftp.was_reused() && err.starts_with("SFTP ") => {
                    sftp.discard();
                    sftp = self.remote.sftp_fresh().await?;
                    tokio::try_join!(local_info(local), remote_info(&sftp, remote))?
                }
                Err(err) => return Err(err),
            };
            let (source, target) = if upload { (l, r) } else { (r, l) };
            let source = source.ok_or("源文件不存在")?;
            if target.is_some() && !overwrite {
                sftp.mark_healthy();
                return Err("目标已存在，请更换名称".into());
            }
            let resumed = record.is_some();
            let record = match record {
                Some(rec) => {
                    if rec.job.source != source || rec.job.target != target {
                        sftp.mark_healthy();
                        return Err("源文件或目标已改变，已拒绝续传".into());
                    }
                    rec
                }
                None => Job {
                    web_assets: false,
                    server_mode: upload,
                    key: Uuid::new_v4().to_string(),
                    peer: self.remote.peer.clone(),
                    local: local.to_path_buf(),
                    remote: remote.into(),
                    upload,
                    source,
                    target,
                    completed: 0,
                    batch: None,
                }
                .save(&self.remote.resume_dir)?,
            };
            let total = self
                .copy_staged(&sftp, &record.job, group, resumed, None)
                .await?;
            sftp.mark_healthy();
            record.finish()?;
            Ok(total)
        })
        .await
    }

    async fn copy_staged(
        &self,
        sftp: &SftpSession,
        job: &Job,
        group: Group,
        resumed: bool,
        on_delta: Option<&(dyn Fn(u64) + Send + Sync)>,
    ) -> Result<u64> {
        let local = job.local.as_path();
        let remote = job.remote.as_str();
        let upload = job.upload;
        let total = job.source.size;
        let (base, grand, counts) = group;
        let name = remote.rsplit('/').next();
        let mut retry_pool = None;
        if upload {
            let mut input = File::open(local).await.map_err(|_| "无法打开本机源文件")?;
            let part = job.remote_part()?;
            let previous = if resumed {
                remote_info(sftp, &part).await?
            } else {
                None
            };
            let offset = previous.as_ref().map_or(0, |s| s.size);
            let mut output = if previous.is_some() {
                sftp.open_with_flags(part.as_str(), OpenFlags::WRITE | OpenFlags::READ)
                    .await
                    .map_err(sftp_error)?
            } else {
                sftp.open_with_flags_and_attributes(
                    part.as_str(),
                    OpenFlags::CREATE | OpenFlags::WRITE | OpenFlags::EXCLUDE,
                    FileAttributes {
                        permissions: Some(0o600),
                        ..Default::default()
                    },
                )
                .await
                .map_err(sftp_error)?
            };
            if resumed {
                align(&mut input, &mut output, offset, total).await?
            }
            let mut done = offset;
            let mut retries = 0u32;
            loop {
                let copy_res = if should_pipeline(total - done, on_delta.is_some()) {
                    let std_in = input.into_std().await;
                    let (res, std_in) = upload_pipelined(
                        std_in,
                        &mut output,
                        total - done,
                        base + done,
                        grand.unwrap_or(total),
                        name,
                        counts,
                        self.progress.as_ref(),
                    )
                    .await;
                    input = File::from_std(std_in);
                    res
                } else {
                    copy_file_stream(
                        &mut input,
                        &mut output,
                        total - done,
                        base + done,
                        grand.unwrap_or(total),
                        name,
                        counts,
                        self.progress.as_ref(),
                        false,
                        on_delta,
                    )
                    .await
                };
                match copy_res {
                    Ok(()) => break,
                    Err(e)
                        if retries < 2
                            && on_delta.is_none()
                            && !self.stop.is_cancelled()
                            && !self.remote.ssh.is_closed()
                            && matches!(
                                e.as_str(),
                                "写入超时" | "写入失败，请检查权限和可用空间"
                            ) =>
                    {
                        retries += 1;
                        drop(output);
                        tokio::time::sleep(Duration::from_millis(if retries == 1 { 300 } else { 1000 })).await;
                        let fresh = self.remote.sftp_fresh().await?;
                        let active_sftp: &SftpSession = retry_pool.insert(fresh);
                        done = remote_info(active_sftp, &part)
                            .await?
                            .map_or(0, |s| s.size);
                        output = active_sftp
                            .open_with_flags(part.as_str(), OpenFlags::WRITE | OpenFlags::READ)
                            .await
                            .map_err(sftp_error)?;
                        align(&mut input, &mut output, done, total).await?;
                    }
                    Err(e) => return Err(e),
                }
            }
            let active_sftp: &SftpSession = retry_pool.as_deref().unwrap_or(sftp);
            output.close().await.map_err(|_| "服务器未确认写入")?;
            let (local_now, part_now, target_now) = tokio::try_join!(
                local_info(local),
                remote_info(active_sftp, &part),
                remote_info(active_sftp, remote)
            )?;
            if local_now.as_ref() != Some(&job.source)
                || part_now.map(|s| s.size) != Some(total)
                || target_now != job.target
            {
                return Err("文件已改变，未发布上传结果".into());
            }
            if job.target.is_some() {
                let mut attrs = active_sftp
                    .symlink_metadata(remote)
                    .await
                    .map_err(sftp_error)?;
                if Some(remote_stamp(attrs.clone())?) != job.target {
                    return Err("上传目标已改变".into());
                }
                if job.web_assets && !private_path(remote) {
                    let mode = attrs.permissions.ok_or("无法确认原文件权限")?;
                    if mode & 0o7000 != 0 {
                        return Err("不支持覆盖带特殊权限的文件".into());
                    }
                    attrs.permissions = Some(0o644);
                }
                crate::remote::text::preserve_permissions(active_sftp, &part, &attrs).await?;
                if !active_sftp
                    .posix_rename(part.as_str(), remote)
                    .await
                    .map_err(sftp_error)?
                {
                    return Err("服务器不支持原子覆盖，原件已保留，请改名上传".into());
                }
            } else {
                // Staging stays private until the transfer and validation finish.
                let mode = if private_path(remote) {
                    0o600
                } else if job.web_assets {
                    0o644
                } else if job.server_mode {
                    self.new_file_mode(active_sftp, &part).await
                } else {
                    0o600
                };
                if mode != 0o600 {
                    set_upload_mode(active_sftp, &part, mode).await?;
                }
                active_sftp
                    .rename(part.as_str(), remote)
                    .await
                    .map_err(sftp_error)?;
            }
            if let Some(mut pooled) = retry_pool {
                pooled.mark_healthy();
            }
        } else {
            let part = job.local_part();
            let previous = if resumed {
                local_info(&part).await?
            } else {
                None
            };
            let offset = previous.as_ref().map_or(0, |s| s.size);
            let mut input = sftp.open(remote).await.map_err(sftp_error)?;
            let mut raw_output = tokio::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(previous.is_none())
                .open(&part)
                .await
                .map_err(|_| "无法打开下载临时文件")?;
            if resumed {
                align(&mut raw_output, &mut input, offset, total).await?
            }
            let buf_cap = (total.max(1) as usize).min(COPY_BUF_BYTES);
            let mut file = raw_output;
            let mut done = offset;
            let mut retries = 0u32;
            loop {
                let copy_res = if should_pipeline(total - done, on_delta.is_some()) {
                    let std_out = file.into_std().await;
                    let (res, std_out) = download_pipelined(
                        &mut input,
                        std_out,
                        total - done,
                        base + done,
                        grand.unwrap_or(total),
                        name,
                        counts,
                        self.progress.as_ref(),
                    )
                    .await;
                    file = File::from_std(std_out);
                    res
                } else {
                    let mut output = BufWriter::with_capacity(buf_cap, file);
                    let res = copy_file_stream(
                        &mut input,
                        &mut output,
                        total - done,
                        base + done,
                        grand.unwrap_or(total),
                        name,
                        counts,
                        self.progress.as_ref(),
                        true,
                        on_delta,
                    )
                    .await;
                    let _ = output.flush().await;
                    file = output.into_inner();
                    res
                };
                match copy_res {
                    Ok(()) => break,
                    Err(e)
                        if retries < 2
                            && on_delta.is_none()
                            && !self.stop.is_cancelled()
                            && !self.remote.ssh.is_closed()
                            && matches!(e.as_str(), "读取超时" | "读取文件失败") =>
                    {
                        retries += 1;
                        done = file
                            .metadata()
                            .await
                            .map_err(|_| "读取本机文件信息失败")?
                            .len();
                        drop(input);
                        tokio::time::sleep(Duration::from_millis(if retries == 1 { 300 } else { 1000 })).await;
                        let fresh = self.remote.sftp_fresh().await?;
                        let active_sftp: &SftpSession = retry_pool.insert(fresh);
                        input = active_sftp.open(remote).await.map_err(sftp_error)?;
                        if remote_stamp(input.metadata().await.map_err(sftp_error)?)? != job.source
                        {
                            return Err("源文件已改变".into());
                        }
                        align(&mut file, &mut input, done, total).await?;
                    }
                    Err(e) => return Err(e),
                }
            }
            let active_sftp: &SftpSession = retry_pool.as_deref().unwrap_or(sftp);
            let (close_res, sync_res) = tokio::join!(input.close(), file.sync_all());
            close_res.map_err(|_| "远端文件关闭失败")?;
            sync_res.map_err(|_| "写入本机文件失败")?;
            drop(file);
            let (remote_now, local_now, part_now) = tokio::try_join!(
                remote_info(active_sftp, remote),
                local_info(local),
                local_info(&part)
            )?;
            if remote_now.as_ref() != Some(&job.source)
                || local_now != job.target
                || part_now.map(|s| s.size) != Some(total)
            {
                return Err("文件已改变，未发布下载结果".into());
            }
            if job.target.is_some() {
                tokio::fs::rename(&part, local)
                    .await
                    .map_err(|_| "替换本机文件失败，原件已保留")?;
            } else {
                let mut temp =
                    tempfile::TempPath::try_from_path(part).map_err(|_| "无效的下载临时路径")?;
                temp.disable_cleanup(true);
                temp.persist_noclobber(local)
                    .map_err(|_| "目标已存在或目录不可写，已保留临时文件")?;
            }
            if let Some(mut pooled) = retry_pool {
                pooled.mark_healthy();
            }
        }
        Ok(total)
    }
}

#[tauri::command]
pub(crate) fn sftp_pending(
    state: State<'_, Native>,
    id: String,
) -> Result<Vec<batch_transfer::Summary>> {
    Ok(pending(state.remote(&id)?.as_ref())
        .into_iter()
        .map(Into::into)
        .collect())
}
#[tauri::command]
pub(crate) async fn sftp_resume(
    state: State<'_, Native>,
    webview: Webview,
    id: String,
    key: String,
    task_id: String,
    progress: JavaScriptChannelId,
) -> Result<TransferOutcome> {
    let remote = state.remote(&id)?;
    let record = Record::load(&remote, &key)?;
    let transfer = remote.start_transfer(Some(task_id), Some(progress.channel_on(webview)))?;
    if record.job.batch.is_some() {
        return transfer.run_batch(record, true).await;
    }
    let job = record.job.clone();
    let size = transfer
        .single(
            &job.local,
            &job.remote,
            job.upload,
            job.target.is_some(),
            (0, None, None),
            Some(record),
        )
        .await?;
    Ok(TransferOutcome {
        name: job.remote.rsplit('/').next().unwrap_or_default().into(),
        local_path: Some(job.local.to_string_lossy().into_owned()),
        size,
        files: 1,
    })
}
#[tauri::command]
pub(crate) async fn sftp_discard(state: State<'_, Native>, id: String, key: String) -> Result<()> {
    let remote = state.remote(&id)?;
    let record = Record::load(&remote, &key)?;
    let jobs_to_clean: Vec<Job> = if let Some(plan) = record.job.batch.as_ref() {
        plan.active_window(&record.job)
    } else {
        vec![record.job.clone()]
    };
    if !jobs_to_clean.is_empty() {
        if record.job.upload {
            let mut sftp = remote.sftp().await?;
            for job in &jobs_to_clean {
                let part = job.remote_part()?;
                if remote_info(&sftp, &part).await?.is_some() {
                    sftp.remove_file(part).await.map_err(sftp_error)?;
                }
            }
            sftp.mark_healthy();
        } else {
            for job in &jobs_to_clean {
                let part = job.local_part();
                if local_info(&part).await?.is_some() {
                    tokio::fs::remove_file(part)
                        .await
                        .map_err(|_| "无法删除临时文件")?;
                }
            }
        }
    }
    record.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::tests::login_with_files;
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    #[tokio::test]
    async fn reconnect_mixed_tree_and_files() {
        use crate::remote::tests::login_with_tree;
        let temp = tempfile::tempdir().unwrap();
        let files = Arc::new(Mutex::new(HashMap::<String, Vec<u8>>::new()));
        let dirs = Arc::new(Mutex::new(std::collections::HashSet::new()));
        let source = temp.path().join("input");
        let tree = source.join("项目");
        let dest = temp.path().join("output");
        let root = temp.path().join("transfers");
        let large = tree.join("子目录").join("big.bin");
        fs::create_dir_all(tree.join("空目录")).unwrap();
        fs::create_dir_all(large.parent().unwrap()).unwrap();
        fs::create_dir(&dest).unwrap();
        let data: Vec<u8> = (0..3_000_001).map(|n| (n % 251) as u8).collect();
        fs::write(&large, &data).unwrap();
        fs::write(source.join("before"), b"first").unwrap();
        fs::write(source.join("after"), b"last").unwrap();
        for upload in [true, false] {
            let (ssh, _, _) = login_with_tree(false, files.clone(), dirs.clone()).await;
            let mut remote = Remote::new(ssh, CancellationToken::new());
            remote.resume_dir = root.clone();
            {
                let t = remote.start_transfer(None, None).unwrap();
                let copy = async {
                    if upload {
                        t.upload_set(
                            "/",
                            vec![source.join("before"), tree.clone(), source.join("after")],
                            false,
                        )
                        .await
                    } else {
                        t.download_set(
                            "/",
                            &dest,
                            vec!["before".into(), "项目".into(), "after".into()],
                        )
                        .await
                    }
                };
                tokio::pin!(copy);
                loop {
                    tokio::select! {
                        result=&mut copy=>panic!("transfer finished before interruption {:?}",result.err()),
                        _=tokio::time::sleep(Duration::from_millis(1))=>{
                            let written=if upload{
                                files.lock().unwrap().iter().any(|(p,v)|p.ends_with("-1.part") && v.len()>131072)
                            }else{
                                fs::read_dir(dest.join("项目/子目录")).ok().into_iter().flatten().flatten()
                                  .any(|f|f.path().extension().is_some_and(|e|e=="part") && fs::File::open(f.path()).unwrap().metadata().unwrap().len()>131072)
                            };
                            if written {break}
                        }
                    }
                }
                remote.stop.cancel();
                assert_eq!(copy.await.err().unwrap(), "传输已取消");
            }
            drop(remote);
            let (ssh, _, _) = login_with_tree(false, files.clone(), dirs.clone()).await;
            let mut remote = Remote::new(ssh, CancellationToken::new());
            remote.resume_dir = root.clone();
            let jobs = pending(&remote);
            assert_eq!(jobs.len(), 1);
            assert_eq!(jobs[0].completed, 1);
            let t = remote.start_transfer(None, None).unwrap();
            if upload {
                fs::rename(&large, source.join("original")).unwrap();
                fs::write(&large, b"changed").unwrap();
                let record = Record::load(&remote, &jobs[0].key).unwrap();
                assert!(t
                    .run_batch(record, true)
                    .await
                    .err()
                    .unwrap()
                    .contains("源文件已改变"));
                assert!(!files.lock().unwrap().contains_key("/after"));
                fs::remove_file(&large).unwrap();
                fs::rename(source.join("original"), &large).unwrap();
            }
            let record = Record::load(&remote, &jobs[0].key).unwrap();
            let result = t.run_batch(record, true).await.unwrap();
            assert_eq!(result.files, 3);
            assert_eq!(result.size, data.len() as u64 + 9);
            assert!(pending(&remote).is_empty());
            assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
        }
        assert_eq!(fs::read(dest.join("before")).unwrap(), b"first");
        assert_eq!(fs::read(dest.join("项目/子目录/big.bin")).unwrap(), data);
        assert_eq!(fs::read(dest.join("after")).unwrap(), b"last");
        assert!(dest.join("项目/空目录").is_dir());
    }

    #[tokio::test]
    async fn reconnect_both_directions() {
        let temp = tempfile::tempdir().unwrap();
        let files = Arc::new(Mutex::new(HashMap::<String, Vec<u8>>::new()));
        let data: Vec<u8> = (0..2_500_001).map(|n| (n % 251) as u8).collect();
        let local = temp.path().join("本地.bin");
        let dest = temp.path().join("download.bin");
        fs::write(&local, &data).unwrap();
        let root = temp.path().join("transfers");
        for upload in [true, false] {
            let (ssh, _, _) = login_with_files(false, files.clone()).await;
            let mut original = Remote::new(ssh, CancellationToken::new());
            original.resume_dir = root.clone();
            let path = if upload { &local } else { &dest };
            {
                let transfer = original.start_transfer(None, None).unwrap();
                let copy = transfer.single(path, "/data.bin", upload, false, (0, None, None), None);
                tokio::pin!(copy);
                loop {
                    tokio::select! {
                        result=&mut copy=>panic!("expected interruption: {result:?}"),
                        _=tokio::time::sleep(Duration::from_millis(1))=>{
                            let written=if upload {
                                files.lock().unwrap().values().any(|v|v.len()>131072)
                            } else {
                                fs::read_dir(temp.path()).unwrap().flatten().any(|f|f.path().extension().is_some_and(|e|e=="part") && fs::File::open(f.path()).unwrap().metadata().unwrap().len()>131072)
                            };
                            if written {break}
                        }
                    }
                }
                assert!(pending(&original).is_empty());
                original.stop.cancel();
                assert!(copy.await.unwrap_err().contains("取消"));
            }
            drop(original);
            let (ssh, _, _) = login_with_files(false, files.clone()).await;
            let mut remote = Remote::new(ssh, CancellationToken::new());
            remote.resume_dir = root.clone();
            remote.peer.3 = "other".into();
            assert!(pending(&remote).is_empty());
            remote.peer.3.clear();
            let jobs = pending(&remote);
            assert_eq!(jobs.len(), 1);
            let job = &jobs[0];
            let transfer = remote.start_transfer(None, None).unwrap();
            if !upload {
                let mut buf = fs::read(job.local_part()).unwrap();
                assert!(buf.len() > 0 && buf.len() < data.len());
                buf[0] ^= 1;
                fs::write(job.local_part(), &buf).unwrap();
                let record = Record::load(&remote, &job.key).unwrap();
                assert!(transfer
                    .single(
                        path,
                        &job.remote,
                        false,
                        false,
                        (0, None, None),
                        Some(record)
                    )
                    .await
                    .unwrap_err()
                    .contains("不匹配"));
                assert!(!dest.exists());
                buf[0] ^= 1;
                fs::write(job.local_part(), &buf).unwrap();
            }
            let record = Record::load(&remote, &job.key).unwrap();
            assert!(Record::load(&remote, &job.key).is_err());
            transfer
                .single(
                    path,
                    &job.remote,
                    upload,
                    false,
                    (0, None, None),
                    Some(record),
                )
                .await
                .unwrap();
            assert!(pending(&remote).is_empty());
            assert_eq!(files.lock().unwrap()["/data.bin"], data);
        }
        assert_eq!(fs::read(dest).unwrap(), data);
    }
}

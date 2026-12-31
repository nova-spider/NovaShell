//! A locked manifest is immutable. Only the count of committed files changes.
use super::*;
use std::collections::HashSet;
use std::io::Write;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex as StdMutex;
use std::task::Poll;

pub(super) const BATCH_CONCURRENCY: usize = 6;
const SCAN_CONCURRENCY: usize = 16;
const SMALL_FILE_THRESHOLD: u64 = 1024 * 1024;

async fn run_wave<'a, T, F>(futures: Vec<F>) -> Vec<Result<T>>
where
    F: Future<Output = Result<T>> + 'a,
{
    let total = futures.len();
    if total == 0 {
        return Vec::new();
    }
    let mut slots: Vec<Option<Pin<Box<F>>>> = futures.into_iter().map(|f| Some(Box::pin(f))).collect();
    let mut results: Vec<Option<Result<T>>> = (0..total).map(|_| None).collect();
    let mut remaining = total;
    std::future::poll_fn(|cx| {
        for i in 0..total {
            if let Some(fut) = slots[i].as_mut() {
                if let Poll::Ready(res) = fut.as_mut().poll(cx) {
                    slots[i] = None;
                    results[i] = Some(res);
                    remaining -= 1;
                }
            }
        }
        if remaining == 0 {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    })
    .await;
    results.into_iter().map(|r| r.unwrap()).collect()
}

#[derive(Clone, Serialize, Deserialize)]
struct Item {
    local: PathBuf,
    remote: String,
    source: Stamp,
    target: Option<Stamp>,
}
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Plan {
    name: String,
    dirs: Vec<(PathBuf, String)>,
    files: Vec<Item>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scan: Option<Selection>,
}
#[derive(Clone, Serialize, Deserialize)]
enum Selection {
    Upload {
        paths: Vec<PathBuf>,
        overwrite: bool,
    },
    Download {
        names: Vec<String>,
    },
}

#[derive(Serialize)]
pub(crate) struct Summary {
    #[serde(rename = "webAssets")]
    web_assets: bool,
    key: String,
    upload: bool,
    local: PathBuf,
    remote: String,
    source: Stamp,
    target: Option<Stamp>,
    name: String,
    files: usize,
    completed: usize,
    batch: bool,
    scanning: bool,
    overwrite: bool,
}
impl From<Job> for Summary {
    fn from(job: Job) -> Self {
        let name = job.label();
        let files = job.batch.as_ref().map_or(1, |p| p.files.len());
        Self {
            web_assets: job.web_assets,
            key: job.key,
            upload: job.upload,
            local: job.local,
            remote: job.remote,
            source: job.source,
            target: job.target,
            name,
            files,
            completed: job.completed,
            batch: job.batch.is_some(),
            scanning: job.batch.as_ref().is_some_and(|p| p.scan.is_some()),
            overwrite: job.batch.as_ref().is_some_and(|p| {
                matches!(
                    p.scan,
                    Some(Selection::Upload {
                        overwrite: true,
                        ..
                    })
                )
            }),
        }
    }
}
impl Job {
    fn label(&self) -> String {
        self.batch
            .as_ref()
            .map(|p| p.name.clone())
            .unwrap_or_else(|| self.remote.rsplit('/').next().unwrap_or_default().into())
    }
}
impl Plan {
    pub(super) fn read_position(&self, path: &Path) -> Result<usize> {
        let index = match fs::read_to_string(path.with_extension("index")) {
            Ok(s) => s.parse::<usize>().map_err(|_| "断点位置无效")?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => 0,
            Err(_) => return Err("无法读取任务进度".into()),
        };
        if index > self.files.len() {
            return Err("任务进度越界".into());
        }
        Ok(index)
    }
    fn item(&self, parent: &Job, index: usize) -> Job {
        let f = &self.files[index];
        Job {
            key: format!("{}-{index}", parent.key),
            peer: parent.peer.clone(),
            upload: parent.upload,
            web_assets: parent.web_assets,
            server_mode: parent.server_mode,
            local: f.local.clone(),
            remote: f.remote.clone(),
            source: f.source.clone(),
            target: f.target.clone(),
            batch: None,
            completed: 0,
        }
    }
    pub(super) fn active_window(&self, parent: &Job) -> Vec<Job> {
        let end = parent
            .completed
            .saturating_add(BATCH_CONCURRENCY)
            .min(self.files.len());
        (parent.completed..end)
            .map(|idx| self.item(parent, idx))
            .collect()
    }
    fn manifest(self, peer: Peer, upload: bool, local: PathBuf, remote: String) -> Result<Job> {
        let mut seen = HashSet::new();
        let mut total = 0u64;
        for (l, r) in self
            .dirs
            .iter()
            .map(|(l, r)| (l, r))
            .chain(self.files.iter().map(|f| (&f.local, &f.remote)))
        {
            let path = if upload {
                r.clone()
            } else {
                l.to_string_lossy().to_lowercase()
            };
            if !seen.insert(path.clone()) {
                return Err(format!("任务中存在重名目标：{path}"));
            }
        }
        for item in &self.files {
            total = total
                .checked_add(item.source.size)
                .ok_or("总大小超出范围")?;
        }
        Ok(Job {
            web_assets: false,
            server_mode: upload,
            key: Uuid::new_v4().to_string(),
            peer,
            upload,
            local,
            remote,
            source: Stamp {
                size: total,
                modified: None,
            },
            target: self.files.iter().find_map(|f| f.target.clone()),
            batch: Some(self),
            completed: 0,
        })
    }
}

fn checkpoint(path: &Path, done: usize) -> Result<()> {
    let mut temp = NamedTempFile::new_in(path.parent().ok_or("无效任务路径")?)
        .map_err(|_| "无法建立进度文件")?;
    write!(temp, "{done}").map_err(|_| "进度写入失败")?;
    temp.persist(path.with_extension("index"))
        .map_err(|_| "无法保存进度")?;
    Ok(())
}
fn display_name(name: &str, count: usize) -> String {
    if count == 1 {
        name.into()
    } else {
        format!("{name} 等 {count} 项")
    }
}
fn local_name(path: &Path) -> Result<&str> {
    path.file_name()
        .and_then(|s| s.to_str())
        .filter(|s| valid_name(s))
        .ok_or("本地名称无效".into())
}
async fn check_dir(path: &Path, create: bool) -> Result<()> {
    match tokio::fs::symlink_metadata(path).await {
        Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => Ok(()),
        Err(e) if create && e.kind() == std::io::ErrorKind::NotFound => tokio::fs::create_dir(path)
            .await
            .map_err(|_| format!("无法建立本机目录 {}", path.display())),
        _ => Err(format!("本机目录无效或为链接 {}", path.display())),
    }
}
async fn snapshot(
    sftp: &SftpSession,
    local: &Path,
    remote: &str,
    upload: bool,
) -> Result<(Stamp, Option<Stamp>)> {
    let l = local_info(local).await?;
    let r = remote_info(sftp, remote).await?;
    let (source, target) = if upload { (l, r) } else { (r, l) };
    Ok((
        source.ok_or_else(|| format!("源文件不存在：{remote}"))?,
        target,
    ))
}
// A process can exit after rename but before the index update. Only accept an
// unrecorded destination if every byte equals the original source.
async fn identical(sftp: &SftpSession, item: &Item) -> Result<bool> {
    let mut local = File::open(&item.local)
        .await
        .map_err(|_| "无法核对本机文件")?;
    let mut remote = sftp.open(item.remote.as_str()).await.map_err(sftp_error)?;
    let mut a = vec![0; 131072];
    let mut b = a.clone();
    let mut left = item.source.size;
    while left > 0 {
        let n = left.min(a.len() as u64) as usize;
        local
            .read_exact(&mut a[..n])
            .await
            .map_err(|_| "本机文件校验失败")?;
        remote
            .read_exact(&mut b[..n])
            .await
            .map_err(|_| "远端文件校验失败")?;
        if a[..n] != b[..n] {
            return Ok(false);
        }
        left -= n as u64;
    }
    Ok(true)
}
impl Transfer<'_> {
    pub(in crate::remote) async fn upload_set(
        &self,
        dir: &str,
        paths: Vec<PathBuf>,
        overwrite: bool,
    ) -> Result<TransferOutcome> {
        let first = paths.first().ok_or("没有选择上传文件")?;
        let name = local_name(first)?;
        if self.web_assets && (paths.len() != 1 || !tokio::fs::symlink_metadata(first)
            .await.is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())) {
            return Err("静态站点部署仅支持单个目录".into());
        }
        if paths.len() == 1
            && tokio::fs::symlink_metadata(first)
                .await
                .is_ok_and(|m| m.is_file())
        {
            let (name, size) = self
                .upload_with_progress(dir, first, overwrite, 0, None, None)
                .await?;
            return Ok(TransferOutcome {
                name,
                size,
                files: 1,
                local_path: Some(first.to_string_lossy().into_owned()),
            });
        }
        let label = display_name(name, paths.len());
        self.start_scan(
            dir,
            first.clone(),
            label,
            Selection::Upload { paths, overwrite },
        )
        .await
    }
    pub(in crate::remote) async fn download_set(
        &self,
        dir: &str,
        parent: &Path,
        names: Vec<String>,
    ) -> Result<TransferOutcome> {
        if names.is_empty() || names.len() > MAX_TREE_FILES {
            return Err("请选取 1 到 5000 项".into());
        }
        let label = display_name(suggested_filename(&names[0]), names.len());
        self.start_scan(
            dir,
            parent.to_path_buf(),
            label,
            Selection::Download { names },
        )
        .await
    }

    async fn start_scan(
        &self,
        dir: &str,
        local: PathBuf,
        name: String,
        selection: Selection,
    ) -> Result<TransferOutcome> {
        let upload = matches!(selection, Selection::Upload { .. });
        let draft = Plan {
            name,
            dirs: vec![],
            files: vec![],
            scan: Some(selection),
        };
        let mut job = draft.manifest(self.remote.peer.clone(), upload, local, dir.into())?;
        job.web_assets = upload && self.web_assets;
        self.run_batch(job.save(&self.remote.resume_dir)?, false)
            .await
    }

    async fn scan(&self, sftp: &SftpSession, job: &Job, selection: &Selection) -> Result<Job> {
        let dir = job.remote.as_str();
        let mut plan = Plan {
            name: job.label(),
            dirs: vec![],
            files: vec![],
            scan: None,
        };
        match selection {
            Selection::Upload { paths, overwrite } => {
                let mut candidates: Vec<(PathBuf, String)> = Vec::new();
                for path in paths {
                    let root = child_path(dir, local_name(path)?)?;
                    let meta = tokio::fs::symlink_metadata(path)
                        .await
                        .map_err(|_| "无法读取本地路径")?;
                    let files = if meta.is_dir() && !meta.file_type().is_symlink() {
                        let tree = collect_local_tree(path).await?;
                        plan.dirs.push((path.clone(), root.clone()));
                        for sub in tree.dirs {
                            plan.dirs.push((path.join(&sub), format!("{root}/{sub}")))
                        }
                        tree.files
                            .into_iter()
                            .map(|(l, r, _)| (l, format!("{root}/{r}")))
                            .collect::<Vec<_>>()
                    } else if meta.is_file() {
                        vec![(path.clone(), root)]
                    } else {
                        return Err("不支持上传链接或特殊文件".into());
                    };
                    if candidates.len() + files.len() > MAX_TREE_FILES {
                        return Err("单次最多传输 5000 个文件".into());
                    }
                    candidates.extend(files);
                }
                for (_, remote) in &candidates {
                    crate::remote::validate_path(remote)?;
                }
                // Pre-check unique remote parent directories concurrently; if a directory does
                // not exist yet on remote, none of its files can exist, skipping N remote lstats.
                let mut unique_dirs: Vec<String> = Vec::new();
                let mut dir_seen = HashSet::new();
                for (_, remote) in &candidates {
                    let parent = remote.rsplit_once('/').map_or("/", |(p, _)| {
                        if p.is_empty() { "/" } else { p }
                    });
                    if dir_seen.insert(parent.to_owned()) {
                        unique_dirs.push(parent.to_owned());
                    }
                }
                let mut existing_dirs = HashSet::new();
                for chunk in unique_dirs.chunks(SCAN_CONCURRENCY) {
                    let futs = chunk
                        .iter()
                        .map(|d| async move {
                            match sftp.symlink_metadata(d.as_str()).await {
                                Ok(meta) if meta.is_dir() => Ok(Some(d.clone())),
                                Ok(_) => Err(format!("远端路径 {d} 已存在且不是目录")),
                                Err(russh_sftp::client::error::Error::Status(s))
                                    if s.status_code == StatusCode::NoSuchFile =>
                                {
                                    Ok(None)
                                }
                                Err(e) => Err(sftp_error(e)),
                            }
                        })
                        .collect();
                    for res in run_wave(futs).await {
                        if let Some(d) = res? {
                            existing_dirs.insert(d);
                        }
                    }
                }
                for chunk in candidates.chunks(SCAN_CONCURRENCY) {
                    let futs = chunk
                        .iter()
                        .map(|(local, remote)| {
                            let parent = remote.rsplit_once('/').map_or("/", |(p, _)| {
                                if p.is_empty() { "/" } else { p }
                            });
                            let parent_exists = existing_dirs.contains(parent);
                            async move {
                                let source = local_info(local)
                                    .await?
                                    .ok_or_else(|| format!("源文件不存在：{remote}"))?;
                                let target = if parent_exists {
                                    remote_info(sftp, remote).await?
                                } else {
                                    None
                                };
                                if target.is_some() && !*overwrite {
                                    return Err(format!("目标已存在：{remote}"));
                                }
                                Ok(Item {
                                    local: local.clone(),
                                    remote: remote.clone(),
                                    source,
                                    target,
                                })
                            }
                        })
                        .collect();
                    for res in run_wave(futs).await {
                        plan.files.push(res?);
                    }
                }
            }
            Selection::Download { names } => {
                let parent = &job.local;
                check_dir(parent, false).await?;
                let mut stack: Vec<(String, PathBuf, usize, Option<FileAttributes>)> = Vec::new();
                for name in names.iter().rev() {
                    stack.push((
                        child_path(dir, name)?,
                        parent.join(suggested_filename(name)),
                        0,
                        None,
                    ));
                }
                while let Some((remote, local, depth, known_attrs)) = stack.pop() {
                    if depth > MAX_TREE_DEPTH {
                        return Err("远端目录层级超过 32 层".into());
                    }
                    let attrs = match known_attrs {
                        Some(attrs) => attrs,
                        None => sftp
                            .symlink_metadata(remote.as_str())
                            .await
                            .map_err(sftp_error)?,
                    };
                    if attrs.is_symlink() {
                        if depth == 0 {
                            return Err("不能批量下载符号链接".into());
                        }
                        continue;
                    }
                    if attrs.is_dir() {
                        plan.dirs.push((local.clone(), remote.clone()));
                        let entries: Vec<_> = sftp
                            .read_dir(remote.as_str())
                            .await
                            .map_err(sftp_error)?
                            .collect();
                        for entry in entries.into_iter().rev() {
                            let name = entry.file_name();
                            let meta = entry.metadata();
                            if !valid_name(&name) || meta.is_symlink() {
                                continue;
                            }
                            stack.push((
                                child_path(&remote, &name)?,
                                local.join(suggested_filename(&name)),
                                depth + 1,
                                Some(meta),
                            ));
                        }
                    } else if attrs.is_regular() {
                        if plan.files.len() >= MAX_TREE_FILES {
                            return Err("单次最多传输 5000 个文件".into());
                        }
                        if local_info(&local).await?.is_some() {
                            return Err(format!(
                                "本机目标已存在，请选择其他目录：{}",
                                local.display()
                            ));
                        }
                        plan.files.push(Item {
                            local,
                            remote,
                            source: remote_stamp(attrs)?,
                            target: None,
                        });
                    } else if depth == 0 {
                        return Err("不支持下载特殊文件".into());
                    }
                }
            }
        }
        let mut manifest = plan.manifest(
            job.peer.clone(),
            job.upload,
            job.local.clone(),
            job.remote.clone(),
        )?;
        manifest.key = job.key.clone();
        manifest.web_assets = job.web_assets;
        manifest.server_mode = job.server_mode;
        Ok(manifest)
    }

    pub(super) async fn run_batch(
        &self,
        record: Record,
        resuming: bool,
    ) -> Result<TransferOutcome> {
        let _permit = self.acquire_slot().await?;
        self.cancellable(async {
            let mut sftp = self.remote.sftp().await?;
            let (record, resuming) = if let Some(selection) = record
                .job
                .batch
                .as_ref()
                .and_then(|plan| plan.scan.as_ref())
            {
                let job = match self.scan(&sftp, &record.job, selection).await {
                    Ok(job) => job,
                    Err(e) if sftp.was_reused() && e.starts_with("SFTP ") => {
                        sftp.discard();
                        sftp = self.remote.sftp_fresh().await?;
                        match self.scan(&sftp, &record.job, selection).await {
                            Ok(job) => job,
                            Err(e) if e.contains("目标已存在") || e.contains("重名目标") => {
                                sftp.mark_healthy();
                                record.finish()?;
                                return Err(e);
                            }
                            Err(e) => return Err(e),
                        }
                    }
                    Err(e) if e.contains("目标已存在") || e.contains("重名目标") => {
                        sftp.mark_healthy();
                        record.finish()?;
                        return Err(e);
                    }
                    Err(e) => return Err(e),
                };
                (record.install(job)?, false)
            } else {
                (record, resuming)
            };
            let job = &record.job;
            let plan = job.batch.as_ref().ok_or("缺少文件清单")?;
            if !job.upload {
                check_dir(&job.local, false).await?
            }
            for (local, remote) in &plan.dirs {
                check_dir(local, !job.upload).await?;
                if job.upload {
                    ensure_remote_dir(&sftp, remote).await?;
                    if job.web_assets && !private_path(remote) {
                        let attrs = sftp.symlink_metadata(remote.as_str()).await.map_err(sftp_error)?;
                        if !attrs.is_dir() {
                            return Err("站点目录已改变".into());
                        }
                        let mode = attrs.permissions.ok_or("无法确认站点目录权限")? & 0o7777;
                        if mode & 0o555 != 0o555 {
                            if mode & 0o7000 != 0 {
                                return Err(format!("请手动检查带特殊权限的目录：{remote}"));
                            }
                            set_upload_mode(&sftp, remote, mode | 0o555).await?;
                        }
                    }
                } else if !sftp
                    .symlink_metadata(remote.as_str())
                    .await
                    .map_err(sftp_error)?
                    .is_dir()
                {
                    return Err(format!("远端目录已改变：{remote}"));
                }
            }
            let total = job.source.size;
            let total_files = plan.files.len();
            let mut done = 0u64;
            if job.completed > 0 {
                // Verify already-completed prefix concurrently.
                for chunk in plan.files[..job.completed].chunks(SCAN_CONCURRENCY) {
                    let futs = chunk
                        .iter()
                        .map(|item| async {
                            let target = if job.upload {
                                remote_info(&sftp, &item.remote).await?
                            } else {
                                local_info(&item.local).await?
                            };
                            if target.map(|s| s.size) != Some(item.source.size) {
                                return Err(format!("已完成的目标缺失或大小改变：{}", item.remote));
                            }
                            Ok(item.source.size)
                        })
                        .collect();
                    for res in run_wave(futs).await {
                        done += res?;
                    }
                }
            }

            let mut index = job.completed;
            while index < total_files {
                let item = &plan.files[index];
                let need_single = item.source.size >= SMALL_FILE_THRESHOLD
                    || (resuming && index < job.completed + BATCH_CONCURRENCY);
                if need_single {
                    let current = plan.item(job, index);
                    let resume = resuming && index < job.completed + BATCH_CONCURRENCY;
                    if resuming {
                        let (source, target) =
                            snapshot(&sftp, &item.local, &item.remote, job.upload).await?;
                        if source != item.source {
                            return Err(format!("源文件已改变，停止续传：{}", item.remote));
                        }
                        if target != item.target {
                            if !resume
                                || target.as_ref().map(|s| s.size) != Some(source.size)
                                || !identical(&sftp, item).await?
                            {
                                return Err(format!("目标文件已改变，未覆盖：{}", item.remote));
                            }
                        } else {
                            self.copy_staged(
                                &sftp,
                                &current,
                                (done, Some(total), Some((index + 1, total_files))),
                                resume && index == job.completed,
                                None,
                            )
                            .await
                            .map_err(|e| format!("{} · {e}", item.remote))?;
                        }
                    } else {
                        self.copy_staged(
                            &sftp,
                            &current,
                            (done, Some(total), Some((index + 1, total_files))),
                            false,
                            None,
                        )
                        .await
                        .map_err(|e| format!("{} · {e}", item.remote))?;
                    }
                    done += item.source.size;
                    index += 1;
                    checkpoint(&record.path, index)?;
                    continue;
                }

                // Batch consecutive small files (< 1 MiB) into a concurrent wave on the shared SFTP session.
                let start = index;
                let mut end = start;
                while end < total_files
                    && end - start < BATCH_CONCURRENCY
                    && plan.files[end].source.size < SMALL_FILE_THRESHOLD
                {
                    end += 1;
                }
                let wave_done = AtomicU64::new(done);
                let wave_files = AtomicUsize::new(start);
                let last_report = StdMutex::new(Instant::now() - PROGRESS_INTERVAL);
                let sftp_ref: &SftpSession = &sftp;
                let futs = (start..end)
                    .map(|idx| {
                        let item = &plan.files[idx];
                        let current = plan.item(job, idx);
                        let file_name = item.remote.rsplit('/').next().unwrap_or_default();
                        let wave_done = &wave_done;
                        let wave_files = &wave_files;
                        let last_report = &last_report;
                        async move {
                            let on_delta = |delta: u64| {
                                let cur_done =
                                    wave_done.fetch_add(delta, Ordering::Relaxed) + delta;
                                if let Some(channel) = self.progress.as_ref() {
                                    let mut guard = last_report.lock().unwrap();
                                    if guard.elapsed() >= PROGRESS_INTERVAL {
                                        *guard = Instant::now();
                                        let completed_count =
                                            wave_files.load(Ordering::Relaxed).min(total_files);
                                        let _ = channel.send(Progress {
                                            done: cur_done,
                                            total,
                                            current_file: Some(file_name.to_owned()),
                                            files_done: Some((completed_count + 1).min(total_files)),
                                            files_total: Some(total_files),
                                        });
                                    }
                                }
                            };
                            self.copy_staged(
                                sftp_ref,
                                &current,
                                (done, Some(total), Some((idx + 1, total_files))),
                                false,
                                Some(&on_delta),
                            )
                            .await
                            .map_err(|e| format!("{} · {e}", item.remote))?;
                            wave_files.fetch_add(1, Ordering::Relaxed);
                            Ok(item.source.size)
                        }
                    })
                    .collect();
                let results = run_wave(futs).await;
                let mut contiguous = 0usize;
                let mut first_err: Option<String> = None;
                for res in results {
                    match res {
                        Ok(sz) if first_err.is_none() => {
                            done += sz;
                            contiguous += 1;
                        }
                        Ok(_) => {}
                        Err(e) if first_err.is_none() => {
                            first_err = Some(e);
                        }
                        Err(_) => {}
                    }
                }
                if contiguous > 0 {
                    index = start + contiguous;
                    checkpoint(&record.path, index)?;
                    if let Some(channel) = self.progress.as_ref() {
                        let _ = channel.send(Progress {
                            done,
                            total,
                            current_file: plan.files[index - 1]
                                .remote
                                .rsplit('/')
                                .next()
                                .map(str::to_owned),
                            files_done: Some(index),
                            files_total: Some(total_files),
                        });
                    }
                }
                if let Some(err) = first_err {
                    return Err(err);
                }
            }
            sftp.mark_healthy();
            let outcome = TransferOutcome {
                name: plan.name.clone(),
                size: total,
                files: plan.files.len(),
                local_path: Some(job.local.to_string_lossy().into_owned()),
            };
            record.finish()?;
            Ok(outcome)
        })
        .await
    }
}

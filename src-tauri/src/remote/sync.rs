//! Incremental directory synchronization, deploy preview, directory compare, and fast rollback.
use super::{
    child_path, sftp_error,
    transfer::{collect_local_tree, ensure_remote_dir, Progress, COPY_BUF_BYTES},
    valid_name, validate_path, Native, Result,
};
use chrono::Local;
use russh_sftp::{
    client::SftpSession,
    protocol::{FileAttributes, OpenFlags, StatusCode},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
    time::{Duration, Instant, UNIX_EPOCH},
};
use tauri::{ipc::JavaScriptChannelId, State, Webview};
use tokio::{
    fs::File,
    io::{AsyncReadExt, AsyncWriteExt},
    time::timeout,
};
use uuid::Uuid;

const SNAPSHOT_DIR: &str = ".novashell-snapshots";
const MAX_SYNC_DEPTH: usize = 32;
const MAX_SYNC_FILES: usize = 5_000;

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SyncStatus {
    Add,
    Modify,
    Same,
    RemoteOnly,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SyncEntry {
    pub rel_path: String,
    pub status: SyncStatus,
    pub local_size: Option<u64>,
    pub remote_size: Option<u64>,
    pub local_mtime: Option<u64>,
    pub remote_mtime: Option<u64>,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SyncPreview {
    pub remote_dir: String,
    pub local_dir: String,
    pub entries: Vec<SyncEntry>,
    pub add_count: usize,
    pub modify_count: usize,
    pub same_count: usize,
    pub remote_only_count: usize,
    pub upload_bytes: u64,
    pub skipped_bytes: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SyncSnapshot {
    pub id: String,
    pub created_at: i64,
    pub remote_dir: String,
    pub backed_up: Vec<String>,
    pub added: Vec<String>,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SyncOutcome {
    pub uploaded_files: usize,
    pub uploaded_bytes: u64,
    pub snapshot_id: Option<String>,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RollbackOutcome {
    pub restored_files: usize,
    pub removed_files: usize,
}

fn validate_rel_path(rel: &str) -> Result<Vec<&str>> {
    if rel.is_empty() || rel.len() > 2048 || rel.starts_with('/') || rel.contains('\\') {
        return Err("无效的相对路径".into());
    }
    let mut parts = Vec::new();
    for seg in rel.split('/') {
        if !valid_name(seg) || seg == SNAPSHOT_DIR {
            return Err(format!("无效的同步路径段：{rel}"));
        }
        parts.push(seg);
    }
    Ok(parts)
}

fn validate_snapshot_id(id: &str) -> Result<()> {
    if id.len() < 6
        || id.len() > 64
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        return Err("无效的快照编号".into());
    }
    Ok(())
}

fn join_remote(root: &str, rel: &str) -> Result<String> {
    validate_path(root)?;
    let _ = validate_rel_path(rel)?;
    let joined = format!("{}/{}", root.trim_end_matches('/'), rel);
    validate_path(&joined)?;
    Ok(joined)
}

async fn ensure_remote_parents(sftp: &SftpSession, root: &str, rel_dir: &str, web_assets: bool) -> Result<()> {
    let mut cur = root.trim_end_matches('/').to_owned();
    if cur.is_empty() {
        cur = "/".into();
    }
    for seg in rel_dir.split('/').filter(|s| !s.is_empty()) {
        cur = child_path(&cur, seg)?;
        ensure_remote_dir(sftp, &cur).await?;
        if web_assets && !seg.starts_with('.') {
            let _ = sftp
                .set_metadata(
                    cur.as_str(),
                    FileAttributes {
                        permissions: Some(0o755),
                        ..Default::default()
                    },
                )
                .await;
        }
    }
    Ok(())
}

async fn collect_remote_files(
    sftp: &SftpSession,
    root: &str,
) -> Result<HashMap<String, (u64, u64)>> {
    let mut map = HashMap::new();
    match sftp.symlink_metadata(root).await {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => return Err("远端同步目标不是目录".into()),
        Err(russh_sftp::client::error::Error::Status(s))
            if s.status_code == StatusCode::NoSuchFile =>
        {
            return Ok(map);
        }
        Err(err) => return Err(sftp_error(err)),
    }
    let mut stack: Vec<(String, String, usize)> = vec![(root.to_owned(), String::new(), 0)];
    while let Some((cur_abs, cur_rel, depth)) = stack.pop() {
        if depth > MAX_SYNC_DEPTH {
            return Err("远端目录层级超过 32 层".into());
        }
        let Ok(entries) = sftp.read_dir(cur_abs.as_str()).await else {
            continue;
        };
        for entry in entries {
            let name = entry.file_name();
            if !valid_name(&name) || name == SNAPSHOT_DIR || name.starts_with(".novashell-") {
                continue;
            }
            let meta = entry.metadata();
            if meta.is_symlink() {
                continue;
            }
            let next_rel = if cur_rel.is_empty() {
                name.clone()
            } else {
                format!("{cur_rel}/{name}")
            };
            let next_abs = child_path(&cur_abs, &name)?;
            if meta.is_dir() {
                stack.push((next_abs, next_rel, depth + 1));
            } else if meta.is_regular() {
                if map.len() >= MAX_SYNC_FILES {
                    return Err("远端目录文件超过 5,000 个，请指定更精确的子目录".into());
                }
                map.insert(next_rel, (meta.size.unwrap_or(0), u64::from(meta.mtime.unwrap_or(0))));
            }
        }
    }
    Ok(map)
}

pub(crate) fn compute_sync_plan(
    remote_dir: &str,
    local_dir: &str,
    local_files: &HashMap<String, (u64, u64)>,
    remote_files: &HashMap<String, (u64, u64)>,
) -> SyncPreview {
    let mut all_keys: BTreeMap<&str, ()> = BTreeMap::new();
    for k in local_files.keys() {
        all_keys.insert(k.as_str(), ());
    }
    for k in remote_files.keys() {
        all_keys.insert(k.as_str(), ());
    }
    let mut entries = Vec::with_capacity(all_keys.len());
    let mut add_count = 0usize;
    let mut modify_count = 0usize;
    let mut same_count = 0usize;
    let mut remote_only_count = 0usize;
    let mut upload_bytes = 0u64;
    let mut skipped_bytes = 0u64;

    for rel in all_keys.keys() {
        match (local_files.get(*rel), remote_files.get(*rel)) {
            (Some(&(ls, lm)), None) => {
                add_count += 1;
                upload_bytes = upload_bytes.saturating_add(ls);
                entries.push(SyncEntry {
                    rel_path: (*rel).to_owned(),
                    status: SyncStatus::Add,
                    local_size: Some(ls),
                    remote_size: None,
                    local_mtime: Some(lm),
                    remote_mtime: None,
                });
            }
            (Some(&(ls, lm)), Some(&(rs, rm))) => {
                let changed = ls != rs || (lm > 0 && rm > 0 && lm > rm.saturating_add(2));
                if changed {
                    modify_count += 1;
                    upload_bytes = upload_bytes.saturating_add(ls);
                    entries.push(SyncEntry {
                        rel_path: (*rel).to_owned(),
                        status: SyncStatus::Modify,
                        local_size: Some(ls),
                        remote_size: Some(rs),
                        local_mtime: Some(lm),
                        remote_mtime: Some(rm),
                    });
                } else {
                    same_count += 1;
                    skipped_bytes = skipped_bytes.saturating_add(ls);
                    entries.push(SyncEntry {
                        rel_path: (*rel).to_owned(),
                        status: SyncStatus::Same,
                        local_size: Some(ls),
                        remote_size: Some(rs),
                        local_mtime: Some(lm),
                        remote_mtime: Some(rm),
                    });
                }
            }
            (None, Some(&(rs, rm))) => {
                remote_only_count += 1;
                entries.push(SyncEntry {
                    rel_path: (*rel).to_owned(),
                    status: SyncStatus::RemoteOnly,
                    local_size: None,
                    remote_size: Some(rs),
                    local_mtime: None,
                    remote_mtime: Some(rm),
                });
            }
            (None, None) => {}
        }
    }

    SyncPreview {
        remote_dir: remote_dir.to_owned(),
        local_dir: local_dir.to_owned(),
        entries,
        add_count,
        modify_count,
        same_count,
        remote_only_count,
        upload_bytes,
        skipped_bytes,
    }
}

async fn upload_one_staged(
    sftp: &SftpSession,
    local_path: &Path,
    remote_path: &str,
    web_assets: bool,
    base_done: u64,
    grand_total: u64,
    file_index: usize,
    file_total: usize,
    progress: Option<&tauri::ipc::Channel<Progress>>,
) -> Result<u64> {
    let mut input = File::open(local_path).await.map_err(|_| "无法打开本地同步文件")?;
    let total = input
        .metadata()
        .await
        .map_err(|_| "无法读取本地文件大小")?
        .len();
    let (dir, name) = remote_path.rsplit_once('/').ok_or("无效远端路径")?;
    let dir = if dir.is_empty() { "/" } else { dir };
    let part = child_path(dir, &format!(".novashell-sync-{}.part", Uuid::new_v4()))?;
    let mut output = sftp
        .open_with_flags_and_attributes(
            part.as_str(),
            OpenFlags::CREATE | OpenFlags::WRITE | OpenFlags::EXCLUDE,
            FileAttributes {
                permissions: Some(0o600),
                ..Default::default()
            },
        )
        .await
        .map_err(sftp_error)?;
    let mut buf = vec![0u8; (total.saturating_add(1) as usize).clamp(4096, COPY_BUF_BYTES)];
    let mut done = 0u64;
    let mut last = Instant::now();
    loop {
        let n = timeout(Duration::from_secs(30), input.read(&mut buf))
            .await
            .map_err(|_| "读取本地文件超时")?
            .map_err(|_| "读取本地文件失败")?;
        if n == 0 {
            break;
        }
        timeout(Duration::from_secs(30), output.write_all(&buf[..n]))
            .await
            .map_err(|_| "写入远端超时")?
            .map_err(|_| "写入远端失败")?;
        done += n as u64;
        if let Some(ch) = progress {
            if last.elapsed() >= Duration::from_millis(80) {
                let _ = ch.send(Progress {
                    done: base_done + done,
                    total: grand_total,
                    current_file: Some(name.to_owned()),
                    files_done: Some(file_index),
                    files_total: Some(file_total),
                });
                last = Instant::now();
            }
        }
    }
    output.close().await.map_err(|_| "远端未确认文件关闭")?;
    let is_private = remote_path
        .to_ascii_lowercase()
        .split('/')
        .any(|p| p.starts_with('.') && p != ".well-known");
    let target_mode = if web_assets && !is_private { 0o644 } else { 0o600 };
    if target_mode != 0o600 {
        let _ = sftp
            .set_metadata(
                part.as_str(),
                FileAttributes {
                    permissions: Some(target_mode),
                    ..Default::default()
                },
            )
            .await;
    }
    let replaced = sftp.posix_rename(part.as_str(), remote_path).await;
    match replaced {
        Ok(true) => {}
        Ok(false) => {
            let _ = sftp.remove_file(remote_path).await;
            sftp.rename(part.as_str(), remote_path)
                .await
                .map_err(sftp_error)?;
        }
        Err(e) => {
            let _ = sftp.remove_file(part.as_str()).await;
            return Err(sftp_error(e));
        }
    }
    if let Some(ch) = progress {
        let _ = ch.send(Progress {
            done: base_done + done,
            total: grand_total,
            current_file: Some(name.to_owned()),
            files_done: Some(file_index),
            files_total: Some(file_total),
        });
    }
    Ok(done)
}

#[tauri::command]
pub async fn sftp_sync_preview(
    state: State<'_, Native>,
    id: String,
    remote_dir: String,
    local_dir: String,
) -> Result<SyncPreview> {
    validate_path(&remote_dir)?;
    let local_root = PathBuf::from(&local_dir);
    if !local_root.is_absolute() {
        return Err("本地同步目录必须为绝对路径".into());
    }
    let meta = tokio::fs::symlink_metadata(&local_root)
        .await
        .map_err(|_| "无法访问本地目录")?;
    if !meta.is_dir() || meta.file_type().is_symlink() {
        return Err("请选择有效的本地文件夹".into());
    }
    let remote = state.remote(&id)?;
    remote
        .run(45, async {
            let tree = collect_local_tree(&local_root).await?;
            let mut local_map = HashMap::with_capacity(tree.files.len());
            for (path, rel, size) in tree.files {
                let mtime = tokio::fs::symlink_metadata(&path)
                    .await
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                local_map.insert(rel, (size, mtime));
            }
            let mut sftp = remote.sftp().await?;
            let remote_map = collect_remote_files(&sftp, &remote_dir).await?;
            sftp.mark_healthy();
            Ok(compute_sync_plan(&remote_dir, &local_dir, &local_map, &remote_map))
        })
        .await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn sftp_sync_apply(
    state: State<'_, Native>,
    webview: Webview,
    id: String,
    remote_dir: String,
    local_dir: String,
    rel_paths: Vec<String>,
    web_assets: Option<bool>,
    backup: Option<bool>,
    task_id: Option<String>,
    progress: Option<JavaScriptChannelId>,
) -> Result<SyncOutcome> {
    validate_path(&remote_dir)?;
    if rel_paths.is_empty() || rel_paths.len() > MAX_SYNC_FILES {
        return Err("请至少选择 1 个同步文件（上限 5,000 个）".into());
    }
    let local_root = PathBuf::from(&local_dir);
    if !local_root.is_absolute() {
        return Err("本地同步目录必须为绝对路径".into());
    }
    let mut normalized = Vec::with_capacity(rel_paths.len());
    let mut seen = HashSet::new();
    let mut grand_total = 0u64;
    for rel in rel_paths {
        let _ = validate_rel_path(&rel)?;
        if !seen.insert(rel.clone()) {
            continue;
        }
        let local_path = local_root.join(&rel);
        let meta = tokio::fs::symlink_metadata(&local_path)
            .await
            .map_err(|_| format!("本地文件不存在：{rel}"))?;
        if !meta.is_file() {
            return Err(format!("仅支持同步普通文件：{rel}"));
        }
        grand_total = grand_total.saturating_add(meta.len());
        normalized.push((rel, local_path, meta.len()));
    }
    let remote = state.remote(&id)?;
    let _transfer = remote.start_transfer(task_id, None)?;
    let ch = progress.map(|p| p.channel_on(webview));
    let web_assets = web_assets.unwrap_or(false);
    let do_backup = backup.unwrap_or(true);

    let mut sftp = remote.sftp().await?;
    ensure_remote_dir(&sftp, &remote_dir).await?;

    let snapshot_id = if do_backup {
        Some(format!(
            "{}-{}",
            Local::now().format("%Y%m%d-%H%M%S"),
            &Uuid::new_v4().to_string()[..6]
        ))
    } else {
        None
    };
    let snap_root = if let Some(ref sid) = snapshot_id {
        let base = child_path(&remote_dir, SNAPSHOT_DIR)?;
        ensure_remote_dir(&sftp, &base).await?;
        let dir = child_path(&base, sid)?;
        ensure_remote_dir(&sftp, &dir).await?;
        let files_dir = child_path(&dir, "files")?;
        ensure_remote_dir(&sftp, &files_dir).await?;
        Some((dir, files_dir))
    } else {
        None
    };

    let mut backed_up = Vec::new();
    let mut added = Vec::new();
    let mut ensured_dirs = HashSet::new();
    let mut uploaded_bytes = 0u64;
    let total_files = normalized.len();

    for (idx, (rel, local_path, _sz)) in normalized.iter().enumerate() {
        let target_remote = join_remote(&remote_dir, rel)?;
        if let Some((rel_parent, _)) = rel.rsplit_once('/') {
            if ensured_dirs.insert(rel_parent.to_owned()) {
                ensure_remote_parents(&sftp, &remote_dir, rel_parent, web_assets).await?;
            }
        }
        let exists = sftp.symlink_metadata(target_remote.as_str()).await.is_ok();
        if let Some((_, ref files_dir)) = snap_root {
            if exists {
                if let Some((rel_parent, _)) = rel.rsplit_once('/') {
                    ensure_remote_parents(&sftp, files_dir, rel_parent, false).await?;
                }
                let backup_dest = join_remote(files_dir, rel)?;
                let _ = sftp.posix_rename(target_remote.as_str(), backup_dest.as_str()).await
                    .or_else(|_| Err(()))
                    .ok();
                if sftp.symlink_metadata(backup_dest.as_str()).await.is_err() {
                    let _ = sftp.rename(target_remote.as_str(), backup_dest.as_str()).await;
                }
                backed_up.push(rel.clone());
            } else {
                added.push(rel.clone());
            }
        }
        let done = upload_one_staged(
            &sftp,
            local_path,
            &target_remote,
            web_assets,
            uploaded_bytes,
            grand_total,
            idx + 1,
            total_files,
            ch.as_ref(),
        )
        .await?;
        uploaded_bytes = uploaded_bytes.saturating_add(done);
    }

    if let (Some(ref sid), Some((ref snap_dir, _))) = (&snapshot_id, &snap_root) {
        let manifest = SyncSnapshot {
            id: sid.clone(),
            created_at: Local::now().timestamp_millis(),
            remote_dir: remote_dir.clone(),
            backed_up,
            added,
        };
        let bytes = serde_json::to_vec_pretty(&manifest).map_err(|_| "序列化快照清单失败")?;
        let manifest_path = child_path(snap_dir, "manifest.json")?;
        let mut f = sftp
            .open_with_flags_and_attributes(
                manifest_path.as_str(),
                OpenFlags::CREATE | OpenFlags::TRUNCATE | OpenFlags::WRITE,
                FileAttributes {
                    permissions: Some(0o600),
                    ..Default::default()
                },
            )
            .await
            .map_err(sftp_error)?;
        f.write_all(&bytes).await.map_err(|_| "写入快照清单失败")?;
        f.close().await.map_err(|_| "关闭快照清单失败")?;
    }

    sftp.mark_healthy();
    Ok(SyncOutcome {
        uploaded_files: total_files,
        uploaded_bytes,
        snapshot_id,
    })
}

#[tauri::command]
pub async fn sftp_sync_snapshots(
    state: State<'_, Native>,
    id: String,
    remote_dir: String,
) -> Result<Vec<SyncSnapshot>> {
    validate_path(&remote_dir)?;
    let remote = state.remote(&id)?;
    remote
        .run(20, async {
            let mut sftp = remote.sftp().await?;
            let base = child_path(&remote_dir, SNAPSHOT_DIR)?;
            let Ok(entries) = sftp.read_dir(base.as_str()).await else {
                sftp.mark_healthy();
                return Ok(Vec::new());
            };
            let mut snapshots = Vec::new();
            for entry in entries {
                let name = entry.file_name();
                if validate_snapshot_id(&name).is_err() || !entry.metadata().is_dir() {
                    continue;
                }
                let Ok(dir) = child_path(&base, &name) else { continue };
                let Ok(manifest_path) = child_path(&dir, "manifest.json") else { continue };
                let Ok(data) = sftp.read(manifest_path.as_str()).await else { continue };
                if let Ok(snap) = serde_json::from_slice::<SyncSnapshot>(&data) {
                    snapshots.push(snap);
                }
            }
            snapshots.sort_by_key(|s| std::cmp::Reverse(s.created_at));
            sftp.mark_healthy();
            Ok(snapshots)
        })
        .await
}

#[tauri::command]
pub async fn sftp_sync_rollback(
    state: State<'_, Native>,
    id: String,
    remote_dir: String,
    snapshot_id: String,
    remove_added: Option<bool>,
) -> Result<RollbackOutcome> {
    validate_path(&remote_dir)?;
    validate_snapshot_id(&snapshot_id)?;
    let remote = state.remote(&id)?;
    remote
        .run(60, async {
            let mut sftp = remote.sftp().await?;
            let base = child_path(&remote_dir, SNAPSHOT_DIR)?;
            let snap_dir = child_path(&base, &snapshot_id)?;
            let files_dir = child_path(&snap_dir, "files")?;
            let manifest_path = child_path(&snap_dir, "manifest.json")?;
            let data = sftp.read(manifest_path.as_str()).await.map_err(sftp_error)?;
            let snap: SyncSnapshot =
                serde_json::from_slice(&data).map_err(|_| "部署快照清单已损坏")?;
            let mut restored_files = 0usize;
            for rel in &snap.backed_up {
                let src = join_remote(&files_dir, rel)?;
                let dst = join_remote(&remote_dir, rel)?;
                if let Some((parent, _)) = rel.rsplit_once('/') {
                    ensure_remote_parents(&sftp, &remote_dir, parent, false).await?;
                }
                match sftp.posix_rename(src.as_str(), dst.as_str()).await {
                    Ok(true) => restored_files += 1,
                    Ok(false) => {
                        let _ = sftp.remove_file(dst.as_str()).await;
                        sftp.rename(src.as_str(), dst.as_str())
                            .await
                            .map_err(sftp_error)?;
                        restored_files += 1;
                    }
                    Err(e) => return Err(sftp_error(e)),
                }
            }
            let mut removed_files = 0usize;
            if remove_added.unwrap_or(false) {
                for rel in &snap.added {
                    let dst = join_remote(&remote_dir, rel)?;
                    if sftp.remove_file(dst.as_str()).await.is_ok() {
                        removed_files += 1;
                    }
                }
            }
            sftp.mark_healthy();
            Ok(RollbackOutcome {
                restored_files,
                removed_files,
            })
        })
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_plan_classifies_added_modified_same_and_remote_only() {
        let mut local = HashMap::new();
        local.insert("index.html".into(), (1200, 1000));
        local.insert("app.js".into(), (4200, 1050));
        local.insert("new.css".into(), (500, 1060));

        let mut remote = HashMap::new();
        remote.insert("index.html".into(), (1200, 1000));
        remote.insert("app.js".into(), (4100, 990));
        remote.insert("legacy.txt".into(), (200, 800));

        let plan = compute_sync_plan("/var/www", "C:\\dist", &local, &remote);
        assert_eq!(plan.add_count, 1);
        assert_eq!(plan.modify_count, 1);
        assert_eq!(plan.same_count, 1);
        assert_eq!(plan.remote_only_count, 1);
        assert_eq!(plan.upload_bytes, 4700);
        assert_eq!(plan.skipped_bytes, 1200);
    }
}

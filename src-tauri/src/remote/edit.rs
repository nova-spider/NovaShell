//! 使用本机默认编辑器打开远端文件并监听保存自动回传。
use super::{child_path, sftp_error, transfer::suggested_filename, Result};
use crate::native::Native;
use serde::Serialize;
use std::time::Duration;
use tauri::{AppHandle, Emitter, State};
use tokio::io::AsyncReadExt;
use uuid::Uuid;

const MAX_EXTERNAL_EDIT_BYTES: u64 = 10 * 1024 * 1024;

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ExternalEditEvent {
    id: String,
    path: String,
    name: String,
    ok: bool,
    message: String,
}

#[tauri::command]
pub async fn sftp_edit_external(
    state: State<'_, Native>,
    app: AppHandle,
    id: String,
    path: String,
    name: String,
) -> Result<String> {
    let remote_path = child_path(&path, &name)?;
    let remote = state.remote(&id)?;
    let data = remote
        .run(25, async {
            let sftp = remote.sftp().await?;
            let file = sftp.open(remote_path.as_str()).await.map_err(sftp_error)?;
            let meta = file.metadata().await.map_err(sftp_error)?;
            if meta.permissions.is_some_and(|p| p & 0o170000 != 0) && !meta.is_regular() {
                return Err("仅支持用本机编辑器打开普通文件".into());
            }
            let size = meta.size.unwrap_or(0);
            if size > MAX_EXTERNAL_EDIT_BYTES {
                return Err("文件超过 10 MiB，请下载后本地编辑".into());
            }
            let mut buf = Vec::with_capacity(size as usize);
            file.take(MAX_EXTERNAL_EDIT_BYTES + 1)
                .read_to_end(&mut buf)
                .await
                .map_err(|_| "读取远端文件失败")?;
            if buf.len() as u64 > MAX_EXTERNAL_EDIT_BYTES {
                return Err("文件超过 10 MiB".into());
            }
            Ok(buf)
        })
        .await?;

    let safe = suggested_filename(&name);
    let temp_dir = std::env::temp_dir()
        .join("novashell-edit")
        .join(Uuid::new_v4().to_string());
    tokio::fs::create_dir_all(&temp_dir)
        .await
        .map_err(|_| "无法创建本机临时目录")?;
    let local_path = temp_dir.join(safe);
    tokio::fs::write(&local_path, &data)
        .await
        .map_err(|_| "无法写入本机临时文件")?;

    let initial_meta = tokio::fs::metadata(&local_path)
        .await
        .map_err(|_| "无法读取临时文件状态")?;
    let mut last_mtime = initial_meta.modified().ok();
    let mut last_bytes = data;

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("cmd.exe")
            .args(["/C", "start", ""])
            .arg(&local_path)
            .creation_flags(0x0800_0000)
            .spawn()
            .map_err(|_| "无法调用 Windows 默认程序打开该文件")?;
    }

    let watch_stop = remote.stop.child_token();
    let watch_remote = remote.clone();
    let watch_dir = temp_dir.clone();
    let watch_file = local_path.clone();
    let session_id = id.clone();
    let remote_dir = path.clone();
    let file_name = name.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_millis(900));
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2 * 3600);
        let mut missing_ticks = 0_u8;
        loop {
            tokio::select! {
                biased;
                _ = watch_stop.cancelled() => break,
                _ = tokio::time::sleep_until(deadline) => break,
                _ = interval.tick() => {
                    let Ok(meta) = tokio::fs::metadata(&watch_file).await else {
                        // Tolerate brief atomic rename-replace windows used by VS Code / Notepad++ / JetBrains.
                        missing_ticks = missing_ticks.saturating_add(1);
                        if missing_ticks >= 5 {
                            break;
                        }
                        continue;
                    };
                    missing_ticks = 0;
                    let mtime = meta.modified().ok();
                    if mtime == last_mtime {
                        continue;
                    }
                    let Ok(updated) = tokio::fs::read(&watch_file).await else {
                        continue;
                    };
                    last_mtime = mtime;
                    if updated == last_bytes {
                        continue;
                    }
                    if updated.len() as u64 > MAX_EXTERNAL_EDIT_BYTES {
                        let _ = app.emit("external-edit-saved", ExternalEditEvent {
                            id: session_id.clone(),
                            path: remote_dir.clone(),
                            name: file_name.clone(),
                            ok: false,
                            message: format!("{file_name} 超过 10 MiB，未自动回传"),
                        });
                        continue;
                    }
                    let upload_res = watch_remote.replace_checked(&remote_dir, &file_name, &last_bytes, &updated).await;
                    match upload_res {
                        Ok(backup) => {
                            last_bytes = updated;
                            let _ = app.emit("external-edit-saved", ExternalEditEvent {
                                id: session_id.clone(),
                                path: remote_dir.clone(),
                                name: file_name.clone(),
                                ok: true,
                                message: format!("已自动回传 {file_name} ，备份 {backup}"),
                            });
                        }
                        Err(err) => {
                            let _ = app.emit("external-edit-saved", ExternalEditEvent {
                                id: session_id.clone(),
                                path: remote_dir.clone(),
                                name: file_name.clone(),
                                ok: false,
                                message: format!("自动回传 {file_name} 失败：{err}"),
                            });
                        }
                    }
                }
            }
        }
        if tokio::fs::read(&watch_file).await.is_ok_and(|data| data == last_bytes) {
            let _ = tokio::fs::remove_dir_all(&watch_dir).await;
        }
    });

    Ok(local_path.to_string_lossy().into_owned())
}

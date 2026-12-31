//! 小文本与图片预览通过当前 SSH 会话的 SFTP 子通道传输，不写本地缓存。
use super::{child_path, ensure_available, sftp_error, Native, Remote, Result};
use russh_sftp::protocol::{FileAttributes, OpenFlags};
use serde::Serialize;
use std::time::Duration;
use chrono::{Local, NaiveDateTime};
use tauri::State;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    time::timeout,
};
use uuid::Uuid;

const LIMIT: usize = 1024 * 1024;
const IMAGE_LIMIT: usize = 5 * 1024 * 1024;
const TOO_LARGE: &str = "文本大小不能超过 1 MiB";

const HISTORY_FORMAT: &str = "%Y%m%d%H%M%S";

fn history_prefix(name: &str) -> String {
    // Reserve space for .YYYYMMDDhhmmss-99.
    if name.len() <= 237 {
        return format!("{name}.");
    }
    // Keep long names with the same leading characters distinct (FNV-1a).
    let tag = name.bytes().fold(0xcbf29ce484222325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
    });
    format!("{}~{tag:016x}.", &name[..name.floor_char_boundary(220)])
}

fn history_timestamp(suffix: &str) -> Option<i64> {
    let (date, seq) = match suffix.split_once('-') {
        Some((date, n)) if n.len() == 2 && n.bytes().all(|b| b.is_ascii_digit()) => (date, n.parse::<i64>().ok()?),
        Some(_) => return None,
        None => (suffix, 0),
    };
    if date.len() != 14 || !date.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let time = NaiveDateTime::parse_from_str(date, HISTORY_FORMAT).ok()?;
    Some(time.and_local_timezone(Local).earliest()?.timestamp_millis() + seq)
}

async fn save_history(sftp: &super::SftpSession, dir: &str, name: &str, data: &[u8]) -> Result<String> {
    let base = format!("{}{}", history_prefix(name), Local::now().format(HISTORY_FORMAT));
    for seq in 0..=99 {
        let candidate = if seq == 0 { base.clone() } else { format!("{base}-{seq:02}") };
        let path = child_path(dir, &candidate)?;
        // Exclusive creation protects both earlier versions and unrelated files.
        match stage_bytes(sftp, &path, data).await {
            Ok(()) => return Ok(candidate),
            Err(e) => {
                if sftp.symlink_metadata(path.as_str()).await.is_err() {
                    return Err(e);
                }
            }
        }
    }
    Err("同秒备份数量已达上限，请稍后再保存".into())
}

#[derive(Serialize)]
pub struct HistoryEntry {
    name: String,
    timestamp: i64,
    size: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GrepHit {
    pub path: String,
    pub dir: String,
    pub name: String,
    pub line: u32,
    pub preview: String,
}

fn sh_single_quote(raw: &str) -> String {
    format!("'{}'", raw.replace('\'', "'\\''"))
}

#[tauri::command]
pub async fn sftp_grep(
    state: State<'_, Native>,
    id: String,
    path: String,
    query: String,
) -> Result<Vec<GrepHit>> {
    super::validate_path(&path)?;
    let needle = query.trim();
    if needle.is_empty() || needle.len() > 128 || needle.chars().any(char::is_control) {
        return Err("请输入 1-128 字符的全文搜索关键词".into());
    }
    let remote = state.remote(&id)?;
    let quoted_dir = sh_single_quote(&path);
    let quoted_needle = sh_single_quote(needle);
    let cmd = format!(
        "grep -rnIF --binary-files=without-match --exclude-dir=.git --exclude-dir=node_modules --exclude-dir=.novashell-snapshots -m 5 -- {quoted_needle} {quoted_dir} 2>/dev/null | head -n 80"
    );
    let raw = remote.run(20, remote.exec_limited(&cmd, 65_536)).await?;
    let mut hits = Vec::new();
    for line in raw.lines() {
        let mut parts = line.splitn(3, ':');
        let Some(file_path) = parts.next() else { continue };
        let Some(line_str) = parts.next() else { continue };
        let Some(snippet) = parts.next() else { continue };
        let Ok(line_no) = line_str.parse::<u32>() else { continue };
        if !file_path.starts_with('/') {
            continue;
        }
        let Some((dir, name)) = file_path.rsplit_once('/') else { continue };
        if !super::valid_name(name) {
            continue;
        }
        hits.push(GrepHit {
            path: file_path.to_owned(),
            dir: if dir.is_empty() { "/".into() } else { dir.to_owned() },
            name: name.to_owned(),
            line: line_no,
            preview: snippet.trim().chars().take(180).collect(),
        });
    }
    Ok(hits)
}

#[tauri::command]
pub async fn sftp_history(
    state: State<'_, Native>,
    id: String,
    path: String,
    name: String,
) -> Result<Vec<HistoryEntry>> {
    child_path(&path, &name)?;
    let dir = super::sftp_list(state, id, path).await?;
    let prefix = history_prefix(&name);
    let tag: String = name.as_bytes().iter().map(|b| format!("{b:02x}")).collect();
    let legacy = format!(".novashell-{tag}-");
    let mut entries = Vec::new();
    for file in dir.entries {
        if file.dir || file.symlink {
            continue;
        }
        let timestamp = if let Some(suffix) = file.name.strip_prefix(&prefix) {
            let Some(time) = history_timestamp(suffix) else { continue };
            time
        } else if file.name.starts_with(&legacy) && file.name.ends_with(".bak") {
            i64::from(file.mtime) * 1000
        } else {
            continue;
        };
        entries.push(HistoryEntry { name: file.name, timestamp, size: file.size });
    }
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.timestamp));
    Ok(entries)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteImage {
    pub mime: String,
    pub data_base64: String,
    pub size: usize,
}

fn image_mime(name: &str) -> Option<&'static str> {
    let ext = name.rsplit('.').next()?.to_ascii_lowercase();
    match ext.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        "svg" => Some("image/svg+xml"),
        "bmp" => Some("image/bmp"),
        "ico" => Some("image/x-icon"),
        _ => None,
    }
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn validate_text(data: &str) -> Result<()> {
    if data.len() > LIMIT {
        return Err(TOO_LARGE.into());
    }
    if data
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r'))
    {
        return Err("检测到二进制数据或控制字符，请下载后查看".into());
    }
    Ok(())
}

fn regular_size(attrs: FileAttributes) -> Result<usize> {
    if !attrs.is_regular() {
        return Err("只能读取普通文件，请勿选择目录、设备或符号链接".into());
    }
    let size = attrs.size.ok_or("服务器未提供文件大小")?;
    if size > LIMIT as u64 {
        return Err(TOO_LARGE.into());
    }
    Ok(size as usize)
}

impl Remote {
    pub(super) async fn read_text(&self, dir: &str, name: &str) -> Result<String> {
        let path = child_path(dir, name)?;
        self.run(25, async {
            let sftp = self.sftp().await?;
            // 打开前先排除管道和设备，再检查实际句柄，防止仅凭目录列表判断。
            regular_size(
                sftp.symlink_metadata(path.as_str())
                    .await
                    .map_err(sftp_error)?,
            )?;
            let mut file = sftp.open(path).await.map_err(sftp_error)?;
            let size = regular_size(file.metadata().await.map_err(sftp_error)?)?;
            let mut bytes = Vec::with_capacity(size);
            (&mut file)
                .take(size as u64 + 1)
                .read_to_end(&mut bytes)
                .await
                .map_err(|_| "无法读取远端文本")?;
            file.close().await.map_err(|_| "远端文件关闭失败")?;
            if bytes.len() != size {
                return Err("文件大小已变化，请重新打开".into());
            }
            let text = String::from_utf8(bytes).map_err(|_| "请使用 UTF-8 文本文件")?;
            validate_text(&text)?;
            Ok(text)
        })
        .await
    }

    #[cfg(test)]
    pub(super) async fn save_text(&self, dir: &str, name: &str, data: &str) -> Result<()> {
        self.save_text_with_mode(dir, name, data, None)
            .await
            .map(|_| ())
    }

    pub(super) async fn save_text_with_mode(
        &self,
        dir: &str,
        name: &str,
        data: &str,
        expected: Option<&str>,
    ) -> Result<Option<String>> {
        validate_text(data)?;
        if let Some(previous) = expected {
            return self
                .replace_checked(dir, name, previous.as_bytes(), data.as_bytes())
                .await
                .map(Some);
        }
        let dest = child_path(dir, name)?;
        let sftp = self.sftp().await?;
        let temp = child_path(dir, &format!(".novashell-{}.part", Uuid::new_v4()))?;
        let mut file = self
            .run(15, async {
                ensure_available(&sftp, &dest).await?;
                sftp.open_with_flags_and_attributes(
                    temp.as_str(),
                    OpenFlags::CREATE | OpenFlags::WRITE | OpenFlags::EXCLUDE,
                    FileAttributes {
                        permissions: Some(0o600),
                        ..Default::default()
                    },
                )
                .await
                .map_err(sftp_error)
            })
            .await?;
        // 仅在排他创建成功后才有权清理此临时文件。标准 SFTP v3 rename 拒绝覆盖。
        let result = self
            .run(25, async {
                file.write_all(data.as_bytes())
                    .await
                    .map_err(|_| "远端文本写入失败")?;
                file.close().await.map_err(|_| "服务器未确认写入")?;
                ensure_available(&sftp, &dest).await?;
                sftp.rename(temp.as_str(), dest).await.map_err(sftp_error)?;
                Ok(())
            })
            .await;
        if result.is_err() {
            let _ = timeout(Duration::from_secs(3), sftp.remove_file(temp)).await;
        }
        result.map(|_| None)
    }

    pub(super) async fn replace_checked(
        &self,
        dir: &str,
        name: &str,
        previous: &[u8],
        next: &[u8],
    ) -> Result<String> {
        let dest = child_path(dir, name)?;
        let sftp = self.sftp().await?;
        let id = Uuid::new_v4();
        let tmp = child_path(dir, &format!(".novashell-{id}.part"))?;
        let old = child_path(dir, &format!(".novashell-{id}.old"))?;
        self.run(90, async {
            let meta = sftp
                .symlink_metadata(dest.as_str())
                .await
                .map_err(sftp_error)?;
            if !meta.is_regular() {
                return Err("仅允许替换普通文件，不能覆盖符号链接".into());
            }
            verify_bytes(&sftp, &dest, previous).await?;
            stage_bytes(&sftp, &tmp, next).await?;
            let result = async {
                preserve_permissions(&sftp, &tmp, &meta).await?;
                let backup_name = save_history(&sftp, dir, name, previous).await?;
                let current = sftp
                    .symlink_metadata(dest.as_str())
                    .await
                    .map_err(sftp_error)?;
                if (current.permissions, current.uid, current.gid)
                    != (meta.permissions, meta.uid, meta.gid)
                {
                    return Err("远端权限已改变，请重新打开文件".into());
                }
                verify_bytes(&sftp, &dest, previous).await?;
                if !sftp
                    .posix_rename(tmp.as_str(), dest.as_str())
                    .await
                    .map_err(sftp_error)?
                {
                    // SFTP v3 has no replace primitive. Keep the original until commit.
                    sftp.rename(dest.as_str(), old.as_str())
                        .await
                        .map_err(sftp_error)?;
                    if sftp.rename(tmp.as_str(), dest.as_str()).await.is_err() {
                        sftp.rename(old.as_str(), dest.as_str())
                            .await
                            .map_err(|_| format!("请从 {old} 恢复原件"))?;
                        return Err("替换失败，已还原原文件".into());
                    }
                    let _ = sftp.remove_file(old.as_str()).await;
                }
                Ok(backup_name)
            }
            .await;
            if result.is_err() {
                let _ = sftp.remove_file(tmp.as_str()).await;
            }
            result
        })
        .await
    }

    pub(super) async fn read_image(&self, dir: &str, name: &str) -> Result<RemoteImage> {
        let mime = image_mime(name).ok_or("不支持预览此图片格式")?;
        let path = child_path(dir, name)?;
        self.run(25, async {
            let sftp = self.sftp().await?;
            let meta = sftp
                .symlink_metadata(path.as_str())
                .await
                .map_err(sftp_error)?;
            if !meta.is_regular() {
                return Err("只能预览普通图片文件，请勿选择目录或符号链接".into());
            }
            let size = meta.size.ok_or("服务器未提供文件大小")?;
            if size > IMAGE_LIMIT as u64 {
                return Err("图片超过 5 MiB 预览上限，请下载后查看".into());
            }
            let mut file = sftp.open(path).await.map_err(sftp_error)?;
            let mut bytes = Vec::with_capacity(size as usize);
            (&mut file)
                .take(size + 1)
                .read_to_end(&mut bytes)
                .await
                .map_err(|_| "无法读取远端图片")?;
            file.close().await.map_err(|_| "远端文件关闭失败")?;
            if bytes.len() as u64 != size {
                return Err("图片大小已变化，请重新打开".into());
            }
            Ok(RemoteImage {
                mime: mime.to_owned(),
                data_base64: base64_encode(&bytes),
                size: bytes.len(),
            })
        })
        .await
    }
}

pub(super) async fn preserve_permissions(
    sftp: &super::SftpSession,
    tmp: &str,
    meta: &FileAttributes,
) -> Result<()> {
    let created = sftp.symlink_metadata(tmp).await.map_err(sftp_error)?;
    let mode = meta.permissions.ok_or("无法确认原文件权限")? & 0o7777;
    if mode & 0o7000 != 0 {
        return Err("不支持覆盖带特殊权限的文件".into());
    }
    if (meta.uid, meta.gid) != (created.uid, created.gid) {
        sftp.set_metadata(
            tmp,
            FileAttributes {
                uid: meta.uid,
                gid: meta.gid,
                ..Default::default()
            },
        )
        .await
        .map_err(|_| "无法保留原文件属主或属组")?;
    }
    if created.permissions.map(|p| p & 0o7777) != Some(mode) {
        sftp.set_metadata(
            tmp,
            FileAttributes {
                permissions: Some(mode),
                ..Default::default()
            },
        )
        .await
        .map_err(sftp_error)?;
    }
    Ok(())
}

async fn verify_bytes(sftp: &super::SftpSession, path: &str, expected: &[u8]) -> Result<()> {
    let file = sftp.open(path).await.map_err(sftp_error)?;
    let mut bytes = Vec::new();
    file.take(expected.len() as u64 + 1)
        .read_to_end(&mut bytes)
        .await
        .map_err(|_| "读取校验失败")?;
    if bytes != expected {
        return Err("文件内容不一致，远端可能已被修改。请另存草稿并重新比较".into());
    }
    Ok(())
}

async fn stage_bytes(sftp: &super::SftpSession, path: &str, data: &[u8]) -> Result<()> {
    let mut file = sftp
        .open_with_flags_and_attributes(
            path,
            OpenFlags::CREATE | OpenFlags::WRITE | OpenFlags::EXCLUDE,
            FileAttributes {
                permissions: Some(0o600),
                ..Default::default()
            },
        )
        .await
        .map_err(sftp_error)?;
    let result = async {
        file.write_all(data).await.map_err(|_| "写入暂存文件失败")?;
        file.close().await.map_err(|_| "服务器未确认写入")?;
        verify_bytes(sftp, path, data).await
    }
    .await;
    if result.is_err() {
        let _ = sftp.remove_file(path).await;
    }
    result
}

#[tauri::command]
pub async fn sftp_log_tail(
    state: State<'_, Native>,
    id: String,
    path: String,
    name: String,
) -> Result<String> {
    use tokio::io::{AsyncSeekExt, SeekFrom};
    let remote = state.remote(&id)?;
    let source = child_path(&path, &name)?;
    let sftp = remote.sftp().await?;
    remote
        .run(15, async {
            let attrs = sftp
                .symlink_metadata(source.as_str())
                .await
                .map_err(sftp_error)?;
            if !attrs.is_regular() {
                return Err("只能跟踪普通文件".into());
            }
            let mut file = sftp.open(source.as_str()).await.map_err(sftp_error)?;
            let size = file
                .metadata()
                .await
                .map_err(sftp_error)?
                .size
                .ok_or("无法确定文件大小")?;
            let start = size.saturating_sub(128 * 1024);
            file.seek(SeekFrom::Start(start))
                .await
                .map_err(|_| "无法定位日志")?;
            let mut bytes = Vec::new();
            file.take(size - start)
                .read_to_end(&mut bytes)
                .await
                .map_err(|_| "读取日志失败")?;
            if bytes.contains(&0) {
                return Err("不支持二进制日志".into());
            }
            Ok(String::from_utf8_lossy(&bytes).into_owned())
        })
        .await
}

#[tauri::command]
pub async fn sftp_read_image(
    state: State<'_, Native>,
    id: String,
    path: String,
    name: String,
) -> Result<RemoteImage> {
    state.remote(&id)?.read_image(&path, &name).await
}

#[tauri::command]
pub async fn sftp_read_text(
    state: State<'_, Native>,
    id: String,
    path: String,
    name: String,
) -> Result<String> {
    state.remote(&id)?.read_text(&path, &name).await
}

#[tauri::command]
pub async fn sftp_save_text(
    state: State<'_, Native>,
    id: String,
    path: String,
    name: String,
    data: String,
    overwrite: Option<bool>,
    original: Option<String>,
) -> Result<Option<String>> {
    if overwrite.unwrap_or(false) != original.is_some() {
        return Err("缺少原始文件版本".into());
    }
    state
        .remote(&id)?
        .save_text_with_mode(&path, &name, &data, original.as_deref())
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_limits_are_in_bytes_and_special_files_are_rejected() {
        let text = "界".repeat(LIMIT / 3) + "\n";
        assert_eq!(text.len(), LIMIT);
        assert!(validate_text(&text).is_ok());
        assert!(validate_text(&(text + "a")).is_err());
        for sample in ["abc\0", "\x1b[0m", "\x7f"] {
            assert!(validate_text(sample).is_err());
        }
        for mode in [0o120777, 0o040755, 0o010600, 0o020600, 0o060600, 0o600] {
            assert!(regular_size(FileAttributes {
                permissions: Some(mode),
                size: Some(5),
                ..Default::default()
            })
            .is_err());
        }
    }

    #[test]
    fn encodes_base64_and_detects_image_mimes() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"NovaShell"), "Tm92YVNoZWxs");
        assert_eq!(image_mime("banner.PNG"), Some("image/png"));
        assert_eq!(image_mime("logo.svg"), Some("image/svg+xml"));
        assert_eq!(image_mime("notes.txt"), None);
    }
}

#[test]
fn history_names_fit_remote_limit() {
    assert_eq!(history_prefix("配置.prod.yml"), "配置.prod.yml.");
    let t = history_timestamp("20261231110530").unwrap();
    assert_eq!(history_timestamp("20261231110530-01"), Some(t + 1));
    assert_eq!(history_timestamp("20260231110530"), None);
    assert_eq!(history_timestamp("20261231110530.bak"), None);
    let long = "配".repeat(84);
    let prefix = history_prefix(&long);
    assert!(prefix.len() + 17 <= 255);
    assert_ne!(prefix, history_prefix(&format!("{long}a")));
}

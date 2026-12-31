//! 自动会话日志录制：将终端输出去除 ANSI 转义后按主机/日期追加落盘。
use std::{
    fs::{self, File, OpenOptions},
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub fn default_log_dir() -> PathBuf {
    if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        return PathBuf::from(home).join("Documents").join("NovaShell-Logs");
    }
    std::env::temp_dir().join("NovaShell-Logs")
}

fn sanitize_folder(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .take(64)
        .collect();
    let trimmed = cleaned.trim_matches('.');
    if trimmed.is_empty() {
        "session".into()
    } else {
        trimmed.to_owned()
    }
}

// 将 Unix 秒数转换为近似 YYYY-MM-DD（UTC）与 HH:MM:SS，无需额外时间依赖。
fn utc_date_time() -> (String, String) {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // Shift +8h for local CN/Asia readability when Windows TZ isn't parsed, or pure UTC.
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let h = rem / 3600;
    let m = (rem % 3600) / 60;
    let s = rem % 60;
    // Civil date from days since 1970-01-01 (Howard Hinnant algorithm)
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let yr = if mo <= 2 { y + 1 } else { y };
    (
        format!("{yr:04}-{mo:02}-{d:02}"),
        format!("{h:02}:{m:02}:{s:02}Z"),
    )
}

// 去除终端 ANSI CSI / OSC 控制序列，保留纯文本与换行，便于在任意编辑器检索日志。
pub fn strip_ansi(input: &[u8]) -> String {
    let text = String::from_utf8_lossy(input);
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == 0x1b {
            i += 1;
            if i >= bytes.len() {
                break;
            }
            match bytes[i] {
                b'[' => {
                    i += 1;
                    while i < bytes.len() && !(0x40..=0x7e).contains(&bytes[i]) {
                        i += 1;
                    }
                    if i < bytes.len() {
                        i += 1;
                    }
                }
                b']' => {
                    i += 1;
                    while i < bytes.len() {
                        if bytes[i] == 0x07 {
                            i += 1;
                            break;
                        }
                        if bytes[i] == 0x1b && i + 1 < bytes.len() && bytes[i + 1] == b'\\' {
                            i += 2;
                            break;
                        }
                        i += 1;
                    }
                }
                _ => {
                    i += 1;
                }
            }
            continue;
        }
        let b = bytes[i];
        if b == b'\r' {
            i += 1;
            continue;
        }
        if b == b'\n' || b == b'\t' || b >= 0x20 {
            out.push(b);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

struct BufferedLog {
    writer: BufWriter<File>,
    pending: usize,
    last_flush: Instant,
}

pub struct SessionLog {
    inner: Mutex<BufferedLog>,
}

impl SessionLog {
    pub fn open(base_dir: &str, host_key: &str) -> Option<Self> {
        let base = if base_dir.trim().is_empty() {
            default_log_dir()
        } else {
            PathBuf::from(base_dir.trim())
        };
        if !base.is_absolute() {
            return None;
        }
        let dir = base.join(sanitize_folder(host_key));
        fs::create_dir_all(&dir).ok()?;
        let (date, time) = utc_date_time();
        let file_path = dir.join(format!("{date}.log"));
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&file_path)
            .ok()?;
        let mut writer = BufWriter::with_capacity(8192, file);
        let _ = writeln!(writer, "\n===== NovaShell 会话开始 [{date} {time}] {host_key} =====");
        let _ = writer.flush();
        Some(Self {
            inner: Mutex::new(BufferedLog {
                writer,
                pending: 0,
                // Allow the first chunk to flush promptly, then coalesce high-rate output bursts.
                last_flush: Instant::now() - Duration::from_secs(1),
            }),
        })
    }

    pub fn write_chunk(&self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        let clean = strip_ansi(bytes);
        if clean.is_empty() {
            return;
        }
        if let Ok(mut guard) = self.inner.lock() {
            let _ = guard.writer.write_all(clean.as_bytes());
            guard.pending += clean.len();
            if guard.pending >= 8192 || guard.last_flush.elapsed() >= Duration::from_millis(250) {
                let _ = guard.writer.flush();
                guard.pending = 0;
                guard.last_flush = Instant::now();
            }
        }
    }
}

impl Drop for SessionLog {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.inner.lock() {
            let _ = guard.writer.flush();
        }
    }
}

#[tauri::command]
pub fn log_default_dir() -> String {
    default_log_dir().to_string_lossy().into_owned()
}

#[tauri::command]
pub async fn log_choose_dir(window: tauri::Window) -> Option<String> {
    rfd::AsyncFileDialog::new()
        .set_parent(&window)
        .set_title("选择会话日志自动保存目录")
        .pick_folder()
        .await
        .map(|f| f.path().to_string_lossy().into_owned())
}

#[tauri::command]
pub fn log_open_dir(dir: Option<String>) -> Result<(), String> {
    let target = dir
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(default_log_dir);
    if !target.is_absolute() {
        return Err("日志路径必须为绝对路径".into());
    }
    fs::create_dir_all(&target).map_err(|_| "无法创建或访问日志目录")?;
    open_path_in_explorer(&target)
}

pub(crate) fn open_path_in_explorer(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("explorer.exe")
            .arg(path)
            .creation_flags(0x0800_0000)
            .spawn()
            .map_err(|_| "无法打开资源管理器".to_owned())?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Err("仅支持 Windows".into())
    }
}

fn validate_reveal_path(raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 1024
        || trimmed.starts_with(r"\\")
        || trimmed.contains('"')
        || trimmed.chars().any(|c| c.is_control())
    {
        return Err("无效的本机文件路径".into());
    }
    let path = PathBuf::from(trimmed);
    if !path.is_absolute() {
        return Err("仅支持定位绝对路径".into());
    }
    Ok(path)
}

#[tauri::command]
pub fn reveal_in_explorer(path: String) -> Result<(), String> {
    let target = validate_reveal_path(&path)?;
    if !target.exists() {
        if let Some(parent) = target.parent().filter(|p| p.is_dir()) {
            return open_path_in_explorer(parent);
        }
        return Err("文件或目录已不存在，可能已被移动或删除".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut cmd = std::process::Command::new("explorer.exe");
        if target.is_file() {
            // Use raw_arg so Windows explorer.exe receives /select,"C:\path with spaces\file"
            // instead of Rust quoting the entire /select,... token.
            cmd.raw_arg(format!("/select,\"{}\"", target.to_string_lossy()));
        } else {
            cmd.arg(&target);
        }
        cmd.creation_flags(0x0800_0000)
            .spawn()
            .map_err(|_| "无法打开资源管理器".to_owned())?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        Err("仅支持 Windows".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_csi_and_osc_keeping_utf8_text() {
        let raw = b"\x1b[1;32mroot@prod\x1b[0m:\x1b[34m/var/log\x1b[0m$ \x1b]0;title\x07ls -la\r\n\xe4\xb8\xad\xe6\x96\x87\r\n";
        assert_eq!(strip_ansi(raw), "root@prod:/var/log$ ls -la\n中文\n");
    }

    #[test]
    fn writes_session_log_into_dated_host_file() {
        let tmp = tempfile::tempdir().unwrap();
        let log = SessionLog::open(tmp.path().to_str().unwrap(), "root@10.0.0.1:22").unwrap();
        log.write_chunk(b"\x1b[31mERROR\x1b[0m disk full\r\n");
        let host_dir = tmp.path().join("root_10.0.0.1_22");
        let files: Vec<_> = fs::read_dir(host_dir).unwrap().collect();
        assert_eq!(files.len(), 1);
        let text = fs::read_to_string(files[0].as_ref().unwrap().path()).unwrap();
        assert!(text.contains("NovaShell 会话开始"));
        assert!(text.contains("ERROR disk full"));
    }

    #[test]
    fn rejects_invalid_or_unc_reveal_paths() {
        for bad in ["", "relative\\file.txt", r"\\server\share\a.txt", "C:\\bad\npath", "C:\\bad\"quote.txt"] {
            assert!(validate_reveal_path(bad).is_err(), "{bad}");
        }
    }
}

//! Native Windows multi-protocol helpers: RDP (mstsc) launcher and Serial Port (COM) terminals.
use crate::session::TerminalInput;
use serial2::SerialPort;
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};
use tauri::{
    async_runtime::spawn_blocking,
    ipc::{Channel, Response},
    State,
};

struct SerialHandle {
    port: Arc<SerialPort>,
    stop: Arc<AtomicBool>,
}

#[derive(Default, Clone)]
pub struct SerialSessions(Arc<Mutex<HashMap<String, SerialHandle>>>);

impl SerialSessions {
    pub fn remove(&self, id: &str) {
        if let Some(handle) = self.0.lock().unwrap().remove(id) {
            handle.stop.store(true, Ordering::SeqCst);
        }
    }

    pub fn shutdown(&self) {
        let all = std::mem::take(&mut *self.0.lock().unwrap());
        for handle in all.into_values() {
            handle.stop.store(true, Ordering::SeqCst);
        }
    }
}

pub(crate) fn validate_serial_port_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().to_ascii_uppercase();
    let Some(num_str) = trimmed.strip_prefix("COM") else {
        return Err("串口名称格式需为 COM1 ~ COM256".into());
    };
    let num: u16 = num_str.parse().map_err(|_| "串口编号无效")?;
    if !(1..=256).contains(&num) {
        return Err("串口编号必须在 COM1 ~ COM256 之间".into());
    }
    Ok(format!("COM{num}"))
}

pub(crate) fn parse_x11_target(display: Option<&str>) -> String {
    let raw = display.unwrap_or("127.0.0.1:0").trim();
    let screen_part = raw.rsplit_once(':').map(|(_, p)| p).unwrap_or("0");
    let display_num: u16 = screen_part
        .split('.')
        .next()
        .and_then(|s| s.parse::<u16>().ok())
        .filter(|n| *n <= 99)
        .unwrap_or(0);
    format!("127.0.0.1:{}", 6000 + display_num)
}

#[tauri::command]
pub fn serial_list() -> Vec<String> {
    let mut ports: Vec<String> = SerialPort::available_ports()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| p.to_str().map(|s| s.to_ascii_uppercase()))
        .filter(|s| validate_serial_port_name(s).is_ok())
        .collect();
    ports.sort_by_key(|name| {
        name.strip_prefix("COM")
            .and_then(|n| n.parse::<u16>().ok())
            .unwrap_or(u16::MAX)
    });
    ports.dedup();
    ports
}

#[tauri::command]
pub async fn serial_connect(
    state: State<'_, SerialSessions>,
    outputs: State<'_, crate::flow::Outputs>,
    id: String,
    port_name: String,
    baud_rate: u32,
    output: Channel<Response>,
) -> Result<(), String> {
    let port_name = validate_serial_port_name(&port_name)?;
    if !(300..=4_000_000).contains(&baud_rate) {
        return Err("波特率必须在 300 ~ 4,000,000 之间".into());
    }
    let pool = state.inner().clone();
    if pool.0.lock().unwrap().contains_key(&id) {
        return Err("串口会话 ID 已存在".into());
    }
    let budget = outputs.register(&id)?;
    let open_name = port_name.clone();
    let port = spawn_blocking(move || {
        let mut port = SerialPort::open(&open_name, baud_rate)
            .map_err(|e| format!("无法打开串口 {open_name}：{e}"))?;
        let _ = port.set_read_timeout(Duration::from_millis(200));
        let _ = port.set_write_timeout(Duration::from_secs(2));
        Ok::<_, String>(Arc::new(port))
    })
    .await
    .map_err(|e| e.to_string())??;

    let stop = Arc::new(AtomicBool::new(false));
    {
        let mut map = pool.0.lock().unwrap();
        if map.contains_key(&id) {
            return Err("串口会话 ID 已存在".into());
        }
        map.insert(
            id.clone(),
            SerialHandle {
                port: port.clone(),
                stop: stop.clone(),
            },
        );
    }

    let reader_pool = pool.clone();
    let reader_id = id.clone();
    thread::spawn(move || {
        let banner = format!("\x1b[32m[NovaShell Serial] 已连接 {port_name} @ {baud_rate} bps (8N1)\x1b[0m\r\n");
        let _ = output.send(Response::new(banner.into_bytes()));
        let mut buf = [0u8; 4096];
        while !stop.load(Ordering::Relaxed) {
            match port.read(&mut buf) {
                Ok(0) => continue,
                Ok(n) => {
                    if !budget.blocking(n) || output.send(Response::new(buf[..n].to_vec())).is_err() {
                        break;
                    }
                }
                Err(e) if matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock) => {
                    continue;
                }
                Err(_) => break,
            }
        }
        reader_pool.remove(&reader_id);
        let _ = output.send(Response::new(Vec::<u8>::new()));
    });
    Ok(())
}

#[tauri::command]
pub async fn serial_write(
    state: State<'_, SerialSessions>,
    id: String,
    data: TerminalInput,
) -> Result<(), String> {
    let port = state
        .0
        .lock()
        .unwrap()
        .get(&id)
        .map(|h| h.port.clone())
        .ok_or("串口会话已结束")?;
    let bytes = data.into_bytes();
    spawn_blocking(move || port.write_all(&bytes).map_err(|e| format!("串口写入失败：{e}")))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn rdp_launch(
    host: String,
    port: Option<u16>,
    user: Option<String>,
    fullscreen: Option<bool>,
) -> Result<(), String> {
    let port = port.unwrap_or(3389);
    let check_user = user.as_deref().filter(|s| !s.is_empty()).unwrap_or("rdp");
    crate::session::validate(&host, check_user, port)?;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let addr = if host.contains(':') {
            format!("[{host}]:{port}")
        } else {
            format!("{host}:{port}")
        };
        let mut rdp_lines = vec![
            format!("full address:s:{addr}"),
            format!("screen mode id:i:{}", if fullscreen.unwrap_or(false) { 2 } else { 1 }),
            "smart sizing:i:1".to_owned(),
            "dynamic resolution:i:1".to_owned(),
            "redirectclipboard:i:1".to_owned(),
        ];
        if let Some(u) = user.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            rdp_lines.push(format!("username:s:{u}"));
        }
        let temp_path = std::env::temp_dir().join(format!("novashell-{}.rdp", uuid::Uuid::new_v4()));
        std::fs::write(&temp_path, rdp_lines.join("\r\n"))
            .map_err(|_| "无法写入临时 RDP 配置文件")?;
        let system = std::path::PathBuf::from(
            std::env::var_os("SystemRoot").ok_or("系统目录不可用")?,
        )
        .join("System32")
        .join("mstsc.exe");
        std::process::Command::new(system)
            .arg(&temp_path)
            .creation_flags(0x0800_0000)
            .spawn()
            .map_err(|_| "无法启动 Windows 远程桌面 (mstsc.exe)")?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (host, port, user, fullscreen);
        Err("RDP 启动仅支持 Windows".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_serial_port_names_and_x11_targets() {
        assert_eq!(validate_serial_port_name("com3").unwrap(), "COM3");
        assert_eq!(validate_serial_port_name("COM12").unwrap(), "COM12");
        assert!(validate_serial_port_name("COM0").is_err());
        assert!(validate_serial_port_name("COM999").is_err());
        assert!(validate_serial_port_name("..\\COM1").is_err());

        assert_eq!(parse_x11_target(None), "127.0.0.1:6000");
        assert_eq!(parse_x11_target(Some("127.0.0.1:0.0")), "127.0.0.1:6000");
        assert_eq!(parse_x11_target(Some("localhost:10.0")), "127.0.0.1:6010");
        assert_eq!(parse_x11_target(Some("evil.host:2")), "127.0.0.1:6002");
    }
}

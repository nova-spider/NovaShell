//! Windows ConPTY sessions. Only explicitly selected, system-provided programs run here.
use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use serde::Deserialize;
use std::{
    collections::HashMap,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{mpsc, Arc, Mutex, Weak},
    thread,
    time::Duration,
};
use tauri::{
    async_runtime::spawn_blocking,
    ipc::{Channel, Response},
    State,
};

type Writer = Arc<Mutex<Box<dyn Write + Send>>>;
type WriterId = Weak<Mutex<Box<dyn Write + Send>>>;
struct Session {
    killer: Box<dyn ChildKiller + Send + Sync>,
    master: Arc<Mutex<Box<dyn MasterPty + Send>>>,
    stdin: Writer,
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.killer.kill();
    }
}

#[derive(Default, Clone)]
pub struct Sessions(Arc<Mutex<HashMap<String, Session>>>);
impl Sessions {
    pub fn shutdown(&self) {
        let sessions = std::mem::take(&mut *self.0.lock().unwrap());
        drop(sessions);
    }
    fn remove(&self, id: &str) {
        // ClosePseudoConsole may block while buffered output drains.
        let session = self.0.lock().unwrap().remove(id);
        drop(session);
    }
    fn finish(&self, id: &str, expected: &WriterId) {
        // A late reader or child waiter must not remove a replacement with the same ID.
        let mut map = self.0.lock().unwrap();
        if map
            .get(id)
            .is_some_and(|s| expected.ptr_eq(&Arc::downgrade(&s.stdin)))
        {
            let session = map.remove(id);
            drop(map);
            drop(session);
        }
    }
}

fn size(cols: u16, rows: u16) -> PtySize {
    PtySize {
        cols: cols.clamp(2, 600),
        rows: rows.clamp(1, 300),
        ..Default::default()
    }
}
fn message(err: impl std::fmt::Display) -> String {
    err.to_string()
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Options {
    local: Option<String>,
    identity: Option<String>,
    jump: Option<String>,
    forward: Option<Forward>,
    log_dir: Option<String>,
    x11: Option<bool>,
    forward_agent: Option<bool>,
}
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Forward {
    local_port: u16,
    target: String,
    target_port: u16,
}

pub fn validate(host: &str, user: &str, port: u16) -> Result<(), String> {
    let valid = |s: &str, extra: &str| {
        !s.is_empty()
            && s.len() <= 253
            && !s.starts_with('-')
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || extra.contains(c))
    };
    if !valid(host, "._-:")
        || !valid(user, "._-")
        || port == 0
        || (host.contains(':') && host.parse::<std::net::Ipv6Addr>().is_err())
    {
        return Err("请检查主机名、用户名和端口".into());
    }
    Ok(())
}

pub(crate) fn parse_jump(jump: &str) -> Result<Vec<(Option<String>, String, u16)>, String> {
    let mut hops = Vec::new();
    for part in jump.split(',') {
        let part = part.trim();
        if part.is_empty() {
            return Err("跳板机格式为 [用户@]主机[:端口]，多个跳板用逗号分隔".into());
        }
        let (explicit_user, peer) = match part.split_once('@') {
            Some((u, p)) => (Some(u), p),
            None => (None, part),
        };
        let check_user = explicit_user.unwrap_or("default");
        let (host, port_str) = if let Some(v6) = peer.strip_prefix('[') {
            let (host, suffix) = v6.split_once(']').ok_or("跳板机 IPv6 格式错误")?;
            host.parse::<std::net::Ipv6Addr>()
                .map_err(|_| "跳板机 IPv6 格式错误")?;
            (
                host,
                if suffix.is_empty() {
                    "22"
                } else {
                    suffix.strip_prefix(':').ok_or("跳板机端口格式错误")?
                },
            )
        } else {
            peer.split_once(':').unwrap_or((peer, "22"))
        };
        let port: u16 = port_str.parse().map_err(|_| "跳板机端口无效")?;
        validate(host, check_user, port)
            .map_err(|_| "跳板机格式为 [用户@]主机[:端口]，多个跳板用逗号分隔")?;
        hops.push((explicit_user.map(str::to_owned), host.to_owned(), port));
        if hops.len() > 8 {
            return Err("最多支持 8 级跳板机串联".into());
        }
    }
    Ok(hops)
}

fn check_jump(jump: &str) -> Result<(), String> {
    // ProxyJump internally invokes a second ssh. Do not allow shell metacharacters.
    parse_jump(jump)?;
    Ok(())
}

fn ssh_args(host: &str, user: &str, port: u16, opts: &Options) -> Result<Vec<String>, String> {
    validate(host, user, port)?;
    let mut args = [
        "-tt",
        "-oStrictHostKeyChecking=ask",
        "-oServerAliveInterval=30",
        "-oConnectTimeout=15",
        "-oForwardAgent=no",
        "-oPermitLocalCommand=no",
        "-p",
        &port.to_string(),
        "-l",
        user,
    ]
    .map(str::to_owned)
    .to_vec();
    if let Some(path) = opts.identity.as_deref().filter(|s| !s.is_empty()) {
        if !Path::new(path).is_absolute()
            || path.starts_with(['\\', '/'])
            || path.contains(['\r', '\n', '"', '%'])
            || !Path::new(path).is_file()
        {
            return Err("请选择可读取的本地私钥文件，路径不能含 %".into());
        }
        args.extend(["-oIdentitiesOnly=yes".into(), "-i".into(), path.into()]);
    }
    if let Some(jump) = opts.jump.as_deref().filter(|s| !s.is_empty()) {
        check_jump(jump)?;
        args.extend(["-J".into(), jump.into()]);
    }
    if let Some(f) = &opts.forward {
        validate(&f.target, user, f.target_port)?;
        if f.local_port == 0 {
            return Err("转发端口无效".into());
        }
        let target = if f.target.contains(':') {
            format!("[{}]", f.target)
        } else {
            f.target.clone()
        };
        args.extend([
            "-oExitOnForwardFailure=yes".into(),
            "-L".into(),
            format!("127.0.0.1:{}:{}:{}", f.local_port, target, f.target_port),
        ]);
    }
    if opts.x11 == Some(true) {
        args.push("-X".into());
    }
    if opts.forward_agent == Some(true) {
        args.push("-A".into());
    }
    args.extend(["--".into(), host.into()]);
    Ok(args)
}

#[tauri::command]
pub async fn choose_identity(window: tauri::Window) -> Option<String> {
    rfd::AsyncFileDialog::new()
        .set_parent(&window)
        .set_title("选择 OpenSSH 私钥")
        .pick_file()
        .await
        .map(|f| f.path().to_string_lossy().into_owned())
}

fn command(host: &str, user: &str, port: u16, opts: &Options) -> Result<CommandBuilder, String> {
    let system =
        PathBuf::from(std::env::var_os("SystemRoot").ok_or("系统目录不可用")?).join("System32");
    let (file, args) = match opts.local.as_deref() {
        Some("powershell") => (
            "WindowsPowerShell/v1.0/powershell.exe",
            vec!["-NoLogo".to_owned()],
        ),
        Some("cmd") => ("cmd.exe", vec!["/d".to_owned()]),
        Some("wsl") => ("wsl.exe", vec!["--cd".to_owned(), "~".to_owned()]),
        Some(_) => return Err("不支持此终端类型".into()),
        None => ("OpenSSH/ssh.exe", ssh_args(host, user, port, opts)?),
    };
    let exe = system.join(file);
    if !exe.is_file() {
        return Err(format!("未找到 {file}，请检查 Windows 可选功能"));
    }
    let mut cmd = CommandBuilder::new(exe);
    cmd.args(args);
    if let Some(home) = std::env::var_os("USERPROFILE") {
        cmd.cwd(home);
    }
    Ok(cmd)
}

// portable-pty creates a Windows console with PSEUDOCONSOLE_INHERIT_CURSOR.
// Only consume the initial position request for a brand-new blank terminal.
// Once the app starts, queries and responses belong to xterm as usual.
fn initial_frame(reader: &mut dyn Read, writer: &Writer, buf: &mut [u8]) -> std::io::Result<usize> {
    const QUERY: &[u8] = b"\x1b[6n";
    let mut length = 0;
    loop {
        let n = reader.read(&mut buf[length..])?;
        length += n;
        if buf[..length].starts_with(QUERY) {
            writer.lock().unwrap().write_all(b"\x1b[1;1R")?;
            buf.copy_within(QUERY.len()..length, 0);
            return Ok(length - QUERY.len());
        }
        if n == 0 || !QUERY.starts_with(&buf[..length]) {
            return Ok(length);
        }
    }
}

fn launch(
    pool: Sessions,
    id: String,
    cmd: CommandBuilder,
    dimensions: PtySize,
    deliver: impl Fn(Vec<u8>) -> bool + Send + 'static,
) -> Result<(), String> {
    if pool.0.lock().unwrap().contains_key(&id) {
        return Err("会话 ID 已存在".into());
    }
    let pair = native_pty_system().openpty(dimensions).map_err(message)?;
    let mut reader = pair.master.try_clone_reader().map_err(message)?;
    let stdin = Arc::new(Mutex::new(pair.master.take_writer().map_err(message)?));
    let owner = Arc::downgrade(&stdin);
    let mut child = pair.slave.spawn_command(cmd).map_err(message)?;
    drop(pair.slave);
    let mut abort = child.clone_killer();
    let session = Session {
        killer: child.clone_killer(),
        master: Arc::new(Mutex::new(pair.master)),
        stdin: stdin.clone(),
    };
    {
        let mut map = pool.0.lock().unwrap();
        if map.contains_key(&id) {
            return Err("会话 ID 已存在".into());
        }
        map.insert(id.clone(), session);
    }
    // Waiting for stdout alone can leave ConPTY alive after exit. Release its master
    // on process exit and let the reader drain the final bytes before sending EOF.
    let waiting = pool.clone();
    let child_id = id.clone();
    let child_owner = owner.clone();
    thread::spawn(move || {
        let _ = child.wait();
        waiting.finish(&child_id, &child_owner);
    });
    let (ready, handshake) = mpsc::channel();
    thread::spawn(move || {
        let mut buf = [0; 32768];
        let initial = initial_frame(&mut reader, &stdin, &mut buf);
        drop(stdin);
        let _ = ready.send(());
        let mut connected = match initial {
            Ok(0) => true,
            Ok(n) => deliver(buf[..n].to_vec()),
            Err(_) => false,
        };
        if !connected {
            let _ = abort.kill();
        }
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
            if connected && !deliver(buf[..n].to_vec()) {
                // The other thread closes the console after child exit. Discard
                // remaining bytes here so its ClosePseudoConsole can finish.
                connected = false;
                let _ = abort.kill();
            }
        }
        drop(reader);
        pool.finish(&id, &owner);
        if connected {
            deliver(Vec::new());
        }
    });
    // Queue user keystrokes behind the cursor response, but never indefinitely
    // delay launch on systems that do not request the cursor position.
    let _ = handshake.recv_timeout(Duration::from_millis(500));
    Ok(())
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn connect(
    state: State<'_, Sessions>,
    outputs: State<'_, crate::flow::Outputs>,
    id: String,
    host: String,
    user: String,
    port: u16,
    cols: u16,
    rows: u16,
    options: Option<Options>,
    output: Channel<Response>,
) -> Result<(), String> {
    let pool = state.inner().clone();
    let budget = outputs.register(&id)?;
    spawn_blocking(move || {
        let opts = options.unwrap_or_default();
        let log_key = if let Some(ref l) = opts.local {
            format!("local_{l}")
        } else {
            format!("{user}@{host}_{port}")
        };
        let session_log = opts
            .log_dir
            .as_deref()
            .and_then(|dir| crate::logging::SessionLog::open(dir, &log_key));
        let cmd = command(&host, &user, port, &opts)?;
        launch(pool, id, cmd, size(cols, rows), move |data| {
            if let Some(ref log) = session_log {
                log.write_chunk(&data);
            }
            (data.is_empty() || budget.blocking(data.len()))
                && output.send(Response::new(data)).is_ok()
        })
    })
    .await
    .map_err(message)?
}

// Legacy mouse reports contain single-byte coordinates that may not be valid UTF-8.
#[derive(Deserialize)]
#[serde(untagged)]
pub enum TerminalInput {
    Text(String),
    Bytes(Vec<u8>),
}

impl TerminalInput {
    pub(crate) fn into_bytes(self) -> Vec<u8> {
        match self {
            Self::Text(text) => text.into_bytes(),
            Self::Bytes(bytes) => bytes,
        }
    }
}

#[tauri::command]
pub async fn input(state: State<'_, Sessions>, id: String, data: TerminalInput) -> Result<(), String> {
    let stdin = state
        .0
        .lock()
        .unwrap()
        .get(&id)
        .ok_or("会话已结束")?
        .stdin
        .clone();
    spawn_blocking(move || {
        stdin
            .lock()
            .unwrap()
            .write_all(&data.into_bytes())
            .map_err(message)
    })
    .await
    .map_err(message)?
}

#[tauri::command]
pub async fn resize(
    state: State<'_, Sessions>,
    id: String,
    cols: u16,
    rows: u16,
) -> Result<(), String> {
    let master = state
        .0
        .lock()
        .unwrap()
        .get(&id)
        .ok_or("会话已结束")?
        .master
        .clone();
    spawn_blocking(move || {
        master
            .lock()
            .unwrap()
            .resize(size(cols, rows))
            .map_err(message)
    })
    .await
    .map_err(message)?
}

#[tauri::command]
pub async fn close(
    state: State<'_, Sessions>,
    native: State<'_, super::native::Native>,
    serial: State<'_, super::protocols::SerialSessions>,
    outputs: State<'_, crate::flow::Outputs>,
    id: String,
) -> Result<(), String> {
    outputs.stop(&id);
    native.remove(&id);
    serial.remove(&id);
    let pool = state.inner().clone();
    spawn_blocking(move || pool.remove(&id))
        .await
        .map_err(message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_input_preserves_utf8_text_and_raw_mouse_bytes() {
        use serde::de::value::{Error, SeqDeserializer, StrDeserializer};
        let text = StrDeserializer::<Error>::new("输入🦀");
        let report = SeqDeserializer::<_, Error>::new([27u64, 91, 77, 96, 152, 40].into_iter());
        assert_eq!(
            TerminalInput::deserialize(text).unwrap().into_bytes(),
            "输入🦀".as_bytes()
        );
        assert_eq!(
            TerminalInput::deserialize(report).unwrap().into_bytes(),
            b"\x1b[M\x60\x98\x28"
        );
    }

    #[test]
    fn rejects_injected_targets() {
        for bad in ["-V", "foo bar", "bad\nhost", "a:22", "u@h", "x;whoami"] {
            assert!(validate(bad, "admin", 22).is_err())
        }
        assert!(validate("::1", "admin", 22).is_ok());
        assert!(validate("host", "root", 0).is_err());
        for bad in [
            "-J",
            "a:0",
            "user@@host",
            "bad & calc",
            "h,",
            "[a]",
            "h:99999",
            "x%h",
        ] {
            assert!(check_jump(bad).is_err())
        }
        assert!(check_jump("admin@bastion:2222,foo@[::1]:22").is_ok());
    }
    #[test]
    fn loopback_forward_and_limits() {
        let opts = Options {
            forward: Some(Forward {
                local_port: 8080,
                target: "::1".into(),
                target_port: 80,
            }),
            ..Options::default()
        };
        let args = ssh_args("host", "alice", 22, &opts).unwrap();
        assert!(args.contains(&"127.0.0.1:8080:[::1]:80".into()));
        assert_eq!(&args[args.len() - 2..], ["--", "host"]);
        assert_eq!(size(0, 0).cols, 2);
        assert_eq!(size(500, 500).rows, 300);
        assert!(command(
            "",
            "",
            0,
            &Options {
                local: Some("other".into()),
                ..Options::default()
            }
        )
        .is_err());
    }
    #[cfg(windows)]
    #[test]
    fn cmd_round_trip_and_exit() {
        let cmd = command(
            "",
            "",
            0,
            &Options {
                local: Some("cmd".into()),
                ..Options::default()
            },
        )
        .unwrap();
        let pool = Sessions::default();
        let (tx, rx) = mpsc::channel();
        launch(
            pool.clone(),
            "round".into(),
            cmd,
            size(90, 24),
            move |buf| tx.send(buf).is_ok(),
        )
        .unwrap();
        let stdin = pool.0.lock().unwrap()["round"].stdin.clone();
        stdin
            .lock()
            .unwrap()
            .write_all(b"echo NOVA%COMSPEC%TEST\rexit\r")
            .unwrap();
        drop(stdin);
        let mut output = vec![];
        loop {
            let chunk = rx
                .recv_timeout(Duration::from_secs(8))
                .expect("PTY failed to exit");
            if chunk.is_empty() {
                break;
            }
            output.extend(chunk);
        }
        let stdout = String::from_utf8_lossy(&output).to_ascii_lowercase();
        assert!(stdout.contains("cmd.exetest"), "{stdout}");
        assert!(pool.0.lock().unwrap().is_empty());
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "manual ConPTY benchmark"]
    fn benchmark_cmd() {
        for trial in 0..=5 {
            let start = std::time::Instant::now();
            cmd_round_trip_and_exit();
            println!(
                "trial {trial}, Cmd round trip through EOF {:.2} ms",
                start.elapsed().as_secs_f64() * 1000.
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn close_running_cmd_reaches_eof() {
        let cmd = command(
            "",
            "",
            0,
            &Options {
                local: Some("cmd".into()),
                ..Options::default()
            },
        )
        .unwrap();
        let pool = Sessions::default();
        let (tx, rx) = mpsc::channel();
        launch(
            pool.clone(),
            "close".into(),
            cmd,
            size(90, 24),
            move |buf| tx.send(buf).is_ok(),
        )
        .unwrap();
        let first = rx.recv_timeout(Duration::from_secs(8)).unwrap();
        assert!(!first.is_empty());
        assert!(!first.starts_with(b"\x1b[6n"));
        let closing = pool.clone();
        let (done, closed) = mpsc::channel();
        thread::spawn(move || {
            closing.remove("close");
            done.send(()).unwrap();
        });
        closed
            .recv_timeout(Duration::from_secs(8))
            .expect("explicit close blocked");
        while !rx
            .recv_timeout(Duration::from_secs(8))
            .expect("no EOF after close")
            .is_empty()
        {}
        assert!(pool.0.lock().unwrap().is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn failed_ipc_stops_cmd_and_drains_console() {
        let cmd = command(
            "",
            "",
            0,
            &Options {
                local: Some("cmd".into()),
                ..Options::default()
            },
        )
        .unwrap();
        let pool = Sessions::default();
        let (tx, rx) = mpsc::channel();
        launch(
            pool.clone(),
            "broken".into(),
            cmd,
            size(90, 24),
            move |buf| {
                let _ = tx.send(buf);
                false
            },
        )
        .unwrap();
        assert!(!rx.recv_timeout(Duration::from_secs(8)).unwrap().is_empty());
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(8)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
        assert!(pool.0.lock().unwrap().is_empty());
    }

    #[test]
    fn startup_consumes_only_the_initial_cursor_request() {
        let stdin: Writer = Arc::new(Mutex::new(Box::new(Vec::new())));
        let mut buf = [0; 64];
        let mut split = (&b"\x1b["[..]).chain(&b"6nhello\x1b[6n"[..]);
        let n = initial_frame(&mut split, &stdin, &mut buf).unwrap();
        assert_eq!(&buf[..n], b"hello\x1b[6n");
        let mut ordinary = &b"\x1b[?9001h"[..];
        let n = initial_frame(&mut ordinary, &stdin, &mut buf).unwrap();
        assert_eq!(&buf[..n], b"\x1b[?9001h");
    }
}

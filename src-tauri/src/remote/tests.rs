use super::*;
use crate::native::{login, open_shell};
use russh::{
    keys::{Algorithm, HashAlg, PrivateKey},
    server::{self, Session},
    Channel, ChannelId, Pty,
};
use russh_sftp::protocol::{
    Attrs, Data, File, FileAttributes, Handle, Name, OpenFlags, SftpHandle, Status,
};
use std::time::Instant;
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
};
use tokio::net::TcpListener;

#[test]
fn child_names_cannot_escape_parent() {
    for name in ["", ".", "..", "a/b", "/abc", "a\nb", "a\0b"] {
        assert!(child_path("/", name).is_err());
    }
    assert_eq!(child_path("/", "测试.txt").unwrap(), "/测试.txt");
    assert_eq!(child_path("/var//", "a b").unwrap(), "/var/a b");
}

// 仅监听回环随机端口。测试服务器没有主机文件或命令执行权限，文件仅存于内存中。
#[derive(Default)]
struct Fixture {
    channels: HashMap<ChannelId, Channel<server::Msg>>,
    attempts: Arc<AtomicUsize>,
    authorized_key: Option<russh::keys::PublicKey>,
    files: Files,
    dirs: Dirs,
    modes: Arc<Mutex<HashMap<String, u32>>>,
}

impl server::Handler for Fixture {
    type Error = russh::Error;
    async fn auth_password(
        &mut self,
        user: &str,
        password: &str,
    ) -> std::result::Result<server::Auth, Self::Error> {
        self.attempts.fetch_add(1, Ordering::SeqCst);
        Ok(
            if self.authorized_key.is_none() && user == "test" && password == "fixture" {
                server::Auth::Accept
            } else {
                server::Auth::reject()
            },
        )
    }
    async fn auth_publickey(
        &mut self,
        user: &str,
        key: server::VerifiedPublicKey<'_>,
    ) -> std::result::Result<server::Auth, Self::Error> {
        self.attempts.fetch_add(1, Ordering::SeqCst);
        Ok(
            if user == "test" && self.authorized_key.as_ref() == Some(key.public_key) {
                server::Auth::Accept
            } else {
                server::Auth::reject()
            },
        )
    }
    async fn channel_open_session(
        &mut self,
        ch: Channel<server::Msg>,
        reply: server::ChannelOpenHandle,
        _: &mut Session,
    ) -> std::result::Result<(), Self::Error> {
        self.channels.insert(ch.id(), ch);
        reply.accept().await;
        Ok(())
    }
    async fn channel_open_direct_tcpip(
        &mut self,
        channel: Channel<server::Msg>,
        host_to_connect: &str,
        port_to_connect: u32,
        _originator_address: &str,
        _originator_port: u32,
        reply: server::ChannelOpenHandle,
        _: &mut Session,
    ) -> std::result::Result<(), Self::Error> {
        if host_to_connect != "127.0.0.1" {
            return Ok(());
        }
        let Ok(mut tcp) = tokio::net::TcpStream::connect(("127.0.0.1", port_to_connect as u16)).await
        else {
            return Ok(());
        };
        reply.accept().await;
        tokio::spawn(async move {
            let mut stream = channel.into_stream();
            let _ = tokio::io::copy_bidirectional(&mut tcp, &mut stream).await;
        });
        Ok(())
    }
    async fn pty_request(
        &mut self,
        id: ChannelId,
        _: &str,
        _: u32,
        _: u32,
        _: u32,
        _: u32,
        _: &[(Pty, u32)],
        s: &mut Session,
    ) -> std::result::Result<(), Self::Error> {
        s.channel_success(id)
    }
    async fn shell_request(
        &mut self,
        id: ChannelId,
        s: &mut Session,
    ) -> std::result::Result<(), Self::Error> {
        s.channel_success(id)?;
        s.data(id, "ready")
    }
    async fn exec_request(
        &mut self,
        id: ChannelId,
        cmd: &[u8],
        s: &mut Session,
    ) -> std::result::Result<(), Self::Error> {
        s.channel_success(id)?;
        if cmd == monitor::SAMPLE.as_bytes() {
            s.data(id, monitor::FIXTURE)?;
        } else if cmd == monitor::SYSINFO.as_bytes() {
            s.data(
                id,
                "HOST=fixture-box\nOS=Ubuntu 24.04 LTS\nKERNEL=Linux 6.8.0\nARCH=x86_64\nCORES=4\nCPU=Test CPU\nIPS=127.0.0.1 192.168.1.50\n",
            )?;
        } else if cmd == tmux::TMUX_LIST.as_bytes() {
            s.data(id, "deploy\t2\t1\t1700000100\nbuild\t1\t0\t1700000200\n")?;
        } else {
            panic!("unexpected exec command");
        }
        s.eof(id)
    }
    async fn subsystem_request(
        &mut self,
        id: ChannelId,
        name: &str,
        s: &mut Session,
    ) -> std::result::Result<(), Self::Error> {
        assert_eq!(name, "sftp");
        s.channel_success(id)?;
        let stream = self.channels.remove(&id).unwrap().into_stream();
        russh_sftp::server::run(
            stream,
            MemoryFs {
                data: self.files.clone(),
                dirs: self.dirs.clone(),
                modes: self.modes.clone(),
                listed: std::collections::HashSet::new(),
            },
        )
        .await;
        Ok(())
    }
}

type Files = Arc<Mutex<HashMap<String, Vec<u8>>>>;
type Dirs = Arc<Mutex<std::collections::HashSet<String>>>;
struct MemoryFs {
    data: Files,
    dirs: Dirs,
    modes: Arc<Mutex<HashMap<String, u32>>>,
    listed: std::collections::HashSet<String>,
}
type Reply<T> = std::result::Result<T, StatusCode>;
fn ok(id: u32) -> Reply<Status> {
    Ok(Status {
        id,
        status_code: StatusCode::Ok,
        error_message: String::new(),
        language_tag: String::new(),
    })
}
fn attrs(size: usize) -> FileAttributes {
    FileAttributes {
        size: Some(size as u64),
        permissions: Some(0o100600),
        ..Default::default()
    }
}
fn dir_attrs() -> FileAttributes {
    FileAttributes {
        size: Some(0),
        permissions: Some(0o040755),
        ..Default::default()
    }
}
fn key(handle: &SftpHandle) -> &str {
    std::str::from_utf8(handle.as_bytes()).unwrap()
}
impl russh_sftp::server::Handler for MemoryFs {
    type Error = StatusCode;
    fn unimplemented(&self) -> StatusCode {
        StatusCode::OpUnsupported
    }
    async fn open(
        &mut self,
        id: u32,
        path: String,
        flags: OpenFlags,
        attrs: FileAttributes,
    ) -> Reply<Handle> {
        let mut files = self.data.lock().unwrap();
        if flags.contains(OpenFlags::WRITE) {
            if flags.contains(OpenFlags::EXCLUDE) {
                assert!(flags.contains(OpenFlags::CREATE));
                if files.contains_key(&path) {
                    return Err(StatusCode::Failure);
                }
                let default = if path.starts_with("/public/") { 0o644 } else { 0o600 };
                self.modes.lock().unwrap().insert(path.clone(), attrs.permissions.unwrap_or(default) & default);
                files.insert(path.clone(), Vec::new());
            } else if flags.contains(OpenFlags::TRUNCATE) {
                if !files.contains_key(&path) && !flags.contains(OpenFlags::CREATE) {
                    return Err(StatusCode::NoSuchFile);
                }
                files.insert(path.clone(), Vec::new());
            }
        }
        if !files.contains_key(&path) {
            return Err(StatusCode::NoSuchFile);
        }
        Ok(Handle {
            id,
            handle: path.into(),
        })
    }
    async fn close(&mut self, id: u32, _: SftpHandle) -> Reply<Status> {
        ok(id)
    }
    async fn realpath(&mut self, id: u32, _: String) -> Reply<Name> {
        Ok(Name {
            id,
            files: vec![File::dummy("/")],
        })
    }
    async fn opendir(&mut self, id: u32, path: String) -> Reply<Handle> {
        let norm = if path == "." || path.is_empty() { "/".to_owned() } else { path };
        self.listed.remove(&norm);
        Ok(Handle {
            id,
            handle: norm.into(),
        })
    }
    async fn readdir(&mut self, id: u32, handle: SftpHandle) -> Reply<Name> {
        let dir = key(&handle).to_owned();
        if !self.listed.insert(dir.clone()) {
            return Err(StatusCode::Eof);
        }
        let prefix = if dir == "/" {
            "/".to_owned()
        } else {
            format!("{}/", dir.trim_end_matches('/'))
        };
        let mut entries = Vec::new();
        for d in self.dirs.lock().unwrap().iter() {
            if let Some(rest) = d.strip_prefix(&prefix) {
                if !rest.is_empty() && !rest.contains('/') {
                    entries.push(File::new(rest, dir_attrs()));
                }
            }
        }
        for (k, v) in self.data.lock().unwrap().iter() {
            if let Some(rest) = k.strip_prefix(&prefix) {
                if !rest.is_empty() && !rest.contains('/') {
                    entries.push(File::new(rest, attrs(v.len())));
                }
            }
        }
        Ok(Name { id, files: entries })
    }
    async fn mkdir(&mut self, id: u32, path: String, _: FileAttributes) -> Reply<Status> {
        let mut dirs = self.dirs.lock().unwrap();
        if dirs.contains(&path) || self.data.lock().unwrap().contains_key(&path) {
            return Err(StatusCode::Failure);
        }
        self.modes.lock().unwrap().insert(path.clone(), 0o700);
        dirs.insert(path);
        ok(id)
    }
    async fn lstat(&mut self, id: u32, path: String) -> Reply<Attrs> {
        if path == "/" || self.dirs.lock().unwrap().contains(&path) {
            return Ok(Attrs {
                id,
                attrs: FileAttributes { permissions: Some(0o040000 | self.modes.lock().unwrap().get(&path).copied().unwrap_or(0o755)), ..dir_attrs() },
            });
        }
        let files = self.data.lock().unwrap();
        let data = files.get(&path).ok_or(StatusCode::NoSuchFile)?;
        Ok(Attrs {
            id,
            attrs: FileAttributes { permissions: Some(0o100000 | self.modes.lock().unwrap().get(&path).copied().unwrap_or(0o600)), ..attrs(data.len()) },
        })
    }
    async fn fstat(&mut self, id: u32, handle: SftpHandle) -> Reply<Attrs> {
        self.lstat(id, key(&handle).into()).await
    }
    async fn write(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        data: Vec<u8>,
    ) -> Reply<Status> {
        let mut files = self.data.lock().unwrap();
        let file = files.get_mut(key(&handle)).unwrap();
        assert_eq!(offset as usize, file.len());
        file.extend(data);
        ok(id)
    }
    async fn read(&mut self, id: u32, handle: SftpHandle, offset: u64, len: u32) -> Reply<Data> {
        let files = self.data.lock().unwrap();
        let bytes = &files[key(&handle)];
        let start = offset as usize;
        if start >= bytes.len() {
            return Err(StatusCode::Eof);
        }
        Ok(Data {
            id,
            data: bytes[start..(start + len as usize).min(bytes.len())].to_vec(),
        })
    }
    async fn rename(&mut self, id: u32, from: String, to: String) -> Reply<Status> {
        if to == "/blocked.txt" {
            return Err(StatusCode::PermissionDenied);
        }
        let mut files = self.data.lock().unwrap();
        assert!(!files.contains_key(&to));
        let bytes = files.remove(&from).unwrap();
        let mut modes = self.modes.lock().unwrap();
        let mode = modes.remove(&from).unwrap_or(0o600);
        modes.insert(to.clone(), mode);
        files.insert(to, bytes);
        ok(id)
    }
    async fn remove(&mut self, id: u32, path: String) -> Reply<Status> {
        self.data
            .lock()
            .unwrap()
            .remove(&path)
            .ok_or(StatusCode::NoSuchFile)?;
        ok(id)
    }
    async fn setstat(&mut self, id: u32, path: String, attrs: FileAttributes) -> Reply<Status> {
        if !self.dirs.lock().unwrap().contains(&path) && !self.data.lock().unwrap().contains_key(&path) {
            return Err(StatusCode::NoSuchFile);
        }
        if let Some(mode) = attrs.permissions {
            self.modes.lock().unwrap().insert(path, mode & 0o7777);
        }
        ok(id)
    }
}

#[tokio::test]
async fn loopback_folder_upload_download_and_file_overwrite() {
    let temp = tempfile::tempdir().unwrap();
    let (ssh, _, _) = login_fixture(false).await;
    let mut remote = Remote::new(ssh, CancellationToken::new());
    remote.resume_dir=temp.path().join("transfers");
    let transfer = remote.start_transfer(Some("folder-task".into()), None).unwrap();

    // Prepare nested local folder with Chinese names
    let src_root = temp.path().join("项目包");
    let src_sub = src_root.join("子目录");
    std::fs::create_dir_all(&src_sub).unwrap();
    std::fs::write(src_root.join("root.txt"), b"hello-root-v2").unwrap();
    std::fs::write(src_sub.join("嵌套.conf"), "配置=成功\n".as_bytes()).unwrap();

    // 1. Recursive folder upload
    let (up_name, up_count, up_bytes) = transfer
        .upload_directory("/", &src_root, false)
        .await
        .unwrap();
    assert_eq!(up_name, "项目包");
    assert_eq!(up_count, 2);
    assert_eq!(up_bytes, 13 + "配置=成功\n".len() as u64);

    // 2. Recursive folder download
    let dl_parent = temp.path().join("downloads");
    std::fs::create_dir_all(&dl_parent).unwrap();
    let (dl_name, dl_count, dl_bytes) = transfer
        .download_directory("/项目包", &dl_parent, "项目包")
        .await
        .unwrap();
    assert_eq!(dl_name, "项目包");
    assert_eq!(dl_count, 2);
    assert_eq!(dl_bytes, up_bytes);
    assert_eq!(
        std::fs::read(dl_parent.join("项目包").join("root.txt")).unwrap(),
        b"hello-root-v2"
    );
    assert_eq!(
        std::fs::read_to_string(dl_parent.join("项目包").join("子目录").join("嵌套.conf")).unwrap(),
        "配置=成功\n"
    );

    // 3. Download file replacement when local file already exists
    let existing = temp.path().join("existing.txt");
    std::fs::write(&existing, b"old-stale-data").unwrap();
    assert!(transfer
        .download_with_overwrite("/项目包/root.txt", &existing, false)
        .await
        .is_err());
    let replaced_bytes = transfer
        .download_with_overwrite("/项目包/root.txt", &existing, true)
        .await
        .unwrap();
    assert_eq!(replaced_bytes, 13);
    assert_eq!(std::fs::read(&existing).unwrap(), b"hello-root-v2");
}

#[tokio::test]
async fn loopback_pinned_shell_sftp_and_metrics_share_one_login() {
    timeout(Duration::from_secs(15), exercise_loopback(512_013, false))
        .await
        .expect("loopback timed out");
}

#[tokio::test]
async fn loopback_encrypted_key_rejects_changed_pin_and_opens_shell_sftp_and_metrics() {
    timeout(Duration::from_secs(30), exercise_loopback(16_385, true))
        .await
        .expect("loopback with encrypted key timed out");
}

#[tokio::test]
#[ignore = "manual loopback benchmark"]
async fn benchmark_loopback() {
    const MIB: usize = 16;
    for trial in 0..=5 {
        let (shell, upload, download) = timeout(
            Duration::from_secs(90),
            exercise_loopback(MIB * 1024 * 1024, false),
        )
        .await
        .expect("loopback timed out");
        println!(
            "trial {trial}, first output {:.2} ms, upload {:.2} MiB/s, download {:.2} MiB/s",
            shell.as_secs_f64() * 1000.,
            MIB as f64 / upload.as_secs_f64(),
            MIB as f64 / download.as_secs_f64()
        );
    }
}

async fn login_fixture(use_key: bool) -> (client::Handle<Pin>, Arc<AtomicUsize>, Instant) {
    login_with_files(use_key, Default::default()).await
}

pub(super) async fn login_with_files(use_key: bool, files: Files) -> (client::Handle<Pin>, Arc<AtomicUsize>, Instant) {
    login_with_tree(use_key,files,Default::default()).await
}
pub(super) async fn login_with_tree(use_key: bool, files: Files, dirs: Dirs) -> (client::Handle<Pin>, Arc<AtomicUsize>, Instant) {
    let temp = tempfile::tempdir().unwrap();
    let (identity, authorized_key) = if use_key {
        let path = temp.path().join("测试 key");
        let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
        let encrypted = key.encrypt(&mut rand::rng(), "fixture").unwrap();
        let pem = encrypted
            .to_openssh(russh::keys::ssh_key::LineEnding::CRLF)
            .unwrap();
        std::fs::write(&path, pem.as_bytes()).unwrap();
        (
            Some(path.to_str().unwrap().to_string()),
            Some(key.public_key().clone()),
        )
    } else {
        (None, None)
    };
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
    let pin = key.public_key().fingerprint(HashAlg::Sha256).to_string();
    let mut config = server::Config::default();
    config.keys.push(key);
    let config = Arc::new(config);
    let count = Arc::new(AtomicUsize::new(0));
    let attempts = count.clone();
    let server = tokio::spawn(async move {
        for _ in 0..2 {
            let (socket, _) = listener.accept().await.unwrap();
            socket.set_nodelay(true).unwrap();
            let handler = Fixture {
                attempts: attempts.clone(),
                authorized_key: authorized_key.clone(),
                files: files.clone(),
                dirs: dirs.clone(),
                ..Default::default()
            };
            let config = config.clone();
            tokio::spawn(async move {
                if let Ok(session) = server::run_stream(config, socket, handler).await {
                    let _ = session.await;
                }
            });
        }
    });
    let connect = |pin: String| {
        login(
            "127.0.0.1",
            port,
            "test",
            Some(pin),
            Some(zeroize::Zeroizing::new("fixture".into())),
            identity.clone(),
        )
    };
    assert!(connect("SHA256:wrong".into())
        .await
        .err()
        .unwrap()
        .contains("指纹"));
    let started = Instant::now();
    let ssh = connect(pin).await.unwrap();
    server.await.unwrap();
    (ssh, count, started)
}

#[tokio::test]
async fn loopback_text_save_as_never_replaces_and_cleans_up_after_failed_rename() {
    let (ssh, count, _) = login_fixture(false).await;
    let remote = Remote::new(ssh, CancellationToken::new());
    let content = "中文\r\n\t🌏\n";
    remote.save_text("/", "测试.txt", content).await.unwrap();
    assert!(remote.save_text("/", "测试.txt", "changed").await.is_err());
    assert_eq!(remote.read_text("/", "测试.txt").await.unwrap(), content);
    assert!(remote.save_text("/", "blocked.txt", content).await.is_err());
    assert!(remote.save_text("/", "binary", "abc\0").await.is_err());
    assert!(remote
        .save_text("/", "large", &"a".repeat(1_048_577))
        .await
        .is_err());
    let list = remote.list("/").await.unwrap();
    assert_eq!(list.entries.len(), 1);
    assert_eq!(list.entries[0].name, "测试.txt");
    assert!(remote.save_text_with_mode("/", "测试.txt", "bad", Some("stale")).await.is_err());
    assert_eq!(remote.read_text("/", "测试.txt").await.unwrap(), content);
    let backup = remote
        .save_text_with_mode("/", "测试.txt", "updated\n", Some(content))
        .await
        .unwrap();
    assert_eq!(remote.read_text("/", "测试.txt").await.unwrap(), "updated\n");
    let backup = backup.unwrap();
    let timestamp = backup.strip_prefix("测试.txt.").unwrap();
    assert_eq!(timestamp.len(), 14);
    assert!(timestamp.bytes().all(|b| b.is_ascii_digit()));
    assert_eq!(remote.read_text("/", &backup).await.unwrap(), content);
    remote.remove_entry("/", &backup, false).await.unwrap();
    remote.chmod("/", "测试.txt", 0o644).await.unwrap();
    assert!(remote.chmod("/", "测试.txt", 0o10000).await.is_err());
    remote.remove_entry("/", "测试.txt", false).await.unwrap();
    assert!(remote.list("/").await.unwrap().entries.is_empty());
    let info = remote.system_info().await.unwrap();
    assert_eq!(info.hostname, "fixture-box");
    assert_eq!(info.cpu_cores, 4);
    assert_eq!(count.load(Ordering::SeqCst), 1);
    remote.stop.cancel();
    assert!(remote.read_text("/", "测试.txt").await.is_err());
    assert!(remote.save_text("/", "cancelled", content).await.is_err());
}

#[tokio::test]
async fn probe_hosts_and_test_connection_verify_latency_and_auth() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
    let mut config = server::Config::default();
    config.keys.push(key);
    let config = Arc::new(config);
    let server = tokio::spawn(async move {
        for _ in 0..5 {
            let Ok((socket, _)) = listener.accept().await else {
                break;
            };
            let _ = socket.set_nodelay(true);
            let config = config.clone();
            tokio::spawn(async move {
                if let Ok(session) = server::run_stream(config, socket, Fixture::default()).await {
                    let _ = session.await;
                }
            });
        }
    });
    let closed_listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let closed_port = closed_listener.local_addr().unwrap().port();
    drop(closed_listener);

    let probes = crate::native::probe_hosts(vec![
        crate::native::ProbeTarget {
            key: "open".into(),
            host: "127.0.0.1".into(),
            port,
        },
        crate::native::ProbeTarget {
            key: "closed".into(),
            host: "127.0.0.1".into(),
            port: closed_port,
        },
    ])
    .await;
    assert_eq!(probes.len(), 2);
    assert!(probes[0].online && probes[0].latency_ms.is_some());
    assert!(!probes[1].online);

    let reachable = crate::native::test_connection(
        "127.0.0.1".into(),
        port,
        "test".into(),
        None,
        None,
        None,
        None,
    )
    .await;
    assert!(reachable.ok && !reachable.authenticated && reachable.fingerprint.is_some());

    let authed = crate::native::test_connection(
        "127.0.0.1".into(),
        port,
        "test".into(),
        Some("fixture".into()),
        None,
        None,
        None,
    )
    .await;
    assert!(authed.ok && authed.authenticated);

    let rejected = crate::native::test_connection(
        "127.0.0.1".into(),
        port,
        "test".into(),
        Some("wrong-pass".into()),
        None,
        None,
        None,
    )
    .await;
    assert!(!rejected.ok && !rejected.authenticated);
    server.abort();
}

#[tokio::test]
async fn native_proxy_jump_local_tunnel_and_tmux_over_loopback() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    // Spawn bastion SSH + target SSH + TCP echo backend on loopback.
    async fn spawn_ssh() -> (u16, String, tokio::task::JoinHandle<()>) {
        let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
        let pin = key.public_key().fingerprint(HashAlg::Sha256).to_string();
        let mut config = server::Config::default();
        config.keys.push(key);
        let config = Arc::new(config);
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = tokio::spawn(async move {
            loop {
                let Ok((socket, _)) = listener.accept().await else {
                    break;
                };
                let _ = socket.set_nodelay(true);
                let cfg = config.clone();
                tokio::spawn(async move {
                    if let Ok(session) = server::run_stream(cfg, socket, Fixture::default()).await {
                        let _ = session.await;
                    }
                });
            }
        });
        (port, pin, handle)
    }

    let (bastion_port, _bastion_pin, bastion_srv) = spawn_ssh().await;
    let (target_port, target_pin, target_srv) = spawn_ssh().await;

    let echo_listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let echo_port = echo_listener.local_addr().unwrap().port();
    let echo_srv = tokio::spawn(async move {
        if let Ok((mut s, _)) = echo_listener.accept().await {
            let mut buf = [0u8; 32];
            if let Ok(n) = s.read(&mut buf).await {
                let _ = s.write_all(&buf[..n]).await;
            }
        }
    });

    // Connect natively through bastion -> target!
    let jump = format!("test@127.0.0.1:{bastion_port}");
    let (ssh, hops) = crate::native::login_with_jump(
        "127.0.0.1",
        target_port,
        "test",
        Some(target_pin),
        Some(zeroize::Zeroizing::new("fixture".into())),
        None,
        Some(jump.as_str()),
        Default::default(),
    )
    .await
    .unwrap();
    assert_eq!(hops.len(), 1);
    let remote = Remote::with_context(ssh, hops, Default::default(), CancellationToken::new());

    // Verify tmux detection works over ProxyJump!
    let tmux_status = remote.tmux_sessions().await.unwrap();
    assert!(tmux_status.installed);
    assert_eq!(tmux_status.sessions.len(), 2);
    assert_eq!(tmux_status.sessions[0].name, "deploy");

    // Verify local port forwarding (-L) over ProxyJump!
    let free = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let local_port = free.local_addr().unwrap().port();
    drop(free);
    let started = remote
        .tunnels
        .start(
            remote.ssh.clone(),
            tunnel::TunnelSpec {
                kind: tunnel::TunnelKind::Local,
                local_port,
                remote_port: 0,
                target_host: "127.0.0.1".into(),
                target_port: echo_port,
            },
        )
        .await
        .unwrap();
    let mut tcp = tokio::net::TcpStream::connect(("127.0.0.1", local_port))
        .await
        .unwrap();
    tcp.write_all(b"NOVA-TUNNEL").await.unwrap();
    let mut reply = [0u8; 11];
    tcp.read_exact(&mut reply).await.unwrap();
    assert_eq!(&reply, b"NOVA-TUNNEL");
    remote.tunnels.stop(&remote.ssh, &started.id).await.unwrap();
    assert!(remote.tunnels.list().is_empty());

    echo_srv.abort();
    target_srv.abort();
    bastion_srv.abort();
}

async fn exercise_loopback(bytes: usize, use_key: bool) -> (Duration, Duration, Duration) {
    let temp = tempfile::tempdir().unwrap();
    let (ssh, count, started) = login_fixture(use_key).await;
    let output = tauri::ipc::Channel::new(|_| Ok(()));
    let budget = crate::flow::Outputs::default().register("test").unwrap();
    let mut shell = open_shell(&ssh, 90, 32, &output, &budget).await.unwrap();
    assert!(matches!(shell.wait().await,Some(ChannelMsg::Data{data}) if data.as_ref()==b"ready"));
    let first = started.elapsed();
    let mut remote = Remote::new(ssh, CancellationToken::new());
    remote.resume_dir = temp.path().join("transfers");
    let source = temp.path().join("测试.bin");
    let dest = temp.path().join("copy.bin");
    let data = (0..bytes).map(|i| i as u8).collect::<Vec<_>>();
    std::fs::write(&source, &data).unwrap();
    let transfer = remote.start_transfer(Some("task-1".into()), None).unwrap();
    assert!(remote.start_transfer(Some("task-1".into()), None).is_err());
    let second = remote.start_transfer(Some("task-2".into()), None).unwrap();
    drop(second);
    let (upload, metrics) = tokio::join!(
        async {
            let started = Instant::now();
            let name = transfer.upload("/", &source).await.unwrap();
            let elapsed = started.elapsed();
            assert_eq!(name, "测试.bin");
            elapsed
        },
        remote.sample()
    );
    let sample = metrics.unwrap();
    assert_eq!(sample.cpu, 20.0);
    assert_eq!(sample.rx_bytes_per_sec, Some(131_072.0));
    assert_eq!(sample.tx_bytes_per_sec, Some(40_960.0));
    let list = remote.list(".").await.unwrap();
    assert_eq!(list.entries.len(), 1);
    assert_eq!(list.entries[0].name, "测试.bin");
    assert_eq!(list.entries[0].size, data.len() as u64);
    assert!(remote.read_text("/", "测试.bin").await.is_err());
    assert!(transfer.upload("/", &source).await.is_err());
    let started = Instant::now();
    transfer.download("/测试.bin", &dest).await.unwrap();
    let download = started.elapsed();
    assert_eq!(std::fs::read(&dest).unwrap(), data);
    assert!(transfer.download("/测试.bin", &dest).await.is_err());
    assert_eq!(count.load(Ordering::SeqCst), 1);
    remote.stop.cancel();
    assert!(transfer
        .upload("/", &source)
        .await
        .unwrap_err()
        .contains("取消"));
    (first, upload, download)
}

#[tokio::test]
async fn static_site_publishes_readable_assets_without_changing_private_uploads() {
    let temp = tempfile::tempdir().unwrap();
    let (ssh, _, _) = login_fixture(false).await;
    let mut remote = Remote::new(ssh, CancellationToken::new());
    remote.resume_dir = temp.path().join("jobs");
    let mut transfer = remote.start_transfer(None, None).unwrap();
    for name in ["private", "dist", "public"] {
        let dir = temp.path().join(name);
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::write(dir.join("assets/main.js"), b"bundle").unwrap();
        std::fs::write(dir.join(".env"), b"example").unwrap();
        transfer.web_assets = name == "dist";
        transfer.upload_directory("/", &dir, false).await.unwrap();
    }
    let sftp = remote.sftp().await.unwrap();
    for (path, expected) in [("/dist", 0o755), ("/dist/assets", 0o755),
        ("/dist/assets/main.js", 0o644), ("/public/assets/main.js", 0o644),
        ("/dist/.env", 0o600), ("/public/.env", 0o600), ("/private", 0o700), ("/private/assets/main.js", 0o600)] {
        assert_eq!(sftp.symlink_metadata(path).await.unwrap().permissions.unwrap() & 0o777, expected, "{path}");
    }
}

#[tokio::test]
async fn ssh_ping_and_sftp_pool_reuse_and_concurrent_small_files_batch() {
    let temp = tempfile::tempdir().unwrap();
    let (ssh, _, _) = login_fixture(false).await;
    let mut remote = Remote::new(ssh, CancellationToken::new());
    remote.resume_dir = temp.path().join("transfers");

    // 1. Live SSH ping works and returns positive RTT.
    let rtt = remote.ping_ms().await.unwrap();
    assert!(rtt >= 1);

    // 2. Concurrent small-file batch upload & download (60 files across 3 subdirs).
    let src_root = temp.path().join("batch_small");
    for d in 0..3 {
        std::fs::create_dir_all(src_root.join(format!("dir_{d}"))).unwrap();
    }
    let mut expected_bytes = 0u64;
    for i in 0..60 {
        let content = format!("payload-{i:03}-{}", "x".repeat((i % 7) * 64 + 17));
        expected_bytes += content.len() as u64;
        std::fs::write(
            src_root.join(format!("dir_{}/file_{i:03}.txt", i % 3)),
            content.as_bytes(),
        )
        .unwrap();
    }
    let transfer = remote.start_transfer(Some("small-batch".into()), None).unwrap();
    let (up_name, up_count, up_size) = transfer
        .upload_directory("/", &src_root, false)
        .await
        .unwrap();
    assert_eq!(up_name, "batch_small");
    assert_eq!(up_count, 60);
    assert_eq!(up_size, expected_bytes);
    // SFTP session should be returned to pool and directory modes cached across transfers.
    assert!(!remote.sftp_pool.lock().unwrap().is_empty());
    assert!(!remote.dir_modes.lock().unwrap().is_empty());

    let dl_parent = temp.path().join("batch_dl");
    std::fs::create_dir_all(&dl_parent).unwrap();
    let (dl_name, dl_count, dl_size) = transfer
        .download_directory("/batch_small", &dl_parent, "batch_small")
        .await
        .unwrap();
    assert_eq!(dl_name, "batch_small");
    assert_eq!(dl_count, 60);
    assert_eq!(dl_size, expected_bytes);
    for i in 0..60 {
        let expected = format!("payload-{i:03}-{}", "x".repeat((i % 7) * 64 + 17));
        let got = std::fs::read_to_string(
            dl_parent.join(format!("batch_small/dir_{}/file_{i:03}.txt", i % 3)),
        )
        .unwrap();
        assert_eq!(got, expected);
    }

    // 3. Cancellation clears SFTP pool and causes ping_ms to fail immediately.
    remote.stop.cancel();
    assert!(remote.ping_ms().await.is_err());
    assert!(remote.sftp_pool.lock().unwrap().is_empty());
}

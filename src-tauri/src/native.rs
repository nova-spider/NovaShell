use crate::remote::{
    tunnel::{
        spawn_remote_forward_relay, RemoteForwardRegistry, TunnelSpec,
    },
    Remote,
};
use keyring::Entry;
use russh::{
    client,
    keys::{self, PrivateKey, PrivateKeyWithHashAlg, PublicKeyOrCertificate},
    ChannelMsg,
};
use std::{
    collections::HashMap,
    fs::OpenOptions,
    io::Read,
    path::Path,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};
use tauri::{
    ipc::{Channel, Response},
    State,
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::TcpStream,
    sync::{mpsc, Semaphore},
    time::timeout,
};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

// 大小写敏感的用户名转为十六进制，避免 Windows 不区分凭据目标大小写。
fn entry(host: &str, port: u16, user: &str) -> Result<Entry, String> {
    super::session::validate(host, user, port)?;
    let account: String = user.bytes().map(|b| format!("{b:02x}")).collect();
    Entry::new("NovaShell.SSH.v1", &format!("{account}@[{host}]:{port}"))
        .map_err(|_| "无法打开 Windows 凭据管理器".into())
}

#[tauri::command]
pub async fn forget(host: String, port: u16, user: String) -> Result<(), String> {
    match entry(&host, port, &user)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(_) => Err("无法删除 Windows 凭据，请检查系统权限".into()),
    }
}

#[derive(Clone, Default)]
pub(crate) struct ChannelOpts {
    pub(crate) x11_target: Option<String>,
    pub(crate) forward_agent: bool,
}

// 探测阶段拒绝登录；实际认证阶段只放行核对过的服务器公钥。
pub(crate) struct Pin {
    expected: String,
    seen: Arc<OnceLock<String>>,
    accept_any: bool,
    remote_forwards: RemoteForwardRegistry,
    opts: ChannelOpts,
}
impl client::Handler for Pin {
    type Error = russh::Error;
    async fn check_server_key(
        &mut self,
        key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let PublicKeyOrCertificate::PublicKey { key, .. } = key else {
            return Ok(false);
        };
        let fp = key.fingerprint(russh::keys::HashAlg::Sha256).to_string();
        let _ = self.seen.set(fp.clone());
        Ok(self.accept_any || fp == self.expected)
    }

    async fn server_channel_open_x11(
        &mut self,
        channel: russh::Channel<client::Msg>,
        _originator_address: &str,
        _originator_port: u32,
        reply: client::ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        if let Some(target) = self.opts.x11_target.clone() {
            reply.accept().await;
            tokio::spawn(async move {
                if let Ok(mut tcp) = TcpStream::connect(target).await {
                    let _ = tcp.set_nodelay(true);
                    let mut stream = channel.into_stream();
                    let _ = tokio::io::copy_bidirectional(&mut tcp, &mut stream).await;
                }
            });
        }
        Ok(())
    }

    async fn server_channel_open_agent_forward(
        &mut self,
        channel: russh::Channel<client::Msg>,
        reply: client::ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        if !self.opts.forward_agent {
            return Ok(());
        }
        #[cfg(windows)]
        {
            reply.accept().await;
            tokio::spawn(async move {
                use tokio::net::windows::named_pipe::ClientOptions;
                const PIPE: &str = r"\\.\pipe\openssh-ssh-agent";
                // Retry briefly when Windows OpenSSH Agent pipe is busy serving a concurrent request.
                let mut client = None;
                for _ in 0..8 {
                    match ClientOptions::new().open(PIPE) {
                        Ok(pipe) => {
                            client = Some(pipe);
                            break;
                        }
                        Err(e) if e.raw_os_error() == Some(231) => {
                            tokio::time::sleep(Duration::from_millis(25)).await;
                        }
                        Err(_) => break,
                    }
                }
                if let Some(mut pipe) = client {
                    let mut stream = channel.into_stream();
                    let _ = tokio::io::copy_bidirectional(&mut pipe, &mut stream).await;
                }
            });
        }
        Ok(())
    }

    async fn server_channel_open_forwarded_tcpip(
        &mut self,
        channel: russh::Channel<client::Msg>,
        _connected_address: &str,
        connected_port: u32,
        _originator_address: &str,
        _originator_port: u32,
        reply: client::ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        let target = if connected_port <= u16::MAX as u32 {
            self.remote_forwards
                .lock()
                .unwrap()
                .get(&(connected_port as u16))
                .cloned()
        } else {
            None
        };
        if let Some(target) = target {
            reply.accept().await;
            spawn_remote_forward_relay(channel, target).await;
        }
        Ok(())
    }
}

fn client_config(keepalive_sec: Option<u64>) -> Arc<client::Config> {
    let mut config = client::Config::default();
    let secs = keepalive_sec.unwrap_or(30);
    config.keepalive_interval = if secs == 0 {
        None
    } else {
        Some(Duration::from_secs(secs.clamp(5, 300)))
    };
    config.keepalive_max = 3;
    config.window_size = 8 * 1024 * 1024;
    config.maximum_packet_size = 32768;
    config.channel_buffer_size = 256;
    config.nodelay = true;
    // Prefer hardware-accelerated AES-GCM (AES-NI) over software ChaCha20 while keeping full fallback.
    config.preferred.cipher = std::borrow::Cow::Borrowed(&[
        russh::cipher::AES_256_GCM,
        russh::cipher::AES_128_GCM,
        russh::cipher::CHACHA20_POLY1305,
        russh::cipher::AES_256_CTR,
        russh::cipher::AES_192_CTR,
        russh::cipher::AES_128_CTR,
    ]);
    Arc::new(config)
}

#[allow(clippy::too_many_arguments)]
async fn handshake(
    host: &str,
    port: u16,
    expected: String,
    seen: Arc<OnceLock<String>>,
    accept_any: bool,
    remote_forwards: RemoteForwardRegistry,
    keepalive_sec: Option<u64>,
    opts: ChannelOpts,
) -> Result<client::Handle<Pin>, String> {
    timeout(
        Duration::from_secs(15),
        client::connect(
            client_config(keepalive_sec),
            (host, port),
            Pin {
                expected,
                seen: seen.clone(),
                accept_any,
                remote_forwards,
                opts,
            },
        ),
    )
    .await
    .map_err(|_| "SSH 连接超时")?
    .map_err(|_| {
        if seen.get().is_some() {
            "主机指纹不一致，已阻止认证。请通过可信渠道核实后再更新。".into()
        } else {
            "无法建立 SSH 连接，请检查地址、端口和算法兼容性".into()
        }
    })
}

#[allow(clippy::too_many_arguments)]
async fn handshake_stream<S>(
    stream: S,
    expected: String,
    seen: Arc<OnceLock<String>>,
    accept_any: bool,
    remote_forwards: RemoteForwardRegistry,
    keepalive_sec: Option<u64>,
    opts: ChannelOpts,
) -> Result<client::Handle<Pin>, String>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    timeout(
        Duration::from_secs(15),
        client::connect_stream(
            client_config(keepalive_sec),
            stream,
            Pin {
                expected,
                seen: seen.clone(),
                accept_any,
                remote_forwards,
                opts,
            },
        ),
    )
    .await
    .map_err(|_| "跳板转发 SSH 握手超时")?
    .map_err(|_| {
        if seen.get().is_some() {
            "主机指纹不一致，已阻止认证。请通过可信渠道核实后再更新。".into()
        } else {
            "通过跳板建立 SSH 连接失败，请检查跳板机连通性与目标端口".into()
        }
    })
}

async fn authenticate_handle_keyboard_interactive(
    ssh: &mut client::Handle<Pin>,
    user: &str,
    password: &str,
    otp: Option<&str>,
) -> Result<bool, String> {
    let mut reply = timeout(
        Duration::from_secs(20),
        ssh.authenticate_keyboard_interactive_start(user, None::<String>),
    )
    .await
    .map_err(|_| "交互认证超时")?
    .map_err(|_| "交互认证中断")?;
    for _ in 0..8 {
        match reply {
            client::KeyboardInteractiveAuthResponse::Success => return Ok(true),
            client::KeyboardInteractiveAuthResponse::Failure { .. } => return Ok(false),
            client::KeyboardInteractiveAuthResponse::InfoRequest {
                instructions,
                prompts,
                ..
            } => {
                let mut answers = Vec::with_capacity(prompts.len());
                for p in prompts {
                    let lower = p.prompt.to_ascii_lowercase();
                    let is_otp = lower.contains("verification")
                        || lower.contains("otp")
                        || lower.contains("code")
                        || lower.contains("token")
                        || lower.contains("authenticator")
                        || lower.contains("动态")
                        || lower.contains("验证");
                    if is_otp {
                        if let Some(code) = otp.filter(|s| !s.is_empty()) {
                            answers.push(code.to_owned());
                        } else {
                            let hint = if p.prompt.trim().is_empty() {
                                instructions.trim().to_owned()
                            } else {
                                p.prompt.trim().to_owned()
                            };
                            return Err(format!(
                                "MFA_REQUIRED:{}",
                                if hint.is_empty() {
                                    "请输入动态验证码 (OTP)"
                                } else {
                                    hint.as_str()
                                }
                            ));
                        }
                    } else {
                        answers.push(password.to_owned());
                    }
                }
                reply = timeout(
                    Duration::from_secs(20),
                    ssh.authenticate_keyboard_interactive_respond(answers),
                )
                .await
                .map_err(|_| "交互认证响应超时")?
                .map_err(|_| "交互认证响应失败")?;
            }
        }
    }
    Ok(false)
}

async fn authenticate_handle_password(
    ssh: &mut client::Handle<Pin>,
    user: &str,
    password: &str,
    otp: Option<&str>,
) -> Result<(), String> {
    let auth = timeout(
        Duration::from_secs(20),
        ssh.authenticate_password(user, password),
    )
    .await
    .map_err(|_| "登录超时")?
    .map_err(|_| "认证中断")?;
    if auth.success() {
        return Ok(());
    }
    // 部分企业堡垒机与启用 Google Authenticator 的主机通过 keyboard-interactive 完成密码+OTP 认证。
    if authenticate_handle_keyboard_interactive(ssh, user, password, otp).await? {
        return Ok(());
    }
    Err("密码登录失败。请检查密码或动态验证码，或选择私钥登录。".into())
}

async fn authenticate_handle_key(
    ssh: &mut client::Handle<Pin>,
    user: &str,
    key: Arc<PrivateKey>,
) -> Result<(), String> {
    let auth = timeout(Duration::from_secs(20), async {
        let hash = if key.algorithm().is_rsa() {
            match ssh
                .best_supported_rsa_hash()
                .await
                .map_err(|_| "密钥签名协商中断")?
            {
                Some(None) => {
                    return Err("服务器未提供 RSA SHA-2 签名，请使用其他密钥或更新服务器")
                }
                Some(hash) => hash,
                None => Some(keys::HashAlg::Sha256),
            }
        } else {
            None
        };
        ssh.authenticate_publickey(user, PrivateKeyWithHashAlg::new(key, hash))
            .await
            .map_err(|_| "密钥认证中断，请检查服务器和密钥算法")
    })
    .await
    .map_err(|_| "密钥认证超时")??;
    if !auth.success() {
        return Err(
            "服务器拒绝密钥登录，请核对用户名和服务器授权的公钥。多因素认证请用 OpenSSH。".into(),
        );
    }
    Ok(())
}

async fn dial_jump_chain(
    jump: &str,
    default_user: &str,
    fallback_password: Option<&str>,
    fallback_key: Option<Arc<PrivateKey>>,
    keepalive_sec: Option<u64>,
) -> Result<Vec<client::Handle<Pin>>, String> {
    let hops = super::session::parse_jump(jump)?;
    let mut handles: Vec<client::Handle<Pin>> = Vec::with_capacity(hops.len());
    for (idx, (hop_user, hop_host, hop_port)) in hops.into_iter().enumerate() {
        let user = hop_user.as_deref().unwrap_or(default_user);
        let vault_cred = entry(&hop_host, hop_port, user)
            .ok()
            .and_then(|v| v.get_password().ok())
            .map(Zeroizing::new);
        let (expected_pin, vault_pw) = match vault_cred.as_deref() {
            Some(rec) => match rec.split_once('\n') {
                Some((pin, pw)) => (pin.to_owned(), Some(Zeroizing::new(pw.to_owned()))),
                None => (String::new(), None),
            },
            None => (String::new(), None),
        };
        let accept_any = expected_pin.is_empty();
        let mut ssh = if let Some(prev) = handles.last() {
            let ch = timeout(
                Duration::from_secs(15),
                prev.channel_open_direct_tcpip(
                    hop_host.clone(),
                    hop_port as u32,
                    "127.0.0.1",
                    0,
                ),
            )
            .await
            .map_err(|_| format!("第 {} 级跳板机 {hop_host}:{hop_port} 转发超时", idx + 1))?
            .map_err(|_| format!("上游跳板机拒绝转发到 {hop_host}:{hop_port}"))?;
            handshake_stream(
                ch.into_stream(),
                expected_pin,
                Default::default(),
                accept_any,
                Default::default(),
                keepalive_sec,
                ChannelOpts::default(),
            )
            .await?
        } else {
            handshake(
                &hop_host,
                hop_port,
                expected_pin,
                Default::default(),
                accept_any,
                Default::default(),
                keepalive_sec,
                ChannelOpts::default(),
            )
            .await?
        };
        let mut authed = false;
        if let Some(ref key) = fallback_key {
            if authenticate_handle_key(&mut ssh, user, key.clone())
                .await
                .is_ok()
            {
                authed = true;
            }
        }
        if !authed {
            if let Some(ref pw) = vault_pw {
                if authenticate_handle_password(&mut ssh, user, pw, None)
                    .await
                    .is_ok()
                {
                    authed = true;
                }
            }
        }
        if !authed {
            if let Some(pw) = fallback_password.filter(|p| !p.is_empty()) {
                if authenticate_handle_password(&mut ssh, user, pw, None)
                    .await
                    .is_ok()
                {
                    authed = true;
                }
            }
        }
        if !authed {
            for h in handles {
                disconnect(&h).await;
            }
            disconnect(&ssh).await;
            return Err(format!(
                "跳板机 {user}@{hop_host}:{hop_port} 认证失败。请先将该跳板机保存并记住密码，或使用与目标主机相同的密钥/密码。"
            ));
        }
        handles.push(ssh);
    }
    Ok(handles)
}

async fn probe_fingerprint(host: &str, port: u16) -> Result<String, String> {
    let seen = Arc::new(OnceLock::new());
    let result = handshake(
        host,
        port,
        String::new(),
        seen.clone(),
        false,
        Default::default(),
        None,
        ChannelOpts::default(),
    )
    .await;
    seen.get()
        .cloned()
        .ok_or_else(|| result.err().unwrap_or("未取得指纹".into()))
}

async fn probe_fingerprint_via_jump(
    host: &str,
    port: u16,
    user: &str,
    jump: Option<&str>,
    password: Option<&str>,
    identity: Option<&str>,
) -> Result<String, String> {
    let Some(jump_spec) = jump.map(str::trim).filter(|s| !s.is_empty()) else {
        return probe_fingerprint(host, port).await;
    };
    let key = if let Some(path) = identity.map(str::trim).filter(|s| !s.is_empty()) {
        let p = path.to_owned();
        let pw = password.map(|s| Zeroizing::new(s.to_owned()));
        tokio::task::spawn_blocking(move || read_identity(Path::new(&p), pw.as_deref().map(String::as_str)))
            .await
            .ok()
            .and_then(|r| r.ok())
            .map(Arc::new)
    } else {
        None
    };
    let hops = dial_jump_chain(jump_spec, user, password, key, Some(30)).await?;
    let seen = Arc::new(OnceLock::new());
    let last = hops.last().unwrap();
    let ch = timeout(
        Duration::from_secs(15),
        last.channel_open_direct_tcpip(host.to_owned(), port as u32, "127.0.0.1", 0),
    )
    .await
    .map_err(|_| "通过跳板连接目标超时")?
    .map_err(|_| "跳板机拒绝转发到目标主机")?;
    let result = handshake_stream(
        ch.into_stream(),
        String::new(),
        seen.clone(),
        false,
        Default::default(),
        None,
        ChannelOpts::default(),
    )
    .await;
    for h in hops {
        disconnect(&h).await;
    }
    seen.get()
        .cloned()
        .ok_or_else(|| result.err().unwrap_or("未取得指纹".into()))
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeTarget {
    pub key: String,
    pub host: String,
    pub port: u16,
}

#[derive(serde::Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ProbeResult {
    pub key: String,
    pub online: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latency_ms: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(serde::Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionTestResult {
    pub ok: bool,
    pub latency_ms: u32,
    pub authenticated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,
    pub message: String,
}

#[tauri::command]
pub async fn probe_hosts(targets: Vec<ProbeTarget>) -> Vec<ProbeResult> {
    let limit = Arc::new(Semaphore::new(16));
    let mut handles = Vec::with_capacity(targets.len().min(128));
    for target in targets.into_iter().take(128) {
        let sem = limit.clone();
        handles.push(tokio::spawn(async move {
            let _permit = sem.acquire_owned().await;
            if super::session::validate(&target.host, "probe", target.port).is_err() {
                return ProbeResult {
                    key: target.key,
                    online: false,
                    latency_ms: None,
                    error: Some("地址或端口无效".into()),
                };
            }
            let started = Instant::now();
            match timeout(
                Duration::from_millis(2500),
                TcpStream::connect((target.host.as_str(), target.port)),
            )
            .await
            {
                Ok(Ok(stream)) => {
                    let ms = started.elapsed().as_millis().min(u32::MAX as u128) as u32;
                    drop(stream);
                    ProbeResult {
                        key: target.key,
                        online: true,
                        latency_ms: Some(ms.max(1)),
                        error: None,
                    }
                }
                Ok(Err(_)) => ProbeResult {
                    key: target.key,
                    online: false,
                    latency_ms: None,
                    error: Some("端口不可达".into()),
                },
                Err(_) => ProbeResult {
                    key: target.key,
                    online: false,
                    latency_ms: None,
                    error: Some("连接超时".into()),
                },
            }
        }));
    }
    let mut out = Vec::with_capacity(handles.len());
    for h in handles {
        if let Ok(result) = h.await {
            out.push(result);
        }
    }
    out
}

#[tauri::command]
pub async fn test_connection(
    host: String,
    port: u16,
    user: String,
    password: Option<String>,
    identity: Option<String>,
    use_vault: Option<bool>,
    jump: Option<String>,
) -> ConnectionTestResult {
    let started = Instant::now();
    let elapsed = || started.elapsed().as_millis().min(u32::MAX as u128) as u32;
    let check_user = if user.is_empty() { "root" } else { user.as_str() };
    if let Err(err) = super::session::validate(&host, check_user, port) {
        return ConnectionTestResult {
            ok: false,
            latency_ms: elapsed(),
            authenticated: false,
            fingerprint: None,
            message: err,
        };
    }
    let clean_identity = identity.filter(|s| !s.trim().is_empty());
    let clean_password = password.filter(|s| !s.is_empty()).map(Zeroizing::new);
    let clean_jump = jump.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let fp = match probe_fingerprint_via_jump(
        &host,
        port,
        check_user,
        clean_jump,
        clean_password.as_deref().map(String::as_str),
        clean_identity.as_deref(),
    )
    .await
    {
        Ok(fp) => fp,
        Err(err) => {
            return ConnectionTestResult {
                ok: false,
                latency_ms: elapsed(),
                authenticated: false,
                fingerprint: None,
                message: err,
            };
        }
    };
    let handshake_ms = elapsed().max(1);

    if let Some(path) = clean_identity {
        if user.is_empty() {
            return ConnectionTestResult {
                ok: false,
                latency_ms: handshake_ms,
                authenticated: false,
                fingerprint: Some(fp),
                message: "请输入用户名后再测试私钥认证".into(),
            };
        }
        return match login_with_jump(
            &host,
            port,
            &user,
            Some(fp.clone()),
            clean_password,
            Some(path),
            clean_jump,
            Default::default(),
        )
        .await
        {
            Ok((ssh, hops)) => {
                disconnect(&ssh).await;
                for h in hops {
                    disconnect(&h).await;
                }
                let total_ms = elapsed().max(1);
                ConnectionTestResult {
                    ok: true,
                    latency_ms: total_ms,
                    authenticated: true,
                    fingerprint: Some(fp),
                    message: format!("私钥认证成功 · 延迟 {handshake_ms} ms"),
                }
            }
            Err(err) => ConnectionTestResult {
                ok: false,
                latency_ms: elapsed().max(1),
                authenticated: false,
                fingerprint: Some(fp),
                message: err,
            },
        };
    }

    if let Some(pw) = clean_password {
        if user.is_empty() {
            return ConnectionTestResult {
                ok: false,
                latency_ms: handshake_ms,
                authenticated: false,
                fingerprint: Some(fp),
                message: "请输入用户名后再测试密码认证".into(),
            };
        }
        return match login_with_jump(
            &host,
            port,
            &user,
            Some(fp.clone()),
            Some(pw),
            None,
            clean_jump,
            Default::default(),
        )
        .await
        {
            Ok((ssh, hops)) => {
                disconnect(&ssh).await;
                for h in hops {
                    disconnect(&h).await;
                }
                ConnectionTestResult {
                    ok: true,
                    latency_ms: handshake_ms,
                    authenticated: true,
                    fingerprint: Some(fp),
                    message: format!("密码认证成功 · 延迟 {handshake_ms} ms"),
                }
            }
            Err(err) => ConnectionTestResult {
                ok: false,
                latency_ms: elapsed().max(1),
                authenticated: false,
                fingerprint: Some(fp),
                message: err,
            },
        };
    }

    if use_vault == Some(true) && !user.is_empty() {
        let vault_result = entry(&host, port, &user).and_then(|v| {
            v.get_password()
                .map(Zeroizing::new)
                .map_err(|_| "未找到已保存的密码，请重新输入".to_owned())
        });
        return match vault_result {
            Ok(record) => {
                let Some((saved_pin, saved_password)) = record.split_once('\n') else {
                    return ConnectionTestResult {
                        ok: false,
                        latency_ms: handshake_ms,
                        authenticated: false,
                        fingerprint: Some(fp),
                        message: "凭据格式异常，请重新保存密码".into(),
                    };
                };
                if !saved_pin.is_empty() && saved_pin != fp.as_str() {
                    return ConnectionTestResult {
                        ok: false,
                        latency_ms: handshake_ms,
                        authenticated: false,
                        fingerprint: Some(fp),
                        message: "主机指纹已变更，已阻止自动发送密码".into(),
                    };
                }
                match login_with_jump(
                    &host,
                    port,
                    &user,
                    Some(fp.clone()),
                    Some(Zeroizing::new(saved_password.to_owned())),
                    None,
                    clean_jump,
                    Default::default(),
                )
                .await
                {
                    Ok((ssh, hops)) => {
                        disconnect(&ssh).await;
                        for h in hops {
                            disconnect(&h).await;
                        }
                        ConnectionTestResult {
                            ok: true,
                            latency_ms: handshake_ms,
                            authenticated: true,
                            fingerprint: Some(fp),
                            message: format!("已保存凭据认证成功 · 延迟 {handshake_ms} ms"),
                        }
                    }
                    Err(err) => ConnectionTestResult {
                        ok: false,
                        latency_ms: elapsed().max(1),
                        authenticated: false,
                        fingerprint: Some(fp),
                        message: err,
                    },
                }
            }
            Err(err) => ConnectionTestResult {
                ok: false,
                latency_ms: handshake_ms,
                authenticated: false,
                fingerprint: Some(fp),
                message: err,
            },
        };
    }

    ConnectionTestResult {
        ok: true,
        latency_ms: handshake_ms,
        authenticated: false,
        fingerprint: Some(fp),
        message: format!("SSH 服务可达 · 延迟 {handshake_ms} ms（填入密码可进一步测试登录认证）"),
    }
}

#[tauri::command]
pub async fn fingerprint(
    host: String,
    port: u16,
    user: String,
    jump: Option<String>,
    identity: Option<String>,
) -> Result<String, String> {
    super::session::validate(&host, &user, port)?;
    let fp = probe_fingerprint_via_jump(
        &host,
        port,
        &user,
        jump.as_deref(),
        None,
        identity.as_deref(),
    )
    .await?;
    match entry(&host, port, &user)?.get_password() {
        Ok(record) => {
            let secret = Zeroizing::new(record);
            if let Some((saved_pin, _)) = secret.split_once('\n') {
                if !saved_pin.is_empty() && saved_pin != fp.as_str() {
                    return Err(
                        "主机指纹已改变，未发送密码。请先核实主机身份，再忘记旧密码。".into(),
                    );
                }
            }
        }
        Err(keyring::Error::NoEntry) => (),
        Err(_) => return Err("无法核对已保存的凭据".into()),
    }
    Ok(fp)
}

fn validate_target(host: &str, port: u16, user: &str, pin: &str) -> Result<(), String> {
    super::session::validate(host, user, port)?;
    if !pin.starts_with("SHA256:") || pin.chars().any(char::is_control) {
        return Err("请核对主机指纹后再连接".into());
    }
    Ok(())
}

const MAX_KEY_BYTES: u64 = 1024 * 1024;

#[cfg(windows)]
fn check_local_path(path: &Path) -> Result<(), String> {
    use std::os::windows::fs::MetadataExt;
    use std::path::{Component, Prefix};
    const INVALID: &str = "私钥必须在本机磁盘上，请选择普通文件，避免使用网络路径或链接";
    let mut components = path.components();
    let Some(Component::Prefix(prefix)) = components.next() else {
        return Err(INVALID.into());
    };
    let Prefix::Disk(letter) = prefix.kind() else {
        return Err(INVALID.into());
    };
    if components.next() != Some(Component::RootDir) {
        return Err(INVALID.into());
    }
    for component in components {
        let Component::Normal(part) = component else {
            return Err(INVALID.into());
        };
        let part = part.to_string_lossy();
        let stem = part
            .split('.')
            .next()
            .unwrap_or_default()
            .trim_end()
            .to_ascii_uppercase();
        if part.contains(':')
            || part.ends_with([' ', '.'])
            || part.chars().any(char::is_control)
            || matches!(
                stem.as_str(),
                "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" | "CLOCK$"
            )
            || (stem.starts_with("COM") || stem.starts_with("LPT"))
                && stem.chars().count() == 4
                && matches!(stem.chars().last(), Some('0'..='9' | '¹' | '²' | '³'))
        {
            return Err(INVALID.into());
        }
    }
    // Exclude mapped network drives even when the path begins with a drive letter.
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDriveTypeW(root: *const u16) -> u32;
    }
    let root = [u16::from(letter), b':' as u16, b'\\' as u16, 0];
    // SAFETY: root is a NUL-terminated UTF-16 drive root valid throughout this call.
    if !matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3 | 5 | 6) {
        return Err(INVALID.into());
    }
    // Check ancestors from the volume down, before traversing possible junctions.
    for part in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        let meta = part
            .symlink_metadata()
            .map_err(|_| "找不到私钥文件或无权访问")?;
        if meta.file_attributes() & 0x400 != 0 {
            return Err(INVALID.into());
        }
    }
    Ok(())
}

fn read_identity(path: &Path, passphrase: Option<&str>) -> Result<PrivateKey, String> {
    if !path.is_absolute() {
        return Err("请选择本机私钥文件的完整路径".into());
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        check_local_path(path)?;
        options.custom_flags(0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    let file = options
        .open(path)
        .map_err(|_| "无法打开私钥文件，请检查路径和权限")?;
    let meta = file.metadata().map_err(|_| "无法读取私钥信息")?;
    if !meta.is_file() || meta.len() > MAX_KEY_BYTES {
        return Err("请选择不超过 1 MiB 的普通私钥文件".into());
    }
    // Recheck the actual byte count in case another process modified the file.
    let mut text = Zeroizing::new(String::with_capacity(meta.len() as usize));
    file.take(MAX_KEY_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(|_| "无法读取私钥，请使用文本格式的私钥文件")?;
    if text.len() > MAX_KEY_BYTES as usize {
        return Err("私钥文件超过 1 MiB".into());
    }
    keys::decode_secret_key(&text, passphrase.filter(|p| !p.is_empty())).map_err(|err| match err {
        keys::Error::KeyIsEncrypted => "私钥已加密，请输入私钥口令".into(),
        _ => "无法解析私钥，请检查私钥格式和口令。请选择私钥文件，勿选择 .pub 公钥".into(),
    })
}

#[allow(clippy::too_many_arguments)]
async fn open_target_handle(
    host: &str,
    port: u16,
    pin: String,
    hops: &[client::Handle<Pin>],
    remote_forwards: RemoteForwardRegistry,
    keepalive_sec: Option<u64>,
    opts: ChannelOpts,
) -> Result<client::Handle<Pin>, String> {
    if let Some(last) = hops.last() {
        let ch = timeout(
            Duration::from_secs(15),
            last.channel_open_direct_tcpip(host.to_owned(), port as u32, "127.0.0.1", 0),
        )
        .await
        .map_err(|_| "通过跳板连接目标主机超时")?
        .map_err(|_| "跳板机拒绝转发到目标主机")?;
        handshake_stream(
            ch.into_stream(),
            pin,
            Default::default(),
            false,
            remote_forwards,
            keepalive_sec,
            opts,
        )
        .await
    } else {
        handshake(
            host,
            port,
            pin,
            Default::default(),
            false,
            remote_forwards,
            keepalive_sec,
            opts,
        )
        .await
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn login_with_jump(
    host: &str,
    port: u16,
    user: &str,
    pin: Option<String>,
    password: Option<Zeroizing<String>>,
    identity: Option<String>,
    jump: Option<&str>,
    remote_forwards: RemoteForwardRegistry,
) -> Result<(client::Handle<Pin>, Vec<client::Handle<Pin>>), String> {
    login_with_options(
        host,
        port,
        user,
        pin,
        password,
        identity,
        jump,
        remote_forwards,
        None,
        None,
        ChannelOpts::default(),
    )
    .await.map(|(ssh, hops, _)| (ssh, hops))
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn login_with_options(
    host: &str,
    port: u16,
    user: &str,
    pin: Option<String>,
    password: Option<Zeroizing<String>>,
    identity: Option<String>,
    jump: Option<&str>,
    remote_forwards: RemoteForwardRegistry,
    keepalive_sec: Option<u64>,
    otp: Option<&str>,
    opts: ChannelOpts,
) -> Result<(client::Handle<Pin>, Vec<client::Handle<Pin>>, String), String> {
    let clean_jump = jump.map(str::trim).filter(|s| !s.is_empty());
    if let Some(path) = identity {
        let pin = pin.ok_or("私钥登录前须核对主机指纹")?;
        validate_target(host, port, user, &pin)?;
        let key = tokio::task::spawn_blocking(move || {
            read_identity(Path::new(&path), password.as_ref().map(|p| p.as_str()))
        })
        .await
        .map_err(|_| "无法加载私钥")??;
        let key = Arc::new(key);
        let hops = if let Some(j) = clean_jump {
            dial_jump_chain(j, user, None, Some(key.clone()), keepalive_sec).await?
        } else {
            Vec::new()
        };
        let mut ssh = match open_target_handle(host, port, pin.clone(), &hops, remote_forwards, keepalive_sec, opts).await {
            Ok(s) => s,
            Err(e) => {
                for h in hops {
                    disconnect(&h).await;
                }
                return Err(e);
            }
        };
        if let Err(e) = authenticate_handle_key(&mut ssh, user, key).await {
            disconnect(&ssh).await;
            for h in hops {
                disconnect(&h).await;
            }
            return Err(e);
        }
        return Ok((ssh, hops, pin));
    }
    match (pin, password) {
        (Some(pin), Some(password)) => {
            validate_target(host, port, user, &pin)?;
            if password.is_empty() {
                return Err("请输入 SSH 登录密码".into());
            }
            let hops = if let Some(j) = clean_jump {
                dial_jump_chain(j, user, Some(password.as_str()), None, keepalive_sec).await?
            } else {
                Vec::new()
            };
            let mut ssh = match open_target_handle(host, port, pin.clone(), &hops, remote_forwards, keepalive_sec, opts).await {
                Ok(s) => s,
                Err(e) => {
                    for h in hops {
                        disconnect(&h).await;
                    }
                    return Err(e);
                }
            };
            if let Err(e) = authenticate_handle_password(&mut ssh, user, &password, otp).await {
                disconnect(&ssh).await;
                for h in hops {
                    disconnect(&h).await;
                }
                return Err(e);
            }
            Ok((ssh, hops, pin))
        }
        (None, None) => {
            let vault = entry(host, port, user)?;
            let record = Zeroizing::new(
                vault
                    .get_password()
                    .map_err(|_| "无法读取保存的密码，请重新设置")?,
            );
            let (saved_pin, saved_password) =
                record.split_once('\n').ok_or("凭据格式错误，请重新保存")?;
            let target_pin = if saved_pin.is_empty() {
                probe_fingerprint_via_jump(host, port, user, clean_jump, Some(saved_password), None)
                    .await?
            } else {
                saved_pin.to_string()
            };
            let hops = if let Some(j) = clean_jump {
                dial_jump_chain(j, user, Some(saved_password), None, keepalive_sec).await?
            } else {
                Vec::new()
            };
            let mut ssh =
                match open_target_handle(host, port, target_pin.clone(), &hops, remote_forwards, keepalive_sec, opts)
                    .await
                {
                    Ok(s) => s,
                    Err(e) => {
                        for h in hops {
                            disconnect(&h).await;
                        }
                        return Err(e);
                    }
                };
            if let Err(e) = authenticate_handle_password(&mut ssh, user, saved_password, otp).await {
                disconnect(&ssh).await;
                for h in hops {
                    disconnect(&h).await;
                }
                return Err(e);
            }
            if saved_pin.is_empty() {
                let pinned = Zeroizing::new(format!("{target_pin}\n{saved_password}"));
                let _ = vault.set_password(&pinned);
            }
            Ok((ssh, hops, target_pin))
        }
        _ => Err("本次登录须同时提供主机指纹和密码".into()),
    }
}

#[cfg(test)]
pub(crate) async fn login(
    host: &str,
    port: u16,
    user: &str,
    pin: Option<String>,
    password: Option<Zeroizing<String>>,
    identity: Option<String>,
) -> Result<client::Handle<Pin>, String> {
    let (ssh, _hops) =
        login_with_jump(host, port, user, pin, password, identity, None, Default::default())
            .await?;
    Ok(ssh)
}

#[tauri::command]
pub async fn remember(
    host: String,
    port: u16,
    user: String,
    pin: String,
    password: String,
    jump: Option<String>,
) -> Result<(), String> {
    let password = Zeroizing::new(password);
    let vault = entry(&host, port, &user)?;
    let (ssh, hops) = login_with_jump(
        &host,
        port,
        &user,
        Some(pin.clone()),
        Some(password.clone()),
        None,
        jump.as_deref(),
        Default::default(),
    )
    .await?;
    disconnect(&ssh).await;
    for h in hops {
        disconnect(&h).await;
    }
    let record = Zeroizing::new(format!("{pin}\n{}", password.as_str()));
    vault
        .set_password(&record)
        .map_err(|_| "验证通过，但 Windows 凭据保存失败".into())
}

// 在添加/编辑主机时直接保存密码到 Windows 凭据管理器。
// 若已有已核对的主机指纹则保留；首次连接时自动核对并固化指纹（TOFU）。
#[tauri::command]
pub async fn save_password(
    host: String,
    port: u16,
    user: String,
    password: String,
) -> Result<(), String> {
    let password = Zeroizing::new(password);
    if password.is_empty() {
        return Err("请输入 SSH 登录密码".into());
    }
    let vault = entry(&host, port, &user)?;
    let existing_pin = match vault.get_password() {
        Ok(record) => {
            let secret = Zeroizing::new(record);
            secret
                .split_once('\n')
                .map(|(pin, _)| pin)
                .filter(|pin| pin.starts_with("SHA256:") && !pin.chars().any(char::is_control))
                .map(str::to_owned)
                .unwrap_or_default()
        }
        Err(keyring::Error::NoEntry) => String::new(),
        Err(_) => return Err("无法访问 Windows 凭据管理器".into()),
    };
    let record = Zeroizing::new(format!("{existing_pin}\n{}", password.as_str()));
    vault
        .set_password(&record)
        .map_err(|_| "无法保存密码到 Windows 凭据管理器".into())
}

#[tauri::command]
pub async fn reveal_password(
    host: String,
    port: u16,
    user: String,
) -> Result<Option<String>, String> {
    let vault = entry(&host, port, &user)?;
    match vault.get_password() {
        Ok(record) => {
            let secret = Zeroizing::new(record);
            let pwd = secret
                .split_once('\n')
                .map(|(_, p)| p)
                .unwrap_or_else(|| secret.as_str());
            if pwd.is_empty() {
                Ok(None)
            } else {
                Ok(Some(pwd.to_owned()))
            }
        }
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(_) => Err("无法读取 Windows 凭据管理器，请检查系统权限".into()),
    }
}

// 从连接阶段就登记，以便关页时中断握手。所有网络等待均在共享锁之外。
enum Action {
    Write(Vec<u8>),
    Size(u16, u16),
}
struct Slot {
    input: mpsc::Sender<Action>,
    stop: CancellationToken,
    remote: Option<Arc<Remote>>,
}
impl Drop for Slot {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

#[derive(Default, Clone)]
pub struct Native(Arc<Mutex<HashMap<String, Slot>>>);

impl Native {
    pub fn shutdown(&self) {
        self.0.lock().unwrap().clear();
    }
    pub fn remove(&self, id: &str) {
        self.0.lock().unwrap().remove(id);
    }
    pub fn trim_idle_pools(&self) {
        let remotes: Vec<Arc<Remote>> = self
            .0
            .lock()
            .unwrap()
            .values()
            .filter_map(|s| s.remote.clone())
            .collect();
        for remote in remotes {
            remote.clear_sftp_pool();
        }
    }

    pub(crate) fn remote(&self, id: &str) -> Result<Arc<Remote>, String> {
        self.0
            .lock()
            .unwrap()
            .get(id)
            .and_then(|s| s.remote.clone())
            .ok_or_else(|| "请先建立原生 SSH 连接".into())
    }

    fn reserve(&self, id: String) -> Result<(Registration, mpsc::Receiver<Action>), String> {
        let mut slots = self.0.lock().unwrap();
        if id.is_empty() || id.len() > 128 || slots.contains_key(&id) {
            return Err("无效或重复的会话标识".into());
        }
        let (input, rx) = mpsc::channel(32);
        let stop = CancellationToken::new();
        slots.insert(
            id.clone(),
            Slot {
                input: input.clone(),
                stop: stop.clone(),
                remote: None,
            },
        );
        Ok((
            Registration {
                pool: self.clone(),
                id,
                input,
                stop,
            },
            rx,
        ))
    }
}

// 只移除自己登记的那一代会话。关闭后立刻重连不会被旧任务误删。
struct Registration {
    pool: Native,
    id: String,
    input: mpsc::Sender<Action>,
    stop: CancellationToken,
}
impl Registration {
    fn attach(&self, remote: Arc<Remote>) -> Result<(), String> {
        let mut slots = self.pool.0.lock().unwrap();
        let current = slots
            .get_mut(&self.id)
            .filter(|s| s.input.same_channel(&self.input))
            .ok_or("会话已关闭")?;
        current.remote = Some(remote);
        Ok(())
    }
}
impl Drop for Registration {
    fn drop(&mut self) {
        let mut slots = self.pool.0.lock().unwrap();
        if slots
            .get(&self.id)
            .is_some_and(|s| s.input.same_channel(&self.input))
        {
            slots.remove(&self.id);
        }
    }
}

#[tauri::command]
pub async fn dispatch(
    state: State<'_, Native>,
    id: String,
    data: Option<crate::session::TerminalInput>,
    cols: Option<u16>,
    rows: Option<u16>,
) -> Result<(), String> {
    let tx = state
        .0
        .lock()
        .unwrap()
        .get(&id)
        .map(|s| s.input.clone())
        .ok_or("会话已结束")?;
    let action = match data {
        Some(input) => Action::Write(input.into_bytes()),
        None => Action::Size(
            cols.ok_or("缺少列数")?.clamp(2, 600),
            rows.ok_or("缺少行数")?.clamp(1, 300),
        ),
    };
    tx.send(action).await.map_err(|_| "会话已结束".into())
}

pub(crate) async fn disconnect(ssh: &client::Handle<Pin>) {
    let _ = timeout(
        Duration::from_secs(2),
        ssh.disconnect(russh::Disconnect::ByApplication, "", "en"),
    )
    .await;
}

pub(crate) async fn open_shell_with_x11(
    ssh: &client::Handle<Pin>,
    cols: u16,
    rows: u16,
    output: &Channel<Response>,
    budget: &crate::flow::Budget,
    enable_x11: bool,
    enable_agent: bool,
) -> Result<russh::Channel<client::Msg>, String> {
    timeout(Duration::from_secs(15), async {
        let mut ch = ssh
            .channel_open_session()
            .await
            .map_err(|_| "打开终端失败")?;
        ch.request_pty(
            true,
            "xterm-256color",
            cols.clamp(2, 600).into(),
            rows.clamp(1, 300).into(),
            0,
            0,
            &[],
        )
        .await
        .map_err(|_| "申请伪终端失败")?;
        if enable_x11 {
            let cookie: String = uuid::Uuid::new_v4().simple().to_string();
            let _ = ch
                .request_x11(false, false, "MIT-MAGIC-COOKIE-1", cookie, 0)
                .await;
        }
        if enable_agent {
            let _ = ch.agent_forward(false).await;
        }
        ch.request_shell(true)
            .await
            .map_err(|_| "请求 Shell 失败")?;
        let mut confirmed = 0;
        while confirmed < 2 {
            match ch.wait().await {
                Some(ChannelMsg::Success) => confirmed += 1,
                Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. })
                    if !data.is_empty() =>
                {
                    if !budget.reserve(data.len()).await {
                        return Err("终端已关闭".to_owned());
                    }
                    output
                        .send(Response::new(data.to_vec()))
                        .map_err(|_| "终端已关闭")?;
                }
                Some(ChannelMsg::Close | ChannelMsg::Eof | ChannelMsg::Failure) | None => {
                    return Err("服务器拒绝打开终端".to_owned())
                }
                _ => (),
            }
        }
        Ok(ch)
    })
    .await
    .map_err(|_| "打开终端超时")?
}

#[cfg(test)]
pub(crate) async fn open_shell(
    ssh: &client::Handle<Pin>,
    cols: u16,
    rows: u16,
    output: &Channel<Response>,
    budget: &crate::flow::Budget,
) -> Result<russh::Channel<client::Msg>, String> {
    open_shell_with_x11(ssh, cols, rows, output, budget, false, false).await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn direct(
    state: State<'_, Native>,
    outputs: State<'_, crate::flow::Outputs>,
    id: String,
    host: String,
    user: String,
    port: u16,
    cols: u16,
    rows: u16,
    output: Channel<Response>,
    pin: Option<String>,
    password: Option<String>,
    identity: Option<String>,
    jump: Option<String>,
    tunnels: Option<Vec<TunnelSpec>>,
    keepalive_sec: Option<u64>,
    log_dir: Option<String>,
    otp: Option<String>,
    x11: Option<bool>,
    x11_display: Option<String>,
    forward_agent: Option<bool>,
) -> Result<(), String> {
    let secret = password.map(Zeroizing::new);
    let budget = outputs.register(&id)?;
    let (reg, mut rx) = state.reserve(id)?;
    let remote_forwards = RemoteForwardRegistry::default();
    let enable_x11 = x11.unwrap_or(false);
    let enable_agent = forward_agent.unwrap_or(false);
    let chan_opts = ChannelOpts {
        x11_target: enable_x11.then(|| crate::protocols::parse_x11_target(x11_display.as_deref())),
        forward_agent: enable_agent,
    };
    let (ssh, hops, ch, verified_pin) = tokio::select! {
        biased;
        _=reg.stop.cancelled()=>return Err("连接已取消".into()),
        result=async {
            let (ssh, hops, verified_pin)=login_with_options(&host,port,&user,pin,secret,identity,jump.as_deref(),remote_forwards.clone(),keepalive_sec,otp.as_deref(),chan_opts).await?;
            let ch=open_shell_with_x11(&ssh,cols,rows,&output,&budget,enable_x11,enable_agent).await?;
            Ok::<_,String>((ssh,hops,ch,verified_pin))
        }=>result?,
    };
    let mut remote = Remote::with_context(
        ssh,
        hops,
        remote_forwards,
        reg.stop.clone(),
    );
    remote.peer = (host.clone(), port, user.clone(), verified_pin, jump.unwrap_or_default());
    let remote = Arc::new(remote);
    if let Some(specs) = tunnels {
        for spec in specs {
            let _ = remote.tunnels.start(remote.ssh.clone(), spec).await;
        }
    }
    reg.attach(remote.clone())?;
    let session_log = log_dir
        .as_deref()
        .and_then(|dir| crate::logging::SessionLog::open(dir, &format!("{user}@{host}_{port}")));
    tauri::async_runtime::spawn(async move {
        // 双向独立轮询。大段粘贴等待远端窗口时仍接收终端输出。
        let (mut reader, writer) = ch.split();
        let input = async {
            while let Some(action) = rx.recv().await {
                let write = match action {
                    Action::Write(data) => writer.data_bytes(data).await,
                    Action::Size(w, h) => writer.window_change(w.into(), h.into(), 0, 0).await,
                };
                if write.is_err() {
                    break;
                }
            }
        };
        let read = async {
            while let Some(msg) = reader.wait().await {
                match msg {
                    ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. } => {
                        if let Some(ref log) = session_log {
                            log.write_chunk(data.as_ref());
                        }
                        if !data.is_empty()
                            && (!budget.reserve(data.len()).await
                                || output.send(Response::new(data.to_vec())).is_err())
                        {
                            break;
                        }
                    }
                    ChannelMsg::Close | ChannelMsg::Eof | ChannelMsg::Failure => break,
                    _ => (),
                }
            }
        };
        tokio::select! { _=reg.stop.cancelled()=>(), _=input=>(), _=read=>() }
        reg.stop.cancel();
        remote.clear_sftp_pool();
        drop(reg);
        let _ = output.send(Response::new(Vec::<u8>::new()));
        disconnect(&remote.ssh).await;
        for hop in &remote.hops {
            disconnect(hop).await;
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_cancels_pending_login_and_late_drop_does_not_remove_reconnect() {
        let pool = Native::default();
        let (first, _) = pool.reserve("tab".into()).unwrap();
        assert!(pool.reserve("tab".into()).is_err());
        pool.remove("tab");
        assert!(first.stop.is_cancelled());
        let (second, _) = pool.reserve("tab".into()).unwrap();
        drop(first);
        assert!(!second.stop.is_cancelled());
        pool.shutdown();
        assert!(second.stop.is_cancelled());
    }

    #[tokio::test]
    async fn missing_half_of_ephemeral_credentials_cannot_fall_back_to_vault() {
        assert!(login(
            "127.0.0.1",
            22,
            "me",
            Some("SHA256:fake".into()),
            None,
            None
        )
        .await
        .is_err());
        assert!(login(
            "127.0.0.1",
            22,
            "me",
            None,
            Some(Zeroizing::new("demo".into())),
            None,
        )
        .await
        .is_err());
        assert!(
            login("127.0.0.1", 22, "me", None, None, Some("invalid".into()))
                .await
                .err()
                .unwrap()
                .contains("指纹")
        );
    }

    #[cfg(windows)]
    #[test]
    fn key_reader_rejects_unc_device_and_stream_paths() {
        for invalid in [
            r"\\server\share\key",
            r"\\?\C:\id_rsa",
            r"\\.\pipe\foo",
            r"C:\NUL.txt",
            r"C:\folder\CON",
            r"C:\PRN",
            r"C:\com¹.txt",
            r"C:\keys\key:stream",
            r"C:relative",
            r"C:\folder\..\key",
            r"..\key",
        ] {
            let err = check_local_path(Path::new(invalid)).unwrap_err();
            assert!(err.contains("本机磁盘"), "{invalid}");
        }
    }

    #[test]
    fn key_reader_handles_plain_and_encrypted_files_without_echoing_secrets() {
        use keys::ssh_key::LineEnding;
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("私钥");
        let key = PrivateKey::random(&mut rand::rng(), keys::Algorithm::Ed25519).unwrap();
        let pem = key.to_openssh(LineEnding::LF).unwrap();
        std::fs::write(&path, pem.as_bytes()).unwrap();
        let decoded = read_identity(&path, Some("")).unwrap();
        assert_eq!(decoded.public_key(), key.public_key());

        let encrypted = key.encrypt(&mut rand::rng(), "temporary").unwrap();
        let pem = encrypted.to_openssh(LineEnding::CRLF).unwrap();
        std::fs::write(&path, pem.as_bytes()).unwrap();
        assert!(read_identity(&path, None).err().unwrap().contains("已加密"));
        let err = read_identity(&path, Some("incorrect")).err().unwrap();
        assert!(err.contains("口令") && !err.contains("incorrect"));
        std::fs::File::create(&path)
            .unwrap()
            .set_len(MAX_KEY_BYTES + 1)
            .unwrap();
        assert!(read_identity(&path, None).err().unwrap().contains("1 MiB"));
        assert!(read_identity(temp.path(), None).is_err());
    }
}

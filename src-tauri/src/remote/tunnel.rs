//! 原生 SSH 端口转发与 SOCKS5 动态代理管理（本地 -L、远端 -R、动态 SOCKS5 -D）。
use crate::native::{Native, Pin};
use russh::client;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    net::{Ipv4Addr, Ipv6Addr},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use tauri::State;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::timeout,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TunnelKind {
    Local,
    Remote,
    Socks5,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TunnelSpec {
    pub kind: TunnelKind,
    #[serde(default)]
    pub local_port: u16,
    #[serde(default)]
    pub remote_port: u16,
    #[serde(default)]
    pub target_host: String,
    #[serde(default)]
    pub target_port: u16,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TunnelStatus {
    pub id: String,
    pub kind: TunnelKind,
    pub bind_addr: String,
    pub target: String,
    pub active_conns: u64,
    pub total_conns: u64,
    pub bytes_tx: u64,
    pub bytes_rx: u64,
}

#[derive(Default)]
pub(crate) struct TunnelStats {
    pub(crate) active_conns: AtomicU64,
    pub(crate) total_conns: AtomicU64,
    pub(crate) bytes_tx: AtomicU64,
    pub(crate) bytes_rx: AtomicU64,
}

#[derive(Clone)]
pub(crate) struct RemoteForwardTarget {
    pub(crate) target_host: String,
    pub(crate) target_port: u16,
    pub(crate) stats: Arc<TunnelStats>,
    pub(crate) stop: CancellationToken,
}

pub(crate) type RemoteForwardRegistry = Arc<Mutex<HashMap<u16, RemoteForwardTarget>>>;

struct ActiveTunnel {
    id: String,
    kind: TunnelKind,
    bind_addr: String,
    target: String,
    remote_port: Option<u16>,
    stats: Arc<TunnelStats>,
    stop: CancellationToken,
}

pub(crate) struct TunnelManager {
    active: Mutex<Vec<ActiveTunnel>>,
    remote_forwards: RemoteForwardRegistry,
    session_stop: CancellationToken,
}

impl TunnelManager {
    pub(crate) fn new(
        remote_forwards: RemoteForwardRegistry,
        session_stop: CancellationToken,
    ) -> Self {
        Self {
            active: Mutex::new(Vec::new()),
            remote_forwards,
            session_stop,
        }
    }

    pub(crate) fn list(&self) -> Vec<TunnelStatus> {
        self.active
            .lock()
            .unwrap()
            .iter()
            .map(|t| TunnelStatus {
                id: t.id.clone(),
                kind: t.kind,
                bind_addr: t.bind_addr.clone(),
                target: t.target.clone(),
                active_conns: t.stats.active_conns.load(Ordering::Relaxed),
                total_conns: t.stats.total_conns.load(Ordering::Relaxed),
                bytes_tx: t.stats.bytes_tx.load(Ordering::Relaxed),
                bytes_rx: t.stats.bytes_rx.load(Ordering::Relaxed),
            })
            .collect()
    }

    pub(crate) async fn start(
        &self,
        ssh: Arc<client::Handle<Pin>>,
        spec: TunnelSpec,
    ) -> Result<TunnelStatus, String> {
        if self.active.lock().unwrap().len() >= 32 {
            return Err("单个会话最多同时运行 32 条隧道".into());
        }
        match spec.kind {
            TunnelKind::Local => self.start_local(ssh, spec).await,
            TunnelKind::Socks5 => self.start_socks5(ssh, spec).await,
            TunnelKind::Remote => self.start_remote(ssh, spec).await,
        }
    }

    async fn start_local(
        &self,
        ssh: Arc<client::Handle<Pin>>,
        spec: TunnelSpec,
    ) -> Result<TunnelStatus, String> {
        if spec.local_port == 0 {
            return Err("本地监听端口必须在 1-65535 之间".into());
        }
        crate::session::validate(&spec.target_host, "tunnel", spec.target_port)?;
        let listener = TcpListener::bind(("127.0.0.1", spec.local_port))
            .await
            .map_err(|_| format!("无法监听 127.0.0.1:{}，端口可能已被占用", spec.local_port))?;
        let bound = listener
            .local_addr()
            .map_err(|_| "无法获取监听地址")?
            .port();
        let id = Uuid::new_v4().to_string();
        let stop = self.session_stop.child_token();
        let stats = Arc::new(TunnelStats::default());
        let bind_addr = format!("127.0.0.1:{bound}");
        let target = format_host_port(&spec.target_host, spec.target_port);

        let loop_stop = stop.clone();
        let loop_stats = stats.clone();
        let target_host = spec.target_host.clone();
        let target_port = spec.target_port;
        tokio::spawn(async move {
            loop {
                let accepted = tokio::select! {
                    biased;
                    _ = loop_stop.cancelled() => break,
                    res = listener.accept() => res,
                };
                let Ok((tcp, peer)) = accepted else {
                    break;
                };
                let _ = tcp.set_nodelay(true);
                let ssh = ssh.clone();
                let stats = loop_stats.clone();
                let conn_stop = loop_stop.clone();
                let host = target_host.clone();
                tokio::spawn(async move {
                    let Ok(Ok(ch)) = timeout(
                        Duration::from_secs(15),
                        ssh.channel_open_direct_tcpip(
                            host,
                            target_port as u32,
                            peer.ip().to_string(),
                            peer.port() as u32,
                        ),
                    )
                    .await
                    else {
                        return;
                    };
                    relay_stream(tcp, ch.into_stream(), stats, conn_stop).await;
                });
            }
        });

        let status = TunnelStatus {
            id: id.clone(),
            kind: TunnelKind::Local,
            bind_addr: bind_addr.clone(),
            target: target.clone(),
            active_conns: 0,
            total_conns: 0,
            bytes_tx: 0,
            bytes_rx: 0,
        };
        self.active.lock().unwrap().push(ActiveTunnel {
            id,
            kind: TunnelKind::Local,
            bind_addr,
            target,
            remote_port: None,
            stats,
            stop,
        });
        Ok(status)
    }

    async fn start_socks5(
        &self,
        ssh: Arc<client::Handle<Pin>>,
        spec: TunnelSpec,
    ) -> Result<TunnelStatus, String> {
        if spec.local_port == 0 {
            return Err("SOCKS5 监听端口必须在 1-65535 之间".into());
        }
        let listener = TcpListener::bind(("127.0.0.1", spec.local_port))
            .await
            .map_err(|_| format!("无法监听 127.0.0.1:{}，端口可能已被占用", spec.local_port))?;
        let bound = listener
            .local_addr()
            .map_err(|_| "无法获取监听地址")?
            .port();
        let id = Uuid::new_v4().to_string();
        let stop = self.session_stop.child_token();
        let stats = Arc::new(TunnelStats::default());
        let bind_addr = format!("127.0.0.1:{bound}");
        let target = "SOCKS5 动态代理".to_owned();

        let loop_stop = stop.clone();
        let loop_stats = stats.clone();
        tokio::spawn(async move {
            loop {
                let accepted = tokio::select! {
                    biased;
                    _ = loop_stop.cancelled() => break,
                    res = listener.accept() => res,
                };
                let Ok((mut tcp, peer)) = accepted else {
                    break;
                };
                let _ = tcp.set_nodelay(true);
                let ssh = ssh.clone();
                let stats = loop_stats.clone();
                let conn_stop = loop_stop.clone();
                tokio::spawn(async move {
                    let Ok(Ok((dest_host, dest_port))) =
                        timeout(Duration::from_secs(10), socks5_handshake(&mut tcp)).await
                    else {
                        return;
                    };
                    match timeout(
                        Duration::from_secs(15),
                        ssh.channel_open_direct_tcpip(
                            dest_host,
                            dest_port as u32,
                            peer.ip().to_string(),
                            peer.port() as u32,
                        ),
                    )
                    .await
                    {
                        Ok(Ok(ch)) => {
                            if tcp
                                .write_all(&[0x05, 0x00, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
                                .await
                                .is_err()
                            {
                                return;
                            }
                            relay_stream(tcp, ch.into_stream(), stats, conn_stop).await;
                        }
                        _ => {
                            let _ = tcp
                                .write_all(&[0x05, 0x05, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
                                .await;
                        }
                    }
                });
            }
        });

        let status = TunnelStatus {
            id: id.clone(),
            kind: TunnelKind::Socks5,
            bind_addr: bind_addr.clone(),
            target: target.clone(),
            active_conns: 0,
            total_conns: 0,
            bytes_tx: 0,
            bytes_rx: 0,
        };
        self.active.lock().unwrap().push(ActiveTunnel {
            id,
            kind: TunnelKind::Socks5,
            bind_addr,
            target,
            remote_port: None,
            stats,
            stop,
        });
        Ok(status)
    }

    async fn start_remote(
        &self,
        ssh: Arc<client::Handle<Pin>>,
        spec: TunnelSpec,
    ) -> Result<TunnelStatus, String> {
        if spec.remote_port == 0 {
            return Err("远端监听端口必须在 1-65535 之间".into());
        }
        let target_host = if spec.target_host.trim().is_empty() {
            "127.0.0.1".to_owned()
        } else {
            spec.target_host.trim().to_owned()
        };
        crate::session::validate(&target_host, "tunnel", spec.target_port)?;
        if self
            .remote_forwards
            .lock()
            .unwrap()
            .contains_key(&spec.remote_port)
        {
            return Err(format!("远端端口 {} 已在转发中", spec.remote_port));
        }
        let assigned = timeout(
            Duration::from_secs(12),
            ssh.tcpip_forward("127.0.0.1", spec.remote_port as u32),
        )
        .await
        .map_err(|_| "远端端口转发请求超时")?
        .map_err(|_| "服务器拒绝建立远端端口转发，请检查 AllowTcpForwarding 配置")?;
        let bound_port = if assigned > 0 && assigned <= 65535 {
            assigned as u16
        } else {
            spec.remote_port
        };

        let id = Uuid::new_v4().to_string();
        let stop = self.session_stop.child_token();
        let stats = Arc::new(TunnelStats::default());
        self.remote_forwards.lock().unwrap().insert(
            bound_port,
            RemoteForwardTarget {
                target_host: target_host.clone(),
                target_port: spec.target_port,
                stats: stats.clone(),
                stop: stop.clone(),
            },
        );
        let bind_addr = format!("远端 127.0.0.1:{bound_port}");
        let target = format_host_port(&target_host, spec.target_port);
        let status = TunnelStatus {
            id: id.clone(),
            kind: TunnelKind::Remote,
            bind_addr: bind_addr.clone(),
            target: target.clone(),
            active_conns: 0,
            total_conns: 0,
            bytes_tx: 0,
            bytes_rx: 0,
        };
        self.active.lock().unwrap().push(ActiveTunnel {
            id,
            kind: TunnelKind::Remote,
            bind_addr,
            target,
            remote_port: Some(bound_port),
            stats,
            stop,
        });
        Ok(status)
    }

    pub(crate) async fn stop(
        &self,
        ssh: &client::Handle<Pin>,
        tunnel_id: &str,
    ) -> Result<(), String> {
        let removed = {
            let mut list = self.active.lock().unwrap();
            let Some(pos) = list.iter().position(|t| t.id == tunnel_id) else {
                return Err("未找到指定隧道".into());
            };
            list.remove(pos)
        };
        removed.stop.cancel();
        if let Some(remote_port) = removed.remote_port {
            self.remote_forwards.lock().unwrap().remove(&remote_port);
            let _ = timeout(
                Duration::from_secs(5),
                ssh.cancel_tcpip_forward("127.0.0.1", remote_port as u32),
            )
            .await;
        }
        Ok(())
    }
}

fn format_host_port(host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

pub(crate) async fn relay_stream<A, B>(
    mut local: A,
    mut remote: B,
    stats: Arc<TunnelStats>,
    stop: CancellationToken,
) where
    A: AsyncRead + AsyncWrite + Unpin,
    B: AsyncRead + AsyncWrite + Unpin,
{
    stats.total_conns.fetch_add(1, Ordering::Relaxed);
    stats.active_conns.fetch_add(1, Ordering::Relaxed);
    let result = tokio::select! {
        biased;
        _ = stop.cancelled() => None,
        res = tokio::io::copy_bidirectional(&mut local, &mut remote) => res.ok(),
    };
    if let Some((tx, rx)) = result {
        stats.bytes_tx.fetch_add(tx, Ordering::Relaxed);
        stats.bytes_rx.fetch_add(rx, Ordering::Relaxed);
    }
    stats.active_conns.fetch_sub(1, Ordering::Relaxed);
}

pub(crate) async fn spawn_remote_forward_relay(
    channel: russh::Channel<client::Msg>,
    target: RemoteForwardTarget,
) {
    tokio::spawn(async move {
        let Ok(Ok(tcp)) = timeout(
            Duration::from_secs(10),
            TcpStream::connect((target.target_host.as_str(), target.target_port)),
        )
        .await
        else {
            let _ = channel.close().await;
            return;
        };
        let _ = tcp.set_nodelay(true);
        relay_stream(tcp, channel.into_stream(), target.stats, target.stop).await;
    });
}

// 最小 RFC 1928 无认证 SOCKS5 CONNECT 握手（仅绑定 127.0.0.1）。
pub(crate) async fn socks5_handshake<S>(stream: &mut S) -> Result<(String, u16), String>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut head = [0u8; 2];
    stream
        .read_exact(&mut head)
        .await
        .map_err(|_| "SOCKS5 握手读取失败")?;
    if head[0] != 0x05 || head[1] == 0 {
        return Err("仅支持 SOCKS5 协议".into());
    }
    let mut methods = vec![0u8; head[1] as usize];
    stream
        .read_exact(&mut methods)
        .await
        .map_err(|_| "SOCKS5 认证方法读取失败")?;
    if !methods.contains(&0x00) {
        let _ = stream.write_all(&[0x05, 0xFF]).await;
        return Err("不支持的 SOCKS5 认证方式".into());
    }
    stream
        .write_all(&[0x05, 0x00])
        .await
        .map_err(|_| "SOCKS5 握手响应失败")?;

    let mut req = [0u8; 4];
    stream
        .read_exact(&mut req)
        .await
        .map_err(|_| "SOCKS5 请求头读取失败")?;
    if req[0] != 0x05 || req[1] != 0x01 {
        let _ = stream
            .write_all(&[0x05, 0x07, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
            .await;
        return Err("仅支持 SOCKS5 CONNECT 命令".into());
    }
    let host = match req[3] {
        0x01 => {
            let mut ip = [0u8; 4];
            stream
                .read_exact(&mut ip)
                .await
                .map_err(|_| "IPv4 读取失败")?;
            Ipv4Addr::from(ip).to_string()
        }
        0x03 => {
            let mut len = [0u8; 1];
            stream
                .read_exact(&mut len)
                .await
                .map_err(|_| "域名长度读取失败")?;
            if len[0] == 0 {
                return Err("SOCKS5 域名为空".into());
            }
            let mut domain = vec![0u8; len[0] as usize];
            stream
                .read_exact(&mut domain)
                .await
                .map_err(|_| "域名读取失败")?;
            String::from_utf8(domain).map_err(|_| "域名非 UTF-8")?
        }
        0x04 => {
            let mut ip = [0u8; 16];
            stream
                .read_exact(&mut ip)
                .await
                .map_err(|_| "IPv6 读取失败")?;
            Ipv6Addr::from(ip).to_string()
        }
        _ => {
            let _ = stream
                .write_all(&[0x05, 0x08, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
                .await;
            return Err("不支持的地址类型".into());
        }
    };
    let mut port_buf = [0u8; 2];
    stream
        .read_exact(&mut port_buf)
        .await
        .map_err(|_| "端口读取失败")?;
    let port = u16::from_be_bytes(port_buf);
    if port == 0 {
        return Err("目标端口无效".into());
    }
    Ok((host, port))
}

#[tauri::command]
pub async fn tunnel_list(state: State<'_, Native>, id: String) -> Result<Vec<TunnelStatus>, String> {
    let remote = state.remote(&id)?;
    Ok(remote.tunnels.list())
}

#[tauri::command]
pub async fn tunnel_start(
    state: State<'_, Native>,
    id: String,
    spec: TunnelSpec,
) -> Result<TunnelStatus, String> {
    let remote = state.remote(&id)?;
    remote.tunnels.start(remote.ssh.clone(), spec).await
}

#[tauri::command]
pub async fn tunnel_stop(
    state: State<'_, Native>,
    id: String,
    tunnel_id: String,
) -> Result<(), String> {
    let remote = state.remote(&id)?;
    remote.tunnels.stop(&remote.ssh, &tunnel_id).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::duplex;

    #[tokio::test]
    async fn socks5_parses_ipv4_domain_and_ipv6_connect_requests() {
        // IPv4 127.0.0.1:8080
        let (mut client, mut server) = duplex(128);
        let task = tokio::spawn(async move { socks5_handshake(&mut server).await });
        client.write_all(&[0x05, 0x01, 0x00]).await.unwrap();
        let mut resp = [0u8; 2];
        client.read_exact(&mut resp).await.unwrap();
        assert_eq!(resp, [0x05, 0x00]);
        client
            .write_all(&[0x05, 0x01, 0x00, 0x01, 127, 0, 0, 1, 0x1F, 0x90])
            .await
            .unwrap();
        assert_eq!(task.await.unwrap().unwrap(), ("127.0.0.1".into(), 8080));

        // Domain example.com:443
        let (mut client, mut server) = duplex(128);
        let task = tokio::spawn(async move { socks5_handshake(&mut server).await });
        client.write_all(&[0x05, 0x01, 0x00]).await.unwrap();
        client.read_exact(&mut resp).await.unwrap();
        let mut req = vec![0x05, 0x01, 0x00, 0x03, 11];
        req.extend_from_slice(b"example.com");
        req.extend_from_slice(&443u16.to_be_bytes());
        client.write_all(&req).await.unwrap();
        assert_eq!(task.await.unwrap().unwrap(), ("example.com".into(), 443));

        // IPv6 ::1:22
        let (mut client, mut server) = duplex(128);
        let task = tokio::spawn(async move { socks5_handshake(&mut server).await });
        client.write_all(&[0x05, 0x01, 0x00]).await.unwrap();
        client.read_exact(&mut resp).await.unwrap();
        let mut req = vec![0x05, 0x01, 0x00, 0x04];
        req.extend_from_slice(&Ipv6Addr::LOCALHOST.octets());
        req.extend_from_slice(&22u16.to_be_bytes());
        client.write_all(&req).await.unwrap();
        assert_eq!(task.await.unwrap().unwrap(), ("::1".into(), 22));
    }

    #[tokio::test]
    async fn socks5_rejects_non_connect_or_unsupported_auth() {
        let (mut client, mut server) = duplex(128);
        let task = tokio::spawn(async move { socks5_handshake(&mut server).await });
        client.write_all(&[0x05, 0x01, 0x02]).await.unwrap();
        assert!(task.await.unwrap().is_err());

        let (mut client, mut server) = duplex(128);
        let task = tokio::spawn(async move { socks5_handshake(&mut server).await });
        client.write_all(&[0x05, 0x01, 0x00]).await.unwrap();
        let mut resp = [0u8; 2];
        client.read_exact(&mut resp).await.unwrap();
        client
            .write_all(&[0x05, 0x02, 0x00, 0x01, 127, 0, 0, 1, 0, 80])
            .await
            .unwrap();
        assert!(task.await.unwrap().is_err());
    }
}

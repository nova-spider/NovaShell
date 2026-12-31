//! 多机批量巡检并发执行（复用已连会话或凭据库免密直连，最多 8 并发）。
use crate::native::{disconnect, login_with_jump, Native, Pin};
use russh::{client, ChannelMsg};
use serde::{Deserialize, Serialize};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tauri::State;
use tokio::{sync::Semaphore, time::timeout};

const MAX_OUTPUT_BYTES: usize = 64 * 1024;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchTarget {
    pub label: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub jump: Option<String>,
    pub session_id: Option<String>,
}

#[derive(Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct BatchResult {
    pub label: String,
    pub endpoint: String,
    pub ok: bool,
    pub exit_code: Option<u32>,
    pub stdout: String,
    pub stderr: String,
    pub duration_ms: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

async fn exec_on_handle(
    ssh: &client::Handle<Pin>,
    command: &str,
    timeout_sec: u64,
) -> Result<(Option<u32>, String, String), String> {
    timeout(Duration::from_secs(timeout_sec), async {
        let mut ch = ssh
            .channel_open_session()
            .await
            .map_err(|_| "无法打开执行通道")?;
        ch.exec(true, command)
            .await
            .map_err(|_| "服务器拒绝执行命令")?;
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut exit_code = None;
        while let Some(msg) = ch.wait().await {
            match msg {
                ChannelMsg::Data { data } => {
                    let remain = MAX_OUTPUT_BYTES.saturating_sub(stdout.len());
                    if remain > 0 {
                        stdout.extend_from_slice(&data[..data.len().min(remain)]);
                    }
                }
                ChannelMsg::ExtendedData { data, .. } => {
                    let remain = MAX_OUTPUT_BYTES.saturating_sub(stderr.len());
                    if remain > 0 {
                        stderr.extend_from_slice(&data[..data.len().min(remain)]);
                    }
                }
                ChannelMsg::ExitStatus { exit_status } => exit_code = Some(exit_status),
                ChannelMsg::Close => break,
                _ => (),
            }
        }
        Ok((
            exit_code,
            String::from_utf8_lossy(&stdout).into_owned(),
            String::from_utf8_lossy(&stderr).into_owned(),
        ))
    })
    .await
    .map_err(|_| format!("命令执行超时（>{timeout_sec}s）"))?
}

#[tauri::command]
pub async fn batch_exec(
    state: State<'_, Native>,
    targets: Vec<BatchTarget>,
    command: String,
    timeout_sec: Option<u64>,
) -> Result<Vec<BatchResult>, String> {
    let cmd = command.trim().to_owned();
    if cmd.is_empty() || cmd.len() > 4096 || cmd.chars().any(|c| c == '\0') {
        return Err("请输入有效的巡检命令".into());
    }
    if targets.is_empty() {
        return Err("请至少选择一台目标主机".into());
    }
    if targets.len() > 50 {
        return Err("单次批量执行最多支持 50 台主机".into());
    }
    let sec = timeout_sec.unwrap_or(15).clamp(3, 60);
    let sem = Arc::new(Semaphore::new(8));
    let pool = state.inner().clone();
    let mut handles = Vec::with_capacity(targets.len());

    for target in targets {
        let sem = sem.clone();
        let pool = pool.clone();
        let cmd = cmd.clone();
        handles.push(tokio::spawn(async move {
            let _permit = sem.acquire_owned().await;
            let started = Instant::now();
            let elapsed = || started.elapsed().as_millis().min(u32::MAX as u128) as u32;
            let endpoint = format!("{}@{}:{}", target.user, target.host, target.port);

            if let Some(ref sid) = target.session_id {
                if let Ok(remote) = pool.remote(sid) {
                    return match exec_on_handle(&remote.ssh, &cmd, sec).await {
                        Ok((exit_code, stdout, stderr)) => BatchResult {
                            label: target.label,
                            endpoint,
                            ok: exit_code == Some(0),
                            exit_code,
                            stdout,
                            stderr,
                            duration_ms: elapsed().max(1),
                            error: None,
                        },
                        Err(err) => BatchResult {
                            label: target.label,
                            endpoint,
                            ok: false,
                            exit_code: None,
                            stdout: String::new(),
                            stderr: String::new(),
                            duration_ms: elapsed().max(1),
                            error: Some(err),
                        },
                    };
                }
            }

            match login_with_jump(
                &target.host,
                target.port,
                &target.user,
                None,
                None,
                None,
                target.jump.as_deref(),
                Default::default(),
            )
            .await
            {
                Ok((ssh, hops)) => {
                    let exec_res = exec_on_handle(&ssh, &cmd, sec).await;
                    disconnect(&ssh).await;
                    for h in hops {
                        disconnect(&h).await;
                    }
                    match exec_res {
                        Ok((exit_code, stdout, stderr)) => BatchResult {
                            label: target.label,
                            endpoint,
                            ok: exit_code == Some(0),
                            exit_code,
                            stdout,
                            stderr,
                            duration_ms: elapsed().max(1),
                            error: None,
                        },
                        Err(err) => BatchResult {
                            label: target.label,
                            endpoint,
                            ok: false,
                            exit_code: None,
                            stdout: String::new(),
                            stderr: String::new(),
                            duration_ms: elapsed().max(1),
                            error: Some(err),
                        },
                    }
                }
                Err(err) => BatchResult {
                    label: target.label,
                    endpoint,
                    ok: false,
                    exit_code: None,
                    stdout: String::new(),
                    stderr: String::new(),
                    duration_ms: elapsed().max(1),
                    error: Some(err),
                },
            }
        }));
    }

    let mut results = Vec::with_capacity(handles.len());
    for h in handles {
        results.push(h.await.map_err(|_| "巡检任务中断，执行结果未知")?);
    }
    Ok(results)
}

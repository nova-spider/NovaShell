//! Docker container inspection and lifecycle actions over the existing SSH session.
use super::{Native, Result};
use serde::Serialize;
use tauri::State;

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DockerContainer {
    pub id: String,
    pub short_id: String,
    pub name: String,
    pub image: String,
    pub state: String,
    pub status: String,
    pub ports: String,
}

fn validate_container_id(raw: &str) -> Result<&str> {
    let id = raw.trim();
    if id.len() < 6 || id.len() > 64 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("无效的 Docker 容器 ID".into());
    }
    Ok(id)
}

fn parse_containers(raw: &str) -> Vec<DockerContainer> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let cols: Vec<&str> = trimmed.split('\t').collect();
        if cols.len() < 5 {
            continue;
        }
        let id = cols[0].trim();
        if validate_container_id(id).is_err() {
            continue;
        }
        let short_id = id.chars().take(12).collect();
        out.push(DockerContainer {
            id: id.to_owned(),
            short_id,
            name: cols[1].trim().to_owned(),
            image: cols[2].trim().to_owned(),
            state: cols[3].trim().to_ascii_lowercase(),
            status: cols[4].trim().to_owned(),
            ports: cols.get(5).copied().unwrap_or("").trim().to_owned(),
        });
        if out.len() >= 200 {
            break;
        }
    }
    out.sort_by(|a, b| {
        let rank = |s: &str| match s {
            "running" => 0,
            "restarting" | "paused" => 1,
            _ => 2,
        };
        rank(&a.state)
            .cmp(&rank(&b.state))
            .then_with(|| a.name.cmp(&b.name))
    });
    out
}

#[tauri::command]
pub async fn docker_list(state: State<'_, Native>, id: String) -> Result<Vec<DockerContainer>> {
    const CMD: &str = "docker ps -a --no-trunc --format '{{.ID}}\t{{.Names}}\t{{.Image}}\t{{.State}}\t{{.Status}}\t{{.Ports}}' 2>&1 || sudo -n docker ps -a --no-trunc --format '{{.ID}}\t{{.Names}}\t{{.Image}}\t{{.State}}\t{{.Status}}\t{{.Ports}}' 2>&1";
    let remote = state.remote(&id)?;
    let raw = remote.run(15, remote.exec_limited(CMD, 65_536)).await?;
    let containers = parse_containers(&raw);
    if containers.is_empty() {
        let lower = raw.to_ascii_lowercase();
        if lower.contains("command not found") || lower.contains("not found") {
            return Err("远端主机未安装 Docker".into());
        }
        if lower.contains("permission denied") || lower.contains("cannot connect to the docker daemon") {
            return Err("无法连接 Docker 守护进程或当前用户无 docker 权限".into());
        }
    }
    Ok(containers)
}

#[tauri::command]
pub async fn docker_action(
    state: State<'_, Native>,
    id: String,
    container_id: String,
    action: String,
) -> Result<String> {
    let cid = validate_container_id(&container_id)?;
    if !matches!(action.as_str(), "start" | "stop" | "restart" | "pause" | "unpause") {
        return Err("仅支持 start / stop / restart / pause / unpause 操作".into());
    }
    let remote = state.remote(&id)?;
    let cmd = format!(
        "(docker {action} {cid} 2>&1 || sudo -n docker {action} {cid} 2>&1) && echo @OK"
    );
    let out = remote.run(30, remote.exec_limited(&cmd, 8_192)).await?;
    if out.lines().any(|l| l.trim() == "@OK") {
        Ok(format!("已对容器 {} 执行 {action}", &cid[..cid.len().min(12)]))
    } else {
        let msg = out.trim();
        Err(if msg.is_empty() {
            format!("执行 docker {action} 失败，请检查权限")
        } else {
            msg.chars().take(240).collect()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_docker_ps_rows_and_validates_ids() {
        let sample = "a1b2c3d4e5f600112233\tnginx-web\tnginx:1.27\texited\tExited (0) 2 hours ago\t\n\
                      deadbeef12345678\tredis-cache\tredis:7-alpine\trunning\tUp 3 days\t0.0.0.0:6379->6379/tcp\n";
        let list = parse_containers(sample);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "redis-cache");
        assert_eq!(list[0].state, "running");
        assert_eq!(list[1].name, "nginx-web");
        assert!(validate_container_id("deadbeef1234").is_ok());
        assert!(validate_container_id("bad;rm -rf /").is_err());
    }
}

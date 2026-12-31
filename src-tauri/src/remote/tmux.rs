//! 远端 tmux 会话探测（固定只读命令，绝不拼接外部输入）。
use super::{Remote, Result};
use crate::native::Native;
use serde::Serialize;
use tauri::State;

pub(super) const TMUX_LIST: &str = r##"sh -c 'command -v tmux >/dev/null 2>&1 || { echo @NO_TMUX; exit 0; }; tmux list-sessions -F "#{session_name}	#{session_windows}	#{session_attached}	#{session_activity}" 2>/dev/null || true'"##;

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TmuxSession {
    pub name: String,
    pub windows: u32,
    pub attached: bool,
    pub activity: u64,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TmuxStatus {
    pub installed: bool,
    pub sessions: Vec<TmuxSession>,
}

fn valid_tmux_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c))
}

pub(super) fn parse_tmux_list(output: &str) -> TmuxStatus {
    let mut sessions = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed == "@NO_TMUX" {
            return TmuxStatus {
                installed: false,
                sessions: Vec::new(),
            };
        }
        if trimmed.is_empty() {
            continue;
        }
        let mut cols = trimmed.split('\t');
        let Some(name) = cols.next().filter(|n| valid_tmux_name(n)) else {
            continue;
        };
        let windows = cols
            .next()
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(1);
        let attached = cols
            .next()
            .and_then(|v| v.parse::<u32>().ok())
            .is_some_and(|n| n > 0);
        let activity = cols
            .next()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        sessions.push(TmuxSession {
            name: name.to_owned(),
            windows,
            attached,
            activity,
        });
        if sessions.len() >= 64 {
            break;
        }
    }
    TmuxStatus {
        installed: true,
        sessions,
    }
}

impl Remote {
    pub(super) async fn tmux_sessions(&self) -> Result<TmuxStatus> {
        let raw = self.exec_limited(TMUX_LIST, 16_384).await?;
        Ok(parse_tmux_list(&raw))
    }
}

#[tauri::command]
pub async fn tmux_list(state: State<'_, Native>, id: String) -> Result<TmuxStatus> {
    let remote = state.remote(&id)?;
    remote.run(10, remote.tmux_sessions()).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tmux_sessions_and_handles_missing_binary() {
        let missing = parse_tmux_list("@NO_TMUX\n");
        assert!(!missing.installed);
        assert!(missing.sessions.is_empty());

        let empty = parse_tmux_list("");
        assert!(empty.installed);
        assert!(empty.sessions.is_empty());

        let parsed = parse_tmux_list(
            "deploy-01\t3\t1\t1700000100\nbuild_job\t1\t0\t1700000200\nbad;cmd\t1\t0\t0\n",
        );
        assert!(parsed.installed);
        assert_eq!(parsed.sessions.len(), 2);
        assert_eq!(parsed.sessions[0].name, "deploy-01");
        assert_eq!(parsed.sessions[0].windows, 3);
        assert!(parsed.sessions[0].attached);
        assert_eq!(parsed.sessions[1].name, "build_job");
        assert!(!parsed.sessions[1].attached);
    }
}

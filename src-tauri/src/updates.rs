use serde::Serialize;
use std::{sync::Mutex, time::Duration};
use tauri::{ipc::Channel, AppHandle, State};
use tauri_plugin_updater::{Update, UpdaterExt};

const STABLE: &str =
    "https://github.com/nova-spider/NovaShell/releases/latest/download/latest.json";
const BETA: &str = "https://raw.githubusercontent.com/nova-spider/NovaShell/updates/beta.json";

#[derive(Default)]
pub struct Pending(Mutex<Option<(Update, Option<Vec<u8>>)>>);

#[derive(Serialize)]
pub struct Available {
    version: String,
    notes: String,
    size: Option<u64>,
}

fn valid_asset(version: &str, url: &str, beta: bool) -> bool {
    (beta || !version.contains('-')) && url == format!(
        "https://github.com/nova-spider/NovaShell/releases/download/v{version}/NovaShell_{version}_x64-setup.exe"
    )
}

#[tauri::command]
pub async fn check_update(
    app: AppHandle,
    pending: State<'_, Pending>,
    beta: bool,
) -> Result<Option<Available>, String> {
    *pending.0.lock().unwrap() = None;
    let endpoint = if beta { BETA } else { STABLE };
    let updater = app
        .updater_builder()
        .endpoints(vec![endpoint.parse().unwrap()])
        .and_then(|builder| builder.timeout(Duration::from_secs(20)).build())
        .map_err(|e| e.to_string())?;
    let Some(mut update) = updater.check().await.map_err(|e| match e {
        tauri_plugin_updater::Error::ReleaseNotFound => {
            "此通道暂无可用的更新清单，请稍后重试或查看发布页。".to_owned()
        }
        _ => format!("无法检查更新，请检查 GitHub 网络连接。{e}"),
    })?
    else {
        return Ok(None);
    };
    if !valid_asset(&update.version, update.download_url.as_str(), beta) {
        return Err("更新通道或安装包来源不匹配".into());
    }
    update.timeout = Some(Duration::from_secs(300));
    let info = Available {
        version: update.version.clone(),
        notes: update.body.clone().unwrap_or_default(),
        size: update.raw_json.get("size").and_then(|v| v.as_u64()),
    };
    *pending.0.lock().unwrap() = Some((update, None));
    Ok(Some(info))
}

#[tauri::command]
pub async fn download_update(
    pending: State<'_, Pending>,
    version: String,
    progress: Channel<(usize, Option<u64>)>,
) -> Result<(), String> {
    let update = pending
        .0
        .lock()
        .unwrap()
        .as_ref()
        .filter(|(u, _)| u.version == version)
        .map(|(u, _)| u.clone())
        .ok_or("请重新检查更新")?;
    let mut received = 0;
    // The updater verifies the signature and its version before returning bytes.
    let bytes = update
        .download(
            |n, total| {
                received += n;
                let _ = progress.send((received, total));
            },
            || {},
        )
        .await
        .map_err(|e| format!("下载或签名验证失败：{e}"))?;
    let mut state = pending.0.lock().unwrap();
    let (_, data) = state
        .as_mut()
        .filter(|(u, _)| u.signature == update.signature && u.version == version)
        .ok_or("更新已变化，请重新检查")?;
    *data = Some(bytes);
    Ok(())
}

#[tauri::command]
pub fn install_update(pending: State<'_, Pending>, version: String) -> Result<(), String> {
    let Some((update, Some(bytes))) = pending.0.lock().unwrap().take() else {
        return Err("请先下载并验证安装包".into());
    };
    if update.version != version {
        return Err("版本已变化，请重新检查".into());
    }
    update
        .install(bytes)
        .map_err(|e| format!("无法启动安装程序：{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restrict_release_assets() {
        let url = "https://github.com/nova-spider/NovaShell/releases/download/v0.3.0-beta/NovaShell_0.3.0-beta_x64-setup.exe";
        assert!(valid_asset("0.3.0-beta", url, true));
        assert!(!valid_asset("0.3.0-beta", url, false));
        assert!(!valid_asset("0.4.0-beta", url, true));
        assert!(!valid_asset(
            "0.3.0-beta",
            &url.replace("github.com", "github.com.example.org"),
            true
        ));
        assert!(valid_asset("0.3.0", &url.replace("-beta", ""), false));
    }
}

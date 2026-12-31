//! 轻量配置持久化（%APPDATA%\NovaShell\config.json）与绿色便携模式（同目录存在 portable.flag 时使用 data\config.json）。
use serde::Serialize;
use std::{fs, path::PathBuf};

const MAX_CONFIG_BYTES: usize = 4 * 1024 * 1024;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigInfo {
    pub path: String,
    pub dir: String,
    pub portable: bool,
}

fn resolve_config_path() -> (PathBuf, bool) {
    if let Some(custom) = std::env::var_os("NOVASHELL_CONFIG_DIR") {
        if !custom.is_empty() {
            return (PathBuf::from(custom).join("config.json"), false);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            if exe_dir.join("portable.flag").is_file() {
                return (exe_dir.join("data").join("config.json"), true);
            }
        }
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        return (PathBuf::from(appdata).join("NovaShell").join("config.json"), false);
    }
    if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        return (PathBuf::from(home).join(".novashell").join("config.json"), false);
    }
    (std::env::temp_dir().join("NovaShell").join("config.json"), false)
}

fn save_atomic(path: &PathBuf, json: &str) -> Result<(), String> {
    if json.len() > MAX_CONFIG_BYTES {
        return Err("配置文件超过 4 MiB 上限".into());
    }
    let dir = path.parent().ok_or("无效的配置路径")?;
    fs::create_dir_all(dir).map_err(|_| "无法创建配置目录")?;
    let temp = dir.join(format!(".config-{}.tmp", uuid::Uuid::new_v4()));
    fs::write(&temp, json.as_bytes()).map_err(|_| "写入临时配置文件失败")?;
    if fs::rename(&temp, path).is_err() {
        // On Windows rename over existing file may need fallback copy+remove
        fs::write(path, json.as_bytes()).map_err(|_| "保存配置文件失败")?;
        let _ = fs::remove_file(&temp);
    }
    Ok(())
}

#[tauri::command]
pub fn config_info() -> ConfigInfo {
    let (path, portable) = resolve_config_path();
    let dir = path
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    ConfigInfo {
        path: path.to_string_lossy().into_owned(),
        dir,
        portable,
    }
}

#[tauri::command]
pub fn config_load() -> Result<Option<String>, String> {
    let (path, _) = resolve_config_path();
    if !path.is_file() {
        return Ok(None);
    }
    let meta = fs::metadata(&path).map_err(|_| "无法读取配置文件元数据")?;
    if meta.len() as usize > MAX_CONFIG_BYTES {
        return Err("配置文件过大".into());
    }
    fs::read_to_string(&path)
        .map(Some)
        .map_err(|_| "无法读取配置文件".into())
}

#[tauri::command]
pub fn config_save(json: String) -> Result<(), String> {
    let (path, _) = resolve_config_path();
    save_atomic(&path, &json)
}

#[tauri::command]
pub fn config_open_dir() -> Result<(), String> {
    let (path, _) = resolve_config_path();
    let dir = path.parent().ok_or("无效的配置目录")?;
    fs::create_dir_all(dir).map_err(|_| "无法创建配置目录")?;
    crate::logging::open_path_in_explorer(dir)
}

fn validate_team_path(raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 1024 || trimmed.chars().any(char::is_control) {
        return Err("无效的团队工作区文件路径".into());
    }
    let path = PathBuf::from(trimmed);
    if !path.is_absolute() {
        return Err("团队工作区路径必须为绝对路径".into());
    }
    Ok(path)
}

#[tauri::command]
pub async fn team_pick_workspace(window: tauri::Window) -> Option<String> {
    rfd::AsyncFileDialog::new()
        .set_parent(&window)
        .set_title("选择团队共享工作区目录（Git / OneDrive / NAS 同步目录）")
        .pick_folder()
        .await
        .map(|f| {
            f.path()
                .join("novashell-team-workspace.json")
                .to_string_lossy()
                .into_owned()
        })
}

#[tauri::command]
pub fn team_read_workspace(path: String) -> Result<Option<String>, String> {
    let target = validate_team_path(&path)?;
    if !target.is_file() {
        return Ok(None);
    }
    let meta = fs::metadata(&target).map_err(|_| "无法读取团队工作区文件信息")?;
    if meta.len() as usize > MAX_CONFIG_BYTES {
        return Err("团队工作区文件超过 4 MiB 上限".into());
    }
    fs::read_to_string(&target)
        .map(Some)
        .map_err(|_| "无法读取团队工作区文件".into())
}

#[tauri::command]
pub fn team_write_workspace(path: String, json: String) -> Result<(), String> {
    let target = validate_team_path(&path)?;
    save_atomic(&target, &json)
}

const MAX_SSH_CONFIG_BYTES: usize = 512 * 1024;

#[tauri::command]
pub fn read_ssh_config() -> Result<Option<String>, String> {
    let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) else {
        return Ok(None);
    };
    let path = PathBuf::from(home).join(".ssh").join("config");
    if !path.is_file() {
        return Ok(None);
    }
    let meta = fs::metadata(&path).map_err(|_| "无法读取 ~/.ssh/config 元数据")?;
    if meta.len() as usize > MAX_SSH_CONFIG_BYTES {
        return Err("~/.ssh/config 文件超过 512 KiB 上限".into());
    }
    fs::read_to_string(&path)
        .map(Some)
        .map_err(|_| "无法读取 ~/.ssh/config".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_overwrites_config_atomically() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("nested").join("config.json");
        save_atomic(&path, r#"{"v":1}"#).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), r#"{"v":1}"#);
        save_atomic(&path, r#"{"v":2}"#).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), r#"{"v":2}"#);
    }
}

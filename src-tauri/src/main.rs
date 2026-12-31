#![windows_subsystem = "windows"]
mod export;
mod flow;
mod keys;
mod logging;
mod memory;
mod native;
mod protocols;
mod remote;
mod session;
mod storage;
mod tray;
mod updates;

use tauri::{window::Color, Manager};

fn initial_dark_preference(system_dark: bool) -> bool {
    let Ok(Some(raw)) = storage::config_load() else {
        return system_dark;
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return system_dark;
    };
    let prefs = val.get("preferences").unwrap_or(&val);
    match prefs.get("themeMode").and_then(|v| v.as_str()) {
        Some("dark") => true,
        Some("light") => false,
        Some("system") => system_dark,
        _ => prefs.get("dark").and_then(|v| v.as_bool()).unwrap_or(system_dark),
    }
}

fn apply_window_theme(window: &tauri::WebviewWindow, dark: bool) {
    let bg = if dark {
        Color(0x0c, 0x0f, 0x17, 0xff)
    } else {
        Color(0xf4, 0xf6, 0xfb, 0xff)
    };
    // Sets both the native Win32 window background and WebView2 DefaultBackgroundColor.
    let _ = window.set_background_color(Some(bg));
    let _ = window.set_theme(Some(if dark {
        tauri::Theme::Dark
    } else {
        tauri::Theme::Light
    }));
    #[cfg(windows)]
    if let Ok(hwnd) = window.hwnd() {
        #[link(name = "dwmapi")]
        unsafe extern "system" {
            fn DwmSetWindowAttribute(
                hwnd: *mut std::ffi::c_void,
                attribute: u32,
                value: *const std::ffi::c_void,
                size: u32,
            ) -> i32;
        }
        const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
        const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
        const DWMWA_CAPTION_COLOR: u32 = 35;
        const DWMWA_TEXT_COLOR: u32 = 36;
        let immersive: i32 = i32::from(dark);
        let corner_round: u32 = 2; // DWMWCP_ROUND on Windows 11
        // COLORREF uses 0x00BBGGRR: dark #161a24 / #eff3ff, light #fbfcff / #16213a
        let caption: u32 = if dark { 0x0024_1a16 } else { 0x00ff_fcfb };
        let text: u32 = if dark { 0x00ff_f3ef } else { 0x003a_2116 };
        unsafe {
            DwmSetWindowAttribute(
                hwnd.0,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&raw const immersive).cast(),
                std::mem::size_of::<i32>() as u32,
            );
            DwmSetWindowAttribute(
                hwnd.0,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&raw const corner_round).cast(),
                std::mem::size_of::<u32>() as u32,
            );
            DwmSetWindowAttribute(
                hwnd.0,
                DWMWA_CAPTION_COLOR,
                (&raw const caption).cast(),
                std::mem::size_of::<u32>() as u32,
            );
            DwmSetWindowAttribute(
                hwnd.0,
                DWMWA_TEXT_COLOR,
                (&raw const text).cast(),
                std::mem::size_of::<u32>() as u32,
            );
        }
    }
}

#[tauri::command]
fn set_theme(window: tauri::WebviewWindow, dark: bool) {
    apply_window_theme(&window, dark);
}

#[tauri::command]
fn win_ready(window: tauri::WebviewWindow, maximized: Option<bool>) {
    if maximized == Some(true) {
        let _ = window.maximize();
    }
    if !window.is_visible().unwrap_or(false) {
        let _ = window.show();
    }
    let _ = window.set_focus();
}

#[tauri::command]
fn win_start_drag(window: tauri::Window) {
    let _ = window.start_dragging();
}

#[tauri::command]
fn win_minimize(window: tauri::Window) {
    let _ = window.minimize();
}

#[tauri::command]
fn win_toggle_maximize(window: tauri::Window) -> bool {
    if window.is_maximized().unwrap_or(false) {
        let _ = window.unmaximize();
        false
    } else {
        let _ = window.maximize();
        true
    }
}

#[tauri::command]
fn win_is_maximized(window: tauri::Window) -> bool {
    window.is_maximized().unwrap_or(false)
}

#[tauri::command]
fn win_close(window: tauri::Window) -> Result<(), String> {
    // The UI already confirmed. Do not emit a second CloseRequested event.
    window.destroy().map_err(|err| err.to_string())
}

fn validate_external_url(url: &str) -> Result<&str, String> {
    let trimmed = url.trim();
    if (!trimmed.starts_with("https://") && !trimmed.starts_with("http://"))
        || trimmed.len() > 2048
        || trimmed.chars().any(|c| {
            c.is_control()
                || c.is_whitespace()
                || matches!(c, '"' | '<' | '>' | '`')
        })
    {
        return Err("仅支持打开安全的 http/https 链接".into());
    }
    Ok(trimmed)
}

#[tauri::command]
fn open_external_url(url: String) -> Result<(), String> {
    let trimmed = validate_external_url(&url)?;
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "shell32")]
        unsafe extern "system" {
            fn ShellExecuteW(
                hwnd: *mut std::ffi::c_void,
                lp_operation: *const u16,
                lp_file: *const u16,
                lp_parameters: *const u16,
                lp_directory: *const u16,
                n_show_cmd: i32,
            ) -> isize;
        }
        let op: Vec<u16> = std::ffi::OsStr::new("open")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let target: Vec<u16> = std::ffi::OsStr::new(trimmed)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        const SW_SHOWNORMAL: i32 = 1;
        // ShellExecuteW bypasses cmd.exe entirely, eliminating shell metacharacter injection (&, |, ^, %).
        let rc = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                op.as_ptr(),
                target.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if rc <= 32 {
            return Err("无法启动默认浏览器".into());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    Err("仅支持 Windows".into())
}

#[tauri::command]
fn win_save_bounds(window: tauri::Window) -> Option<(i32, i32, u32, u32, bool)> {
    let maximized = window.is_maximized().unwrap_or(false);
    let pos = window.outer_position().ok()?;
    let size = window.inner_size().ok()?;
    Some((pos.x, pos.y, size.width, size.height, maximized))
}

#[tauri::command]
fn win_restore_bounds(window: tauri::Window, x: i32, y: i32, width: u32, height: u32, maximized: bool) {
    if (760..=7680).contains(&width) && (500..=4320).contains(&height) {
        let _ = window.set_size(tauri::Size::Physical(tauri::PhysicalSize::new(width, height)));
    }
    if (-3000..=7000).contains(&x) && (-2000..=4000).contains(&y) {
        let _ = window.set_position(tauri::Position::Physical(tauri::PhysicalPosition::new(x, y)));
    }
    // Only maximize immediately when already visible; hidden startup defers maximize to win_ready to prevent premature flash.
    if maximized && window.is_visible().unwrap_or(true) {
        let _ = window.maximize();
    }
}

fn initial_webgl_preference() -> bool {
    let Ok(Some(raw)) = storage::config_load() else {
        return false;
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return false;
    };
    let prefs = val.get("preferences").unwrap_or(&val);
    prefs
        .get("webglRenderer")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

fn build_webview2_args(existing: &str, enable_gpu: bool) -> String {
    let mut parts: Vec<&str> = Vec::new();
    let trimmed = existing.trim();
    if !trimmed.is_empty() {
        parts.push(trimmed);
    }
    if !enable_gpu && !trimmed.contains("--disable-gpu") {
        // Avoids D3D11/ANGLE driver & shader-cache overhead in WebView2 GPU process (~400 MB -> ~6 MB).
        parts.push("--disable-gpu");
    }
    for flag in [
        "--disable-extensions",
        "--disable-background-networking",
        "--disable-component-update",
        "--no-default-browser-check",
        "--disable-features=msSmartScreenProtection,msWebOOUI,msPdfOOUI,Translate",
    ] {
        let key = flag.split('=').next().unwrap_or(flag);
        if !trimmed.contains(key) {
            parts.push(flag);
        }
    }
    parts.join(" ")
}

fn main() {
    #[cfg(windows)]
    {
        let existing = std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").unwrap_or_default();
        let args = build_webview2_args(&existing, initial_webgl_preference());
        std::env::set_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", args);
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| tray::restore(app)))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(updates::Pending::default())
        .setup(|app| {
            // A missing system tray must never prevent opening or exiting the app.
            if let Err(error) = tray::install(app) {
                eprintln!("无法创建系统托盘：{error}");
            }
            if let Some(window) = app.get_webview_window("main") {
                let system_dark = matches!(window.theme(), Ok(tauri::Theme::Dark));
                let dark = initial_dark_preference(system_dark);
                apply_window_theme(&window, dark);
                // Safety net: reveal window after 2.5s if frontend never invokes win_ready.
                let fallback = window.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(2500)).await;
                    if !fallback.is_visible().unwrap_or(true) {
                        let _ = fallback.show();
                        let _ = fallback.set_focus();
                    }
                });
            }
            Ok(())
        })
        .manage(session::Sessions::default())
        .manage(native::Native::default())
        .manage(protocols::SerialSessions::default())
        .manage(flow::Outputs::default())
        .invoke_handler(tauri::generate_handler![
            updates::check_update,
            updates::download_update,
            updates::install_update,
            set_theme,
            win_ready,
            win_start_drag,
            win_minimize,
            win_toggle_maximize,
            win_is_maximized,
            win_close,
            tray::win_to_tray,
            win_save_bounds,
            win_restore_bounds,
            memory::memory_stats,
            memory::trim_memory,
            open_external_url,
            export::export_text,
            storage::config_info,
            storage::config_load,
            storage::config_save,
            storage::config_open_dir,
            storage::team_pick_workspace,
            storage::team_read_workspace,
            storage::team_write_workspace,
            storage::read_ssh_config,
            protocols::serial_list,
            protocols::serial_connect,
            protocols::serial_write,
            protocols::rdp_launch,
            logging::log_default_dir,
            logging::log_choose_dir,
            logging::log_open_dir,
            logging::reveal_in_explorer,
            keys::key_list,
            keys::key_generate,
            keys::key_read_pub,
            keys::key_deploy_to_session,
            flow::parsed,
            session::connect,
            session::input,
            session::resize,
            session::close,
            session::choose_identity,
            native::direct,
            native::dispatch,
            native::fingerprint,
            native::probe_hosts,
            native::test_connection,
            native::remember,
            native::save_password,
            native::reveal_password,
            native::forget,
            remote::sftp_list,
            remote::sftp_find,
            remote::sftp_mkdir,
            remote::sftp_rename,
            remote::sftp_delete,
            remote::sftp_chmod,
            remote::sftp_pick_upload,
            remote::sftp_upload_paths,
            remote::text::sftp_log_tail,
            remote::text::sftp_read_text,
            remote::text::sftp_save_text,
            remote::text::sftp_history,
            remote::text::sftp_grep,
            remote::text::sftp_read_image,
            remote::transfer::resume::sftp_pending,
            remote::transfer::resume::sftp_resume,
            remote::transfer::resume::sftp_discard,
            remote::sftp_download,
            remote::sftp_download_dir,
            remote::sftp_cancel,
            remote::sync::sftp_sync_preview,
            remote::sync::sftp_sync_apply,
            remote::sync::sftp_sync_snapshots,
            remote::sync::sftp_sync_rollback,
            remote::edit::sftp_edit_external,
            remote::batch::batch_exec,
            remote::tunnel::tunnel_list,
            remote::tunnel::tunnel_start,
            remote::tunnel::tunnel_stop,
            remote::tmux::tmux_list,
            remote::kill_process,
            remote::list_services,
            remote::service_action,
            remote::docker::docker_list,
            remote::docker::docker_action,
            remote::metrics,
            remote::ssh_ping,
            remote::system_info
        ])
        .on_window_event(|window, event| {
            if matches!(event, tauri::WindowEvent::Destroyed) {
                window.state::<flow::Outputs>().shutdown();
                window.state::<native::Native>().shutdown();
                window.state::<protocols::SerialSessions>().shutdown();
                window.state::<session::Sessions>().shutdown();
            }
        })
        .run(tauri::generate_context!())
        .expect("NovaShell 启动失败");
}

#[cfg(test)]
mod tests {
    use super::validate_external_url;

    #[test]
    fn validates_external_urls_strictly() {
        assert!(validate_external_url("https://example.com/a?b=1&c=2").is_ok());
        assert!(validate_external_url("http://127.0.0.1:8080/health").is_ok());
        for bad in [
            "javascript:alert(1)",
            "file:///C:/Windows/win.ini",
            "https://example.com/\"calc",
            "https://example.com/<script>",
            "https://example.com/has space",
            "https://example.com/\ncmd",
        ] {
            assert!(validate_external_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn builds_low_memory_webview2_args_preserving_existing_flags() {
        let low_mem = super::build_webview2_args("--remote-debugging-port=0", false);
        assert!(low_mem.contains("--remote-debugging-port=0"));
        assert!(low_mem.contains("--disable-gpu"));
        assert!(low_mem.contains("--disable-extensions"));
        let gpu_on = super::build_webview2_args("--remote-debugging-port=0", true);
        assert!(!gpu_on.contains("--disable-gpu"));
    }
}

use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    App, AppHandle, Emitter, Manager, Window,
};

const TRAY: &str = "novashell";

pub(crate) fn restore(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        if window.is_minimized().unwrap_or(false) {
            let _ = window.unminimize();
        }
        let _ = window.set_focus();
    }
}

pub fn install(app: &App) -> Result<(), Box<dyn std::error::Error>> {
    let icon = app.default_window_icon().ok_or("缺少托盘图标")?.clone();
    let show = MenuItem::with_id(app, "tray-show", "显示 NovaShell", true, None::<&str>)?;
    let exit = MenuItem::with_id(app, "tray-exit", "退出 NovaShell", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &exit])?;
    TrayIconBuilder::with_id(TRAY)
        .icon(icon)
        .tooltip("NovaShell · 单击显示窗口")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event {
                restore(tray.app_handle());
            }
        })
        .on_menu_event(|app, event| match event.id.as_ref() {
            "tray-show" => restore(app),
            "tray-exit" => {
                // Keep the confirmation visible, including when the window was hidden.
                restore(app);
                let _ = app.emit_to("main", "tray-exit", ());
            }
            _ => {}
        })
        .build(app)?;
    Ok(())
}

#[tauri::command]
pub fn win_to_tray(window: Window, native: tauri::State<'_, crate::native::Native>) -> Result<(), String> {
    if window.app_handle().tray_by_id(TRAY).is_none() {
        return Err("系统托盘不可用，窗口已保留".into());
    }
    window.hide().map_err(|e| e.to_string())?;
    let _ = crate::memory::trim_now(&native);
    Ok(())
}

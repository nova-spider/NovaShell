//! Only user-chosen, new files. No arbitrary local paths from a webview.
use std::{fs::OpenOptions, io::Write};
#[tauri::command]
pub async fn export_text(
    window: tauri::Window,
    data: String,
    kind: String,
) -> Result<bool, String> {
    let (name, ext) = match kind.as_str() {
        "hosts" => ("NovaShell-hosts.json", "json"),
        "scrollback" => ("terminal.txt", "txt"),
        _ => return Err("未知导出格式".into()),
    };
    let Some(file) = rfd::AsyncFileDialog::new()
        .set_parent(&window)
        .set_title("另存为新文件")
        .add_filter(ext, [ext].as_slice())
        .set_file_name(name)
        .save_file()
        .await
    else {
        return Ok(false);
    };
    let path = file.path().to_path_buf();
    if !path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case(ext))
    {
        return Err(format!("请以 .{ext} 为文件扩展名"));
    }
    tauri::async_runtime::spawn_blocking(move || {
        let mut dest = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|e| format!("无法创建文件，请使用新文件名。{e}"))?;
        if let Err(err) = dest.write_all(data.as_bytes()).and_then(|()| dest.flush()) {
            drop(dest);
            let _ = std::fs::remove_file(path);
            return Err(format!("写入失败。{err}"));
        }
        Ok(true)
    })
    .await
    .map_err(|e| e.to_string())?
}

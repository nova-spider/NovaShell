# 开发与贡献

请使用 Windows x64 和 PowerShell。安装 [Node.js](https://nodejs.org/) 22.12 或更高的 22.x 版本、[Rust](https://rustup.rs/) stable MSVC、Visual Studio Build Tools 的「使用 C++ 的桌面开发」工作负载、Windows SDK 和 WebView2。首次构建需要下载依赖。无需复制维护者的 `.tools` 目录。

## 本地开发

```powershell
npm.cmd ci
npm.cmd run tauri -- dev
```

Tauri 会启动 Vite。单独运行 `npm.cmd run dev` 只能预览前端，SSH、凭据库和文件操作需要桌面后端。

| 位置 | 职责 |
| --- | --- |
| `src/App.vue`、`src/useSessions.ts` | 工作区、会话生命周期与面板联动 |
| `src/model.ts`、`src/useLibrary.ts` | 主机模型、配置与迁移 |
| `src/TerminalPane.vue`、`src/FilePanel.vue` | 终端交互与文件管理 |
| `src-tauri/src/native.rs`、`native/` | SSH 连接、认证与通道 |
| `src-tauri/src/remote.rs`、`remote/` | 远端操作和传输任务 |
| `tests/`、`tools/` | 前端测试、桌面回归与 Windows 构建脚本 |

## 验证修改

```powershell
npm.cmd test
npm.cmd run build
.\tools\cargo.cmd test --manifest-path src-tauri\Cargo.toml
```

桌面测试另需 PATH 中的 Python 和 asyncssh。先退出所有 NovaShell 实例，包括系统托盘中的窗口，避免单实例互斥。测试使用本机回环 SSH 服务。

```powershell
python -m pip install asyncssh
.\build.cmd
npm.cmd run test:desktop
npm.cmd run test:resume
npm.cmd run test:regression
```

需要验证真实 Vim 时，可在装有 Vim 和 APT 的 WSL Ubuntu 环境中设置 `$env:NOVASHELL_WSL_TEST='1'` 后运行桌面测试。

## 提交变更

- Issue 请附版本、Windows 版本、复现步骤、预期与实际结果。使用虚构主机名和测试文件。
- 每个 PR 聚焦一个问题，说明影响范围和实际执行过的测试。界面修改请附脱敏截图，修复缺陷时尽量补回归用例。
- 保留 npm 和 Cargo 锁文件。不要提交个人配置、凭据、构建目录或安装包。敏感问题请参阅 [SECURITY.md](SECURITY.md)。

## 发布 Windows 版本

0.2 起使用 [版本同步、签名和发布指南](docs/release.md)。PR 会运行版本检查、前端测试、构建和 Rust 测试。下列步骤用于本机验收。

1. 核对 `package.json`、`src-tauri/Cargo.toml`、`src-tauri/tauri.conf.json` 版本一致并同步锁文件。完成上述测试。
2. `.\build.cmd` 生成根目录单文件程序。运行 `npm.cmd run package` 生成中英文 NSIS 安装包，首次运行可能需要联网获取打包工具。
3. 在干净的 Windows 用户环境验证安装、启动、升级与卸载。核对签名状态，按最终文件生成校验值。

```powershell
Get-FileHash .\src-tauri\target\release\bundle\nsis\*-setup.exe -Algorithm SHA256
```

4. 将安装包、校验值和 [GPL 第 3 版全文](LICENSE) 附在对应版本的 Release 中，同时提供与二进制对应的完整源码和构建脚本下载链接。标注签名状态、系统要求、主要变化和已知限制。

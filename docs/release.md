# Windows 版本发布

稳定版用 `0.2.0`，预发布版用 `0.2.0-beta` 或 `0.2.0-beta.1`。每次发布使用新版本号，不覆盖已经分发的安装包。

## 首次配置

1. 确认仓库为 `nova-spider/NovaShell`。维护自己的分支版本时，还需替换 Rust、前端、发布工具和工作流中的仓库地址和更新公钥。
2. 维护者需持有与 `src-tauri/tauri.conf.json` 内公钥对应的 Tauri 私钥。为新的独立项目生成密钥可用 `npm.cmd run tauri -- signer generate -w <仓库外路径>`。已有版本请继续使用原密钥，否则老客户端无法验证新包。
3. 在 GitHub 的 Settings → Environments 建立 `release` 环境，限制为发布标签，建议配置审批人。添加环境密钥 `TAURI_SIGNING_PRIVATE_KEY`（私钥文件内容）和 `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`（私钥口令）。仅发布任务使用这两个值。不得上传私钥文件、口令、DPAPI 文件或将它们写进日志。
4. 设置标签规则，限制谁能创建、修改和删除 `v*` 标签。发布工作流需要写入 Release 和独立的 `updates` 分支。PR 检查不需要签名权限。首次运行 Checks 成功后，可在 main 的保护规则中将 verify 设为必需检查。

## 开发与发布

首次 0.2 Beta 由维护者本机签名并手动发布。配置好上述签名密钥后，在仓库 Actions Variables 中将 `SIGNED_RELEASES` 设为 `true`，再使用标签自动发布。未开启时，标签只执行检查。

在开发分支同步版本号，补充根目录 CHANGELOG.md 中以 `## 版本号` 开头的段落。版本脚本同时更新 npm、Cargo、Tauri 和两个锁文件。无参数运行仅检查一致性。

```powershell
npm.cmd run version:sync -- 0.2.0-beta
npm.cmd test
npm.cmd run build
.\tools\cargo.cmd test --locked --manifest-path src-tauri\Cargo.toml
git push -u origin dev/0.2.0
```

推送前提交修改，打开 PR。通过检查并合并后，在干净的 main 上核对目标提交，再执行下列命令。**推送标签将触发对外发布。**

```powershell
git switch main
git pull --ff-only
node tools/version.mjs
git tag v0.2.0-beta
git push origin v0.2.0-beta
```

工作流校验标签与源码版本、main 提交历史，运行前端和 Rust 测试，构建 NSIS 安装包，验证更新签名与版本绑定，生成绿色版、签名文件、latest.json、SHA256SUMS.txt 和许可证。发布内容来自 CHANGELOG.md。预发布标签不会标为 Latest。

## 更新通道

- 稳定版读取 GitHub 最新正式 Release 的 `latest.json`。首个正式版本发布前该通道可能没有清单。
- Beta 通道读取 `updates` 分支的 `beta.json`，包含最新的预发布版或更高的正式版。工作流只快进更新该分支，不修改 main。若创建 Release 成功而清单推送失败，先核对该 Release 的安装包、签名和清单，再在持有对应 latest.json 的工作目录单独运行 `tools/publish-feed.mjs`，不要重新发布同一版本。
- 客户端只下载本仓库符合版本命名的 Windows x64 安装包。Tauri 验证更新签名和签名内的版本。安装使用 NSIS，绿色版用户需要手动替换单文件程序。

## 本地验收

普通构建使用 `npm.cmd run package`，不会生成更新签名。维护者本机的 `tools/package-signed.ps1` 从当前 Windows 用户的 `~/.tauri/NovaShell/updater.key` 和 `updater.key.dpapi` 读取私钥与受保护的口令。DPAPI 文件绑定当前 Windows 用户环境，务必另行安全备份私钥与原始口令。仅持有公钥的贡献者无需配置签名。

```powershell
.\tools\package-signed.ps1
.\tools\cargo.cmd test --locked --manifest-path src-tauri\Cargo.toml --test signed_artifact -- --ignored
node tools/artifacts.mjs
```

产物在 `.tools/release/`。不同版本请分开存放。发布后用旧版测试机核对稳定版与 Beta 通道、跳过、手动重试、安装前会话提示和升级后配置，避免在生产连接中直接测试升级。

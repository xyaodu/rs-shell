# rs-shell v1.3.2 — Windows x64 & macOS Universal

`v1.3.2` 是 v1.3.1 之后的维护性功能版本：对话区新增自动跟随最新输出；终端权限新增「只读命令」档位（Rust 安全白名单校验后直接执行单行只读检查）；新增 GLM / 智谱与 Kimi / Moonshot 服务商预设及 GLM 思考强度支持；切换目标服务器时隔离模型上下文；并修复若干对话 / 审批记录界面问题。

## 安装包

| 文件 | 平台 | 说明 |
| --- | --- | --- |
| `rs-shell-v1.3.2-windows-x64-portable.zip` | Windows 10 / 11 x64 | 便携版；有正常显卡 / OpenGL 3.x 时使用，解压后直接运行 `rs-shell.exe` |
| `rs-shell-v1.3.2-windows-x64-portable-cloud.zip` | Windows 10 / 11 x64（云主机 / RDP / 无 GPU） | 便携版 + Mesa3D 26.3.2 软件 OpenGL；整个文件夹解压后运行 `rs-shell.exe`，详见 [Windows 云主机启动说明](https://github.com/xyaodu/rs-shell/blob/v1.3.2/docs/windows-cloud-startup.md) |
| `rs-shell-v1.3.2-macos-universal.dmg` | macOS 11 及以上（Apple Silicon 与 Intel） | 磁盘映像，把 `rs-shell.app` 拖入「应用程序」 |
| `rs-shell-v1.3.2-macos-universal.zip` | macOS 11 及以上（Apple Silicon 与 Intel） | `rs-shell.app` 的 zip 压缩包 |

`SHA256SUMS.txt` 覆盖全部四个安装包；Windows 应用内更新（设置 → 版本与更新）同样用这份文件校验下载的便携包。

## 重点更新

### 对话自动跟随最新输出

- 有新消息、流式文本、工具结果、提示或思考内容时，对话区会自动滚动到最底部的最新位置——即使之前向上滚动查看旧内容，新输出到达时也会回到最新。
- 没有新输出时保持用户当前的滚动位置；不会每帧被拉回，也不影响翻看历史。

### 终端权限：新增「只读命令」

- 终端权限菜单新增「只读命令」档：Agent 可直接执行通过 Rust 安全白名单校验的**单行只读检查命令**（如 `ls` / `cat` / `df` / `free` / `ps` / `ss` / `ip addr show` / `systemctl status` / `journalctl -n` / `docker ps` / `nginx -t` 等，支持受限管道），用于总结现状、排查问题和准备方案。
- 白名单由 Rust 强制校验，并在执行前再次确认：写操作、重定向 `>` `<`、`;` / `&&` / `||` 串联、`&` 后台、子 shell、命令替换、`sudo`、`rm`、`restart`、`tail -f` 等一律拒绝；`terminal_type` 在该模式下仍被拒绝。
- 每一次只读执行仍写入审批记录（记录标注「只读命令模式」）。默认权限仍是「仅查看」；启用「只读命令」需用户在终端权限菜单中显式选择。
- 这只是只读诊断白名单，不是沙箱：白名单之外的操作需要用户切换到「逐条审批」/「完全权限」后确认执行。

### 服务商与思考强度

- 新增 **GLM / 智谱（官方 API）** 与 **Kimi / Moonshot（官方 API）** 服务商预设，填写 API Key 后可「获取模型」或手动填写模型名。
- DeepSeek / GLM 均支持「思考强度」（关闭 / Low / High / Max）；为 GLM 的连接测试、上下文压缩与只读复核加入低强度思考兼容处理（部分新版 GLM 模型不支持关闭思考，失败时改选 Low）。
- 移除写死的快捷模型列表（不再硬编码 `deepseek-flash` / `deepseek-v4-pro` 等），避免与服务商实际可用模型不一致。

### 上下文与界面

- 切换目标服务器或关闭目标终端时隔离模型上下文：可见历史保留供查看，但后续回合不会带入上一台服务器的状态；显示分隔提示，并在切换后的首条消息附带当前目标终端说明。
- 思考过程改为可折叠的「思考过程 · N 字符」块：流式时默认展开并跟随最新内容，结束后可展开 / 收起查看完整思考（保存上限提升至 24,000 字符）；折叠时显示尾段预览。
- 运行中在输入框上方显示「AI 工作中…」动态指示与当前阶段；不再在消息标题、工具卡片上重复显示旋转动画。
- 「最近任务」切换对话时保留列表不收起，方便连续浏览多个对话；需要时可用列表右上角按钮收起。

### 修复

- AI 对话栏右侧内容被滚动条 / 侧栏边框裁切：为消息列预留滚动条宽度，卡片宽度扣除描边，并改为对称边距；产出栏、会话列表与 AI 栏使用无分隔线的卡片式边距。
- 审批记录页在宽窗口下内容被限制在 1140 px、列表高度偏小：页面随窗口自适应宽度，记录列表使用剩余高度。
- 审批记录中长会话标题被截断：按实际可用宽度动态计算可显示字符数。
- 对话思考内容与流式等待状态的展示更清晰（等待模型响应提示、思考折叠与工具状态显示）。

## 升级建议

- 建议 v1.3.1 及更早版本升级。连接、凭据、对话记录、知识库与设置都保存在本机配置目录，升级不会清除。
- Windows 用户可在「设置 → 版本与更新」中检查更新到 v1.3.2；也可以下载安装包覆盖旧的 `rs-shell.exe`（覆盖前请先退出正在运行的 rs-shell）。
- 「只读命令」是新权限档位，不会自动开启；升级后终端权限仍保持原有选择。若需要使用它，请在输入区终端权限菜单中手动选择。

## 安装与安全提示

- **Windows**：当前 `rs-shell.exe` 未做代码签名，首次运行若被 SmartScreen 拦截，请按系统提示确认来源后继续。`-cloud` 包内的 Mesa3D DLL 只影响同目录的 `rs-shell.exe`，不要复制到 `C:\Windows\System32`。
- **macOS**：`.app` 使用临时 ad-hoc 签名（无 Developer ID、未公证），首次打开可能提示「无法验证开发者」，请通过「系统设置 → 隐私与安全性」允许；不要关闭系统安全防护或运行来源不明的绕过命令。
- 应用内更新只接受发布附件中与 `SHA256SUMS.txt` 一致的便携包，并只替换当前 `rs-shell.exe`；校验失败会取消更新，不替换程序。
- 「只读命令」白名单是保守的静态校验，只能降低风险，不能证明任意命令安全；使用前请确认任务可信，并在审批记录中核对实际执行内容。详见 [SECURITY.md](https://github.com/xyaodu/rs-shell/blob/v1.3.2/SECURITY.md)。

## 验证说明

- 自动化：`cargo test --workspace -j 1` 为 **199 passed / 0 failed / 2 ignored**（忽略项为需要网络或英文界面渲染的审计测试，均已单独运行通过）；`cargo check --workspace --all-targets` 通过。
- 自动滚动：`transcript_fingerprint_changes_when_new_output_arrives` 覆盖新消息 / 流式文本 / 工具结果触发滚动；`new_output_forces_scroll_back_to_the_newest_row` 用 egui ScrollArea 模拟用户滚轮上翻 → 无新输出时不回弹 → 新输出到达后跳回最新行。
- 「只读命令」：Rust 单元测试覆盖安全只读命令与受限管道通过，以及写入、串联、重定向、命令替换、`sudo`、危险命令被拒绝。
- 版本检查与发布资产：以 v1.3.1 对照 GitHub 最新发布 v1.3.2 报告有更新（选中 `rs-shell-v1.3.2-windows-x64-portable.zip` 与 `SHA256SUMS.txt`）；v1.3.2 对照同一发布返回 `CURRENT=1.3.2 LATEST=1.3.2 HAS_UPDATE=false`。Windows 便携包已下载并按 `SHA256SUMS.txt` 校验一致。
- 限制：本机到 GitHub 发布资产 CDN 的网络间歇性超时，本轮未能通过应用内下载完成 v1.3.1 → v1.3.2 的端到端替换；应用内更新链路沿用 v1.3.1 已验证的代码路径。
- 本版本由 `main` 上的 `v1.3.2` 标签触发 GitHub Actions：Windows x64（标准包与 `-cloud` 包）在 `windows-latest` 上构建；macOS Universal 在 `macos-15-intel` 上编译 arm64 与 x86_64、运行测试并通过 `lipo` 合成。**macOS 安装包尚未在实体 Mac 上做人工界面走查**。
- 安装包完整性见 Release 资产 `SHA256SUMS.txt`。

## 文档

- [更新日志](https://github.com/xyaodu/rs-shell/blob/v1.3.2/CHANGELOG.md) · [安全策略](https://github.com/xyaodu/rs-shell/blob/v1.3.2/SECURITY.md) · [贡献指南](https://github.com/xyaodu/rs-shell/blob/v1.3.2/CONTRIBUTING.md) · [云主机启动说明](https://github.com/xyaodu/rs-shell/blob/v1.3.2/docs/windows-cloud-startup.md)

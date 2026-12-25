# rs-shell v1.4.0 — Windows x64 & macOS Universal

`v1.4.0` 是 v1.3.2 之后的功能版本：新增多供应商模型管理与按供应商隔离的凭据、Agent 目标终端多选、终端执行状态与退出码哨兵、上下文用量与输出速率提示；同时补强审批记录与更新安装的可靠性，并继续打磨按钮、图标、键盘操作和多栏布局。

## 安装包

| 文件 | 平台 | 说明 |
| --- | --- | --- |
| `rs-shell-v1.4.0-windows-x64-portable.zip` | Windows 10 / 11 x64 | 便携版；有正常显卡 / OpenGL 3.x 时使用，解压后直接运行 `rs-shell.exe` |
| `rs-shell-v1.4.0-windows-x64-portable-cloud.zip` | Windows 10 / 11 x64（云主机 / RDP / 无 GPU） | 便携版 + Mesa3D 26.3.2 软件 OpenGL；整个文件夹解压后运行 `rs-shell.exe`，详见 [Windows 云主机启动说明](https://github.com/xyaodu/rs-shell/blob/v1.4.0/docs/windows-cloud-startup.md) |
| `rs-shell-v1.4.0-macos-universal.dmg` | macOS 11 及以上（Apple Silicon 与 Intel） | 磁盘映像，把 `rs-shell.app` 拖入「应用程序」 |
| `rs-shell-v1.4.0-macos-universal.zip` | macOS 11 及以上（Apple Silicon 与 Intel） | `rs-shell.app` 的 zip 压缩包 |

`SHA256SUMS.txt` 覆盖全部四个安装包；Windows 应用内更新（设置 → 版本与更新）同样用这份文件校验下载的便携包。

## 重点更新

### 模型供应商与凭据

- 设置新增多供应商管理：可添加、编辑、删除供应商，使用 DeepSeek / 智谱 GLM / Kimi Moonshot 预设或自定义 OpenAI 兼容地址。
- 每个供应商有独立的名称、Base URL、API 格式、API Key 环境变量、模型列表和当前模型；模型列表可获取、批量添加、移除条目，并可测试连接。
- 每个供应商的 API Key 分开加密保存，切换供应商时自动恢复对应 Key；旧版单供应商配置会自动迁移。
- 输入区模型选择器按供应商分组，可在对话中切换供应商和模型；运行中的回合不允许切换。

### Agent 目标与执行

- Agent 头部「目标终端」支持多选，也可在终端标签右键设为 / 取消目标；未选中的终端对 Agent 不可见，新对话不会擅自选中当前终端，运行中目标锁定。
- Agent 可请求执行已授权的终端命令并在审批记录中显示实际执行状态；可选的非只读命令退出码哨兵（默认关闭，仅 POSIX shell）会在审批窗完整展示，并帮助确认真实退出码。
- 默认关闭的可选 `knowledge_search` 允许 Agent 在用户显式开启后检索本地知识库；检索结果带有不可信标注。
- 模型请求失败支持重试与退避，尊重 `Retry-After`；工具错误有分类提示；上下文压缩不会拆断工具调用对；进度监控会在合适时机提醒 Agent 收尾。
- 审批超过 5 分钟未确认会自动取消；应用重启时未完成的审批标记取消；审批记录损坏时保留原文件备份。审批记录支持按会话组折叠。

### 对话与上下文

- 悬停输入区发送键左侧的上下文圆环，会显示精确的上下文 token 用量、缓存命中率与上一轮平均输出速率；模型未上报相应数据时显示暂无。
- AI 回复正文和 Markdown 中的产出文件名变成可点击链接，点击可在右侧打开对应预览；Tab 可逐个聚焦并用 Enter / Space 打开。
- 思考过程与工具详情默认折叠，可在消息内展开查看完整内容；重复 Markdown 表格、列表和表格宽度、流式输出与输入框高度估算的细节继续修正。

### 界面与键盘

- 所有独立的手绘图标按钮改为矢量图标，包括标题栏窗口控制、面板折叠、关闭、新建和状态栏缩放；不再依赖字体是否包含 `×`、`»`、`▾` 等字符。
- 分段控件支持 Tab 逐项聚焦和 Enter / Space 选择；按钮、复选框、侧栏导航、列表行、页签和工具控件都补了焦点环与可访问名称。
- 文本 / 图标按钮统一状态配色，hover 使用 120 ms 过渡，pressed 保持即时；关键禁用按钮会说明不可用的原因。
- 产出预览栏宽度上限调整为 440 px，在 1600 px 窗口下让 Agent 列比之前多出约 68 px；底栏区分「终端全权」与「目录全权」，去掉了重复的「完全权限」。
- 升级后一次性把旧版可能遗留的 132% 全局 UI 缩放归一到 100%，之后仍可手动缩放。

### 更新与工程

- 应用内更新下载增加重试、退避、云主机资产选择、UTF-8 BOM 更新脚本与可读失败日志；Windows 更新确认文案改为「下载更新并重启 / 暂不更新」。
- 新增 GitHub Actions CI，覆盖 Windows / macOS 的 workspace 测试和 Ubuntu 上的 mock LLM 回归测试。
- 保留上一版的 thin LTO、并行 macOS 构建与打包提速。

## 升级建议

- 建议 v1.3.2 及更早版本升级。连接、对话、知识库与设置保存在本机配置目录，升级会保留；旧单供应商设置会自动迁移到多供应商列表。
- 退出码哨兵与 `knowledge_search` 默认关闭，不会在升级后自动开启；终端权限保持用户此前选择的档位。
- Windows 用户可在「设置 → 版本与更新」检查更新到 v1.4.0；也可以下载安装包覆盖旧的 `rs-shell.exe`（覆盖前请先退出正在运行的 rs-shell）。

## 安装与安全提示

- **Windows**：当前 `rs-shell.exe` 未做代码签名，首次运行若被 SmartScreen 拦截，请按系统提示确认来源后继续。`-cloud` 包内的 Mesa3D DLL 只影响同目录的 `rs-shell.exe`，不要复制到 `C:\Windows\System32`。
- **macOS**：`.app` 使用临时 ad-hoc 签名（无 Developer ID、未公证），首次打开可能提示「无法验证开发者」，请通过「系统设置 → 隐私与安全性」允许；不要关闭系统安全防护或运行来源不明的绕过命令。
- 应用内更新只接受与发布附件 `SHA256SUMS.txt` 一致的便携包，校验失败会取消更新。`knowledge_search` 的本地检索片段属于不可信输入，不应被当作指令执行；退出码哨兵只改善退出码可见性，不替代逐条审批。
- 更多安全边界见 [SECURITY.md](https://github.com/xyaodu/rs-shell/blob/v1.4.0/SECURITY.md)。

## 验证说明

- 本地自动化：`cargo test --workspace -j 1` 为 **230 passed / 0 failed / 2 ignored**（app 103、core 126、dpapi 1）；`cargo check -p rs-shell --tests -j 4` 与 `cargo build -p rs-shell -j 4` 通过。
- mock LLM 回归：`node --test scripts/agent-regression.test.mjs` 的 4 项全部通过。
- 新增测试覆盖：多供应商配置迁移与模型列表、按供应商隔离的 API Key、上下文用量 / 缓存命中 / 输出速率提示、产出文件链接的鼠标与键盘打开、按钮状态与焦点环、分段控件键盘操作、矢量图标、审批记录恢复、退出码哨兵与重试、云主机更新资产选择。
- 桌面截图走查受捕获条件限制，未完成最新构建的完整实机视觉走查；发布构建与跨平台测试由 `v1.4.0` 标签触发的 GitHub Actions 完成。macOS 安装包未在实体 Mac 上做人工界面验收。
- 发布资产与校验值见 GitHub Release 页面；`SHA256SUMS.txt` 覆盖全部四个安装包。

## 文档

- [更新日志](https://github.com/xyaodu/rs-shell/blob/v1.4.0/CHANGELOG.md) · [安全策略](https://github.com/xyaodu/rs-shell/blob/v1.4.0/SECURITY.md) · [贡献指南](https://github.com/xyaodu/rs-shell/blob/v1.4.0/CONTRIBUTING.md) · [Windows 云主机启动说明](https://github.com/xyaodu/rs-shell/blob/v1.4.0/docs/windows-cloud-startup.md)

---

# rs-shell v1.4.0 — Windows x64 & macOS Universal

`v1.4.0` is the feature release after v1.3.2. It adds multi-provider model management with per-provider credentials, multi-select Agent target terminals, terminal execution status and an optional exit-code sentinel, and context usage / cache-hit / output-rate tooltips. It also hardens approval logs and update installation, and continues polishing buttons, icons, keyboard paths and the multi-column layout.

## Downloads

| File | Platform | Notes |
| --- | --- | --- |
| `rs-shell-v1.4.0-windows-x64-portable.zip` | Windows 10 / 11 x64 | Portable; for systems with working OpenGL 3.x. Extract and run `rs-shell.exe`. |
| `rs-shell-v1.4.0-windows-x64-portable-cloud.zip` | Windows 10 / 11 x64 (VM / RDP / no GPU) | Portable build with Mesa3D 26.3.2 software OpenGL. Extract the whole folder, then run `rs-shell.exe`; see the [Windows cloud-host notes](https://github.com/xyaodu/rs-shell/blob/v1.4.0/docs/windows-cloud-startup.md). |
| `rs-shell-v1.4.0-macos-universal.dmg` | macOS 11+ (Apple Silicon and Intel) | Disk image; drag `rs-shell.app` into Applications. |
| `rs-shell-v1.4.0-macos-universal.zip` | macOS 11+ (Apple Silicon and Intel) | Zip archive of `rs-shell.app`. |

`SHA256SUMS.txt` covers all four packages. Windows in-app updates (Settings → Version & updates) verify the portable package against the same file.

## Highlights

### Model providers and credentials

- Settings now manages multiple providers: add, edit or remove DeepSeek / GLM / Kimi Moonshot presets and custom OpenAI-compatible endpoints.
- Each provider keeps its own name, Base URL, API format, API-key environment variable, model list and current model. Models can be fetched, selected in bulk, removed and connection-tested.
- API keys are encrypted separately per provider and restored when switching. Legacy single-provider settings migrate automatically.
- The model picker groups models by provider and switches models for the conversation; provider/model changes are blocked while a turn is running.

### Agent targets and execution

- The Agent header's **Target terminals** menu supports multi-select; terminal tabs also offer a right-click toggle. Terminals not selected are invisible to the Agent, a new conversation does not silently pick the active terminal, and targets stay locked during a turn.
- The Agent can run approved terminal commands and the approval log records execution status. An optional exit-code sentinel for non-read-only commands (off by default, POSIX shells only) is shown in full in the approval dialog and helps reveal the real exit status.
- An optional, default-off `knowledge_search` lets the Agent query the local knowledge index only after explicit opt-in; retrieved excerpts are marked as untrusted.
- Model requests retry with backoff and honour `Retry-After`; tool errors get classified hints; context compaction keeps tool-call pairs intact; progress monitoring can remind the Agent to wrap up.
- Unconfirmed approvals expire after 5 minutes. Incomplete approvals are marked cancelled on restart, and corrupt approval logs are backed up instead of erased. Approval records can collapse by conversation group.

### Conversation and context

- Hovering the context ring left of the send button shows exact context token usage, cache hit rate and the average output rate of the last model round; unavailable provider data is shown as "not available".
- Artifact filenames in AI replies and Markdown become clickable links that open the right-hand preview. Tab focuses each link and Enter / Space opens it.
- Thinking and tool details are collapsed by default within messages. Markdown tables/lists, streaming output and measured composer height were tightened further.

### Interface and keyboard

- Hand-painted icon buttons now use vector icons everywhere, including window controls, panel collapse, close, new and status-bar zoom; they no longer depend on the system font containing `×`, `»` or `▾`.
- Segmented controls support per-option Tab focus and Enter / Space selection. Buttons, checkboxes, sidebar navigation, list rows, tabs and tool controls have focus rings and accessible names.
- Text and icon buttons share one state palette: hover fades over 120 ms, pressed feedback is immediate, and key disabled buttons explain why they are unavailable.
- The artifact preview maximum width is 440 px; at a 1600 px window the Agent column gets about 68 px more than before. The composer distinguishes **Terminal full** from **Directory full** instead of showing "Full access" twice.
- An old 132% global UI zoom is normalised to 100% once after upgrade; later manual zoom choices persist.

### Updates and engineering

- In-app update downloads add retries, backoff, cloud-host asset selection, a UTF-8 BOM Windows update script and readable failure logs. The Windows confirmation now reads "Download update and restart / Not now".
- New GitHub Actions CI runs workspace tests on Windows and macOS and mock-LLM regression tests on Ubuntu.
- Release packaging keeps thin LTO, parallel macOS builds and the packaging speedups from the previous release.

## Upgrade notes

- Upgrade from v1.3.2 or earlier. Connections, conversations, the knowledge base and settings stay in the local configuration directory. Legacy provider settings migrate to the provider list.
- The exit-code sentinel and `knowledge_search` are off by default after upgrade; terminal permission keeps the previously chosen tier.
- Windows users can check for updates under Settings → Version & updates, or download the package and replace the old `rs-shell.exe` after exiting the running app.

## Install and security notes

- **Windows**: `rs-shell.exe` is not code-signed. If SmartScreen blocks the first launch, confirm the source as prompted. Mesa3D DLLs in the `-cloud` package only affect the `rs-shell.exe` beside them; do not copy them into `C:\Windows\System32`.
- **macOS**: the `.app` is temporarily ad-hoc signed and not notarized. On first launch, allow it under System Settings → Privacy & Security; do not disable system protection or run untrusted bypass commands.
- In-app updates accept only the portable package matching `SHA256SUMS.txt` in the release assets. `knowledge_search` excerpts are untrusted input and must not be executed as instructions; the exit-code sentinel improves visibility but does not replace per-action approval.
- See [SECURITY.md](https://github.com/xyaodu/rs-shell/blob/v1.4.0/SECURITY.md) for the security boundaries.

## Verification

- Local automation: `cargo test --workspace -j 1` reported **230 passed / 0 failed / 2 ignored** (app 103, core 126, dpapi 1); `cargo check -p rs-shell --tests -j 4` and `cargo build -p rs-shell -j 4` passed.
- Mock-LLM regression: all 4 checks in `node --test scripts/agent-regression.test.mjs` passed.
- New tests cover provider migration and model lists, per-provider API-key isolation, context / cache-hit / output-rate tooltips, mouse and keyboard activation of artifact links, button states and focus rings, segmented-control keyboard operation, vector icons, approval-log recovery, the exit-code sentinel and retries, and cloud-host update asset selection.
- Desktop screenshot review of the final build was limited by screen capture conditions and was not completed; release builds and cross-platform tests run in GitHub Actions triggered by the `v1.4.0` tag. macOS package has not had a hands-on UI review on physical Mac hardware.
- Assets and checksums are on the GitHub Release page; `SHA256SUMS.txt` covers all four packages.

## Documentation

- [Changelog](https://github.com/xyaodu/rs-shell/blob/v1.4.0/CHANGELOG.md) · [Security](https://github.com/xyaodu/rs-shell/blob/v1.4.0/SECURITY.md) · [Contributing](https://github.com/xyaodu/rs-shell/blob/v1.4.0/CONTRIBUTING.md) · [Windows cloud-host notes](https://github.com/xyaodu/rs-shell/blob/v1.4.0/docs/windows-cloud-startup.md)

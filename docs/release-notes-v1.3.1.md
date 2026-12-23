# rs-shell v1.3.1 — Windows x64 & macOS Universal

`v1.3.1` 是 1.3.0 之后的维护性功能版本：修正对话交互与终端宽高变化后的重排，新增真正的「插话」转向、排队消息编辑、按目录权限控制的本机 PowerShell 操作与逐条审批、设置中的「检查更新 / 自更新」，以及「最近任务」点击即展开对话。SSH / SFTP、凭据、模型、Skill 与知识库的既有逻辑保持不变。

## 安装包

| 文件 | 平台 | 说明 |
| --- | --- | --- |
| `rs-shell-v1.3.1-windows-x64-portable.zip` | Windows 10 / 11 x64 | 便携版；有正常显卡 / OpenGL 3.x 时使用，解压后直接运行 `rs-shell.exe` |
| `rs-shell-v1.3.1-windows-x64-portable-cloud.zip` | Windows 10 / 11 x64（云主机 / RDP / 无 GPU） | 便携版 + Mesa3D 26.3.2 软件 OpenGL；整个文件夹解压后运行 `rs-shell.exe`，详见 [Windows 云主机启动说明](https://github.com/xyaodu/rs-shell/blob/v1.3.1/docs/windows-cloud-startup.md) |
| `rs-shell-v1.3.1-macos-universal.dmg` | macOS 11 及以上（Apple Silicon 与 Intel） | 磁盘映像，把 `rs-shell.app` 拖入「应用程序」 |
| `rs-shell-v1.3.1-macos-universal.zip` | macOS 11 及以上（Apple Silicon 与 Intel） | `rs-shell.app` 的 zip 压缩包 |

`SHA256SUMS.txt` 覆盖全部四个安装包，下载后可据此校验文件完整性；Windows 应用内更新同样使用这份校验文件验证下载的便携包。

## 重点更新

### 对话与 Agent

- 「插话」不再是停止：运行中按 Enter / 点「插话」会中断当前模型输出或等待中的工具，把这条指令注入同一个运行中的任务，AI 收到后调整并继续当前任务（不再以“已停止”结算）。打断时的待审批请求与终端命令会被取消。
- 运行中的「排队」消息新增「编辑」「取消」：编辑会把整条消息和引用退回输入框，改完可再次发送；点停止会清空排队。
- 被隐藏的 AI 对话面板新增顶栏「AI 对话」按钮，点一下即可重新打开（也可用「视图 → AI 面板」或 Ctrl+K）。
- 对话栏拖动宽度上限从 440 px 提高到 760 px，同时保证终端至少 520 px。
- `write_artifact` 的产出记录按工具调用 id 跨 UI 帧保存，修复一次回合多个工具时「产出文件」栏为空的问题。
- 修复 Markdown 表格 / 列表里用 `、` 分隔的英文 token 被从中间拆行的问题。

### 本机操作与目录权限

- 新增 `local_execute`：在当前这台电脑上以 PowerShell 执行命令并回读输出与退出码（不是转发到 SSH 终端）。
- **完全权限**：可读写任意本地路径，并可直接执行本机 PowerShell 命令；每次执行仍记入审批记录。
- **工作区内修改**：本机命令以会话工作目录为启动目录，只能修改该目录内文件；`local_execute` 与 `write_workspace_file` 每一次都弹审批——命令展示解析 / 影响 / 预期，写文件展示目标路径与内容预览，确认后才执行。
- **仅可查看**：`local_execute` 与 `write_workspace_file` 都不可用。
- 审批记录新增「本机命令」「写入本机文件」类别；目录权限菜单与提示同步说明本机能力。

### 版本与更新

- 「设置 → 版本与更新」新增检查更新：读取 GitHub Releases 最新发布版本并与当前版本比较。
- 有更新时弹窗询问「是否更新到最新版本 vX.Y.Z？」，按钮为「是」「否」：选「是」后下载 Windows 便携包、用发布附带的 `SHA256SUMS.txt` 校验 SHA-256、替换当前 `rs-shell.exe` 并自动重启；选「否」取消。
- 版本一致时明确显示「已经是最新版本了」。
- 应用内自动替换目前仅支持 Windows 便携版；macOS 可检查版本，更新请前往 Release 手动下载。

### 最近任务与终端

- 「最近任务 / 工作区」列表：点击对话会直接切换并展开（收起列表、确保 AI 对话栏可见），点当前对话也会展开；切换对话 / 新建任务不再改动排序时间，不会因为点了一下就把条目重排到最上面。
- 终端宽度变化时重排已打印文本：放宽时把旧宽度下的自动折行接回整行，缩窄时按新宽度重排；点过「清屏」后，重排不会让已清空的回滚内容重新出现。
- 左侧主机列表第二行空间不足时不再重叠：地址优先保留，延迟 / 系统标签写入悬停提示。

## 升级建议

- 建议 v1.3.0 及更早版本升级。连接、凭据、对话记录、知识库与设置都保存在本机配置目录，升级不会清除。
- 本版本起可以在「设置 → 版本与更新」里检查并安装后续更新（Windows 便携版）。升级到本版本仍请下载安装包覆盖旧的 `rs-shell.exe`；覆盖前请先退出正在运行的 rs-shell。
- 新增的本机操作能力由目录权限控制，默认仍为「仅可查看」。使用「完全权限」前请确认任务可信；「工作区内修改」下本机命令的启动目录是会话工作目录，但其访问范围最终以你逐条审批时看到的命令为准。

## 安装与安全提示

- **Windows**：当前 `rs-shell.exe` 未做代码签名，首次运行若被 SmartScreen 拦截，请按系统提示确认来源后继续。`-cloud` 包内的 Mesa3D DLL 只影响同目录的 `rs-shell.exe`，不要复制到 `C:\Windows\System32`。
- **macOS**：`.app` 使用临时 ad-hoc 签名（无 Developer ID、未公证），首次打开可能提示「无法验证开发者」，请通过「系统设置 → 隐私与安全性」允许；不要关闭系统安全防护或运行来源不明的绕过命令。
- 应用内更新只接受发布附件中与 `SHA256SUMS.txt` 一致的便携包，并只替换当前 `rs-shell.exe`；校验失败会取消更新，不替换程序。
- 代码签名与静态扫描只能降低风险，不能证明安全；生产环境请先在测试主机评估。详见 [SECURITY.md](https://github.com/xyaodu/rs-shell/blob/v1.3.1/SECURITY.md)。

## 验证说明

- 自动化：`cargo test --workspace -j 1` 为 **193 passed / 0 failed / 2 ignored**（忽略项为需要网络或英文界面渲染的审计测试，均已单独运行通过）；`cargo check --workspace --all-targets` 通过。
- 版本检查：以 v1.3.0 对照 GitHub 最新发布 v1.3.1 得到“有更新”，选中 `rs-shell-v1.3.1-windows-x64-portable.zip` 与 `SHA256SUMS.txt`；以 v1.3.1 对照同一发布得到“已是最新”。在本地插桩构建（v1.3.0 代码路径）的「设置 → 版本与更新」中实际点击「检查更新」，核对了请求、状态与按钮布局，并验证了无更新分支的显示逻辑。
- 更新链路：用与发布版相同的 `update` 模块（当前版本按 v1.3.0 比较）走通真实流程：检查到 v1.3.1 → 下载 Windows 便携包 → 用 `SHA256SUMS.txt` 校验 SHA-256 → 解压并写入 `rs-shell.exe.new` → 旧进程退出后由 PowerShell 助手替换桌面的 `rs-shell.exe` 并自动启动。更新后的 exe SHA-256 `d4fabc874e16a625cee785728686411d17e4523bff277216a2ee4cab58779c98` 与 Release 便携包内的 `rs-shell.exe` 完全一致，`.new` 已清理，新进程从 `rs-shell.exe` 启动；随后版本检查返回 `CURRENT=1.3.1 LATEST=1.3.1 HAS_UPDATE=false`。
- 限制：桌面截图通道受限，**“发现新版本”确认弹窗的鼠标点击路径未做人工界面走查**（对应状态机分支与按钮由代码审查及版本检查覆盖）；**macOS 安装包尚未在实体 Mac 上做人工界面走查**。
- 发布资产：Windows 便携包、`-cloud` 包与 macOS zip 已下载并复算 SHA-256，与 `SHA256SUMS.txt` 一致；macOS DMG 因下载源 TLS 超时未能在本机复算（哈希由 Release 工作流生成）。
- 本版本由 `main` 上的 `v1.3.1` 标签触发 GitHub Actions：Windows x64（标准包与 `-cloud` 包）在 `windows-latest` 上构建；macOS Universal 在 `macos-15-intel` 上编译 arm64 与 x86_64、运行测试并通过 `lipo` 合成。

## 文档

- [更新日志](https://github.com/xyaodu/rs-shell/blob/v1.3.1/CHANGELOG.md) · [安全策略](https://github.com/xyaodu/rs-shell/blob/v1.3.1/SECURITY.md) · [贡献指南](https://github.com/xyaodu/rs-shell/blob/v1.3.1/CONTRIBUTING.md) · [云主机启动说明](https://github.com/xyaodu/rs-shell/blob/v1.3.1/docs/windows-cloud-startup.md)

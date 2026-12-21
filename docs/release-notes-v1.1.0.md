# rs-shell v1.1.0 — Windows x64 & macOS Universal

`v1.1.0` 为功能版本：重做连接列表与文件夹导航，新增多终端 / Agent 目标选择、SFTP 显示位置与进度、新建连接凭据输入，并补充 Windows 云主机 / RDP 的 Mesa3D 兼容包。延续 v1.0.1 的 `zip` 安全修复。

## 安装包

| 文件 | 平台 | 说明 |
| --- | --- | --- |
| `rs-shell-v1.1.0-windows-x64-portable.zip` | Windows 10 / 11 x64 | 便携版；有正常显卡 / OpenGL 3.x 时使用，解压后直接运行 `rs-shell.exe` |
| `rs-shell-v1.1.0-windows-x64-portable-cloud.zip` | Windows 10 / 11 x64（云主机 / RDP / 无 GPU） | 便携版 + Mesa3D 26.3.2 软件 OpenGL；整个文件夹解压后运行 `rs-shell.exe`，详见 [Windows 云主机启动说明](https://github.com/xyaodu/rs-shell/blob/v1.1.0/docs/windows-cloud-startup.md) |
| `rs-shell-v1.1.0-macos-universal.dmg` | macOS 11 及以上（Apple Silicon 与 Intel） | 磁盘映像，把 `rs-shell.app` 拖入「应用程序」 |
| `rs-shell-v1.1.0-macos-universal.zip` | macOS 11 及以上（Apple Silicon 与 Intel） | `rs-shell.app` 的 zip 压缩包 |

`SHA256SUMS.txt` 覆盖全部四个安装包，下载后可据此校验文件完整性。

## 重点更新

### SFTP 文件体验

- 默认下载目录改为桌面上的 `rs-shell` 文件夹；首次启动自动创建，设置中仍可配置自定义路径。
- 上传 / 下载进度更清晰：传输卡片显示方向、百分比、已传 / 总大小与实时速度；每 64 KiB 更新一次进度。
- SFTP 工具栏新增「显示」切换：`独立文件页` 与 `终端下方` 两种布局可随时互换；`仅 SFTP` 会话保持独立文件页。

### 连接列表与连接编辑

- 连接列表改为左右全高工作区：左侧层级文件夹树（可展开 / 收起子文件夹），右侧整合路径、主机统计、搜索与文件夹操作；空文件夹提供新建连接、导入连接 / 新建子文件夹入口。
- 在选中的文件夹下新建连接会自动带入该文件夹；在「全部」下新建文件夹时可选择上级文件夹，留空即顶层。
- 新建 / 编辑连接新增密码与私钥口令输入（可显示 / 隐藏）；保存时通过本机凭据库（Windows DPAPI / macOS Keychain）加密写入 `secrets.json`，编辑时自动载入已保存凭据，清空字段保存即删除。
- 删除文件夹增加二次确认：不会删除连接；其中的连接和子文件夹会保留并移到上一级，顶层文件夹的内容回到「全部」。

### 多终端与 Agent 目标

- 终端标签右键新增「复制标签」（同一连接再开一个独立终端）、「重新连接」以及「设为 / 取消 Agent 目标」。
- 「目标终端」选择器支持多选、全选已连接、清空选择；选中 1～2 台时直接显示 `T01 / T02`；有已连接终端未选择时给出提示。
- 在任务运行期间目标选择保持锁定；同时选中多台但请求没有指明目标时，Agent 会先列出候选并向用户确认，不会自行挑一台。
- 关闭终端标签会自动从所有对话的 Agent 目标中移除，无需手动清空；断线但未关闭的标签会保留以便重连。

### Windows 云主机 / RDP 启动兼容

- 新增带 Mesa3D 26.3.2（llvmpipe 软件 OpenGL）的 `-cloud` 便携包：`opengl32.dll`、`libgallium_wgl.dll`、`dxil.dll` 与 `rs-shell.exe` 同目录。
- 启动失败时弹出错误提示并写入 `startup-error.log`（位于 `%APPDATA%\rs-shell\`），不再静默退出。
- 完整原因与使用方式见 [Windows 云主机 / RDP 启动说明](https://github.com/xyaodu/rs-shell/blob/v1.1.0/docs/windows-cloud-startup.md)。

### 修复

- 模型设置：获取模型列表后，勾选模型会设为当前模型并填入上方「模型」输入框；「全部选择」时若当前默认模型不在列表中，会切换到列表第一项。
- Agent 工具卡片：从历史会话恢复的已完成工具不再用启动时间兜底显示并持续“读秒”；只显示当次真实测量的耗时。
- 关闭终端标签后 Agent 目标选择会立即刷新。

## 升级建议

建议所有 v1.0.x 用户升级。v1.0.0 内置的 `zip` 2.6.1 存在已知漏洞，请使用 v1.0.2 或更高的版本；v1.1.0 包含其修复。原有连接、凭据与对话记录保存在本机配置目录，升级不会清除。没有独立 GPU、仅通过 RDP 访问的 Windows 云主机请下载 `-cloud` 包。

## 安装与安全提示

- **Windows**：当前 `rs-shell.exe` 未做代码签名，首次运行若被 SmartScreen 拦截，请按系统提示确认来源后继续。`-cloud` 包内的 Mesa3D DLL 只影响与其同目录的 `rs-shell.exe`，不要复制到 `C:\Windows\System32`。
- **macOS**：`.app` 使用临时 ad-hoc 签名（无 Developer ID、未公证），首次打开可能提示「无法验证开发者」，请通过「系统设置 → 隐私与安全性」允许。请勿关闭系统安全防护，也不要运行来源不明的命令绕过警告。
- 代码签名与静态扫描只能降低风险，不能证明安全；生产环境请先在测试主机评估。详见 [SECURITY.md](https://github.com/xyaodu/rs-shell/blob/v1.1.0/SECURITY.md)。

## 验证说明

- 本版本由 `main` 上的 `v1.1.0` 标签触发 GitHub Actions：Windows x64（标准包与 `-cloud` 包）在 `windows-latest` 上构建，macOS Universal 在 `macos-15-intel` 上编译 arm64 与 x86_64 后以 `lipo` 合成，并运行原生 runner 测试。
- Windows 标准 ZIP 内含 `rs-shell.exe`、README、CHANGELOG 与两份许可证；`-cloud` ZIP 另含 Mesa3D 运行所需 DLL、启动说明、Mesa 许可证摘要与来源声明；macOS `.app` 同时包含两份许可证文本。
- 四个安装包的 SHA-256 见 Release 资产 `SHA256SUMS.txt`，下载后可直接复核。
- 主体改动在 Windows 调试构建与自动化测试中核对；Mesa3D `-cloud` 包已做模块加载验证；macOS 安装包由 macOS runner 自动测试，**尚未在实体 Mac 上人工界面走查**。

## 文档

- [更新日志](https://github.com/xyaodu/rs-shell/blob/v1.1.0/CHANGELOG.md) · [安全策略](https://github.com/xyaodu/rs-shell/blob/v1.1.0/SECURITY.md) · [贡献指南](https://github.com/xyaodu/rs-shell/blob/v1.1.0/CONTRIBUTING.md) · [云主机启动说明](https://github.com/xyaodu/rs-shell/blob/v1.1.0/docs/windows-cloud-startup.md)

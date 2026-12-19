# rs-shell v1.0.2 — Windows x64 & macOS Universal

`v1.0.2` 为界面与对话行为改进版本（不含新的安全漏洞修复，延续 v1.0.1 的 `zip` 修复）。

## 安装包

| 文件 | 平台 | 说明 |
| --- | --- | --- |
| `rs-shell-v1.0.2-windows-x64-portable.zip` | Windows 10 / 11 x64 | 便携版，解压后直接运行 `rs-shell.exe` |
| `rs-shell-v1.0.2-macos-universal.dmg` | macOS 11 及以上（Apple Silicon 与 Intel） | 磁盘映像，把 `rs-shell.app` 拖入「应用程序」 |
| `rs-shell-v1.0.2-macos-universal.zip` | macOS 11 及以上（Apple Silicon 与 Intel） | `rs-shell.app` 的 zip 压缩包 |

`SHA256SUMS.txt` 覆盖上述全部安装包，下载后可据此校验文件完整性。

## 变更

### 界面

- 短用户消息气泡按文本内容自适应宽度并右对齐（带引用时保持原状）。
- 只读工具卡片默认折叠，点击标题行展开 / 收起（▸ / ▾ 提示）。
- 写工具保持展开，修正其被误标「只读」的问题。

### 对话与工具使用

- 纯问候 / 感谢 / 确认 / 闲聊不再调用任何工具。
- 不再每轮例行调用 `session_info` / `terminal_list`。
- `session_info` 已包含目标终端列表。
- `service-triage` 技能仅在开始排查时调用 `session_info` 确认会话。

## 升级建议

推荐从 v1.0.0 / v1.0.1 升级；v1.0.0 内置的 `zip` 2.6.1 存在已知漏洞，本版本延续 v1.0.1 的修复。

## 安装与安全提示

- **Windows**：当前 `rs-shell.exe` 未做代码签名，首次运行若被 SmartScreen 拦截，请按系统提示确认来源后继续。
- **macOS**：`.app` 使用临时 ad-hoc 签名（无 Developer ID、未公证），首次打开可能提示「无法验证开发者」，请通过「系统设置 → 隐私与安全性」允许。请勿关闭系统安全防护，也不要运行来源不明的命令绕过警告。
- 代码签名与静态扫描只能降低风险，不能证明安全；生产环境请先在测试主机评估。详见 [SECURITY.md](https://github.com/xyaodu/rs-shell/blob/v1.0.2/SECURITY.md)。

## 验证说明

- 本版本由 `main` 上的 `v1.0.2` 标签触发 GitHub Actions：Windows x64 在 `windows-latest` 上构建，macOS Universal 在 `macos-15-intel` 上编译 arm64 与 x86_64 后以 `lipo` 合成，并运行原生 runner 测试。
- Windows ZIP 内含 `rs-shell.exe`、README、CHANGELOG、`LICENSE-MIT` 与 `LICENSE-APACHE`；macOS `.app` 同时包含两份许可证文本。
- 三个安装包的 SHA-256 见 Release 资产 `SHA256SUMS.txt`，下载后可直接复核。
- 界面改动已在调试构建中人工核对：短用户消息气泡按内容收窄并右对齐；只读工具卡片默认折叠、点击标题行可展开。Windows 安装包会用隔离配置实际启动确认；macOS 安装包由 GitHub Actions macOS runner 自动测试，**尚未在实体 Mac 上人工界面走查**。

## 文档

- [更新日志](https://github.com/xyaodu/rs-shell/blob/v1.0.2/CHANGELOG.md) · [安全策略](https://github.com/xyaodu/rs-shell/blob/v1.0.2/SECURITY.md) · [贡献指南](https://github.com/xyaodu/rs-shell/blob/v1.0.2/CONTRIBUTING.md)

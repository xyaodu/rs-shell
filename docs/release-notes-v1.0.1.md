# rs-shell v1.0.1 — Windows x64 & macOS Universal

`v1.0.1` 是 rs-shell 的首个**安全补丁**版本：升级 `zip` 依赖以修复三个已知漏洞，其它功能与 v1.0.0 一致。

## 安装包

| 文件 | 平台 | 说明 |
| --- | --- | --- |
| `rs-shell-v1.0.1-windows-x64-portable.zip` | Windows 10 / 11 x64 | 便携版，解压后直接运行 `rs-shell.exe` |
| `rs-shell-v1.0.1-macos-universal.dmg` | macOS 11 及以上（Apple Silicon 与 Intel） | 磁盘映像，把 `rs-shell.app` 拖入「应用程序」 |
| `rs-shell-v1.0.1-macos-universal.zip` | macOS 11 及以上（Apple Silicon 与 Intel） | `rs-shell.app` 的 zip 压缩包 |

`SHA256SUMS.txt` 覆盖上述全部安装包，下载后可据此校验文件完整性。

## 变更

- **安全修复**：`zip` 依赖从 2.6.1 升级到 9.10.0，修复三个已知漏洞：
  - `GHSA-m665-v7pm-7grj`（critical，zip cloaking / 任意文件写）
  - `GHSA-q7v9-x93c-xqv3`（high，symlink target OOM / abort）
  - `GHSA-8hxf-qr8p-62x4`（medium，premature EOF 时 AES HMAC bypass）
- **影响范围**：技能导入的 ZIP 解析受上述漏洞影响。
- **新增 Dependabot 配置**：自动接收依赖安全更新。

## 升级建议

v1.0.0 用户请升级到 v1.0.1 或更高版本；v1.0.0 内置的 `zip` 2.6.1 存在上述已知漏洞。

## 安装与安全提示

- **Windows**：当前 `rs-shell.exe` 未做代码签名，首次运行若被 SmartScreen 拦截，请按系统提示确认来源后继续。
- **macOS**：`.app` 使用临时 ad-hoc 签名（无 Developer ID、未公证），首次打开可能提示「无法验证开发者」，请通过「系统设置 → 隐私与安全性」允许。请勿关闭系统安全防护，也不要运行来源不明的命令绕过警告。
- 代码签名与静态扫描只能降低风险，不能证明安全；生产环境请先在测试主机评估。详见 [SECURITY.md](https://github.com/xyaodu/rs-shell/blob/v1.0.1/SECURITY.md)。

## 验证说明

- 本版本由 `main` 上的 `v1.0.1` 标签触发 GitHub Actions：Windows x64 在 `windows-latest` 上构建，macOS Universal 在 `macos-15-intel` 上编译 arm64 与 x86_64 后以 `lipo` 合成，并运行原生 runner 测试。
- Windows ZIP 内含 `rs-shell.exe`、README、CHANGELOG、`LICENSE-MIT` 与 `LICENSE-APACHE`；macOS `.app` 同时包含两份许可证文本。
- 三个安装包的 SHA-256 见 Release 资产 `SHA256SUMS.txt`，下载后可直接复核。
- Windows 安装包会用隔离配置实际启动确认；macOS 安装包由 GitHub Actions macOS runner 自动测试，**尚未在实体 Mac 上人工界面走查**；Apple Silicon 切片以编译与 `lipo` 合成为准。

## 文档

- [更新日志](https://github.com/xyaodu/rs-shell/blob/v1.0.1/CHANGELOG.md) · [安全策略](https://github.com/xyaodu/rs-shell/blob/v1.0.1/SECURITY.md) · [贡献指南](https://github.com/xyaodu/rs-shell/blob/v1.0.1/CONTRIBUTING.md)

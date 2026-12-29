# rs-shell v1.4.1 — Windows x64 & macOS Universal

`v1.4.1` 是 v1.4.0 之后的增强与修复版本：新增并在设置中重写了连接器（MCP + Skill）配置体验，支持标准 `mcpServers` JSON、远程 Streamable HTTP 与本地 `stdio` 命令三种接入方式及异步连接测试，同时紧凑化终端标签栏与顶部栏，并修复了 Windows 下的 MCP 错误编码与多行粘贴显示问题。

## 安装包

| 文件 | 平台 | 说明 |
| --- | --- | --- |
| `rs-shell-v1.4.1-windows-x64-portable.zip` | Windows 10 / 11 x64 | 便携版；有正常显卡 / OpenGL 3.x 时使用，解压后直接运行 `rs-shell.exe` |
| `rs-shell-v1.4.1-windows-x64-portable-cloud.zip` | Windows 10 / 11 x64（云主机 / RDP / 无 GPU） | 便携版 + Mesa3D 26.3.2 软件 OpenGL；整个文件夹解压后运行 `rs-shell.exe`，详见 [Windows 云主机启动说明](https://github.com/xyaodu/rs-shell/blob/v1.4.1/docs/windows-cloud-startup.md) |
| `rs-shell-v1.4.1-macos-universal.dmg` | macOS 11 及以上（Apple Silicon 与 Intel） | 磁盘映像，把 `rs-shell.app` 拖入「应用程序」 |
| `rs-shell-v1.4.1-macos-universal.zip` | macOS 11 及以上（Apple Silicon 与 Intel） | `rs-shell.app` 的 zip 压缩包 |

`SHA256SUMS.txt` 覆盖全部四个安装包；Windows 应用内更新（设置 → 版本与更新）同样用这份文件校验下载的便携包。

## 重点更新

### 连接器（MCP + Skill）

- 设置页新增并重写「连接器」分组，并在对话头部提供按会话持久化的连接器多选器。
- **绑定技能改为下拉多选**：内置搜索框、`全选` / `清空` 与可滚动列表，避免技能增多时页面拥挤；触发按钮展示简洁摘要，悬停可查看完整已选技能列表。
- **支持纯 MCP 模式**：允许不绑定任何技能直接使用 MCP 工具（标签显示 `仅 MCP`）。
- **大尺寸多行 MCP 配置框**：支持标准 `mcpServers` JSON（`url` / `serverUrl` / `httpUrl` + `headers`，以及 `command` + `args` + `env`）、远程 Streamable HTTP URL（`http://` / `https://`）与本地 `stdio` 启动命令；粘贴时自动规范化 CRLF 为 LF，避免出现方框乱码。
- **连接测试与工具预览**：新增 `粘贴`、`复制` 与异步 `测试连接` 按钮，执行 `initialize` → `notifications/initialized` → `tools/list`，显示耗时、服务端名称/版本与工具数量，支持展开查看工具列表。
- HTTP MCP 客户端在独立线程与 `tokio` 运行时中运行，支持 `Mcp-Session-Id`、普通 JSON 与 `text/event-stream` SSE 响应；报错不回显 `headers` / `env` 敏感值；工具结果按不可信外部数据包裹。

### 界面与交互

- AI 回复中的命令以深色代码块展示，支持一键复制。
- 终端标签栏与顶部栏进一步紧凑化。
- 新标签 `+` 按钮改为直接打开已保存连接列表。
- 设置页点击「保存并应用」后保持停留在当前页面，并保留命令未变连接器的 MCP 测试结果。

### 修复

- 修复 Windows 中文环境下 `cmd.exe /C` 启动 MCP 失败时 GBK/CP936 `stderr` 乱码问题；单行错误提示折叠换行，悬停可查看完整原文。
- Windows 下启动 MCP 子进程时设置 `CREATE_NO_WINDOW`，避免闪烁控制台窗口。
- 修复在单行输入框粘贴多行 JSON 时换行符显示为方框 `□` 的问题。

---

# rs-shell v1.4.1 — English Summary

`v1.4.1` builds on v1.4.0 with Connectors (MCP + Skill), a redesigned connector editor supporting standard `mcpServers` JSON, remote Streamable HTTP URLs, and local `stdio` commands, plus compact tab chrome and Windows encoding fixes.

## Highlights

- **Connectors (MCP + Skill)**: new Connectors settings section and per-conversation picker in the chat header.
- **Searchable skill dropdown**: multi-select dropdown with search, select all, clear, and scrollable list; supports MCP-only connectors with no bound skills (`MCP only`).
- **Multi-format MCP client**: large scrollable monospace config editor accepting standard `mcpServers` JSON (`url` + `headers` or `command` + `args` + `env`), remote Streamable HTTP URLs, and local `stdio` commands. Includes Paste, Copy, async Test connection (`initialize` + `tools/list`), and expandable tool preview.
- **HTTP & security**: Streamable HTTP runs on a dedicated worker thread / `tokio` runtime supporting `Mcp-Session-Id`, JSON, and SSE responses. Error messages omit `headers` / `env` values, and MCP tool outputs are wrapped as untrusted data.
- **UI polish**: compact terminal tab strip and header chrome, saved connections picker on the `+` button, dark copyable command blocks in AI replies, and staying in Settings after Save & apply.
- **Windows fixes**: decodes non-UTF-8 (GBK/CP936) stderr output when spawning MCP commands, normalizes CRLF on paste, and sets `CREATE_NO_WINDOW` on child processes.

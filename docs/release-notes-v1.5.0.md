# rs-shell v1.5.0 — Windows x64 & macOS Universal

`v1.5.0` 是 v1.4.1 之后的功能版本：连接器改为先选类型再配置（MCP+Skill / 仅 MCP / API+Skill / 仅 API），新增 Kubernetes、Prometheus、Loki、Tempo 四个只读云原生 API 连接器与四个独立查询技能，Agent 支持多选连接器自动挂载；同时完成全页面 UI 精细化、图标重绘与刻度统一，并新增 Agent 上下文清理开关。

## 安装包

| 文件 | 平台 | 说明 |
| --- | --- | --- |
| `rs-shell-v1.5.0-windows-x64-portable.zip` | Windows 10 / 11 x64 | 便携版；有正常显卡 / OpenGL 3.x 时使用，解压后直接运行 `rs-shell.exe` |
| `rs-shell-v1.5.0-windows-x64-portable-cloud.zip` | Windows 10 / 11 x64（云主机 / RDP / 无 GPU） | 便携版 + Mesa3D 26.3.2 软件 OpenGL；整个文件夹解压后运行 `rs-shell.exe`，详见 [Windows 云主机启动说明](https://github.com/xyaodu/rs-shell/blob/v1.5.0/docs/windows-cloud-startup.md) |
| `rs-shell-v1.5.0-macos-universal.dmg` | macOS 11 及以上（Apple Silicon 与 Intel） | 磁盘映像，把 `rs-shell.app` 拖入「应用程序」 |
| `rs-shell-v1.5.0-macos-universal.zip` | macOS 11 及以上（Apple Silicon 与 Intel） | `rs-shell.app` 的 zip 压缩包 |

`SHA256SUMS.txt` 覆盖全部四个安装包；Windows 应用内更新（设置 → 版本与更新）同样用这份文件校验下载的便携包。

## 重点更新

### 连接器类型与云原生 API

- **添加连接器先选类型**：MCP+Skill / 仅 MCP / API+Skill / 仅 API；不选 Skill 时不显示绑定技能界面。旧连接器数据兼容加载。
- **API 连接器首批支持**：Kubernetes（Pod/Deployment/Service/Node/Namespace/Events 列表与详情、Pod 日志尾部）、Prometheus（即时/区间查询、告警、目标）、Loki（区间日志查询、标签与标签值）、Tempo（链路搜索、按 ID 查链路、标签）。
- **只读与安全边界**：API 工具全部为固定 GET 端点，模型参数逐项校验/编码，Secret 类资源不开放；凭据加密存本机、不写配置文件；工具结果按不可信外部数据包裹。终端命令逐条审批体系不变。
- **配置与测试**：地址、认证（无 / Bearer Token / Basic）、默认命名空间（Kubernetes）、超时、CA 证书路径、TLS 跳过校验（默认关）；「测试连接」显示版本/ready 与工具数。
- **Agent 多选挂载**：对话中可多选连接器（MCP/API 混合），选中自动挂载工具，Agent 按需调用；未选中不启动、不挂载。

### 内置技能

- service / disk / network / nginx / docker 五个排查技能大幅补全（触发条件、工作原则、分步排查、故障模式、修复分级、验证与安全边界）。
- 新增四个独立查询技能：`prometheus-query`、`loki-query`、`tempo-query`、`cloud-native-query`，分别对应一种 API 连接器。

### 界面与交互

- 全页面 UI 精细化：连接器卡片响应式、弹窗随屏收窄可滚动、列表滚动区按剩余高度、空状态统一、窄窗口溢出修复。
- 图标全应用重绘：统一线宽与圆角接头，左侧菜单图标重做，修复「产出文件」与「设置」共用图标。
- 字号与按钮高度刻度统一；英文模式补齐未译 UI 词条。
- 新增「取消选中/关闭目标终端时清理 Agent 上下文」开关（设置 → Agent 与技能），默认开启保持原行为；关闭后保留上下文并注入目标核对提醒。

---

# rs-shell v1.5.0 — English Summary

`v1.5.0` adds typed connector creation (MCP+Skill / MCP only / API+Skill / API only), read-only Kubernetes, Prometheus, Loki, and Tempo API connectors with four separate query skills, multi-select connector mounting for the agent, a full UI refinement pass with redrawn icons, and a toggle for clearing agent context when deselecting the target terminal.

## Highlights

- **Typed connectors**: the skill binding UI only appears when a skill is part of the chosen type; existing connector data keeps loading.
- **Cloud-native API connectors**: fixed read-only GET endpoints with validated parameters, no Secret access, credentials encrypted locally, results wrapped as untrusted data. Terminal command approval is unchanged.
- **Multi-select mounting**: select several MCP/API connectors in a conversation; tools mount automatically and the agent calls them as needed.
- **Skills**: five triage skills greatly expanded; new `prometheus-query`, `loki-query`, `tempo-query`, and `cloud-native-query` skills.
- **UI**: responsive cards/modals/scroll areas, redrawn icons with unified stroke weight, unified type/control scales, completed English strings, and the agent context-clear toggle (default preserves prior behavior).

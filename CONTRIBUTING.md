# 贡献指南

感谢你愿意改进 rs-shell。无论是修复缺陷、补充测试、完善文档还是提出界面建议，都欢迎参与。

## 开始之前

- 仓库默认分支为 `main`（稳定发布分支），日常开发请切换到 `dev` 集成分支。请从最新的 `dev` 创建功能分支，并以 `dev` 为目标分支发起 Pull Request。
- **外部贡献者请先 Fork**：在自己的 fork 里新建功能分支，再向本仓库的 `dev` 分支提交 PR；不要向 `main` 提 PR，也不要直接在本仓库 `dev` 上改。详细步骤见下方「外部贡献者（没有本仓库写权限）」。
- `main` 只接受本仓库 `dev` → `main` 的合并，禁止直接提交到 `main`；`main` 仅由仓库所有者 `xyaodu` 合并与发布。
- 提交前请先搜索已有 Issue，避免重复报告；新功能建议请先说明使用场景、预期行为和替代方案。
- 不要在 Issue、PR、日志、截图或测试夹具中粘贴真实密码、私钥、访问令牌、API Key 或未脱敏的生产主机信息。
- 安全问题不要通过公开 Issue 披露，请先阅读 [SECURITY.md](SECURITY.md)。

## 开发流程

以下流程适用于有本仓库写权限的维护者；外部贡献者请使用下一节 Fork 流程。

1. 从最新的 `dev` 创建功能分支：

   ```powershell
   git switch dev
   git pull --ff-only
   git switch -c feat/short-description
   ```

2. 完成修改并补充相应测试或文档。
3. 在本地运行格式化、检查和测试：

   ```powershell
   cargo fmt --all -- --check
   cargo check -p rs-shell --tests -j 4
   cargo test -p rs-shell-core -j 1
   cargo test -p rs-shell -j 1
   ```

4. 使用清晰的提交信息，例如 `feat: ...`、`fix: ...`、`docs: ...`、`refactor: ...`、`test: ...`。
5. 推送功能分支并创建面向 `dev` 的 Pull Request。

### 外部贡献者（没有本仓库写权限）

外部贡献者不需要本仓库的写权限，也不需要把分支建在本仓库里；请按以下流程：

1. 在 GitHub 上 **Fork** `xyaodu/rs-shell` 到你自己的账号。
2. 在 fork 中基于最新的 `upstream/dev` 创建功能分支（例如 `feat/short-description`），完成修改并推送到自己的 fork。
3. 向本仓库的 **`dev`** 分支发起 Pull Request：base 为 `xyaodu/rs-shell:dev`，head 为你 fork 的功能分支。
4. **不要向 `main` 提 PR**，也不要把 fork 的 `main` 当作目标。`main` 只接受本仓库 `dev` → `main` 的合并，branch-policy 会拒绝 fork 或其他源分支；指向 `main` 的外部 PR 无法通过 required check。
5. 维护者 review 后会在 `dev` 上合并你的 PR；发布时由仓库所有者在确认后另做 `dev` → `main` 和版本标签。请勿直接要求写权限。

## 分支与发版

- 版本号遵循 [Semantic Versioning](https://semver.org/lang/zh-CN/)，当前版本为 **1.0.2**（见根目录 `Cargo.toml` 的 `workspace.package.version`）。
- 发版准备在 `dev` 分支进行：更新 `Cargo.toml` 版本号、`CHANGELOG.md` 与 `docs/release-notes-*.md`，然后创建 `dev` → `main` 的 Pull Request。
- 合并到 `main` 后，在 `main` 上打 `vX.Y.Z` 标签（如 `v1.0.0`）并推送，由 `.github/workflows/release.yml` 触发构建、测试与 GitHub Release；`dev` 分支本身不发布正式包。
- **合并与发版须等用户当次明确指示**：日常修改只提交并推送到 `dev`；只有用户明确要求时才合并 `dev` → `main`，且只有用户明确要求发版时才创建/推送版本标签。不要因为改动完成就自动合并或发版。
- `main` 已启用服务端分支保护：要求通过 PR 合并、必须通过 `Require dev -> main (same repo)` 状态检查且分支保持最新、管理员同样适用、禁止 force push 与删除。CI 的 branch-policy 检查要求合入 `main` 的 PR 源分支必须是 `dev`，并在 main push 时校验合并提交来自 `dev`；发布 job 再校验 tag 位于 `main` 历史中。

## Pull Request 检查清单

- [ ] 改动聚焦，不包含无关格式化或无关重构。
- [ ] 新增或修复的行为有测试、手动验证步骤或明确说明未验证范围。
- [ ] 已运行相关测试，并在 PR 中写明环境、命令与结果。
- [ ] 界面改动附上修改前后的截图或录屏；不要包含真实主机地址或凭据。
- [ ] 权限、审批、技能扫描、知识库、凭据或网络代理相关改动说明安全影响。
- [ ] 更新了相关文档，包括 README、CHANGELOG、详细指南或配置说明。
- [ ] 面向用户的功能或安装方式变更时，请同步更新简体中文 README 与英文 README。
- [ ] 保持对外品牌、Rust 包名、配置目录与环境变量统一使用 `rs-shell` / `rs-shell` / `RS_SHELL_*` 命名，不重新引入旧标识。

## 代码与文档约定

- UI 文本与新增文档默认使用简体中文；代码标识符、Rust 类型与命令使用英文。
- 根目录 `README.md` 是简体中文主文档，`README.en.md` 是英文版本；不再维护其他语言翻译。两者不一致时，以中文主文档和实际代码为准。
- 权限判断必须在 Rust 或 UI 侧执行，不能只依靠提示词、模型输出或外部文档约束。
- 新功能不得把密码、私钥口令、API Key 或认证令牌写入配置文件、日志、文档或截图。
- 对外文案只客观描述当前版本已实现的功能与边界，不写关于产品离线性、缺少账号或云服务的绝对化宣传口号，也不对后续账号体系与平台服务作否定性承诺；完整约束见 [AGENTS.md](AGENTS.md) 的「对外文案约束」。
- 界面、帮助、关于页和文档不提及特定第三方工具的名称、来源或对比关系，交互说明只描述 rs-shell 自身。
- 对涉及外部内容（远端终端输出、Skill、知识库片段、模型输出）的功能，遵循项目根目录 [AGENTS.md](AGENTS.md) 中的安全边界。
- 文档截图放入 `docs/images/` 下，引用时使用相对路径。

## 提交许可

除非你明确声明，否则你提交到本仓库的贡献将按 [MIT](LICENSE-MIT) 或 [Apache-2.0](LICENSE-APACHE) 双许可（由贡献者任选其一）授权。提交贡献前请确认你同意该许可证条款。

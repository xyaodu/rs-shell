<p align="center">
  <b>English</b> ·
  <a href="README.md">简体中文</a>
</p>

<h1 align="center">rs-shell</h1>

<p align="center"><b>A pure-Rust SSH / SFTP workbench with a built-in, auditable AI Agent</b></p>

<p align="center">
  <a href="CHANGELOG.md"><img src="https://img.shields.io/badge/version-1.5.0-blue.svg" alt="version"></a>
  <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/Rust-2021-orange.svg?logo=rust" alt="Rust"></a>
  <a href="LICENSE-MIT"><img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg" alt="license"></a>
  <img src="https://img.shields.io/badge/platform-Windows%20x64%20%2F%20macOS%20Universal-lightgrey.svg" alt="platform">
</p>

<p align="center">
  <img src="docs/images/screenshots/rs-shell-home-en.png" alt="rs-shell main window" width="820">
</p>

rs-shell is a desktop SSH / SFTP workbench written from the protocol stack to the interface in Rust. It puts an auditable AI Agent in the same process and the same terminal workflow: choose target terminals → the model reads → you approve → it executes → it reads back results → it produces previewable documents.

There is no browser engine and no Node.js child process. SSH is driven by `russh`, the terminal is parsed by `vt100` and drawn with `egui`, the window uses `eframe`, and async work runs on `tokio`.

## Why rs-shell

### 1. A pure-Rust native build

- **One language from protocol to interface**: `russh` / `russh-sftp` + `vt100` + `tokio` + `eframe/egui`. Window, terminal, Agent and approvals share one Rust process.
- **No bundled Chromium or Node.js runtime**: the standard Windows build is a portable zip with a single `rs-shell.exe`; macOS gets a Universal `.app` (Apple Silicon + Intel).
- **Direct, reproducible build**: the workspace contains only `crates/app`, `crates/core` and `crates/dpapi`; `cargo build --release -p rs-shell` produces the desktop app.
- **Continuous automated checks**: Rust unit / behaviour tests cover the core and UI, plus mock-LLM regression tests; CI runs on Windows, macOS and Ubuntu.

### 2. A download size that is a fraction of common Electron terminals

This table compares **Windows download-package size only**, from each project's GitHub Releases (2026-12-25):

| Terminal | Windows download size | How much smaller rs-shell is |
| --- | ---: | ---: |
| **rs-shell v1.3.2** (x64 portable zip) | **3.7 MB** | baseline |
| [WezTerm](https://github.com/wez/wezterm/releases) (Windows zip) | 66.2 MB | about **18× smaller** |
| [Tabby](https://github.com/Eugeny/tabby/releases) (x64 installer) | 169.7 MB | about **45× smaller** |

Scope: this is download-package size, not startup time, memory use or a performance benchmark. Tabby's figure is an installer, WezTerm's is a zip, and rs-shell is a portable zip; packaging and feature scope differ. The ratio illustrates the size effect of carrying no browser or Node runtime. See the [latest Release](https://github.com/xyaodu/rs-shell/releases/latest) for the actual v1.4.0 assets.

### 3. The Agent works in the terminals you choose

- **Controlled target terminals**: the Agent header selects one or more connected terminals. Unchecked terminals are invisible to the Agent; a new conversation does not silently pick a terminal, and the target is locked while a turn runs.
- **Multiple model providers**: manage DeepSeek / GLM / Kimi or custom OpenAI-compatible providers in Settings. Each has its own models, context budget and API key; the composer groups the model picker by provider.
- **A complete workflow**: streamed replies, collapsible thinking and tool details, context compaction, context / cache-hit / output-rate tooltips, clickable artifact names in replies, and a Markdown artifact preview on the right.
- **Context and execution state**: provider-reported prompt / completion / total tokens; terminal execution can verify echo changes, prompt return and exit status.

### 4. Permissions are enforced by Rust and the UI, not by prompts

- **Terminal permission**: view-only by default, with read-only command allowlist, per-action approval and full-access tiers. Every executable command opens a centered modal with parsed command, write effect, expected result and risk before it can run.
- **Directory permission**: view-only / workspace-write / full-access separately gate local files and PowerShell; workspace writes and commands still enter per-action approval.
- **Optional capabilities start off**: the exit-code sentinel (POSIX shell only) and local-knowledge `knowledge_search` require explicit opt-in; knowledge excerpts are treated as untrusted input.
- **Credentials and skills**: API keys are encrypted with Windows DPAPI / macOS Keychain and isolated per provider; imported skills are quarantined, statically scanned and confirmed before enabling. Corrupt approval logs are backed up, and expired approvals are cancelled automatically.

### 5. Everyday operations in one window

- SSH tabs, split view, OSC 7 working directories, terminal search, scrollback, font / UI zoom.
- SFTP folder tree, drag-and-drop upload, downloads to a default folder with live size, speed and progress.
- Local knowledge base (allowlisted folders, offline lexical index, line references), categorised skill centre, recent tasks, approval log and artifact preview.
- Instant Simplified Chinese / English switching; light and dark themes; Windows x64 and macOS Universal releases.

## What's new in v1.5.0

- **Typed connector creation**: pick MCP+Skill, MCP only, API+Skill, or API only when adding a connector; the skill binding UI only appears when a skill is part of the type.
- **Cloud-native API connectors**: read-only Kubernetes, Prometheus, Loki, and Tempo connectors with config forms, connection test, and agent tools; credentials are encrypted locally and never written to the config file.
- **Multi-select mounting**: select several connectors (MCP/API mixed) in a conversation; their tools mount automatically and the agent calls them as needed.
- **Richer built-in skills**: the five triage skills are greatly expanded, plus four separate query skills for Prometheus, Loki, Tempo, and cloud-native APIs.
- **Full UI refinement**: all icons redrawn, unified type/control scales, responsive modals and scroll areas, and a new toggle for clearing agent context when deselecting the target terminal (default keeps prior behavior).

Read the [v1.5.0 release notes](docs/release-notes-v1.5.0.md) and [CHANGELOG](CHANGELOG.md) for details.

## Quick Start

Download the package for your platform from [Releases](https://github.com/xyaodu/rs-shell/releases/latest), or build from source:

```sh
git clone https://github.com/xyaodu/rs-shell.git
cd rs-shell

cargo test --workspace -j 1          # workspace tests
cargo build --release -p rs-shell -j 1
```

Run: Windows `.\target\release\rs-shell.exe`, macOS `./target/release/rs-shell`.

> **Windows**: 10/11 x64 + stable Rust (verified on 1.100.1); GNU targets need `gcc` and `dlltool` on `PATH`. The `.\scripts\cargo.ps1` wrapper auto-detects Rust / MinGW paths.
>
> **Windows VM / RDP**: if double-clicking `rs-shell.exe` does nothing, the session usually lacks a sufficient OpenGL version. Use the Windows `-cloud` package (bundled Mesa3D software OpenGL); see [Windows cloud-host / RDP startup notes](docs/windows-cloud-startup.md).
>
> **macOS**: download the `.dmg` / `.zip`. It is ad-hoc signed and not notarized; on first launch, if the system blocks it, allow it in "System Settings → Privacy & Security".

## Quick Tips

- **Start a conversation**: add a model provider in Settings and test the connection; pick target terminals in the Agent header, then choose the model and permissions in the composer. Enter sends, Ctrl+Enter inserts a newline.
- **Artifacts**: deployment documents / runbooks written by the Agent through `write_artifact` appear in the right preview column. Open or collapse it from **Artifacts** in the left rail; the preview follows the active conversation. `.md` renders as Markdown; `.txt` stays monospaced.
- **Approvals and skills**: terminal commands are approved one at a time; `Esc` or closing rejects. Imported skills are quarantined, statically scanned, confirmed by you, and only then enabled.
- **Language and layout**: switch Simplified Chinese / English instantly. Below 1440 px the artifact preview uses the right slot and returns to the Agent when collapsed. Release notes are bilingual.

## Security and Data

- Permissions are enforced by Rust / the UI, not by prompts; static scanning can reduce risk but cannot prove safety. See [SECURITY.md](SECURITY.md).
- Local configuration: Windows `%APPDATA%\rs-shell\config.json`, macOS `~/Library/Application Support/rs-shell/config.json`; approval records in `approvals.json`.
- Credentials: on Windows encrypted with DPAPI into `secrets.json`; on macOS stored in the system Keychain, with `secrets.json` keeping only a random index into the entries.
- Downloads: SFTP downloads go to the desktop `rs-shell` folder by default; change it in Settings → Window & layout → SFTP & layout → Download folder; leave empty to restore the default.
- Upgrade compatibility: `RS_SHELL_CONFIG_DIR` / `RS_SHELL_AI_KEY` keep their names; legacy configuration migrates to the multi-provider model list on first launch.

## Development & Contributing

- Bug fixes, tests, docs and UI suggestions are welcome. Development environment: stable Rust (verified on 1.100.1); Windows 10/11 x64 or macOS 11+.
- Project layout: `crates/core` covers SSH/SFTP, the Agent, skills and the knowledge base; `crates/app` is the egui desktop UI; `crates/dpapi` wraps Windows DPAPI / macOS Keychain.
- Before submitting run `cargo fmt --all -- --check`, `cargo check --workspace --tests`, and `cargo test --workspace`. UI changes should include screenshots from an isolated config with no real hosts, accounts or credentials.
- Branch model: `dev` is the integration branch and `main` the stable release branch (only `dev` → `main` merges); pushing a `vX.Y.Z` tag triggers the Release. Suggested commit prefixes: `feat:`, `fix:`, `docs:`, `test:`.
- For security-sensitive changes read [SECURITY.md](SECURITY.md) and [AGENTS.md](AGENTS.md) first. Full workflow, conventions and contribution licensing are in [CONTRIBUTING.md](CONTRIBUTING.md).

## Documentation and License

- [Changelog](CHANGELOG.md) · [v1.5.0 release notes](docs/release-notes-v1.5.0.md) · [Contributing](CONTRIBUTING.md) · [Security policy](SECURITY.md)
- License: dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.

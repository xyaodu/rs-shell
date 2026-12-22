<p align="center">
  <b>English</b> ·
  <a href="README.md">简体中文</a>
</p>

<h1 align="center">rs-shell</h1>

<p align="center"><b>Pure-Rust native SSH / SFTP terminal · native, auditable AI Agent</b></p>

<p align="center">
  <a href="CHANGELOG.md"><img src="https://img.shields.io/badge/version-1.3.0-blue.svg" alt="version"></a>
  <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/Rust-2021-orange.svg?logo=rust" alt="Rust"></a>
  <a href="LICENSE-MIT"><img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg" alt="license"></a>
  <img src="https://img.shields.io/badge/platform-Windows%20x64%20%2F%20macOS%20Universal-lightgrey.svg" alt="platform">
</p>

<p align="center">
  <img src="docs/images/screenshots/rs-shell-home-en.png" alt="rs-shell main window" width="820">
</p>

rs-shell is a desktop SSH / SFTP terminal and operations workbench written from scratch in Rust. SSH sessions are driven by `russh`, the terminal is parsed by `vt100` and natively rendered with `egui`, and the embedded AI Agent runs in the same process — reading, analyzing, getting your approval, executing, and reading back against the very SSH terminal you are using.

Starting with v1.3.0, the interface ships a dark-first **Graphite workbench**: a resizable host folder tree, two-line terminal tabs with OSC 7 working directories, collapsible Agent tool cards, an artifact preview that follows the current conversation and renders Markdown, and a redesigned layout for lists and tables in AI replies. SSH / SFTP, Agent, approval, credential, and knowledge-base behavior is unchanged.

## Highlights

- **🦀 Rust-native**: `russh` + `russh-sftp` + `vt100` + `tokio` + `eframe/egui` — a fully native implementation from the protocol stack to the interface, carrying no browser engine or Node.js runtime.
- **🤖 The Agent lives in the terminal**: OpenAI-compatible, tool calling, streaming output, context compaction; commands actually go into the SSH terminal you selected.
- **🔐 Permissions enforced in Rust / the UI**: per-action approval, high-risk skills quarantined, credentials encrypted with Windows DPAPI / macOS Keychain.
- **📁 SFTP file transfer**: tree browsing, drag-and-drop uploads, downloads to the default folder, with live upload/download percentage, size, and speed.
- **🎨 Graphite workbench**: dark-first with a light theme; the host rail follows real folder nesting with search, favorites, and scrolling; model and permission controls stay in the composer, and artifacts open per conversation from the left rail.
- **📦 Dual-platform distribution**: a Windows x64 portable zip plus a macOS Universal `.app` (Apple Silicon + Intel, arm64 + x86_64).

## Quick Start

Download the installer for your platform from [Releases](https://github.com/xyaodu/rs-shell/releases/latest), or build from source:

```sh
git clone https://github.com/xyaodu/rs-shell.git
cd rs-shell

cargo test --workspace -j 1          # run all tests
cargo build --release -p rs-shell -j 1
```

After building, run: Windows `.\target\release\rs-shell.exe`, macOS `./target/release/rs-shell`.

> **Windows**: 10/11 x64 + a stable Rust toolchain (verified on 1.100.1); GNU targets need `gcc` and `dlltool` on `PATH`. The `.\scripts\cargo.ps1` wrapper auto-detects the Rust / MinGW paths.
>
> **Windows VM / RDP**: if double-clicking `rs-shell.exe` does nothing, the VM or remote session usually lacks a sufficient OpenGL version; use the Windows `-cloud` package from Releases (bundled Mesa3D software OpenGL). See [Windows cloud-host / RDP startup notes](docs/windows-cloud-startup.md).
>
> **macOS**: download the `.dmg` / `.zip` package. It is ad-hoc signed and not notarized; on first launch, if the system blocks it, allow it in "System Settings → Privacy & Security".

## Quick Tips

- **Model**: fill in Base URL / model / API Key in Settings, or "Fetch Models" to pull and multi-select / select all; the model menu at the bottom of the AI panel switches models, context budget, and reasoning effort.
- **Layout**: the left rail holds the host folder tree and navigation (Workbench, Connections, Knowledge base, Skill Center, Approval log, Recent tasks, Artifacts, Settings); the right side is the Agent panel. The model selector is fixed in the composer and shows the current model name; terminal and directory permissions also live in the composer. Below 1440 px, the artifact preview takes the right slot and returns to the Agent panel when collapsed.
- **Artifacts**: documents written by the Agent through `write_artifact` appear in the right preview panel. Open or collapse it from **Artifacts** in the left rail; the list and preview follow the current conversation. `.md` files render as Markdown (headings, lists, code blocks, tables); `.txt` stays monospaced, and "Copy all" copies the original text.
- **Approvals**: terminal commands are approved one at a time in a centered modal dialog showing command parsing, write effect, expected result, and risk. `Esc` or closing the dialog rejects; there is no "allow for this session" option.
- **Skills**: built-in troubleshooting skills + your own `SKILL.md`, with ZIP / single-file / folder / link import (quarantine + static scan + review) and soft-delete / restore.
- **Language**: switch between Simplified Chinese and English instantly; Simplified Chinese is the default.

## Security

Permissions are enforced by Rust / the UI, not by prompts; the terminal is View-Only by default, writes / executions need per-action approval, and skills are scanned before use — scanning can only reduce risk, never prove safety. See [SECURITY.md](SECURITY.md).

## Configuration Directory

- Local configuration: Windows `%APPDATA%\rs-shell\config.json`, macOS `~/Library/Application Support/rs-shell/config.json`; approval records in `approvals.json`.
- Credentials: on Windows they are encrypted with DPAPI into `secrets.json`; on macOS they are stored in the system Keychain, and `secrets.json` keeps only a random index into the Keychain entries.
- Downloads: SFTP downloads go to the `rs-shell` folder on your Desktop by default (created on first launch). Change it under Settings → Window & layout → SFTP & layout → Download folder; leave the field empty to restore the default.
- Upgrade compatibility: on case-sensitive filesystems, if the new `rs-shell/config.json` does not exist yet but a legacy `RS-shell/config.json` does, the app falls back to the legacy directory. If both exist, the new directory wins; the old one is not merged or deleted. The `RS_SHELL_CONFIG_DIR` / `RS_SHELL_AI_KEY` environment variable names remain unchanged.

## Development & Contributing

- Bug fixes, tests, documentation improvements, and UI suggestions are welcome. Development environment: stable Rust (verified on 1.100.1); Windows 10/11 x64 or macOS 11+. Build and test commands are in [Quick Start](#quick-start).
- Project layout: `crates/core` covers SSH/SFTP, the Agent, skills, and the knowledge base; `crates/app` is the egui desktop UI; `crates/dpapi` wraps Windows DPAPI / macOS Keychain credentials.
- Before submitting, run `cargo fmt --all -- --check`, `cargo check --workspace --tests`, and `cargo test --workspace`. UI changes should include screenshots from an isolated config with no real hosts, accounts, or credentials.
- Branching model: `dev` is the integration branch (feature branches target `dev`); `main` is the stable release branch (accepts only `dev` → `main` merges; direct commits are not allowed); `dev` does not publish releases — pushing a `vX.Y.Z` tag on `main` triggers the Release. Suggested commit prefixes are `feat:`, `fix:`, `docs:`, and `test:`.
- For security-sensitive changes, read [SECURITY.md](SECURITY.md) and [AGENTS.md](AGENTS.md) first. Full workflow, code conventions, and contribution licensing are in [CONTRIBUTING.md](CONTRIBUTING.md).

## Documentation and License

- [Changelog](CHANGELOG.md) · [v1.3.0 release notes](docs/release-notes-v1.3.0.md) · [Contributing](CONTRIBUTING.md) · [Security policy](SECURITY.md)
- License: dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.

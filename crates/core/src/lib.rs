//! rs-shell core: everything that is not pixels.
//!
//! Design rule that matters most for this product:
//!
//! * [`ai`] can only *propose* commands. It has no handle to a session.
//! * [`ssh::SshSession`] only accepts keystrokes from a human-driven UI or a
//!   single-line insertion that never carries `\r`/`\n` (see [`safety`]).
//!
//! There is deliberately no arbitrary `exec` API; remote integrations must be added explicitly.

#![forbid(unsafe_code)]

pub mod agent;
pub mod ai;
pub mod api_connectors;
pub mod analysis;
pub mod config;
pub mod knowledge;
pub mod mcp;
pub mod monitor;
pub mod safety;
pub mod sftp;
pub mod skill_import;
pub mod skills;
pub mod ssh;
pub mod terminal;
pub mod update;

pub use config::{
    AgentMode, AgentSettings, AiSettings, AppConfig, AuthMethod, Connector, ServerProfile,
    TunnelKind, TunnelRule, UiSettings,
};
pub use monitor::{format_bytes, format_rate, Metrics};
pub use safety::{CommandProposal, InsertError, Risk};
pub use sftp::{RemoteEntry, SftpEvent};
pub use skills::SkillInfo;
pub use ssh::{AuthMaterial, ConnectRequest, SessionEvent, SshSession};

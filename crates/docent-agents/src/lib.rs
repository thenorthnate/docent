//! The user's coding agents. Every agent process Docent starts goes through
//! this crate, so its environment is scrubbed, and it is stopped, in one
//! place.

mod acp;
mod backend;
mod kiro;
mod lens;
mod lockdown;
mod policy;
mod process;
pub mod profiles;
mod run;

pub use acp::AcpBackend;
pub use backend::{AgentBackend, AgentInfo, LaunchError};
pub use lens::{Lens, LensError};
pub use process::RunningAgents;
pub use profiles::ProfileError;
pub use run::{RunEnd, RunEvent, ToolStatus};
pub use tokio_util::sync::CancellationToken;

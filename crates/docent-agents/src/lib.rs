//! The user's coding agents. Every agent process Docent starts goes through
//! this crate, so its environment is scrubbed, and it is stopped, in one
//! place.

mod acp;
mod backend;
mod process;
mod profiles;

pub use acp::AcpBackend;
pub use backend::{AgentBackend, AgentInfo, LaunchError};
pub use process::RunningAgents;
pub use profiles::{
    DetectedAgent, ListedProfile, ProfileError, create, detect, find, list, update,
};

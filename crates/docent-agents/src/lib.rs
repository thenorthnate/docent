//! The user's coding agents: the profiles that say how to launch one.

mod profiles;

pub use profiles::{DetectedAgent, ListedProfile, ProfileError, create, detect, list, update};

//! Forge accounts: which hosts the user has connected, the token for each,
//! and what Docent asks of the forge with it.

mod accounts;
mod error;
#[cfg(feature = "fake")]
mod fake;
mod forge;
mod gh;
pub mod github;
mod host;
mod overview;
mod repo;
mod review;
mod threads;
mod token;

pub use accounts::{AccountSummary, Accounts};
pub use error::ConnectError;
#[cfg(feature = "fake")]
pub use fake::FakeForge;
pub use forge::{
    CiStatus, Forge, HeadRepo, HostFailure, ManualMove, PullDetails, PullLifecycle, PullOrigin,
    PullRef, PullState, PullStates, PullSummary, ReviewLifecycles, ReviewStage, ReviewState,
    Section, SectionPulls,
};
pub use gh::GhCli;
pub use host::Host;
pub use overview::{Check, CheckState, PullOverview, ReviewVerdict, SubmittedReview, TimelineItem};
pub use repo::{ForgeRepo, RepoError};
pub use review::{CommentPlace, NewReview, NewReviewComment, ReviewEvent};
pub use threads::{DiffSide, PullThreads, ReviewThread, ThreadComment, ThreadSubject};
pub use token::Token;

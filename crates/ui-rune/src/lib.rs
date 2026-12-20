//! Shared Rune presentation. The iPhone renderer lives in apps/ios.
#[cfg(not(target_os = "ios"))]
mod desktop;
pub mod shared;
#[cfg(not(target_os = "ios"))]
pub use desktop::{Profile, Window, run, with_customize, workspace};
#[cfg(not(target_os = "ios"))]
pub mod shell;

#[cfg(not(target_os = "ios"))]
pub(crate) mod conversation;

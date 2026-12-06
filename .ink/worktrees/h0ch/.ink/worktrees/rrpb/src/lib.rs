//! minigrep library skeleton.
//!
//! Module layout and public shape follow DESIGN.md. No search behavior is
//! implemented yet: the stage modules are empty and `run` lands in Stage 1.

mod config;
mod error;
mod input;
mod matcher;
mod output;
mod run;
mod search;
mod walk;

pub use config::{PatternSpec, RunConfig, SearchConfig, WalkConfig};
pub use error::{FatalError, OutputError};
pub use run::RunReport;

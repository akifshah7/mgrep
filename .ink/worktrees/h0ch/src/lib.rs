//! minigrep library: byte-oriented search over explicitly named files.
//!
//! The binary only parses arguments and maps [`RunReport`] to an exit code.
//! Matching, line handling, formatting, and error classification live here and
//! are tested with injected readers/writers. Recursion (Stage 2) is not here yet.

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
pub use run::{run, RunReport};

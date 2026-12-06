//! Plain configuration structs; no clap, walkdir, or writers.

use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatternSpec {
    pub pattern: String,
    pub fixed: bool,
    pub ignore_case: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchConfig {
    pub invert: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WalkConfig {
    pub skip_hidden: bool,
    pub skip_target: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunConfig {
    pub pattern: PatternSpec,
    pub search: SearchConfig,
    pub walk: WalkConfig,
    pub line_numbers: bool,
    pub roots: Vec<PathBuf>,
}

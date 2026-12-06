//! Typed error shapes; variants and behavior land in Stage 1.

use std::io;

#[derive(Debug)]
pub struct OutputError {
    pub source: io::Error,
}

#[derive(Debug)]
pub enum FatalError {}

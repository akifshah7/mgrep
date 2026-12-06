//! Run orchestration and aggregation (Stage 1).

use crate::error::OutputError;

#[derive(Debug, Default)]
pub struct RunReport {
    pub matched_any: bool,
    pub had_error: bool,
    pub output_error: Option<OutputError>,
}

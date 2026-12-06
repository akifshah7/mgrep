//! Orchestration: compile once, decide display once, continue past file errors,
//! stop on output errors, aggregate the exit-code report.

use std::io::Write;

use crate::config::RunConfig;
use crate::error::{FatalError, FileError, OutputError};
use crate::matcher::Matcher;
use crate::output::OutputFormatter;
use crate::search::{search_file, SearchError};

/// Aggregated outcome of one invocation.
#[derive(Debug, Default)]
pub struct RunReport {
    /// At least one line was written, or a binary report was written, or a
    /// file failed after writing matches. Selection, not count, drives exits.
    pub matched_any: bool,
    /// Any real error: per-file, traversal, non-broken-pipe output, stderr.
    /// Broken pipe alone does not set this.
    pub had_error: bool,
    /// Set when output failed; the search stopped at that point.
    pub output_error: Option<OutputError>,
}

impl RunReport {
    /// 2 wins over matches; then broken pipe is a clean stop at 0; then 0/1.
    pub fn exit_code(&self) -> i32 {
        if self.had_error {
            return 2;
        }
        if let Some(error) = &self.output_error {
            return if error.is_broken_pipe() { 0 } else { 2 };
        }
        if self.matched_any {
            0
        } else {
            1
        }
    }
}

fn diagnose<E: Write>(stderr: &mut E, error: &FileError) -> std::io::Result<()> {
    writeln!(stderr, "minigrep: {error}")
}

/// Non-broken-pipe output failure: one line, just the plain reason. Broken
/// pipe never reaches here.
fn diagnose_output<E: Write>(stderr: &mut E, error: &OutputError) -> std::io::Result<()> {
    writeln!(stderr, "minigrep: {error}")
}

/// Search the named files in order. Stdout is supplied by the caller (locked
/// and buffered in the binary); this never locks, exits, or reads argv.
///
/// Explicit-file slice: operands are searched as files (opening follows a file
/// symlink; a directory is a per-file error). Recursion is Stage 2. `-` is not
/// special here; the CLI rejects it while stdin is undecided.
pub fn run<W: Write, E: Write>(
    config: &RunConfig,
    mut stdout: W,
    mut stderr: E,
) -> Result<RunReport, FatalError> {
    // Pattern failure aborts before any file is touched or byte written.
    let matcher = Matcher::new(&config.pattern).map_err(FatalError::Pattern)?;

    // Confirmed prefix rule, decided once up front from the operands, never
    // from how many files happen to be found.
    let show_prefix = config.roots.len() > 1
        || config
            .roots
            .iter()
            .any(|root| std::fs::metadata(root).map(|m| m.is_dir()).unwrap_or(false));

    let mut report = RunReport::default();
    let mut output_failed = false;
    for root in &config.roots {
        let formatter = OutputFormatter::new(root, show_prefix, config.line_numbers);
        let outcome = search_file(
            &matcher,
            root,
            &formatter,
            config.search.invert,
            &mut stdout,
        );
        if apply_outcome(&mut report, &mut stderr, outcome) {
            output_failed = true;
            break;
        }
    }

    // Flush even when only file errors occurred; matches must not be lost.
    if !output_failed {
        if let Err(source) = stdout.flush() {
            finish_output_error(&mut report, &mut stderr, OutputError { source });
        }
    }
    Ok(report)
}

/// Fold one file's outcome into the report. Returns true when output failed
/// and the caller must stop; file errors are diagnosed and never stop the run.
fn apply_outcome<E: Write>(
    report: &mut RunReport,
    stderr: &mut E,
    outcome: crate::search::SearchOutcome,
) -> bool {
    report.matched_any |= outcome.stats.selected_any;
    match outcome.error {
        None => false,
        Some(SearchError::File(error)) => {
            report.had_error = true;
            if diagnose(stderr, &error).is_err() {
                // Stderr failure is itself an error (exit 2); keep searching.
                report.had_error = true;
            }
            false
        }
        Some(SearchError::Output(error)) => {
            finish_output_error(report, stderr, error);
            true
        }
    }
}

/// Broken pipe is quiet and is not a real error; anything else is recorded and diagnosed.
fn finish_output_error<E: Write>(report: &mut RunReport, stderr: &mut E, error: OutputError) {
    if !error.is_broken_pipe() {
        report.had_error = true;
        if diagnose_output(stderr, &error).is_err() {
            report.had_error = true;
        }
    }
    report.output_error = Some(error);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{PatternSpec, RunConfig, SearchConfig, WalkConfig};
    use std::io;
    use std::path::PathBuf;

    fn config(roots: Vec<PathBuf>, pattern: &str) -> RunConfig {
        RunConfig {
            pattern: PatternSpec {
                pattern: pattern.into(),
                fixed: false,
                ignore_case: false,
            },
            search: SearchConfig { invert: false },
            walk: WalkConfig {
                skip_hidden: true,
                skip_target: true,
            },
            line_numbers: false,
            roots,
        }
    }

    fn tempdir() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    struct FailWriter {
        kind: io::ErrorKind,
        attempts: Vec<Vec<u8>>,
    }
    impl Write for FailWriter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.attempts.push(buf.to_vec());
            Err(io::Error::new(self.kind, "nope"))
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    struct FlushFailWriter {
        kind: io::ErrorKind,
        buf: Vec<u8>,
    }
    impl Write for FlushFailWriter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.buf.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Err(io::Error::new(self.kind, "flush failed"))
        }
    }

    struct FailingStderr;
    impl Write for FailingStderr {
        fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
            Err(io::Error::new(io::ErrorKind::Other, "stderr gone"))
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn invalid_pattern_aborts_before_output() {
        let dir = tempdir();
        let file = dir.path().join("f");
        std::fs::write(&file, "x\n").unwrap();
        let mut out = Vec::new();
        let mut err = Vec::new();
        let result = run(&config(vec![file], "("), &mut out, &mut err);
        assert!(result.is_err());
        assert!(out.is_empty());
        assert!(err.is_empty());
    }

    #[test]
    fn broken_pipe_is_quiet_and_exits_zero() {
        let dir = tempdir();
        let file = dir.path().join("f");
        std::fs::write(&file, "x\n").unwrap();
        let mut out = FailWriter {
            kind: io::ErrorKind::BrokenPipe,
            attempts: Vec::new(),
        };
        let mut err = Vec::new();
        let report = run(&config(vec![file], "x"), &mut out, &mut err).unwrap();
        assert_eq!(report.exit_code(), 0);
        assert!(!report.had_error);
        assert!(report.output_error.as_ref().unwrap().is_broken_pipe());
        assert!(err.is_empty(), "broken pipe must not be diagnosed");
    }

    #[test]
    fn broken_pipe_after_real_error_exits_two() {
        let dir = tempdir();
        let missing = dir.path().join("missing");
        let file = dir.path().join("f");
        std::fs::write(&file, "x\n").unwrap();
        let mut out = FailWriter {
            kind: io::ErrorKind::BrokenPipe,
            attempts: Vec::new(),
        };
        let mut err = Vec::new();
        let report = run(&config(vec![missing, file], "x"), &mut out, &mut err).unwrap();
        assert_eq!(report.exit_code(), 2);
        assert!(report.had_error);
        // Only the file error is diagnosed; the broken pipe stays quiet.
        let stderr = String::from_utf8(err).unwrap();
        assert_eq!(stderr.lines().count(), 1);
        assert!(stderr.contains("missing"));
    }

    #[test]
    fn non_broken_pipe_output_error_stops_remaining_files() {
        let dir = tempdir();
        let first = dir.path().join("first");
        let second = dir.path().join("second");
        std::fs::write(&first, "x\n").unwrap();
        std::fs::write(&second, "x\n").unwrap();
        let mut out = FailWriter {
            kind: io::ErrorKind::PermissionDenied,
            attempts: Vec::new(),
        };
        let mut err = Vec::new();
        let report = run(
            &config(vec![first.clone(), second.clone()], "x"),
            &mut out,
            &mut err,
        )
        .unwrap();
        assert_eq!(report.exit_code(), 2);
        assert!(!out.attempts.is_empty());
        let second_bytes = second.as_os_str().to_string_lossy().into_owned().into_bytes();
        assert!(
            out.attempts
                .iter()
                .all(|attempt| !attempt
                    .windows(second_bytes.len())
                    .any(|w| w == second_bytes.as_slice())),
            "second file must never be written after output failure"
        );
        // Plain-reason contract: one line, no category segment, no errno tail.
        let stderr = String::from_utf8(err).unwrap();
        assert_eq!(stderr, "minigrep: nope\n", "{stderr}");
    }

    #[test]
    fn flush_errors_are_output_errors() {
        let dir = tempdir();
        let file = dir.path().join("f");
        std::fs::write(&file, "x\n").unwrap();
        for (kind, expected) in [
            (io::ErrorKind::BrokenPipe, 0),
            (io::ErrorKind::PermissionDenied, 2),
        ] {
            let mut out = FlushFailWriter {
                kind,
                buf: Vec::new(),
            };
            let mut err = Vec::new();
            let report = run(&config(vec![file.clone()], "x"), &mut out, &mut err).unwrap();
            assert_eq!(report.exit_code(), expected, "{kind:?}");
            if kind == io::ErrorKind::BrokenPipe {
                assert!(err.is_empty());
                assert!(!report.had_error);
            } else {
                assert!(report.had_error);
                assert_eq!(
                    String::from_utf8(err).unwrap(),
                    "minigrep: flush failed\n"
                );
            }
        }
    }

    #[test]
    fn matches_plus_unreadable_file_still_exit_two() {
        let dir = tempdir();
        let file = dir.path().join("f");
        let missing = dir.path().join("missing");
        std::fs::write(&file, "x\n").unwrap();
        let mut out = Vec::new();
        let mut err = Vec::new();
        let report = run(
            &config(vec![file.clone(), missing.clone()], "x"),
            &mut out,
            &mut err,
        )
        .unwrap();
        assert_eq!(report.exit_code(), 2);
        assert!(report.matched_any);
        assert!(report.had_error);
        assert_eq!(out, format!("{}:x\n", file.display()).into_bytes());
        let stderr = String::from_utf8(err).unwrap();
        assert!(stderr.contains("minigrep: "));
        assert!(stderr.contains(&missing.display().to_string()));
    }

    #[test]
    fn error_after_a_match_still_exits_two() {
        // A mid-file read error after output: stats keep the earlier match,
        // but the error wins. search.rs covers that search_file produces this
        // outcome with output already written; here we pin run's aggregation.
        let mut report = RunReport::default();
        let mut err = Vec::new();
        let outcome = crate::search::SearchOutcome {
            stats: crate::search::FileStats { selected_any: true },
            error: Some(SearchError::File(crate::error::FileError {
                path: PathBuf::from("f.txt"),
                kind: crate::error::FileErrorKind::Read,
                source: io::Error::new(io::ErrorKind::PermissionDenied, "boom"),
            })),
        };
        assert!(!apply_outcome(&mut report, &mut err, outcome));
        assert!(report.matched_any);
        assert!(report.had_error);
        assert_eq!(report.exit_code(), 2);
        let stderr = String::from_utf8(err).unwrap();
        // Plain-reason contract: kind is typed, not printed; no OS tail.
        assert_eq!(stderr, "minigrep: f.txt: boom\n", "{stderr}");
    }

    #[test]
    fn output_error_diagnostic_strips_tail_and_stderr_failure_still_two() {
        // Raw OS error: Display tail is stripped in the diagnostic, source kept.
        let mut report = RunReport::default();
        let mut err = Vec::new();
        finish_output_error(
            &mut report,
            &mut err,
            OutputError {
                source: io::Error::from_raw_os_error(13),
            },
        );
        assert!(report.had_error);
        let stderr = String::from_utf8(err).unwrap();
        assert!(stderr.starts_with("minigrep: "), "{stderr}");
        assert!(stderr.ends_with('\n') && stderr.lines().count() == 1, "{stderr}");
        assert!(!stderr.contains("(os error"), "{stderr}");
        assert_eq!(
            report.output_error.unwrap().source.raw_os_error(),
            Some(13),
            "source preserved"
        );

        // Stderr failure while diagnosing output is itself an error → 2.
        let mut report = RunReport::default();
        finish_output_error(
            &mut report,
            &mut FailingStderr,
            OutputError {
                source: io::Error::new(io::ErrorKind::PermissionDenied, "nope"),
            },
        );
        assert!(report.had_error);
        assert_eq!(report.exit_code(), 2);

        // Broken pipe: not diagnosed even if stderr would fail, not a real error.
        let mut report = RunReport::default();
        finish_output_error(
            &mut report,
            &mut FailingStderr,
            OutputError {
                source: io::Error::from(io::ErrorKind::BrokenPipe),
            },
        );
        assert!(!report.had_error);
        // Broken pipe exits 0 even when nothing had been selected yet.
        assert_eq!(report.exit_code(), 0);
    }

    #[test]
    fn binary_read_error_after_selection_reports_no_match_and_exits_two() {
        // Decision from DESIGN.md: a binary file reports only after clean EOF,
        // so a mid-scan error leaves selected_any false even though lines were
        // selected during the scan. Exit 2 either way, but the report must not
        // claim a match that was never printed.
        let mut report = RunReport::default();
        let outcome = crate::search::SearchOutcome {
            stats: crate::search::FileStats { selected_any: false },
            error: Some(SearchError::File(crate::error::FileError {
                path: PathBuf::from("b.bin"),
                kind: crate::error::FileErrorKind::Read,
                source: io::Error::new(io::ErrorKind::PermissionDenied, "boom"),
            })),
        };
        assert!(!apply_outcome(&mut report, &mut Vec::new(), outcome));
        assert!(!report.matched_any);
        assert_eq!(report.exit_code(), 2);
    }

    #[test]
    fn stderr_failure_counts_as_error() {
        let dir = tempdir();
        let missing = dir.path().join("missing");
        let file = dir.path().join("f");
        std::fs::write(&file, "x\n").unwrap();
        let mut out = Vec::new();
        let report = run(&config(vec![missing, file], "x"), &mut out, FailingStderr).unwrap();
        assert_eq!(report.exit_code(), 2);
        assert!(report.had_error);
        // Matches from the readable file are still printed.
        assert!(!out.is_empty());
    }

    #[test]
    fn broken_pipe_after_stderr_failure_still_exits_two() {
        let dir = tempdir();
        let missing = dir.path().join("missing");
        let file = dir.path().join("f");
        std::fs::write(&file, "x\n").unwrap();
        let out = FailWriter {
            kind: io::ErrorKind::BrokenPipe,
            attempts: Vec::new(),
        };
        let report = run(&config(vec![missing, file], "x"), out, FailingStderr).unwrap();
        assert_eq!(report.exit_code(), 2);
    }

    #[test]
    fn exit_code_contract() {
        let base = RunReport::default();
        assert_eq!(base.exit_code(), 1);
        let matched = RunReport {
            matched_any: true,
            ..RunReport::default()
        };
        assert_eq!(matched.exit_code(), 0);
        let matched_err = RunReport {
            matched_any: true,
            had_error: true,
            ..RunReport::default()
        };
        assert_eq!(matched_err.exit_code(), 2);
        let bp = RunReport {
            output_error: Some(OutputError {
                source: io::Error::new(io::ErrorKind::BrokenPipe, "closed"),
            }),
            ..RunReport::default()
        };
        assert_eq!(bp.exit_code(), 0);
        let bp_err = RunReport {
            had_error: true,
            ..bp
        };
        assert_eq!(bp_err.exit_code(), 2);
        let other_output = RunReport {
            output_error: Some(OutputError {
                source: io::Error::new(io::ErrorKind::Other, "disk"),
            }),
            ..RunReport::default()
        };
        assert_eq!(other_output.exit_code(), 2);
    }

    #[test]
    fn prefix_decided_from_operands_not_files_found() {
        // One named file that does not exist plus nothing else: single-operand,
        // so no prefix can ever appear; two operands always prefix, even when
        // only one exists. Exercised through real output in tests/cli.rs; here
        // we pin the pure decision by checking rendered bytes.
        let dir = tempdir();
        let only = dir.path().join("only");
        std::fs::write(&only, "x\n").unwrap();
        let mut out = Vec::new();
        let report = run(&config(vec![only], "x"), &mut out, Vec::new()).unwrap();
        assert_eq!(report.exit_code(), 0);
        assert_eq!(out, b"x\n");
        // Two operands, one missing: the existing one is prefixed.
        let missing = dir.path().join("missing");
        let mut cfg = config(vec![dir.path().join("only"), missing], "x");
        cfg.line_numbers = true;
        let mut out = Vec::new();
        let report = run(&cfg, &mut out, Vec::new()).unwrap();
        assert_eq!(report.exit_code(), 2);
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains(':'));
        assert!(text.ends_with(":1:x\n"), "{text:?}");
    }

    #[test]
    fn directory_operand_prefixes_but_is_not_searched() {
        let dir = tempdir();
        let file = dir.path().join("f");
        std::fs::write(&file, "x\n").unwrap();
        let mut out = Vec::new();
        let mut err = Vec::new();
        let report = run(
            &config(vec![dir.path().to_path_buf(), file.clone()], "x"),
            &mut out,
            &mut err,
        )
        .unwrap();
        assert_eq!(report.exit_code(), 2);
        // Any directory operand prefixes every file's output.
        let text = String::from_utf8(out).unwrap();
        assert_eq!(text, format!("{}:x\n", file.display()));
        assert_eq!(
            String::from_utf8(err).unwrap(),
            format!("minigrep: {}: Is a directory\n", dir.path().display())
        );
    }
}

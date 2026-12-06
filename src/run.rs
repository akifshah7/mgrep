//! Orchestration: compile once, decide display once, continue past file errors,
//! stop on output errors, aggregate the exit-code report.

use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};

use crate::config::RunConfig;
use crate::error::{FatalError, FileError, OutputError};
use crate::matcher::Matcher;
use crate::output::OutputFormatter;
use crate::search::{search_buffered, search_file, SearchError};

/// PATH operand that selects standard input instead of a filesystem path.
const STDIN_OPERAND: &str = "-";
/// Fixed display name for stdin: match prefix, binary report, diagnostics.
const STDIN_LABEL: &str = "(standard input)";

fn is_stdin_operand(path: &Path) -> bool {
    path.as_os_str() == STDIN_OPERAND
}

/// Display/diagnostic name for an operand; stdin has no path.
fn display_name(path: &Path) -> PathBuf {
    if is_stdin_operand(path) {
        PathBuf::from(STDIN_LABEL)
    } else {
        path.to_path_buf()
    }
}

/// Omitted PATH means one implicit stdin operand. Otherwise exactly the given
/// operands, in order; repeated `-` share the single stdin stream.
fn effective_operands(config: &RunConfig) -> Vec<&Path> {
    if config.roots.is_empty() {
        vec![Path::new(STDIN_OPERAND)]
    } else {
        config.roots.iter().map(PathBuf::as_path).collect()
    }
}

/// Aggregated outcome of one invocation.
#[derive(Debug, Default)]
pub struct RunReport {
    /// Lines mode: at least one line was written, or a binary report was written.
    /// Count mode: at least one input reported a clean-EOF count >0. List mode:
    /// at least one input's name was written. An input that fails before reporting
    /// contributes nothing (lines already written still do); the error wins.
    pub matched_any: bool,
    /// Any real error: per-file, traversal, non-broken-pipe output, stderr.
    /// Broken pipe alone does not set this.
    pub had_error: bool,
    /// Set when output failed; the search stopped at that point.
    pub output_error: Option<OutputError>,
}

impl RunReport {
    /// 2 wins over matches/counts; then broken pipe is a clean stop at 0; then 0/1.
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

/// Search the operands in order. `stdin` is read only if an operand is `-`
/// (or PATH was omitted, which is one implicit `-`); multiple `-` operands share
/// one buffered reader, so later ones see exactly the bytes earlier ones did not
/// consume — including bytes an early-stopping list-mode operand left buffered.
/// Stdout/stdin are supplied by the caller (locked and buffered in the binary);
/// this never locks, exits, reads argv, or touches process stdin.
///
/// Explicit-file slice: non-`-` operands are searched as files (opening follows a
/// file symlink; a directory is a per-file error). Recursion is Stage 2.
pub fn run<S: Read, W: Write, E: Write>(
    config: &RunConfig,
    stdin: S,
    mut stdout: W,
    mut stderr: E,
) -> Result<RunReport, FatalError> {
    // Pattern failure aborts before any file is touched, stdin byte read, or output written.
    let matcher = Matcher::new(&config.pattern).map_err(FatalError::Pattern)?;

    // Confirmed prefix rule, decided once up front from the effective operands,
    // never from how many files happen to be found. `-` is stdin, not a path:
    // it is never stat'ed and never counts as a directory.
    let operands = effective_operands(config);
    // Prefix decision, once up front. List mode always names the source and ignores
    // prefixes/overrides. Otherwise -H/-h force the decision and need no directory
    // stat; Auto applies the design rule from effective operands (stdin never stat'ed).
    let show_prefix = match (config.output, config.prefix) {
        (crate::config::OutputMode::FilesWithMatches, _) => false,
        (_, crate::config::PrefixMode::WithFilename) => true,
        (_, crate::config::PrefixMode::NoFilename) => false,
        (_, crate::config::PrefixMode::Auto) => {
            operands.len() > 1
                || operands.iter().any(|root| {
                    !is_stdin_operand(root)
                        && std::fs::metadata(root).map(|m| m.is_dir()).unwrap_or(false)
                })
        }
    };
    // One buffered stdin reader for the whole run. Search borrows it per operand;
    // dropping a per-operand buffer would discard bytes an early-stopping list-mode
    // operand had already read past its first selection, hiding them from a later `-`.
    let mut stdin = BufReader::new(stdin);

    let mut report = RunReport::default();
    let mut output_failed = false;
    for root in operands {
        let name = display_name(root);
        let formatter = OutputFormatter::new(&name, show_prefix, config.line_numbers, config.output);
        let outcome = if is_stdin_operand(root) {
            search_buffered(
                &matcher,
                &mut stdin,
                &name,
                &formatter,
                config.search.invert,
                &mut stdout,
            )
        } else {
            search_file(
                &matcher,
                root,
                &formatter,
                config.search.invert,
                &mut stdout,
            )
        };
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
    use crate::config::{OutputMode, PatternSpec, RunConfig, SearchConfig, WalkConfig};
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
            prefix: crate::config::PrefixMode::Auto,
            output: crate::config::OutputMode::Lines,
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
        let result = run(&config(vec![file], "("), &[][..], &mut out, &mut err);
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
        let report = run(&config(vec![file], "x"), &[][..], &mut out, &mut err).unwrap();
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
        let report = run(&config(vec![missing, file], "x"), &[][..], &mut out, &mut err).unwrap();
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
            &[][..],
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
            let report = run(&config(vec![file.clone()], "x"), &[][..], &mut out, &mut err).unwrap();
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
            &[][..],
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
        let report = run(&config(vec![missing, file], "x"), &[][..], &mut out, FailingStderr).unwrap();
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
        let report = run(&config(vec![missing, file], "x"), &[][..], out, FailingStderr).unwrap();
        assert_eq!(report.exit_code(), 2);
    }

    /// Panics if anything reads it; proves pattern errors and file-only runs
    /// never touch stdin.
    struct PanicReader;
    impl Read for PanicReader {
        fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
            panic!("stdin must not be read")
        }
    }

    #[test]
    fn invalid_pattern_reads_no_stdin() {
        for roots in [vec![], vec![PathBuf::from("-")]] {
            let mut out = Vec::new();
            let mut err = Vec::new();
            let result = run(&config(roots, "("), PanicReader, &mut out, &mut err);
            assert!(result.is_err());
            assert!(out.is_empty() && err.is_empty());
        }
    }

    #[test]
    fn file_operands_never_read_stdin() {
        let dir = tempdir();
        let file = dir.path().join("f");
        std::fs::write(&file, "x\n").unwrap();
        let mut out = Vec::new();
        let report = run(&config(vec![file], "x"), PanicReader, &mut out, Vec::new()).unwrap();
        assert_eq!(report.exit_code(), 0);
        assert_eq!(out, b"x\n");
    }

    #[test]
    fn omitted_path_is_one_implicit_stdin_operand_without_prefix() {
        let mut cfg = config(vec![], "needle");
        cfg.line_numbers = true;
        let mut out = Vec::new();
        let report = run(&cfg, &b"no\nneedle\n"[..], &mut out, Vec::new()).unwrap();
        assert_eq!(report.exit_code(), 0);
        // Single (implicit) stdin: no prefix, -n is LINE:TEXT.
        assert_eq!(out, b"2:needle\n");
        // No-match stdin selects nothing; empty stdin (even with -v) is 1.
        for (input, invert) in [(&b"no\n"[..], false), (&b""[..], false), (&b""[..], true)] {
            let mut cfg = config(vec![], "needle");
            cfg.search.invert = invert;
            let mut out = Vec::new();
            let report = run(&cfg, input, &mut out, Vec::new()).unwrap();
            assert_eq!(report.exit_code(), 1, "{input:?} invert={invert}");
            assert!(out.is_empty());
        }
    }

    #[test]
    fn single_dash_stdin_matches_implicit_form() {
        let mut cfg = config(vec![PathBuf::from("-")], "needle");
        cfg.line_numbers = true;
        let mut out = Vec::new();
        let report = run(&cfg, &b"needle\n"[..], &mut out, Vec::new()).unwrap();
        assert_eq!(report.exit_code(), 0);
        assert_eq!(out, b"1:needle\n");
    }

    #[test]
    fn stdin_preserves_bytes_and_inverts_like_a_file() {
        // CRLF kept, invalid bytes kept, missing final newline terminated.
        let input = [b'f', b'o', b'o', b'\r', b'\n', b'b', b'a', b'd', b':', 0xff, b'\n', b'l'];
        let mut out = Vec::new();
        let report = run(&config(vec![], "foo$|l"), &input[..], &mut out, Vec::new()).unwrap();
        assert_eq!(report.exit_code(), 0);
        assert_eq!(out, [b'f', b'o', b'o', b'\r', b'\n', b'l', b'\n']);
        // -v selects non-matching lines, raw invalid bytes included.
        let mut cfg = config(vec![], "foo$");
        cfg.search.invert = true;
        let mut out = Vec::new();
        run(&cfg, &input[..], &mut out, Vec::new()).unwrap();
        assert_eq!(out, [b'b', b'a', b'd', b':', 0xff, b'\n', b'l', b'\n']);
    }

    #[test]
    fn binary_stdin_reports_standard_input_label() {
        for roots in [vec![], vec![PathBuf::from("-")]] {
            let mut out = Vec::new();
            let report = run(&config(roots, "needle"), &b"needle\0bin\nneedle\n"[..], &mut out, Vec::new()).unwrap();
            assert_eq!(report.exit_code(), 0);
            assert_eq!(out, b"(standard input): binary file matches\n");
        }
    }

    #[test]
    fn stdin_among_operands_is_prefixed_in_operand_order() {
        let dir = tempdir();
        let first = dir.path().join("first");
        let last = dir.path().join("last");
        std::fs::write(&first, "needle\n").unwrap();
        std::fs::write(&last, "needle\n").unwrap();
        let mut cfg = config(vec![first.clone(), PathBuf::from("-"), last.clone()], "needle");
        cfg.line_numbers = true;
        let mut out = Vec::new();
        let report = run(&cfg, &b"needle\n"[..], &mut out, Vec::new()).unwrap();
        assert_eq!(report.exit_code(), 0);
        assert_eq!(
            out,
            format!("{}:1:needle\n(standard input):1:needle\n{}:1:needle\n", first.display(), last.display()).into_bytes()
        );
        // A directory operand prefixes stdin too; `-` itself is never a directory.
        let mut out = Vec::new();
        let mut err = Vec::new();
        let report = run(
            &config(vec![dir.path().to_path_buf(), PathBuf::from("-")], "needle"),
            &b"needle\n"[..],
            &mut out,
            &mut err,
        )
        .unwrap();
        assert_eq!(report.exit_code(), 2); // directory error wins over stdin match
        assert_eq!(out, b"(standard input):needle\n");
        assert!(String::from_utf8(err).unwrap().contains("Is a directory"));
    }

    #[test]
    fn repeated_dash_shares_stdin_first_reads_to_eof() {
        // Two operands => prefix; the second sees only post-EOF stdin, selects
        // nothing, and prints no second report.
        let mut out = Vec::new();
        let report = run(
            &config(vec![PathBuf::from("-"), PathBuf::from("-")], "needle"),
            &b"needle\n"[..],
            &mut out,
            Vec::new(),
        )
        .unwrap();
        assert_eq!(report.exit_code(), 0);
        assert_eq!(out, b"(standard input):needle\n");
        // A later real file is still searched after the exhausted stdin.
        let dir = tempdir();
        let file = dir.path().join("f");
        std::fs::write(&file, "needle\n").unwrap();
        let mut out = Vec::new();
        let report = run(
            &config(vec![PathBuf::from("-"), PathBuf::from("-"), file.clone()], "needle"),
            &b"nope\n"[..],
            &mut out,
            Vec::new(),
        )
        .unwrap();
        assert_eq!(report.exit_code(), 0);
        assert_eq!(out, format!("{}:needle\n", file.display()).into_bytes());
    }

    #[test]
    fn dash_is_never_stat_as_a_path() {
        // Even with a real ./- present, `-` is stdin, not that file. (A single
        // stdin operand also means no prefix.) Use a cwd-independent check: with
        // roots ['-', real file], prefix is on and output names stdin, not '-'.
        let dir = tempdir();
        let file = dir.path().join("f");
        std::fs::write(&file, "needle\n").unwrap();
        let mut out = Vec::new();
        run(
            &config(vec![PathBuf::from("-"), file.clone()], "needle"),
            &b"needle\n"[..],
            &mut out,
            Vec::new(),
        )
        .unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.starts_with("(standard input):needle\n"), "{text:?}");
        assert!(!text.contains("-:needle"), "{text:?}");
    }

    /// Sniff sees clean EOF at end of data; the search phase then fails.
    struct SniffThenFail<'a> {
        data: &'a [u8],
        pos: usize,
        sniff_done: bool,
    }
    impl Read for SniffThenFail<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.pos < self.data.len() {
                let n = (self.data.len() - self.pos).min(buf.len());
                buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
                self.pos += n;
                return Ok(n);
            }
            if !self.sniff_done {
                self.sniff_done = true;
                return Ok(0);
            }
            Err(io::Error::new(io::ErrorKind::PermissionDenied, "boom"))
        }
    }

    struct FailSniff;
    impl Read for FailSniff {
        fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::new(io::ErrorKind::PermissionDenied, "sniff boom"))
        }
    }

    #[test]
    fn stdin_sniff_failure_is_labeled_per_source_error() {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let report = run(&config(vec![], "x"), FailSniff, &mut out, &mut err).unwrap();
        assert_eq!(report.exit_code(), 2);
        assert!(!report.matched_any && report.had_error);
        assert!(out.is_empty());
        assert_eq!(String::from_utf8(err).unwrap(), "minigrep: (standard input): sniff boom\n");
    }

    #[test]
    fn stdin_read_error_after_match_keeps_output_and_exits_two() {
        let reader = SniffThenFail { data: b"yes\nlater\n", pos: 0, sniff_done: false };
        let mut out = Vec::new();
        let mut err = Vec::new();
        let report = run(&config(vec![], "yes"), reader, &mut out, &mut err).unwrap();
        assert_eq!(out, b"yes\n");
        assert!(report.matched_any && report.had_error);
        assert_eq!(report.exit_code(), 2);
        assert_eq!(String::from_utf8(err).unwrap(), "minigrep: (standard input): boom\n");
    }

    #[test]
    fn binary_stdin_read_error_suppresses_report() {
        let reader = SniffThenFail { data: b"needle\0\n", pos: 0, sniff_done: false };
        let mut out = Vec::new();
        let mut err = Vec::new();
        let report = run(&config(vec![], "needle"), reader, &mut out, &mut err).unwrap();
        assert!(out.is_empty(), "no binary report without clean EOF");
        assert!(!report.matched_any && report.had_error);
        assert_eq!(report.exit_code(), 2);
        assert_eq!(String::from_utf8(err).unwrap(), "minigrep: (standard input): boom\n");
    }

    #[test]
    fn stdin_error_does_not_stop_later_operands() {
        let dir = tempdir();
        let file = dir.path().join("f");
        std::fs::write(&file, "yes\n").unwrap();
        let mut out = Vec::new();
        let mut err = Vec::new();
        let report = run(
            &config(vec![PathBuf::from("-"), file.clone()], "yes"),
            FailSniff,
            &mut out,
            &mut err,
        )
        .unwrap();
        assert_eq!(report.exit_code(), 2);
        assert_eq!(out, format!("{}:yes\n", file.display()).into_bytes());
        assert_eq!(String::from_utf8(err).unwrap(), "minigrep: (standard input): sniff boom\n");
    }

    /// Counts bytes consumed; sniff takes at most 8192, so a broken pipe on the
    /// first selected line must leave the rest of a large stdin unread.
    struct CountingReader {
        data: Vec<u8>,
        pos: usize,
    }
    impl Read for CountingReader {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let n = (self.data.len() - self.pos).min(buf.len());
            buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
            self.pos += n;
            Ok(n)
        }
    }

    #[test]
    fn broken_pipe_stops_before_consuming_rest_of_stdin() {
        let mut data = b"x\n".to_vec();
        data.extend(std::iter::repeat(b'y').take(10_000));
        let total = data.len();
        let reader = CountingReader { data, pos: 0 };
        // Need the final position back: wrap in a shared cell via &mut.
        let mut reader = reader;
        let mut out = FailWriter { kind: io::ErrorKind::BrokenPipe, attempts: Vec::new() };
        let mut err = Vec::new();
        let report = run(&config(vec![], "x"), &mut reader, &mut out, &mut err).unwrap();
        assert_eq!(report.exit_code(), 0); // broken pipe alone is a quiet stop
        assert!(err.is_empty());
        assert_eq!(reader.pos, crate::input::SNIFF_LEN, "only the sniff prefix is consumed");
        assert!(reader.pos < total);
    }

    fn count_config(roots: Vec<PathBuf>, pattern: &str) -> RunConfig {
        let mut c = config(roots, pattern);
        c.output = OutputMode::Count;
        c
    }

    fn list_config(roots: Vec<PathBuf>, pattern: &str) -> RunConfig {
        let mut c = config(roots, pattern);
        c.output = OutputMode::FilesWithMatches;
        c
    }

    fn prefix_config(
        roots: Vec<PathBuf>,
        pattern: &str,
        mode: OutputMode,
        prefix: crate::config::PrefixMode,
    ) -> RunConfig {
        let mut c = config(roots, pattern);
        c.output = mode;
        c.prefix = prefix;
        c
    }

    /// Data then an immediate read error (no clean EOF). Unlike SniffThenFail,
    /// whose pre-sniff EOF answer can end a list-mode input before any error.
    struct TailError<'a> {
        data: &'a [u8],
        pos: usize,
    }
    impl Read for TailError<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.pos < self.data.len() {
                let n = (self.data.len() - self.pos).min(buf.len());
                buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
                self.pos += n;
                return Ok(n);
            }
            Err(io::Error::new(io::ErrorKind::PermissionDenied, "tail boom"))
        }
    }

    #[test]
    fn count_implicit_stdin_is_unprefixed_and_n_ignores_line_numbers() {
        for numbers in [false, true] {
            let mut c = count_config(vec![], "yes");
            c.line_numbers = numbers;
            let mut out = Vec::new();
            let report = run(&c, &b"no\nyes\nyes\n"[..], &mut out, Vec::new()).unwrap();
            assert_eq!(out, b"2\n");
            assert_eq!(report.exit_code(), 0);
        }
        // -v counts the non-matching lines; empty input prints 0 and exits 1.
        let mut c = count_config(vec![], "yes");
        c.search.invert = true;
        let mut out = Vec::new();
        let report = run(&c, &b"yes\nno\n"[..], &mut out, Vec::new()).unwrap();
        assert_eq!(out, b"1\n");
        assert_eq!(report.exit_code(), 0);
        let mut out = Vec::new();
        let report = run(&count_config(vec![], "yes"), &[][..], &mut out, Vec::new()).unwrap();
        assert_eq!(out, b"0\n");
        assert_eq!(report.exit_code(), 1);
        assert!(!report.matched_any);
        // Single explicit `-` behaves like the implicit operand: no prefix.
        let mut out = Vec::new();
        run(
            &count_config(vec![PathBuf::from("-")], "yes"),
            &b"yes\n"[..],
            &mut out,
            Vec::new(),
        )
        .unwrap();
        assert_eq!(out, b"1\n");
    }

    #[test]
    fn count_prefixes_each_operand_in_order_including_stdin() {
        let dir = tempdir();
        let first = dir.path().join("first");
        let last = dir.path().join("last");
        std::fs::write(&first, "yes\nyes\n").unwrap();
        std::fs::write(&last, "no\n").unwrap();
        let c = count_config(vec![first.clone(), PathBuf::from("-"), last.clone()], "yes");
        let mut out = Vec::new();
        let report = run(&c, &b"yes\nno\nyes\n"[..], &mut out, Vec::new()).unwrap();
        assert_eq!(
            out,
            format!("{}:2\n(standard input):2\n{}:0\n", first.display(), last.display())
                .into_bytes()
        );
        assert_eq!(report.exit_code(), 0);
        // Duplicates are searched and counted twice.
        let c = count_config(vec![first.clone(), first.clone()], "yes");
        let mut out = Vec::new();
        run(&c, &[][..], &mut out, Vec::new()).unwrap();
        assert_eq!(out, format!("{0}:2\n{0}:2\n", first.display()).into_bytes());
    }

    #[test]
    fn count_repeated_stdin_operands_each_report_remainder() {
        let c = count_config(vec![PathBuf::from("-"), PathBuf::from("-")], "yes");
        let mut out = Vec::new();
        let report = run(&c, &b"yes\n"[..], &mut out, Vec::new()).unwrap();
        assert_eq!(out, b"(standard input):1\n(standard input):0\n");
        assert_eq!(report.exit_code(), 0);
        // A drained stdin makes both counts zero; printing them is not a match.
        let mut out = Vec::new();
        let report = run(&c, &[][..], &mut out, Vec::new()).unwrap();
        assert_eq!(out, b"(standard input):0\n(standard input):0\n");
        assert_eq!(report.exit_code(), 1);
    }

    #[test]
    fn count_directory_operand_prefixes_stdin_count_and_errors() {
        let dir = tempdir();
        let c = count_config(vec![dir.path().to_path_buf(), PathBuf::from("-")], "yes");
        let mut out = Vec::new();
        let mut err = Vec::new();
        let report = run(&c, &b"yes\n"[..], &mut out, &mut err).unwrap();
        assert_eq!(out, b"(standard input):1\n");
        assert!(report.matched_any && report.had_error);
        assert_eq!(report.exit_code(), 2);
        assert_eq!(
            String::from_utf8(err).unwrap(),
            format!("minigrep: {}: Is a directory\n", dir.path().display())
        );
    }

    #[test]
    fn count_file_error_emits_no_count_but_later_inputs_still_report() {
        let dir = tempdir();
        let missing = dir.path().join("missing");
        let good = dir.path().join("good");
        std::fs::write(&good, "yes\nyes\n").unwrap();
        // Missing first: its error is diagnosed, the good file still counts.
        let c = count_config(vec![missing.clone(), good.clone()], "yes");
        let mut out = Vec::new();
        let mut err = Vec::new();
        let report = run(&c, &[][..], &mut out, &mut err).unwrap();
        assert_eq!(out, format!("{}:2\n", good.display()).into_bytes());
        assert!(report.matched_any && report.had_error);
        assert_eq!(report.exit_code(), 2);
        assert_eq!(String::from_utf8(err).unwrap().lines().count(), 1);
        // Good first, missing second: the earlier count stays printed.
        let c = count_config(vec![good.clone(), missing.clone()], "yes");
        let mut out = Vec::new();
        let report = run(&c, &[][..], &mut out, Vec::new()).unwrap();
        assert_eq!(out, format!("{}:2\n", good.display()).into_bytes());
        assert_eq!(report.exit_code(), 2);
    }

    #[test]
    fn count_stdin_errors_emit_no_count_and_later_operands_continue() {
        // Read error after a selection: nothing is printed for stdin.
        let reader = SniffThenFail { data: b"yes\nlater\n", pos: 0, sniff_done: false };
        let mut out = Vec::new();
        let mut err = Vec::new();
        let report = run(&count_config(vec![], "yes"), reader, &mut out, &mut err).unwrap();
        assert!(out.is_empty());
        assert!(!report.matched_any && report.had_error);
        assert_eq!(report.exit_code(), 2);
        assert_eq!(String::from_utf8(err).unwrap(), "minigrep: (standard input): boom\n");
        // Sniff failure on the first operand does not stop the second.
        let dir = tempdir();
        let file = dir.path().join("f");
        std::fs::write(&file, "yes\n").unwrap();
        let mut out = Vec::new();
        let mut err = Vec::new();
        let report = run(
            &count_config(vec![PathBuf::from("-"), file.clone()], "yes"),
            FailSniff,
            &mut out,
            &mut err,
        )
        .unwrap();
        assert_eq!(out, format!("{}:1\n", file.display()).into_bytes());
        assert_eq!(report.exit_code(), 2);
        assert_eq!(String::from_utf8(err).unwrap(), "minigrep: (standard input): sniff boom\n");
    }

    #[test]
    fn count_binary_stdin_counts_lines_with_label_and_no_report() {
        let dir = tempdir();
        let file = dir.path().join("f");
        std::fs::write(&file, "needle\n").unwrap();
        let c = count_config(vec![PathBuf::from("-"), file.clone()], "needle");
        let mut out = Vec::new();
        let report = run(&c, &b"a\0 needle\nneedle again\n"[..], &mut out, Vec::new()).unwrap();
        assert_eq!(
            out,
            format!("(standard input):2\n{}:1\n", file.display()).into_bytes()
        );
        assert_eq!(report.exit_code(), 0);
        // Single binary stdin: bare count, still no report.
        let mut out = Vec::new();
        run(
            &count_config(vec![], "needle"),
            &b"a\0 needle\nneedle\n"[..],
            &mut out,
            Vec::new(),
        )
        .unwrap();
        assert_eq!(out, b"2\n");
    }

    #[test]
    fn count_output_error_stops_later_operands_and_leaves_stdin_unread() {
        let dir = tempdir();
        let first = dir.path().join("first");
        std::fs::write(&first, "x\n").unwrap();
        for (kind, expected_code, expect_quiet) in [
            (io::ErrorKind::PermissionDenied, 2, false),
            (io::ErrorKind::BrokenPipe, 0, true),
        ] {
            let mut reader = CountingReader { data: b"x\n".to_vec(), pos: 0 };
            let mut out = FailWriter { kind, attempts: Vec::new() };
            let mut err = Vec::new();
            let report = run(
                &count_config(vec![first.clone(), PathBuf::from("-")], "x"),
                &mut reader,
                &mut out,
                &mut err,
            )
            .unwrap();
            assert_eq!(report.exit_code(), expected_code, "kind={kind:?}");
            assert_eq!(reader.pos, 0, "stdin operand must not be read after output failure");
            assert!(!report.matched_any, "a count that failed to write is no match");
            if expect_quiet {
                assert!(err.is_empty() && !report.had_error);
            } else {
                assert!(report.had_error);
                assert_eq!(String::from_utf8(err).unwrap(), "minigrep: nope\n");
            }
        }
    }

    #[test]
    fn count_broken_pipe_after_real_error_exits_two() {
        let dir = tempdir();
        let missing = dir.path().join("missing");
        let file = dir.path().join("f");
        std::fs::write(&file, "x\n").unwrap();
        let mut out = FailWriter { kind: io::ErrorKind::BrokenPipe, attempts: Vec::new() };
        let mut err = Vec::new();
        let report = run(
            &count_config(vec![missing, file], "x"),
            &[][..],
            &mut out,
            &mut err,
        )
        .unwrap();
        assert_eq!(report.exit_code(), 2);
        assert!(report.had_error);
        assert_eq!(String::from_utf8(err).unwrap().lines().count(), 1);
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
        let report = run(&config(vec![only], "x"), &[][..], &mut out, Vec::new()).unwrap();
        assert_eq!(report.exit_code(), 0);
        assert_eq!(out, b"x\n");
        // Two operands, one missing: the existing one is prefixed.
        let missing = dir.path().join("missing");
        let mut cfg = config(vec![dir.path().join("only"), missing], "x");
        cfg.line_numbers = true;
        let mut out = Vec::new();
        let report = run(&cfg, &[][..], &mut out, Vec::new()).unwrap();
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
            &[][..],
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

    #[test]
    fn list_implicit_stdin_prints_label_once_and_exit_codes() {
        // Implicit and single explicit `-`: just the label, prefix rule irrelevant,
        // -n ignored. No selection prints nothing and exits 1.
        for numbers in [false, true] {
            let mut c = list_config(vec![], "yes");
            c.line_numbers = numbers;
            let mut out = Vec::new();
            let report = run(&c, &b"no\nyes\nyes\n"[..], &mut out, Vec::new()).unwrap();
            assert_eq!(out, b"(standard input)\n");
            assert_eq!(report.exit_code(), 0);
        }
        let mut out = Vec::new();
        let report = run(&list_config(vec![PathBuf::from("-")], "yes"), &b"yes\n"[..], &mut out, Vec::new()).unwrap();
        assert_eq!(out, b"(standard input)\n");
        assert_eq!(report.exit_code(), 0);
        for (input, invert) in [(&b""[..], false), (b"yes\n", true), (b"no\n", false)] {
            let mut c = list_config(vec![], "yes");
            c.search.invert = invert;
            let mut out = Vec::new();
            let report = run(&c, input, &mut out, Vec::new()).unwrap();
            assert!(out.is_empty(), "input={input:?}");
            assert_eq!(report.exit_code(), 1);
            assert!(!report.matched_any);
        }
        // -v selects non-matching lines and qualifies on the first one.
        let mut c = list_config(vec![], "yes");
        c.search.invert = true;
        let mut out = Vec::new();
        let report = run(&c, &b"yes\nno\nyes\n"[..], &mut out, Vec::new()).unwrap();
        assert_eq!(out, b"(standard input)\n");
        assert_eq!(report.exit_code(), 0);
    }

    #[test]
    fn list_prefix_rule_does_not_apply_even_with_multiple_operands_or_directory() {
        let dir = tempdir();
        let first = dir.path().join("first");
        let second = dir.path().join("second");
        std::fs::write(&first, "yes\n").unwrap();
        std::fs::write(&second, "yes\n").unwrap();
        // Multiple operands would prefix lines/count; list prints bare names in order.
        let mut out = Vec::new();
        let report = run(
            &list_config(vec![first.clone(), PathBuf::from("-"), second.clone()], "yes"),
            &b"yes\n"[..],
            &mut out,
            Vec::new(),
        )
        .unwrap();
        assert_eq!(
            out,
            format!("{}\n(standard input)\n{}\n", first.display(), second.display()).into_bytes()
        );
        assert_eq!(report.exit_code(), 0);
        // Directory operand: error diagnosed, no name for it, later file still lists;
        // list does not need the directory stat the other modes use for prefixes.
        let mut out = Vec::new();
        let mut err = Vec::new();
        let report = run(
            &list_config(vec![dir.path().to_path_buf(), first.clone()], "yes"),
            &[][..],
            &mut out,
            &mut err,
        )
        .unwrap();
        assert_eq!(out, format!("{}\n", first.display()).into_bytes());
        assert_eq!(report.exit_code(), 2);
        assert!(report.matched_any && report.had_error);
        let stderr = String::from_utf8(err).unwrap();
        assert!(stderr.contains("Is a directory"), "{stderr:?}");
        assert!(!stderr.contains("first"), "good file must not be diagnosed: {stderr:?}");
    }

    #[test]
    fn list_duplicates_print_name_once_per_operand_occurrence() {
        let dir = tempdir();
        let file = dir.path().join("f");
        std::fs::write(&file, "yes\n").unwrap();
        let mut out = Vec::new();
        let report = run(
            &list_config(vec![file.clone(), file.clone(), file.clone()], "yes"),
            &[][..],
            &mut out,
            Vec::new(),
        )
        .unwrap();
        assert_eq!(out, format!("{0}\n{0}\n{0}\n", file.display()).into_bytes());
        assert_eq!(report.exit_code(), 0);
        // A non-matching occurrence prints nothing; order is operand order.
        let other = dir.path().join("other");
        std::fs::write(&other, "no\n").unwrap();
        let mut out = Vec::new();
        let report = run(
            &list_config(vec![other.clone(), file.clone()], "yes"),
            &[][..],
            &mut out,
            Vec::new(),
        )
        .unwrap();
        assert_eq!(out, format!("{}\n", file.display()).into_bytes());
        assert_eq!(report.exit_code(), 0);
    }

    #[test]
    fn list_repeated_stdin_first_early_stop_leaves_buffered_remainder() {
        // First `-` stops at the first selected line. Its BufReader has already
        // consumed 8192 bytes from the underlying reader, including a second `yes`
        // at ~byte 4000. A per-operand buffer would drop those bytes; the run's
        // shared buffer must let the second `-` select the buffered remainder.
        let mut data = b"yes\n".to_vec();
        while data.len() < 4000 {
            data.extend_from_slice(b"no\n");
        }
        data.extend_from_slice(b"yes\n");
        while data.len() < 10_000 {
            data.extend_from_slice(b"no\n");
        }
        let mut reader = CountingReader { data, pos: 0 };
        let mut out = Vec::new();
        let report = run(
            &list_config(vec![PathBuf::from("-"), PathBuf::from("-")], "yes"),
            &mut reader,
            &mut out,
            Vec::new(),
        )
        .unwrap();
        assert_eq!(out, b"(standard input)\n(standard input)\n");
        assert_eq!(report.exit_code(), 0);
        // Second operand stopped inside the first 8192-byte buffer; no refill.
        assert_eq!(reader.pos, crate::input::SNIFF_LEN);
    }

    #[test]
    fn list_repeated_stdin_first_no_match_drains_eof_later_sees_nothing() {
        let mut out = Vec::new();
        let report = run(
            &list_config(vec![PathBuf::from("-"), PathBuf::from("-")], "yes"),
            &b"no\nno\n"[..],
            &mut out,
            Vec::new(),
        )
        .unwrap();
        assert!(out.is_empty());
        assert_eq!(report.exit_code(), 1);
        // First matches only the final line; later operands see EOF and print nothing.
        let mut out = Vec::new();
        let report = run(
            &list_config(vec![PathBuf::from("-"), PathBuf::from("-")], "yes"),
            &b"no\nyes\n"[..],
            &mut out,
            Vec::new(),
        )
        .unwrap();
        assert_eq!(out, b"(standard input)\n");
        assert_eq!(report.exit_code(), 0);
    }

    #[test]
    fn list_later_read_error_after_first_selection_is_never_observed() {
        // Selection happens before the poisoned tail; list returns, error never read.
        let mut out = Vec::new();
        let mut err = Vec::new();
        let report = run(
            &list_config(vec![], "yes"),
            TailError { data: b"yes\nlater\n", pos: 0 },
            &mut out,
            &mut err,
        )
        .unwrap();
        assert_eq!(out, b"(standard input)\n");
        assert_eq!(report.exit_code(), 0);
        assert!(err.is_empty());
        // No selection: the tail error is a Read error, no name, exit 2.
        let mut out = Vec::new();
        let mut err = Vec::new();
        let report = run(
            &list_config(vec![], "yes"),
            TailError { data: b"no\nlater\n", pos: 0 },
            &mut out,
            &mut err,
        )
        .unwrap();
        assert!(out.is_empty());
        assert_eq!(report.exit_code(), 2);
        assert_eq!(String::from_utf8(err).unwrap(), "minigrep: (standard input): tail boom\n");
        // Sniff failure is not a distinct class in list mode: Read error, same diagnostic shape.
        let mut out = Vec::new();
        let mut err = Vec::new();
        let report = run(&list_config(vec![], "yes"), FailSniff, &mut out, &mut err).unwrap();
        assert!(out.is_empty());
        assert_eq!(report.exit_code(), 2);
        assert_eq!(String::from_utf8(err).unwrap(), "minigrep: (standard input): sniff boom\n");
    }

    #[test]
    fn list_error_after_earlier_listed_input_exits_two_names_remain() {
        let dir = tempdir();
        let good = dir.path().join("good");
        std::fs::write(&good, "yes\n").unwrap();
        let missing = dir.path().join("missing");
        // Good first: name printed, later missing input still errors, exit 2.
        let mut out = Vec::new();
        let mut err = Vec::new();
        let report = run(
            &list_config(vec![good.clone(), missing.clone()], "yes"),
            &[][..],
            &mut out,
            &mut err,
        )
        .unwrap();
        assert_eq!(out, format!("{}\n", good.display()).into_bytes());
        assert_eq!(report.exit_code(), 2);
        assert!(report.matched_any && report.had_error);
        assert_eq!(String::from_utf8(err).unwrap().lines().count(), 1);
        // Missing first: no name for it, later good file still lists.
        let mut out = Vec::new();
        let report = run(
            &list_config(vec![missing, good.clone()], "yes"),
            &[][..],
            &mut out,
            Vec::new(),
        )
        .unwrap();
        assert_eq!(out, format!("{}\n", good.display()).into_bytes());
        assert_eq!(report.exit_code(), 2);
    }

    #[test]
    fn list_repeated_stdin_later_operand_can_fail_after_first_listed() {
        // First `-` stops at yes; second `-` reads the remainder and hits the tail error.
        let mut out = Vec::new();
        let mut err = Vec::new();
        let report = run(
            &list_config(vec![PathBuf::from("-"), PathBuf::from("-")], "yes"),
            TailError { data: b"yes\nno\n", pos: 0 },
            &mut out,
            &mut err,
        )
        .unwrap();
        assert_eq!(out, b"(standard input)\n");
        assert!(report.matched_any && report.had_error);
        assert_eq!(report.exit_code(), 2);
        assert_eq!(String::from_utf8(err).unwrap(), "minigrep: (standard input): tail boom\n");
    }

    #[test]
    fn list_binary_stdin_names_it_with_no_report_and_no_full_scan() {
        // NUL in first line: lines/count would sniff; list does not, and stops at
        // the first selection. No binary report, just the label.
        let mut out = Vec::new();
        let report = run(
            &list_config(vec![], "needle"),
            &b"needle\0binary\nneedle again\nlast\n"[..],
            &mut out,
            Vec::new(),
        )
        .unwrap();
        assert_eq!(out, b"(standard input)\n");
        assert_eq!(report.exit_code(), 0);
        // Binary file operand lists its name; never a report.
        let dir = tempdir();
        let bin = dir.path().join("b.bin");
        std::fs::write(&bin, b"needle\0binary\nneedle\n").unwrap();
        let mut out = Vec::new();
        let report = run(&list_config(vec![bin.clone()], "needle"), &[][..], &mut out, Vec::new()).unwrap();
        assert_eq!(out, format!("{}\n", bin.display()).into_bytes());
        assert_eq!(report.exit_code(), 0);
    }

    #[test]
    fn list_output_failure_stops_remaining_operands_and_stdin() {
        let dir = tempdir();
        let first = dir.path().join("first");
        let second = dir.path().join("second");
        std::fs::write(&first, "yes\n").unwrap();
        std::fs::write(&second, "yes\n").unwrap();
        // Broken pipe: quiet, exit 0 without earlier real error; nothing later written.
        let mut out = FailWriter { kind: io::ErrorKind::BrokenPipe, attempts: Vec::new() };
        let report = run(
            &list_config(vec![first.clone(), second.clone()], "yes"),
            &[][..],
            &mut out,
            Vec::new(),
        )
        .unwrap();
        assert_eq!(report.exit_code(), 0);
        assert!(!report.had_error && !report.matched_any);
        assert_eq!(out.attempts.len(), 1, "only the first name write is attempted");
        // Broken pipe after a real error: exit 2, pipe stays quiet.
        let missing = dir.path().join("missing");
        let mut out = FailWriter { kind: io::ErrorKind::BrokenPipe, attempts: Vec::new() };
        let mut err = Vec::new();
        let report = run(
            &list_config(vec![missing, first.clone()], "yes"),
            &[][..],
            &mut out,
            &mut err,
        )
        .unwrap();
        assert_eq!(report.exit_code(), 2);
        assert!(err.is_ascii() && String::from_utf8(err.clone()).unwrap().lines().count() == 1);
        // Non-pipe output failure: diagnosed plain, exit 2.
        let mut out = FailWriter { kind: io::ErrorKind::PermissionDenied, attempts: Vec::new() };
        let mut err = Vec::new();
        let report = run(&list_config(vec![first], "yes"), &[][..], &mut out, &mut err).unwrap();
        assert_eq!(report.exit_code(), 2);
        assert_eq!(String::from_utf8(err).unwrap(), "minigrep: nope\n");
        // Failure after an earlier name was written: that name remains, later
        // operands stop. Broken pipe stays quiet (exit 0, no prior real error);
        // a non-pipe failure is diagnosed and exits 2.
        struct BudgetWriter {
            remaining: usize,
            kind: io::ErrorKind,
            buf: Vec<u8>,
        }
        impl Write for BudgetWriter {
            fn write(&mut self, b: &[u8]) -> io::Result<usize> {
                if self.remaining == 0 {
                    return Err(io::Error::new(self.kind, "budget spent"));
                }
                let n = self.remaining.min(b.len());
                self.buf.extend_from_slice(&b[..n]);
                self.remaining -= n;
                Ok(n)
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        for (kind, code, diag) in [
            (io::ErrorKind::BrokenPipe, 0, false),
            (io::ErrorKind::PermissionDenied, 2, true),
        ] {
            let dir2 = tempdir();
            let f1 = dir2.path().join("f1");
            let f2 = dir2.path().join("f2");
            std::fs::write(&f1, "yes\n").unwrap();
            std::fs::write(&f2, "yes\n").unwrap();
            let name_len = f1.as_os_str().len() + 1;
            let mut out = BudgetWriter { remaining: name_len, kind, buf: Vec::new() };
            let mut err = Vec::new();
            let report = run(
                &list_config(vec![f1.clone(), f2.clone()], "yes"),
                &[][..],
                &mut out,
                &mut err,
            )
            .unwrap();
            assert_eq!(report.exit_code(), code, "{kind:?}");
            assert_eq!(out.buf, format!("{}\n", f1.display()).into_bytes());
            assert!(report.matched_any, "first input was listed: {kind:?}");
            assert_eq!(!err.is_empty(), diag, "{kind:?}: {err:?}");
        }
        // Name write failure is not a match: later operands never run.
        let mut out = FailWriter { kind: io::ErrorKind::BrokenPipe, attempts: Vec::new() };
        let mut reader = CountingReader { data: b"yes\nrest\n".to_vec(), pos: 0 };
        let report = run(
            &list_config(vec![PathBuf::from("-"), second], "yes"),
            &mut reader,
            &mut out,
            Vec::new(),
        )
        .unwrap();
        assert_eq!(report.exit_code(), 0);
        assert_eq!(out.attempts.len(), 1);
    }

    /// PrefixMode × OutputMode × operand shape, with stdin included.
    #[test]
    fn prefix_overrides_force_decision_in_lines_and_count() {
        use crate::config::PrefixMode::*;
        let dir = tempdir();
        let f = dir.path().join("f.txt");
        let g = dir.path().join("g.txt");
        std::fs::write(&f, "yes\n").unwrap();
        std::fs::write(&g, "yes\n").unwrap();
        for mode in [OutputMode::Lines, OutputMode::Count] {
            for (prefix, single, multi) in [
                (Auto, false, true),
                (WithFilename, true, true),
                (NoFilename, false, false),
            ] {
                let one = |p: &PathBuf| -> Vec<u8> {
                    match (mode, single) {
                        (OutputMode::Lines, false) => b"yes\n".to_vec(),
                        (OutputMode::Lines, true) => format!("{}:yes\n", p.display()).into_bytes(),
                        (OutputMode::Count, false) => b"1\n".to_vec(),
                        _ => format!("{}:1\n", p.display()).into_bytes(),
                    }
                };
                // Single explicit file.
                let mut out = Vec::new();
                let report = run(
                    &prefix_config(vec![f.clone()], "yes", mode, prefix),
                    &[][..],
                    &mut out,
                    Vec::new(),
                )
                .unwrap();
                assert_eq!(out, one(&f), "{mode:?} {prefix:?} single");
                assert_eq!(report.exit_code(), 0);
                // Multiple files (duplicates would be indistinguishable under No).
                let mut out = Vec::new();
                run(
                    &prefix_config(vec![f.clone(), g.clone()], "yes", mode, prefix),
                    &[][..],
                    &mut out,
                    Vec::new(),
                )
                .unwrap();
                let expected: Vec<u8> = match (mode, multi) {
                    (OutputMode::Lines, true) => {
                        format!("{}:yes\n{}:yes\n", f.display(), g.display()).into_bytes()
                    }
                    (OutputMode::Lines, false) => b"yes\nyes\n".to_vec(),
                    (OutputMode::Count, true) => {
                        format!("{}:1\n{}:1\n", f.display(), g.display()).into_bytes()
                    }
                    (OutputMode::Count, false) => b"1\n1\n".to_vec(),
                    _ => unreachable!(),
                };
                assert_eq!(out, expected, "{mode:?} {prefix:?} multi");
                // Directory operand: Auto prefixes (recursion may yield many files),
                // overrides win; diagnostic still names the directory.
                let mut out = Vec::new();
                let mut err = Vec::new();
                let report = run(
                    &prefix_config(vec![dir.path().to_path_buf(), f.clone()], "yes", mode, prefix),
                    &[][..],
                    &mut out,
                    &mut err,
                )
                .unwrap();
                let expected = match (mode, multi) {
                    (OutputMode::Lines, true) => format!("{}:yes\n", f.display()).into_bytes(),
                    (OutputMode::Lines, false) => b"yes\n".to_vec(),
                    (OutputMode::Count, true) => format!("{}:1\n", f.display()).into_bytes(),
                    _ => b"1\n".to_vec(),
                };
                assert_eq!(out, expected, "{mode:?} {prefix:?} directory");
                assert_eq!(report.exit_code(), 2);
                let stderr = String::from_utf8(err).unwrap();
                assert!(
                    stderr.contains(&format!("minigrep: {}: Is a directory", dir.path().display())),
                    "{stderr:?}"
                );
            }
        }
    }

    #[test]
    fn prefix_overrides_apply_to_stdin_including_repeated_and_n() {
        use crate::config::PrefixMode::*;
        for mode in [OutputMode::Lines, OutputMode::Count] {
            for prefix in [Auto, WithFilename, NoFilename] {
                // Single implicit stdin operand.
                let mut c = prefix_config(vec![], "yes", mode, prefix);
                c.line_numbers = true;
                let mut out = Vec::new();
                run(&c, &b"yes\n"[..], &mut out, Vec::new()).unwrap();
                let expected: Vec<u8> = match (mode, prefix) {
                    (OutputMode::Lines, WithFilename) => b"(standard input):1:yes\n".to_vec(),
                    (OutputMode::Lines, _) => b"1:yes\n".to_vec(),
                    (OutputMode::Count, WithFilename) => b"(standard input):1\n".to_vec(),
                    _ => b"1\n".to_vec(),
                };
                assert_eq!(out, expected, "{mode:?} {prefix:?} implicit stdin -n");
                // Mixed file + stdin: overrides decide both.
                let dir = tempdir();
                let f = dir.path().join("f.txt");
                std::fs::write(&f, "yes\n").unwrap();
                let mut out = Vec::new();
                run(
                    &prefix_config(vec![f.clone(), PathBuf::from("-")], "yes", mode, prefix),
                    &b"yes\n"[..],
                    &mut out,
                    Vec::new(),
                )
                .unwrap();
                let expected = match (mode, prefix) {
                    (OutputMode::Lines, NoFilename) => b"yes\nyes\n".to_vec(),
                    (OutputMode::Lines, _) => {
                        format!("{}:yes\n(standard input):yes\n", f.display()).into_bytes()
                    }
                    (OutputMode::Count, NoFilename) => b"1\n1\n".to_vec(),
                    _ => format!("{}:1\n(standard input):1\n", f.display()).into_bytes(),
                };
                assert_eq!(out, expected, "{mode:?} {prefix:?} mixed stdin");
                // Repeated -: No makes both counts/lines bare and indistinguishable.
                let mut out = Vec::new();
                run(
                    &prefix_config(vec![PathBuf::from("-"), PathBuf::from("-")], "yes", mode, prefix),
                    &b"yes\n"[..],
                    &mut out,
                    Vec::new(),
                )
                .unwrap();
                let expected = match (mode, prefix) {
                    (OutputMode::Lines, NoFilename) => b"yes\n".to_vec(),
                    (OutputMode::Lines, _) => b"(standard input):yes\n".to_vec(),
                    (OutputMode::Count, NoFilename) => b"1\n0\n".to_vec(),
                    _ => b"(standard input):1\n(standard input):0\n".to_vec(),
                };
                assert_eq!(out, expected, "{mode:?} {prefix:?} repeated stdin");
            }
        }
    }

    #[test]
    fn prefix_overrides_do_not_change_binary_report_or_diagnostics() {
        use crate::config::PrefixMode::*;
        let dir = tempdir();
        let bin = dir.path().join("b.bin");
        std::fs::write(&bin, b"needle\0binary\nneedle\n").unwrap();
        // -h: report still names the file (report is independent of match prefix).
        for prefix in [Auto, WithFilename, NoFilename] {
            let mut out = Vec::new();
            let report = run(
                &prefix_config(vec![bin.clone()], "needle", OutputMode::Lines, prefix),
                &[][..],
                &mut out,
                Vec::new(),
            )
            .unwrap();
            assert_eq!(
                out,
                format!("{}: binary file matches\n", bin.display()).into_bytes(),
                "{prefix:?}"
            );
            assert!(report.matched_any);
            // Stdin binary report still uses the label under -h.
            let mut out = Vec::new();
            run(
                &prefix_config(vec![], "needle", OutputMode::Lines, prefix),
                &b"needle\0\n"[..],
                &mut out,
                Vec::new(),
            )
            .unwrap();
            assert_eq!(out, b"(standard input): binary file matches\n", "{prefix:?}");
        }
        // Count mode: no report; override controls only the count prefix.
        let mut out = Vec::new();
        run(
            &prefix_config(vec![bin.clone()], "needle", OutputMode::Count, NoFilename),
            &[][..],
            &mut out,
            Vec::new(),
        )
        .unwrap();
        assert_eq!(out, b"2\n");
        // -h does not strip names from diagnostics; later operands still searched.
        let missing = dir.path().join("missing");
        for mode in [OutputMode::Lines, OutputMode::Count] {
            let mut out = Vec::new();
            let mut err = Vec::new();
            let report = run(
                &prefix_config(
                    vec![missing.clone(), bin.clone()],
                    "needle",
                    mode,
                    NoFilename,
                ),
                &[][..],
                &mut out,
                &mut err,
            )
            .unwrap();
            assert_eq!(report.exit_code(), 2);
            let stderr = String::from_utf8(err).unwrap();
            assert_eq!(
                stderr,
                format!("minigrep: {}: No such file or directory\n", missing.display())
            );
            // Binary file still produces its report/count, with no match prefix.
            match mode {
                OutputMode::Lines => {
                    assert_eq!(
                        out,
                        format!("{}: binary file matches\n", bin.display()).into_bytes()
                    );
                }
                _ => assert_eq!(out, b"2\n"),
            }
        }
    }

    #[test]
    fn prefix_overrides_are_ignored_in_list_mode() {
        use crate::config::PrefixMode::*;
        let dir = tempdir();
        let f = dir.path().join("f.txt");
        let g = dir.path().join("g.txt");
        std::fs::write(&f, "yes\n").unwrap();
        std::fs::write(&g, "yes\n").unwrap();
        for prefix in [Auto, WithFilename, NoFilename] {
            for roots in [vec![f.clone()], vec![f.clone(), g.clone()]] {
                let mut out = Vec::new();
                run(
                    &prefix_config(roots.clone(), "yes", OutputMode::FilesWithMatches, prefix),
                    &[][..],
                    &mut out,
                    Vec::new(),
                )
                .unwrap();
                let expected: Vec<u8> = roots
                    .iter()
                    .flat_map(|p| format!("{}\n", p.display()).into_bytes())
                    .collect();
                assert_eq!(out, expected, "{prefix:?} {roots:?}");
            }
        }
    }
}

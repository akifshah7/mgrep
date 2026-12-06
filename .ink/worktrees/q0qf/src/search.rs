//! Per-file search: selection, inversion, binary policy, error classification.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;

use crate::error::{FileError, FileErrorKind, OutputError};
use crate::input::{sniff, LineBuffer};
use crate::matcher::Matcher;
use crate::output::OutputFormatter;

/// What this file contributed. Selection is what exit codes reflect.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FileStats {
    /// A text line was written, or a binary report was written. A binary file
    /// that fails mid-scan reports nothing and does not set this.
    pub(crate) selected_any: bool,
}

/// File failures are recorded and the run continues; output failures stop it.
#[derive(Debug)]
pub(crate) enum SearchError {
    File(FileError),
    Output(OutputError),
}

/// Stats survive an error: matches already written still count (exit is 2 regardless).
pub(crate) struct SearchOutcome {
    pub(crate) stats: FileStats,
    pub(crate) error: Option<SearchError>,
}

impl SearchOutcome {
    fn new(stats: FileStats, error: Option<SearchError>) -> Self {
        Self { stats, error }
    }
}

fn file_error(path: &Path, kind: FileErrorKind, source: io::Error) -> SearchError {
    SearchError::File(FileError {
        path: path.to_path_buf(),
        kind,
        source,
    })
}

fn output_error(source: io::Error) -> SearchError {
    SearchError::Output(OutputError { source })
}

/// Open, sniff, and search one named file. Opening follows a symlink whose
/// target is a file; a directory is a per-file error, not recursion.
pub(crate) fn search_file<W: Write + ?Sized>(
    matcher: &Matcher,
    path: &Path,
    formatter: &OutputFormatter,
    invert: bool,
    out: &mut W,
) -> SearchOutcome {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(source) => {
            return SearchOutcome::new(
                FileStats::default(),
                Some(file_error(path, FileErrorKind::Open, source)),
            );
        }
    };
    match file.metadata() {
        Ok(metadata) if metadata.is_dir() => {
            return SearchOutcome::new(
                FileStats::default(),
                Some(file_error(
                    path,
                    FileErrorKind::Directory,
                    io::Error::new(io::ErrorKind::Other, "Is a directory"),
                )),
            );
        }
        Ok(_) => {}
        Err(source) => {
            return SearchOutcome::new(
                FileStats::default(),
                Some(file_error(path, FileErrorKind::Open, source)),
            );
        }
    }
    let (binary, chained) = match sniff(file) {
        Ok(sniffed) => sniffed,
        Err(source) => {
            return SearchOutcome::new(
                FileStats::default(),
                Some(file_error(path, FileErrorKind::Sniff, source)),
            );
        }
    };
    let mut reader = BufReader::new(chained);
    search_reader(
        matcher, &mut reader, path, formatter, invert, binary, out,
    )
}

/// Search an already-open byte stream. `binary` comes from [`sniff`]; tests may
/// pass it directly. Binary files are scanned to EOF before any report.
pub(crate) fn search_reader<R: BufRead + ?Sized, W: Write + ?Sized>(
    matcher: &Matcher,
    reader: &mut R,
    path: &Path,
    formatter: &OutputFormatter,
    invert: bool,
    binary: bool,
    out: &mut W,
) -> SearchOutcome {
    let mut buffer = LineBuffer::new();
    let mut stats = FileStats::default();
    let mut binary_selected = false;
    loop {
        let line = match buffer.read_line(reader) {
            Ok(Some(line)) => line,
            Ok(None) => break,
            Err(source) => {
                // A binary file reports only after clean EOF, so a mid-scan
                // failure emits no report for that file.
                return SearchOutcome::new(
                    stats,
                    Some(file_error(path, FileErrorKind::Read, source)),
                );
            }
        };
        let selected = matcher.is_match(line.text) != invert;
        if !selected {
            continue;
        }
        if binary {
            binary_selected = true;
            continue;
        }
        if let Err(source) = formatter.write_line(out, &line) {
            return SearchOutcome::new(stats, Some(output_error(source)));
        }
        stats.selected_any = true;
    }
    if binary && binary_selected {
        if let Err(source) = formatter.write_binary_report(out) {
            return SearchOutcome::new(stats, Some(output_error(source)));
        }
        stats.selected_any = true;
    }
    SearchOutcome::new(stats, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::PatternSpec;
    use std::io::Cursor;

    fn matcher(pattern: &str) -> Matcher {
        Matcher::new(&PatternSpec {
            pattern: pattern.into(),
            fixed: false,
            ignore_case: false,
        })
        .unwrap()
    }

    fn run(input: &[u8], pattern: &str, invert: bool, binary: bool) -> (SearchOutcome, Vec<u8>) {
        let m = matcher(pattern);
        let path = Path::new("f.txt");
        let formatter = OutputFormatter::new(path, false, false);
        let mut reader = Cursor::new(input.to_vec());
        let mut out = Vec::new();
        let outcome = search_reader(
            &m,
            &mut reader,
            path,
            &formatter,
            invert,
            binary,
            &mut out,
        );
        (outcome, out)
    }

    #[test]
    fn selects_matching_lines_only() {
        let (outcome, out) = run(b"yes\nno\nyes\n", "yes", false, false);
        assert!(outcome.stats.selected_any);
        assert!(outcome.error.is_none());
        assert_eq!(out, b"yes\nyes\n");
    }

    #[test]
    fn invert_selects_non_matching_lines() {
        let (outcome, out) = run(b"yes\nno\n", "yes", true, false);
        assert_eq!(out, b"no\n");
        assert!(outcome.stats.selected_any);
    }

    #[test]
    fn invert_on_empty_file_selects_nothing() {
        let (outcome, out) = run(b"", "x", true, false);
        assert!(!outcome.stats.selected_any);
        assert!(out.is_empty());
    }

    #[test]
    fn crlf_pattern_dollar_matches_and_raw_is_printed() {
        let (outcome, out) = run(b"foo\r\nbar\r\n", "foo$", false, false);
        assert!(outcome.stats.selected_any);
        assert_eq!(out, b"foo\r\n");
    }

    #[test]
    fn invalid_utf8_lines_do_not_stop_the_file() {
        let (outcome, out) = run(
            &[b'o', b'k', b'\n', b'b', b'a', b'd', b':', 0xff, 0xfe, b'\n', b'a', b'f', b't', b'e', b'r', b'\n'],
            "after",
            false,
            false,
        );
        assert!(outcome.stats.selected_any);
        assert_eq!(out, b"after\n");
    }

    #[test]
    fn binary_emits_no_raw_bytes_and_one_report() {
        let input = b"a\0b needle\nneedle again\n";
        let (outcome, out) = run(input, "needle", false, true);
        assert!(outcome.stats.selected_any);
        assert_eq!(out, b"f.txt: binary file matches\n");
    }

    #[test]
    fn binary_without_selection_reports_nothing() {
        let (outcome, out) = run(b"a\0b\n", "absent", false, true);
        assert!(!outcome.stats.selected_any);
        assert!(out.is_empty());
    }

    /// Yields `data`, then fails once.
    struct FailAfter<'a> {
        data: &'a [u8],
        pos: usize,
    }
    impl io::Read for FailAfter<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.pos == self.data.len() {
                return Err(io::Error::new(io::ErrorKind::PermissionDenied, "boom"));
            }
            let n = (self.data.len() - self.pos).min(buf.len());
            buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
            self.pos += n;
            Ok(n)
        }
    }
    impl BufRead for FailAfter<'_> {
        fn fill_buf(&mut self) -> io::Result<&[u8]> {
            if self.pos == self.data.len() {
                return Err(io::Error::new(io::ErrorKind::PermissionDenied, "boom"));
            }
            Ok(&self.data[self.pos..])
        }
        fn consume(&mut self, amt: usize) {
            self.pos = (self.pos + amt).min(self.data.len());
        }
    }

    #[test]
    fn read_error_after_text_match_keeps_stats_and_classifies_file() {
        let m = matcher("yes");
        let path = Path::new("f.txt");
        let formatter = OutputFormatter::new(path, false, false);
        let mut reader = FailAfter {
            data: b"yes\nlater\n",
            pos: 0,
        };
        let mut out = Vec::new();
        let outcome = search_reader(
            &m, &mut reader, path, &formatter, false, false, &mut out,
        );
        assert_eq!(out, b"yes\n");
        assert!(outcome.stats.selected_any);
        assert!(matches!(
            outcome.error,
            Some(SearchError::File(FileError {
                kind: FileErrorKind::Read,
                ..
            }))
        ));
    }

    #[test]
    fn read_error_after_binary_selection_suppresses_report() {
        let m = matcher("needle");
        let path = Path::new("b.bin");
        let formatter = OutputFormatter::new(path, false, false);
        let mut reader = FailAfter {
            data: b"needle\0\n",
            pos: 0,
        };
        let mut out = Vec::new();
        let outcome = search_reader(
            &m, &mut reader, path, &formatter, false, true, &mut out,
        );
        assert!(out.is_empty());
        assert!(!outcome.stats.selected_any);
        assert!(matches!(
            outcome.error,
            Some(SearchError::File(FileError {
                kind: FileErrorKind::Read,
                ..
            }))
        ));
    }

    struct FailWriter(io::ErrorKind);
    impl Write for FailWriter {
        fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
            Err(io::Error::new(self.0, "nope"))
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn output_error_is_distinct_from_file_error() {
        let m = matcher("x");
        let path = Path::new("f.txt");
        let formatter = OutputFormatter::new(path, false, false);
        let mut reader = Cursor::new(b"x\n".to_vec());
        let mut out = FailWriter(io::ErrorKind::PermissionDenied);
        let outcome = search_reader(
            &m, &mut reader, path, &formatter, false, false, &mut out,
        );
        assert!(matches!(
            outcome.error,
            Some(SearchError::Output(OutputError { .. }))
        ));
        assert!(!outcome.stats.selected_any);
    }

    #[test]
    fn binary_report_output_error_is_distinct() {
        let m = matcher("x");
        let path = Path::new("b");
        let formatter = OutputFormatter::new(path, false, false);
        let mut reader = Cursor::new(b"x\0\n".to_vec());
        let mut out = FailWriter(io::ErrorKind::BrokenPipe);
        let outcome = search_reader(
            &m, &mut reader, path, &formatter, false, true, &mut out,
        );
        match outcome.error {
            Some(SearchError::Output(e)) => assert!(e.is_broken_pipe()),
            other => panic!("expected output error, got {}", other.is_some()),
        }
    }
}

//! Per-file search: selection, inversion, binary policy, error classification.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;

use crate::config::OutputMode;
use crate::error::{FileError, FileErrorKind, OutputError};
use crate::input::{sniff, LineBuffer};
use crate::matcher::Matcher;
use crate::output::OutputFormatter;

/// What this input contributed. Reporting, not selection alone, drives exit codes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FileStats {
    /// Lines mode: a text line was written, or a binary report was written.
    /// Count mode: a count >0 was written after clean EOF. List mode: the input's
    /// name was written. An input that fails before reporting emits nothing and
    /// does not set this (text lines already written still do); the error wins.
    pub(crate) selected_any: bool,
}

/// File failures are recorded and the run continues; output failures stop it.
#[derive(Debug)]
pub(crate) enum SearchError {
    File(FileError),
    Output(OutputError),
}

/// Stats survive an error: output already written still counts (exit is 2 regardless).
/// Count mode writes only at clean EOF; list mode returns at the first selection,
/// so a later read error is never observed.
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

/// Open and search one named file. Opening follows a symlink whose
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
    let mut reader = BufReader::new(file);
    search_buffered(matcher, &mut reader, path, formatter, invert, out)
}

/// Search an already-buffered input (a file after open/metadata checks, or the
/// caller's shared stdin reader — borrowing it, never dropping it, so bytes an
/// earlier operand buffered but did not consume stay available to a later `-`).
/// Lines and count modes sniff first (failures are per-source errors; nothing is
/// read or written before [`sniff`] returns). List mode does not sniff: it has no
/// binary policy, and skipping the 8192-byte sniff lets it stop at the first
/// selected line on a pipe instead of waiting for the sniff to finish.
pub(crate) fn search_buffered<R: BufRead + ?Sized, W: Write + ?Sized>(
    matcher: &Matcher,
    reader: &mut R,
    path: &Path,
    formatter: &OutputFormatter,
    invert: bool,
    out: &mut W,
) -> SearchOutcome {
    if formatter.mode() == OutputMode::FilesWithMatches {
        return search_reader(matcher, reader, path, formatter, invert, false, out);
    }
    let (binary, mut chained) = match sniff(reader) {
        Ok(sniffed) => sniffed,
        Err(source) => {
            return SearchOutcome::new(
                FileStats::default(),
                Some(file_error(path, FileErrorKind::Sniff, source)),
            );
        }
    };
    // Chain<Cursor<Vec<u8>>, &mut R> is BufRead when R is, so line splitting reads
    // prefix bytes directly and only touches the underlying reader past the prefix.
    search_reader(matcher, &mut chained, path, formatter, invert, binary, out)
}

/// Search an already-open byte stream. `binary` comes from [`sniff`] (lines/count);
/// list mode passes false and ignores it. Binary files are scanned to EOF before
/// any lines-mode report; count mode counts their selected lines like text lines and
/// never reports; list mode returns at the first selection.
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
    let mut selected_lines: u64 = 0;
    let mode = formatter.mode();
    loop {
        let line = match buffer.read_line(reader) {
            Ok(Some(line)) => line,
            Ok(None) => break,
            Err(source) => {
                // Lines mode reports a binary match only after clean EOF; count
                // mode reports its count only after clean EOF. A mid-scan failure
                // emits neither for this input.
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
        if mode == OutputMode::FilesWithMatches {
            // First selection qualifies the input: name it, stop reading it.
            // Nothing after this line is read, so later errors are never seen.
            if let Err(source) = formatter.write_name(out) {
                return SearchOutcome::new(stats, Some(output_error(source)));
            }
            stats.selected_any = true;
            return SearchOutcome::new(stats, None);
        }
        selected_lines = match selected_lines.checked_add(1) {
            Some(count) => count,
            None => {
                // Matches line-number overflow handling: a source error, no count.
                return SearchOutcome::new(
                    stats,
                    Some(file_error(
                        path,
                        FileErrorKind::Read,
                        io::Error::new(
                            io::ErrorKind::InvalidData,
                            "selected line count overflow",
                        ),
                    )),
                );
            }
        };
        match mode {
            OutputMode::Lines if binary => {}
            OutputMode::Lines => {
                if let Err(source) = formatter.write_line(out, &line) {
                    return SearchOutcome::new(stats, Some(output_error(source)));
                }
                stats.selected_any = true;
            }
            OutputMode::Count | OutputMode::FilesWithMatches => {}
        }
    }
    match mode {
        OutputMode::Lines => {
            if binary && selected_lines > 0 {
                if let Err(source) = formatter.write_binary_report(out) {
                    return SearchOutcome::new(stats, Some(output_error(source)));
                }
                stats.selected_any = true;
            }
        }
        OutputMode::Count => {
            if let Err(source) = formatter.write_count(out, selected_lines) {
                return SearchOutcome::new(stats, Some(output_error(source)));
            }
            if selected_lines > 0 {
                stats.selected_any = true;
            }
        }
        // List mode reaches EOF only with no selection: nothing to print.
        OutputMode::FilesWithMatches => {}
    }
    SearchOutcome::new(stats, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::PatternSpec;
    use std::io::{Cursor, Read};

    fn matcher(pattern: &str) -> Matcher {
        Matcher::new(&PatternSpec {
            pattern: pattern.into(),
            fixed: false,
            ignore_case: false,
        })
        .unwrap()
    }

    fn run(input: &[u8], pattern: &str, invert: bool, binary: bool) -> (SearchOutcome, Vec<u8>) {
        run_mode(input, pattern, invert, binary, OutputMode::Lines)
    }

    fn run_mode(
        input: &[u8],
        pattern: &str,
        invert: bool,
        binary: bool,
        mode: OutputMode,
    ) -> (SearchOutcome, Vec<u8>) {
        let m = matcher(pattern);
        let path = Path::new("f.txt");
        let formatter = OutputFormatter::new(path, false, false, mode);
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

    /// Bytes are readable only up to `stop`; past it, reads fail. List mode must
    /// never touch the poisoned tail once an earlier line is selected.
    struct PoisonAfter {
        inner: Cursor<Vec<u8>>,
        stop: u64,
    }
    impl Read for PoisonAfter {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.inner.position() >= self.stop {
                return Err(io::Error::new(io::ErrorKind::Other, "poisoned tail"));
            }
            let allowed = (self.stop - self.inner.position()).min(buf.len() as u64) as usize;
            self.inner.read(&mut buf[..allowed])
        }
    }
    impl BufRead for PoisonAfter {
        fn fill_buf(&mut self) -> io::Result<&[u8]> {
            if self.inner.position() >= self.stop {
                return Err(io::Error::new(io::ErrorKind::Other, "poisoned tail"));
            }
            let pos = self.inner.position();
            let data = self.inner.fill_buf()?;
            let allowed = (self.stop - pos).min(data.len() as u64) as usize;
            Ok(&data[..allowed])
        }
        fn consume(&mut self, amt: usize) {
            self.inner.consume(amt)
        }
    }

    fn list_on<R: BufRead + ?Sized>(
        reader: &mut R,
        pattern: &str,
        invert: bool,
        binary: bool,
    ) -> (SearchOutcome, Vec<u8>) {
        let m = matcher(pattern);
        let path = Path::new("f.txt");
        let formatter = OutputFormatter::new(path, true, true, OutputMode::FilesWithMatches);
        let mut out = Vec::new();
        let outcome = search_reader(&m, reader, path, &formatter, invert, binary, &mut out);
        (outcome, out)
    }

    #[test]
    fn list_stops_reading_at_first_selection() {
        // Stop position is exactly past the first selected line; later bytes unread.
        let cases: &[(&[u8], &str, bool, u64)] = &[
            (b"yes\nno\nyes\n", "yes", false, 4),
            (b"no\nno\nyes\ntail\n", "yes", false, 10),
            // -v selects the first non-matching line; a matching first line is skipped.
            (b"yes\nno\nlater\n", "yes", true, 7),
            // Invalid UTF-8/NUL lines are just lines; selection still stops there.
            (&[b'o', b'k', 0xff, b'\n', b'y', b'e', b's', b'\n', b'x'], "ok", false, 4),
        ];
        for &(input, pattern, invert, stop) in cases {
            let mut reader = Cursor::new(input.to_vec());
            let (outcome, out) = list_on(&mut reader, pattern, invert, false);
            assert!(outcome.stats.selected_any && outcome.error.is_none(), "{pattern:?}");
            assert_eq!(out, b"f.txt\n", "{pattern:?}");
            assert_eq!(reader.position(), stop, "{pattern:?}");
        }
        // A poisoned tail past the first selection is never observed.
        let mut reader = PoisonAfter {
            inner: Cursor::new(b"yes\npoison\n".to_vec()),
            stop: 4,
        };
        let (outcome, out) = list_on(&mut reader, "yes", false, false);
        assert!(outcome.stats.selected_any && outcome.error.is_none());
        assert_eq!(out, b"f.txt\n");
        // With no selection the poison is reached and is a Read error, no name.
        let mut reader = PoisonAfter {
            inner: Cursor::new(b"no\npoison\n".to_vec()),
            stop: 3,
        };
        let (outcome, out) = list_on(&mut reader, "yes", false, false);
        assert!(!outcome.stats.selected_any);
        assert!(matches!(
            outcome.error,
            Some(SearchError::File(ref e)) if e.kind == FileErrorKind::Read
        ));
        assert!(out.is_empty());
    }

    #[test]
    fn list_without_selection_prints_nothing_at_eof() {
        for (input, invert) in [(&b""[..], false), (b"yes\n", true), (b"no\n", false)] {
            let mut reader = Cursor::new(input.to_vec());
            let (outcome, out) = list_on(&mut reader, "yes", invert, false);
            assert!(!outcome.stats.selected_any && outcome.error.is_none());
            assert!(out.is_empty(), "input={input:?} invert={invert}");
        }
    }

    #[test]
    fn list_has_no_binary_policy_even_if_flag_set() {
        // Binary flag is ignored: the name is printed at the first selection,
        // no binary report, no scan to EOF.
        let mut reader = Cursor::new(b"yes\0binary\nyes\nlast\n".to_vec());
        let (outcome, out) = list_on(&mut reader, "yes", false, true);
        assert!(outcome.stats.selected_any && outcome.error.is_none());
        assert_eq!(out, b"f.txt\n");
        assert_eq!(reader.position(), 11);
    }

    #[test]
    fn list_skips_sniff_so_sniff_failures_are_read_errors() {
        // List mode calls search_buffered without sniffing; a reader whose first
        // read fails surfaces as Read, never Sniff, and no name is printed.
        struct FailRead;
        impl Read for FailRead {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::new(io::ErrorKind::InvalidData, "boom"))
            }
        }
        let mut reader = BufReader::new(FailRead);
        let m = matcher("yes");
        let path = Path::new("f.txt");
        let formatter = OutputFormatter::new(path, false, false, OutputMode::FilesWithMatches);
        let mut out = Vec::new();
        let outcome = search_buffered(&m, &mut reader, path, &formatter, false, &mut out);
        assert!(matches!(
            outcome.error,
            Some(SearchError::File(ref e)) if e.kind == FileErrorKind::Read
        ));
        assert!(!outcome.stats.selected_any && out.is_empty());
    }

    #[test]
    fn list_name_write_failure_is_output_error_and_not_a_match() {
        struct FailWrite;
        impl Write for FailWrite {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::Error::new(io::ErrorKind::BrokenPipe, "closed"))
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let m = matcher("yes");
        let path = Path::new("f.txt");
        let formatter = OutputFormatter::new(path, false, false, OutputMode::FilesWithMatches);
        let mut reader = Cursor::new(b"yes\nno\n".to_vec());
        let outcome = search_reader(&m, &mut reader, path, &formatter, false, false, &mut FailWrite);
        assert!(!outcome.stats.selected_any);
        assert!(matches!(outcome.error, Some(SearchError::Output(_))));
    }

    #[test]
    fn count_reports_selected_lines_not_lines_themselves() {
        let (outcome, out) = run_mode(b"yes\nno\nyes\n", "yes", false, false, OutputMode::Count);
        assert_eq!(out, b"2\n");
        assert!(outcome.stats.selected_any && outcome.error.is_none());
    }

    #[test]
    fn count_with_invert_counts_non_matching_lines() {
        let (outcome, out) = run_mode(b"yes\nno\nyes\n", "yes", true, false, OutputMode::Count);
        assert_eq!(out, b"1\n");
        assert!(outcome.stats.selected_any);
    }

    #[test]
    fn count_zero_is_printed_and_is_not_a_match() {
        for (input, invert) in [(&b""[..], false), (b"yes\n", true), (b"no\n", false)] {
            let (outcome, out) = run_mode(input, "yes", invert, false, OutputMode::Count);
            assert_eq!(out, b"0\n", "input={input:?} invert={invert}");
            assert!(!outcome.stats.selected_any && outcome.error.is_none());
        }
    }

    #[test]
    fn count_counts_a_selected_line_once_however_often_it_matches() {
        let (outcome, out) = run_mode(b"yes yes yes\n", "yes", false, false, OutputMode::Count);
        assert_eq!(out, b"1\n");
        assert!(outcome.stats.selected_any);
    }

    #[test]
    fn count_binary_counts_selected_lines_and_never_reports() {
        // NUL makes it binary; count mode still counts both selected lines and
        // emits no line bytes and no binary report.
        let input = b"a\0 needle\nneedle again\nlast\n";
        let (outcome, out) = run_mode(input, "needle", false, true, OutputMode::Count);
        assert_eq!(out, b"2\n");
        assert!(outcome.stats.selected_any);
        // Binary with nothing selected prints 0, not silence and not a report.
        let (outcome, out) = run_mode(b"a\0b\n", "absent", false, true, OutputMode::Count);
        assert_eq!(out, b"0\n");
        assert!(!outcome.stats.selected_any);
        // Binary + invert counts the non-matching lines, NUL line included.
        let (outcome, out) = run_mode(b"a\0b\nneedle\n", "needle", true, true, OutputMode::Count);
        assert_eq!(out, b"1\n");
        assert!(outcome.stats.selected_any);
    }

    #[test]
    fn count_read_error_after_selection_emits_no_count() {
        let m = matcher("yes");
        let path = Path::new("f.txt");
        let formatter = OutputFormatter::new(path, false, false, OutputMode::Count);
        let mut reader = FailAfter {
            data: b"yes\nlater\n",
            pos: 0,
        };
        let mut out = Vec::new();
        let outcome = search_reader(
            &m, &mut reader, path, &formatter, false, false, &mut out,
        );
        // Unlike lines mode (which keeps already-written matches), nothing was
        // written and the partial selection does not count as a match.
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

    #[test]
    fn count_output_error_is_distinct_and_emits_nothing() {
        let m = matcher("x");
        let path = Path::new("f.txt");
        let formatter = OutputFormatter::new(path, false, false, OutputMode::Count);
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
        let formatter = OutputFormatter::new(path, false, false, OutputMode::Lines);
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
        let formatter = OutputFormatter::new(path, false, false, OutputMode::Lines);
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
        let formatter = OutputFormatter::new(path, false, false, OutputMode::Lines);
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
        let formatter = OutputFormatter::new(path, false, false, OutputMode::Lines);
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

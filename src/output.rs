//! Exact output bytes. No locking, flushing, or per-line String allocation.

use std::io::{self, Write};
use std::path::Path;

use crate::input::Line;
use crate::config::OutputMode;

/// Path bytes as the filesystem holds them on Unix; lossy UTF-8 elsewhere.
fn path_bytes(path: &Path) -> Vec<u8> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        path.as_os_str().as_bytes().to_vec()
    }
    #[cfg(not(unix))]
    {
        path.as_os_str().to_string_lossy().as_bytes().to_vec()
    }
}

/// Formats one input's output. The display and mode decisions are made before searching.
pub(crate) struct OutputFormatter {
    path: Vec<u8>,
    show_prefix: bool,
    line_numbers: bool,
    mode: OutputMode,
}

impl OutputFormatter {
    pub(crate) fn new(
        path: &Path,
        show_prefix: bool,
        line_numbers: bool,
        mode: OutputMode,
    ) -> Self {
        Self {
            path: path_bytes(path),
            show_prefix,
            line_numbers,
            mode,
        }
    }

    /// Reporting mode; search uses it to choose lines/binary report vs count.
    pub(crate) fn mode(&self) -> OutputMode {
        self.mode
    }

    /// `[PATH:][LINE:]` followed by the original line bytes; append `\n` only
    /// when the line had no terminator, so matches never run together.
    pub(crate) fn write_line<W: Write + ?Sized>(
        &self,
        out: &mut W,
        line: &Line<'_>,
    ) -> io::Result<()> {
        if self.show_prefix {
            out.write_all(&self.path)?;
            out.write_all(b":")?;
        }
        if self.line_numbers {
            write!(out, "{}:", line.number)?;
        }
        out.write_all(line.raw)?;
        if !line.raw.ends_with(b"\n") {
            out.write_all(b"\n")?;
        }
        Ok(())
    }

    /// List mode: `NAME\n` — just the source name, no prefix rule, no separator
    /// suffix, no line number. Raw path bytes, unescaped (same rule as prefixes);
    /// stdin's name is `(standard input)`.
    pub(crate) fn write_name<W: Write + ?Sized>(&self, out: &mut W) -> io::Result<()> {
        out.write_all(&self.path)?;
        out.write_all(b"\n")
    }

    /// Count mode: `[NAME:]N\n`. Uses the match-prefix rule (unlike the binary
    /// report, a lone count needs no source name); line numbers never appear.
    pub(crate) fn write_count<W: Write + ?Sized>(
        &self,
        out: &mut W,
        count: u64,
    ) -> io::Result<()> {
        if self.show_prefix {
            out.write_all(&self.path)?;
            out.write_all(b":")?;
        }
        writeln!(out, "{count}")
    }

    /// Always names the file, independent of the match-prefix rule.
    pub(crate) fn write_binary_report<W: Write + ?Sized>(&self, out: &mut W) -> io::Result<()> {
        out.write_all(&self.path)?;
        out.write_all(b": binary file matches\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line<'a>(number: u64, raw: &'a [u8]) -> Line<'a> {
        let mut text = raw;
        if let Some((&b'\n', rest)) = text.split_last() {
            text = rest;
            if let Some((&b'\r', rest)) = text.split_last() {
                text = rest;
            }
        }
        Line { number, raw, text }
    }

    fn render(path: &Path, prefix: bool, numbers: bool, raw: &[u8]) -> Vec<u8> {
        let formatter = OutputFormatter::new(path, prefix, numbers, OutputMode::Lines);
        let mut out = Vec::new();
        formatter.write_line(&mut out, &line(7, raw)).unwrap();
        out
    }

    #[test]
    fn single_file_has_no_prefix_even_with_line_numbers() {
        assert_eq!(render(Path::new("f.txt"), false, false, b"x\n"), b"x\n");
        assert_eq!(render(Path::new("f.txt"), false, true, b"x\n"), b"7:x\n");
    }

    #[test]
    fn prefixed_output_uses_colon_separators() {
        assert_eq!(
            render(Path::new("d/f.txt"), true, true, b"x\n"),
            b"d/f.txt:7:x\n"
        );
        assert_eq!(
            render(Path::new("d/f.txt"), true, false, b"x\n"),
            b"d/f.txt:x\n"
        );
    }

    #[test]
    fn crlf_is_preserved_not_normalized() {
        assert_eq!(render(Path::new("f"), false, false, b"x\r\n"), b"x\r\n");
        assert_eq!(
            render(Path::new("f"), true, true, b"x\r\n"),
            b"f:7:x\r\n"
        );
    }

    #[test]
    fn invalid_utf8_passes_through() {
        assert_eq!(
            render(Path::new("f"), false, false, &[b'x', 0xff, 0xfe, b'\n']),
            [b'x', 0xff, 0xfe, b'\n']
        );
    }

    #[test]
    fn missing_newline_is_appended() {
        assert_eq!(render(Path::new("f"), false, false, b"x"), b"x\n");
        assert_eq!(render(Path::new("f"), true, true, b"x"), b"f:7:x\n");
    }

    #[test]
    fn empty_match_line_is_just_terminator() {
        assert_eq!(render(Path::new("f"), false, false, b"\n"), b"\n");
        assert_eq!(render(Path::new("f"), true, true, b"\n"), b"f:7:\n");
    }

    #[test]
    fn count_line_is_n_or_name_n_and_never_has_line_number() {
        // Line numbers are a lines-mode option; count mode ignores them even if set.
        for (prefix, numbers, expected) in [
            (false, false, b"7\n".as_slice()),
            (false, true, b"7\n".as_slice()),
            (true, false, b"f.txt:7\n".as_slice()),
            (true, true, b"f.txt:7\n".as_slice()),
        ] {
            let f = OutputFormatter::new(Path::new("f.txt"), prefix, numbers, OutputMode::Count);
            let mut out = Vec::new();
            f.write_count(&mut out, 7).unwrap();
            assert_eq!(out, expected);
        }
        // Zero is a real count line, not an omission.
        let f = OutputFormatter::new(Path::new("e"), false, true, OutputMode::Count);
        let mut out = Vec::new();
        f.write_count(&mut out, 0).unwrap();
        assert_eq!(out, b"0\n");
        // u64 max prints in full, no padding/sign.
        let f = OutputFormatter::new(Path::new("e"), true, false, OutputMode::Count);
        let mut out = Vec::new();
        f.write_count(&mut out, u64::MAX).unwrap();
        assert_eq!(out, b"e:18446744073709551615\n");
    }

    #[cfg(unix)]
    #[test]
    fn count_prefix_uses_path_bytes_like_line_prefix() {
        use std::os::unix::ffi::OsStrExt;
        let path = Path::new(std::ffi::OsStr::from_bytes(&[b'f', 0xff]));
        let f = OutputFormatter::new(path, true, false, OutputMode::Count);
        let mut out = Vec::new();
        f.write_count(&mut out, 3).unwrap();
        assert_eq!(out, [b'f', 0xff, b':', b'3', b'\n']);
    }

    #[test]
    fn binary_report_always_names_file() {
        for prefix in [false, true] {
            let formatter = OutputFormatter::new(Path::new("b.bin"), prefix, false, OutputMode::Lines);
            let mut out = Vec::new();
            formatter.write_binary_report(&mut out).unwrap();
            assert_eq!(out, b"b.bin: binary file matches\n");
        }
    }

    #[test]
    fn list_name_is_bare_path_regardless_of_prefix_and_line_numbers() {
        // The prefix rule and -n do not apply: list mode always just names the source.
        for prefix in [false, true] {
            for numbers in [false, true] {
                let f = OutputFormatter::new(
                    Path::new("dir/f.txt"),
                    prefix,
                    numbers,
                    OutputMode::FilesWithMatches,
                );
                let mut out = Vec::new();
                f.write_name(&mut out).unwrap();
                assert_eq!(out, b"dir/f.txt\n");
            }
        }
        // A filename containing a newline is emitted raw, not escaped.
        let f = OutputFormatter::new(Path::new("a\nb"), true, true, OutputMode::FilesWithMatches);
        let mut out = Vec::new();
        f.write_name(&mut out).unwrap();
        assert_eq!(out, b"a\nb\n");
    }

    #[cfg(unix)]
    #[test]
    fn list_name_uses_path_bytes_like_prefixes() {
        use std::os::unix::ffi::OsStrExt;
        let path = Path::new(std::ffi::OsStr::from_bytes(&[b'f', 0xff, b'\n']));
        let f = OutputFormatter::new(path, false, false, OutputMode::FilesWithMatches);
        let mut out = Vec::new();
        f.write_name(&mut out).unwrap();
        assert_eq!(out, [b'f', 0xff, b'\n', b'\n']);
    }

    #[cfg(unix)]
    #[test]
    fn unix_path_bytes_are_not_utf8_lossy() {
        use std::os::unix::ffi::OsStrExt;
        let path = Path::new(std::ffi::OsStr::from_bytes(&[b'f', 0xff]));
        assert_eq!(
            render(path, true, false, b"x\n"),
            [b'f', 0xff, b':', b'x', b'\n']
        );
    }
}

//! Typed errors for pattern setup, per-file work, traversal, and output.

use std::fmt;
use std::io;
use std::path::PathBuf;

/// Failure to compile the pattern. Detected before any file is searched.
/// Display is the one-line diagnostic contract in DESIGN.md; the crate's
/// multi-line rendering is deliberately not shown, only preserved as source.
#[derive(Debug)]
pub struct PatternError {
    /// The pattern as supplied (for `-F`, before escaping).
    pub(crate) pattern: String,
    pub(crate) source: regex::Error,
}

/// Pattern excerpt: at most this many Unicode scalar values, then `…`.
const PATTERN_EXCERPT_CHARS: usize = 48;
/// Reason excerpt: at most this many Unicode scalar values, then `…`.
const REASON_EXCERPT_CHARS: usize = 160;

/// Line/paragraph separators would break the one-physical-line contract even
/// though they are not `char::is_control`.
fn is_line_separator(ch: char) -> bool {
    matches!(ch, '\u{2028}' | '\u{2029}')
}

/// Append `ch` in a form that cannot terminate or visually break the line.
fn push_escaped(out: &mut String, ch: char) {
    match ch {
        '\\' => out.push_str("\\\\"),
        '"' => out.push_str("\\\""),
        '\n' => out.push_str("\\n"),
        '\r' => out.push_str("\\r"),
        '\t' => out.push_str("\\t"),
        c if c.is_control() || is_line_separator(c) => {
            use std::fmt::Write as _;
            let _ = write!(out, "\\u{{{:x}}}", c as u32);
        }
        c => out.push(c),
    }
}

/// First `max` scalar values of `s`, with `…` appended when truncated, escaped.
fn escaped_excerpt(s: &str, max: usize) -> String {
    let mut chars = s.chars();
    let mut out = String::new();
    for _ in 0..max {
        match chars.next() {
            Some(ch) => push_escaped(&mut out, ch),
            None => return out,
        }
    }
    if chars.next().is_some() {
        out.push('…');
    }
    out
}

/// Strip the regex crate's rendering down to its reason. Syntax errors are a
/// preformatted block ending in `error: <reason>` (a multi-line pattern inserts
/// line-number notes before it); anything else is already a single line.
fn reason_from_message(message: &str) -> &str {
    let mut last_nonempty = None;
    for line in message.lines().rev() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(reason) = line.strip_prefix("error:") {
            let reason = reason.trim();
            if reason.is_empty() {
                // A content-free reason line is not useful fallback text.
                continue;
            }
            return reason;
        }
        if last_nonempty.is_none() {
            last_nonempty = Some(line);
        }
    }
    last_nonempty.unwrap_or("regex error")
}

fn reason(source: &regex::Error) -> String {
    let message = source.to_string();
    let reason = match source {
        regex::Error::Syntax(_) => reason_from_message(&message),
        _ => {
            let trimmed = message.trim();
            if trimmed.is_empty() {
                "regex error"
            } else {
                trimmed
            }
        }
    };
    escaped_excerpt(reason, REASON_EXCERPT_CHARS)
}

impl fmt::Display for PatternError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "invalid pattern \"{}\": {}",
            escaped_excerpt(&self.pattern, PATTERN_EXCERPT_CHARS),
            reason(&self.source)
        )
    }
}

impl std::error::Error for PatternError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.source)
    }
}

/// Errors that abort setup before any search work begins.
#[derive(Debug)]
pub enum FatalError {
    Pattern(PatternError),
}

impl fmt::Display for FatalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pattern(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for FatalError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Pattern(error) => Some(error),
        }
    }
}

/// Which part of per-file handling failed. Typed for classification and tests;
/// deliberately not shown in the diagnostic (see DESIGN.md).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FileErrorKind {
    Open,
    Directory,
    Sniff,
    Read,
}

/// The plain reason for a file failure: the source's Display with one trailing
/// ` (os error N)` suffix removed, grep-style. `N` is optional `-` then ASCII
/// digits. Anything else (including a missing reason before the tail) is kept.
fn plain_io_reason(message: &str) -> &str {
    const MARKER: &str = " (os error ";
    let Some(idx) = message.rfind(MARKER) else {
        return message;
    };
    let Some(inner) = message[idx + MARKER.len()..].strip_suffix(')') else {
        return message;
    };
    let digits = inner.strip_prefix('-').unwrap_or(inner);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return message;
    }
    let reason = &message[..idx];
    if reason.trim().is_empty() {
        return message;
    }
    reason
}

/// Per-file failure: recorded, diagnosed, and the run continues. Display is the
/// one-line `PATH: REASON` contract; the kind is not printed. Source preserved.
#[derive(Debug)]
pub(crate) struct FileError {
    pub(crate) path: PathBuf,
    /// Typed for classification and asserted by tests; never printed.
    #[allow(dead_code)]
    pub(crate) kind: FileErrorKind,
    pub(crate) source: io::Error,
}

impl fmt::Display for FileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = self.source.to_string();
        write!(
            f,
            "{}: {}",
            self.path.to_string_lossy(),
            plain_io_reason(&message)
        )
    }
}

/// Traversal failure, forged in Stage 2; kept typed from the start.
#[allow(dead_code)]
#[derive(Debug)]
pub(crate) struct WalkError {
    pub(crate) path: Option<PathBuf>,
    pub(crate) source: walkdir::Error,
}

#[allow(dead_code)]
impl fmt::Display for WalkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.path {
            Some(path) => write!(f, "{}: {}", path.to_string_lossy(), self.source),
            None => write!(f, "{}", self.source),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pattern_error(pattern: &str) -> PatternError {
        regex::bytes::RegexBuilder::new(pattern)
            .build()
            .map_err(|source| PatternError {
                pattern: pattern.into(),
                source,
            })
            .unwrap_err()
    }

    fn assert_one_line(rendered: &str) {
        assert_eq!(
            rendered.chars().filter(|c| *c == '\n' || *c == '\r').count(),
            0,
            "diagnostic must be one physical line: {rendered:?}"
        );
        for sep in ['\u{2028}', '\u{2029}', '\u{85}'] {
            assert!(!rendered.contains(sep), "{rendered:?}");
        }
    }

    #[test]
    fn syntax_error_is_one_line_naming_pattern_and_reason() {
        let rendered = pattern_error("foo(").to_string();
        assert_eq!(rendered, r#"invalid pattern "foo(": unclosed group"#);
        assert_one_line(&rendered);
    }

    #[test]
    fn caret_art_and_crate_banner_are_not_shown() {
        for pattern in ["foo(", "a{2,1}", "(?=a)", r"\1", "*", "(?P<n>a)(?P<n>b)"] {
            let rendered = pattern_error(pattern).to_string();
            assert_one_line(&rendered);
            for leaked in ["regex parse error", "^", "    "] {
                assert!(
                    !rendered.contains(leaked),
                    "{pattern:?} leaked {leaked:?}: {rendered:?}"
                );
            }
            assert!(rendered.starts_with("invalid pattern \""), "{rendered}");
        }
    }

    #[test]
    fn unsupported_features_keep_their_reason() {
        let look = pattern_error("(?=a)").to_string();
        assert!(look.contains("look-around"), "{look}");
        let backref = pattern_error(r"\1").to_string();
        assert!(backref.contains("backreferences are not supported"), "{backref}");
    }

    #[test]
    fn multi_line_pattern_does_not_break_the_line() {
        let rendered = pattern_error("foo(\nbar)\n[").to_string();
        assert_one_line(&rendered);
        // Pattern is echoed escaped, not reproduced.
        assert!(rendered.contains(r"foo(\nbar)\n["), "{rendered}");
        assert!(!rendered.contains("on line"), "{rendered}");
    }

    #[test]
    fn control_and_separator_characters_are_escaped() {
        let pattern = "a\tb\u{7}\u{1b}c\u{2028}d\u{2029}e\u{85}f\"g\\h";
        let rendered = pattern_error(&format!("{pattern}(")).to_string();
        assert_one_line(&rendered);
        for escaped in [r"\t", r"\u{7}", r"\u{1b}", r"\u{2028}", r"\u{2029}", r"\u{85}", r#"\""#, r"\\"] {
            assert!(rendered.contains(escaped), "{rendered} lost {escaped}");
        }
    }

    #[test]
    fn long_pattern_is_an_excerpt_not_the_whole_pattern() {
        let pattern = format!("{}(", "a".repeat(200));
        let rendered = pattern_error(&pattern).to_string();
        assert_one_line(&rendered);
        let expected_excerpt = "a".repeat(PATTERN_EXCERPT_CHARS);
        assert!(
            rendered.starts_with(&format!(r#"invalid pattern "{expected_excerpt}…": "#)),
            "{rendered}"
        );
        assert!(!rendered.contains(&"a".repeat(PATTERN_EXCERPT_CHARS + 1)));
    }

    #[test]
    fn multibyte_pattern_excerpt_counts_scalars() {
        let pattern = format!("{}(", "é".repeat(PATTERN_EXCERPT_CHARS + 10));
        let rendered = pattern_error(&pattern).to_string();
        let expected = format!("invalid pattern \"{}…\": ", "é".repeat(PATTERN_EXCERPT_CHARS));
        assert!(rendered.starts_with(&expected), "{rendered}");
    }

    #[test]
    fn reason_excerpt_is_capped() {
        let long = "x".repeat(REASON_EXCERPT_CHARS + 50);
        let excerpt = escaped_excerpt(&long, REASON_EXCERPT_CHARS);
        assert_eq!(excerpt.chars().count(), REASON_EXCERPT_CHARS + 1);
        assert!(excerpt.ends_with('…'));
    }

    #[test]
    fn reason_extraction_takes_trailing_error_line() {
        let message = "regex parse error:\n~~~~~~~~\n1: foo(\n      ^\n~~~~~~~~\non line 1 (column 4) through line 1 (column 4)\nerror: unclosed group";
        assert_eq!(reason_from_message(message), "unclosed group");
    }

    #[test]
    fn reason_extraction_falls_back_to_last_nonempty_line() {
        assert_eq!(
            reason_from_message("regex parse error:\n    ^\nsomething went wrong\n\n"),
            "something went wrong"
        );
        assert_eq!(reason_from_message("\n  \n"), "regex error");
        assert_eq!(reason_from_message("error: "), "regex error");
        // A trailing empty reason does not hide an earlier real one.
        assert_eq!(reason_from_message("error: real\nerror: "), "real");
    }

    #[test]
    fn reason_extraction_prefers_last_error_line() {
        // Defensive: if a future crate emits more than one, the final one wins.
        assert_eq!(
            reason_from_message("error: first\nnotes\nerror: second"),
            "second"
        );
    }

    #[test]
    fn source_is_preserved() {
        let error = pattern_error("foo(");
        let source = std::error::Error::source(&error).unwrap();
        assert!(source.to_string().contains("unclosed group"));
        assert!(source.to_string().contains('\n'), "full rendering kept");
    }

    #[test]
    fn plain_io_reason_strips_only_a_trailing_os_error_tail() {
        for (input, expected) in [
            (
                "No such file or directory (os error 2)",
                "No such file or directory",
            ),
            ("Permission denied (os error 13)", "Permission denied"),
            ("Access is denied. (os error 5)", "Access is denied."),
            ("weird (os error -2)", "weird"),
            // Not a well-formed tail: keep everything.
            ("boom (os error x)", "boom (os error x)"),
            ("boom (os error )", "boom (os error )"),
            ("boom (os error 2", "boom (os error 2"),
            ("boom (os error 2) extra", "boom (os error 2) extra"),
            ("boom (os error 2))", "boom (os error 2))"),
            ("boom (os error 2) ", "boom (os error 2) "),
            ("(os error 2)", "(os error 2)"),
            // No tail at all (custom io::Error Display).
            ("boom", "boom"),
            ("Is a directory", "Is a directory"),
        ] {
            assert_eq!(plain_io_reason(input), expected, "{input}");
        }
    }

    #[test]
    fn plain_io_reason_strips_only_the_last_tail() {
        assert_eq!(
            plain_io_reason("wrap (os error 1): inner (os error 2)"),
            "wrap (os error 1): inner"
        );
    }

    #[test]
    fn file_error_display_is_path_colon_plain_reason_without_kind() {
        for (kind, source, expected_reason) in [
            (
                FileErrorKind::Open,
                io::Error::from_raw_os_error(2),
                io::Error::from_raw_os_error(2).to_string(),
            ),
            (
                FileErrorKind::Read,
                io::Error::new(io::ErrorKind::PermissionDenied, "boom"),
                "boom".to_string(),
            ),
            (
                FileErrorKind::Sniff,
                io::Error::from_raw_os_error(5),
                io::Error::from_raw_os_error(5).to_string(),
            ),
            (
                FileErrorKind::Directory,
                io::Error::new(io::ErrorKind::Other, "Is a directory"),
                "Is a directory".to_string(),
            ),
        ] {
            let error = FileError {
                path: PathBuf::from("some/file.txt"),
                kind,
                source,
            };
            let rendered = error.to_string();
            let expected_reason = plain_io_reason(&expected_reason).to_string();
            assert_eq!(
                rendered,
                format!("some/file.txt: {expected_reason}"),
                "{kind:?}"
            );
            for leaked in ["open:", "read:", "sniff:", "directory:", "(os error "] {
                assert!(!rendered.contains(leaked), "{kind:?}: {rendered}");
            }
        }
    }

    #[test]
    fn file_error_preserves_source_including_tail() {
        let error = FileError {
            path: PathBuf::from("nope.txt"),
            kind: FileErrorKind::Open,
            source: io::Error::from_raw_os_error(2),
        };
        let source = error.source.to_string();
        assert!(source.contains("(os error 2)"), "{source}");
        assert!(!error.to_string().contains("(os error 2)"));
    }

    #[test]
    fn output_error_display_is_plain_reason_source_preserved() {
        for source in [
            io::Error::from_raw_os_error(13),
            io::Error::new(io::ErrorKind::Other, "boom"),
            io::Error::new(io::ErrorKind::Other, "wrap (os error 1): inner (os error 2)"),
            io::Error::new(io::ErrorKind::Other, "malformed (os error x)"),
        ] {
            let original = source.to_string();
            let error = OutputError { source };
            let rendered = error.to_string();
            assert_eq!(rendered, plain_io_reason(&original));
            assert_eq!(error.source.to_string(), original, "source must keep tail");
        }
        // Raw OS error really renders with the tail on this platform, and is stripped.
        let error = OutputError {
            source: io::Error::from_raw_os_error(13),
        };
        assert!(error.source.to_string().contains("(os error 13)"));
        assert!(!error.to_string().contains("(os error"));
        // Broken pipe Display is plain too, though the runner never diagnoses it.
        let bp = OutputError {
            source: io::Error::from(io::ErrorKind::BrokenPipe),
        };
        assert!(bp.is_broken_pipe());
        assert!(!bp.to_string().contains("(os error"));
    }

    #[test]
    fn escaped_excerpt_exact_boundary() {
        let exact = "a".repeat(PATTERN_EXCERPT_CHARS);
        assert_eq!(escaped_excerpt(&exact, PATTERN_EXCERPT_CHARS), exact);
        let over = format!("{exact}b");
        assert_eq!(
            escaped_excerpt(&over, PATTERN_EXCERPT_CHARS),
            format!("{exact}…")
        );
    }
}

/// Stdout write/flush failure. The run stops; this is never a per-file error.
/// Display is the plain-reason contract: source Display with one trailing
/// ` (os error N)` stripped; source preserved unchanged.
#[derive(Debug)]
pub struct OutputError {
    pub source: io::Error,
}

impl OutputError {
    pub(crate) fn is_broken_pipe(&self) -> bool {
        self.source.kind() == io::ErrorKind::BrokenPipe
    }
}

impl fmt::Display for OutputError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = self.source.to_string();
        f.write_str(plain_io_reason(&message))
    }
}

impl std::error::Error for OutputError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.source)
    }
}

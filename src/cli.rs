//! clap wiring and usage-error rendering. The library never sees argv.
//! Usage errors are rendered here per DESIGN.md, never clap's default block.

use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;

use clap::Parser;
use minigrep::{PatternSpec, RunConfig, SearchConfig, WalkConfig};

/// The one usage line printed for every usage error; also overrides clap's help usage.
pub(crate) const USAGE_LINE: &str = "Usage: minigrep [OPTIONS] [-e] PATTERN PATH...";

/// Reason excerpt cap, matching the pattern-diagnostic contract.
const REASON_EXCERPT_CHARS: usize = 160;

#[derive(Parser)]
#[command(
    name = "minigrep",
    version,
    override_usage = "minigrep [OPTIONS] [-e] PATTERN PATH...",
    about = "Search named files for a pattern and print matching lines",
    long_about = "Search named files for a pattern and print matching lines.\n\n\
                  PATTERN is Rust regex syntax by default (linear-time; no \
                  backreferences or look-around). -F treats it as a fixed string, \
                  -i matches case-insensitively (Unicode-aware), -v selects lines \
                  that do not match, -n prints 1-based line numbers. An empty \
                  pattern matches every line (with -v, none are selected).\n\n\
                  Matches are bytes: file contents need not be UTF-8, and matching \
                  lines are printed exactly as read (CRLF preserved). A file whose \
                  first 8192 bytes contain NUL is binary: no line bytes are printed; \
                  if any line is selected the single report 'PATH: binary file matches' \
                  is printed and counts as a match.\n\n\
                  This build searches named files only; directory operands are an \
                  error and there is no recursive skip-list behavior yet. '-' as a \
                  PATH is rejected; standard input is not supported. Multiple PATH \
                  operands are searched in order and prefix every match with PATH; \
                  a single file operand prints no prefix. Duplicate operands are \
                  searched twice.\n\n\
                  Exit codes: 0 = at least one line selected/reported; 1 = none and no \
                  error; 2 = any error (invalid pattern or usage, file, output, or \
                  stderr failure), even if matches were printed. A broken pipe stops \
                  the search quietly: exit 0 unless a real error already occurred, then 2.",
    after_help = "Examples:\n  minigrep needle haystack.txt\n  minigrep -n -i 'error|warn' log.txt other.log\n  minigrep -F 'a.c+' literal.txt\n  minigrep -e -leading-dash file.txt"
)]
struct Cli {
    /// Treat PATTERN as a fixed string, not a regex
    #[arg(short = 'F', long = "fixed-strings")]
    fixed: bool,
    /// Case-insensitive matching (Unicode-aware)
    #[arg(short = 'i', long = "ignore-case")]
    ignore_case: bool,
    /// Select lines that do NOT match
    #[arg(short = 'v', long = "invert-match")]
    invert: bool,
    /// Print 1-based line numbers
    #[arg(short = 'n', long = "line-number")]
    line_numbers: bool,
    /// Pattern (use when it begins with '-'); all positional arguments are then PATHs
    #[arg(short = 'e', long = "regexp", value_name = "PATTERN", allow_hyphen_values = true)]
    regexp: Option<String>,
    /// PATTERN followed by PATH..., or PATH... when -e is given
    #[arg(value_name = "PATTERN_OR_PATH")]
    args: Vec<OsString>,
}

/// Operand validation or clap parse failure; rendered as two lines by [`render_usage_error`].
pub(crate) struct UsageError {
    reason: String,
}

impl UsageError {
    fn new(reason: impl Into<String>) -> Self {
        Self {
            reason: reason_excerpt(&reason.into()),
        }
    }
}

/// `--help`/`--version`: clap's own output, exit 0. Not a usage error.
pub(crate) enum Parsed {
    Run(RunConfig),
    Help(clap::Error),
}

/// Line/paragraph separators would break the one-physical-line contract.
fn is_line_separator(ch: char) -> bool {
    matches!(ch, '\u{2028}' | '\u{2029}')
}

/// Control characters escaped (`\n`, `\r`, `\t`, `\u{…}`); printable text kept.
fn push_escaped(out: &mut String, ch: char) {
    match ch {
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

/// First `max` scalar values, `…` when truncated, control characters escaped.
fn excerpt(s: &str, max: usize) -> String {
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

fn reason_excerpt(reason: &str) -> String {
    excerpt(reason, REASON_EXCERPT_CHARS)
}

/// Condense clap's multi-line rendering to its reason: first non-empty line,
/// leading `error:` removed. Tips/usage/help lines are dropped by the caller.
fn clap_reason(error: &clap::Error) -> String {
    let rendered = error.to_string();
    let first = rendered
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("invalid arguments");
    // Strip any leading `error:` prefixes; one with nothing after it is no reason.
    let mut reason = first;
    while let Some(rest) = reason.strip_prefix("error:") {
        reason = rest.trim();
    }
    if reason.is_empty() {
        reason = "invalid arguments";
    }
    reason_excerpt(reason)
}

/// Missing operands are validated here, not by clap, so the reason can say
/// which of PATTERN/PATH is absent.
fn config_from(cli: Cli) -> Result<RunConfig, UsageError> {
    let mut args = cli.args.into_iter();
    let pattern = match cli.regexp {
        Some(pattern) => pattern,
        None => match args.next() {
            Some(first) => first
                .into_string()
                .map_err(|_| UsageError::new("PATTERN must be valid UTF-8"))?,
            None => return Err(UsageError::new("missing PATTERN and PATH")),
        },
    };
    let roots: Vec<PathBuf> = args.map(PathBuf::from).collect();
    if roots.is_empty() {
        return Err(UsageError::new("missing PATH"));
    }
    if roots.iter().any(|root| root.as_os_str() == "-") {
        return Err(UsageError::new(
            "'-' (standard input) is not supported; name a file",
        ));
    }

    Ok(RunConfig {
        pattern: PatternSpec {
            pattern,
            fixed: cli.fixed,
            ignore_case: cli.ignore_case,
        },
        search: SearchConfig {
            invert: cli.invert,
        },
        // Stage 2 consumes these; the explicit-file slice does not recurse.
        walk: WalkConfig {
            skip_hidden: true,
            skip_target: true,
        },
        line_numbers: cli.line_numbers,
        roots,
    })
}

/// Parse argv (excluding argv[0] handling is clap's concern).
pub(crate) fn parse_from<I, T>(itr: I) -> Result<Parsed, UsageError>
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    match Cli::try_parse_from(itr) {
        Ok(cli) => config_from(cli).map(Parsed::Run),
        Err(error) => match error.kind() {
            clap::error::ErrorKind::DisplayHelp | clap::error::ErrorKind::DisplayVersion => {
                Ok(Parsed::Help(error))
            }
            _ => Err(UsageError::new(clap_reason(&error))),
        },
    }
}

/// Exactly two physical lines: what is wrong, then the one usage line.
pub(crate) fn render_usage_error<W: Write>(out: &mut W, error: &UsageError) -> std::io::Result<()> {
    writeln!(out, "minigrep: {}", error.reason)?;
    writeln!(out, "{USAGE_LINE}")
}

/// Test-visible reason, so integration behavior can be pinned without argv.
#[cfg(test)]
pub(crate) fn reason(error: &UsageError) -> &str {
    &error.reason
}

#[cfg(test)]
pub(crate) fn help_is_help(error: &clap::Error) -> bool {
    matches!(
        error.kind(),
        clap::error::ErrorKind::DisplayHelp | clap::error::ErrorKind::DisplayVersion
    )
}

/// Expose clap's command for tests that need to construct errors.
#[cfg(test)]
pub(crate) fn command() -> clap::Command {
    use clap::CommandFactory;
    Cli::command()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Parsed, UsageError> {
        let mut argv = vec!["minigrep"];
        argv.extend_from_slice(args);
        parse_from(argv)
    }

    fn usage(args: &[&str]) -> UsageError {
        match parse(args) {
            Err(error) => error,
            Ok(_) => panic!("expected usage error for {args:?}"),
        }
    }

    #[test]
    fn missing_operand_reasons_say_what_is_missing() {
        assert_eq!(reason(&usage(&[])), "missing PATTERN and PATH");
        assert_eq!(reason(&usage(&["-F"])), "missing PATTERN and PATH");
        assert_eq!(reason(&usage(&["needle"])), "missing PATH");
        assert_eq!(reason(&usage(&["-e", "needle"])), "missing PATH");
        assert_eq!(reason(&usage(&["-n", "-i", "needle"])), "missing PATH");
    }

    #[test]
    fn missing_option_value_and_unknown_flag_are_condensed() {
        let missing_value = reason(&usage(&["--regexp"])).to_string();
        assert!(
            missing_value.contains("--regexp"),
            "{missing_value}"
        );
        assert!(!missing_value.contains('\n'), "{missing_value}");
        let unknown = reason(&usage(&["--bogus", "needle", "f"])).to_string();
        assert!(unknown.contains("--bogus"), "{unknown}");
        assert!(!unknown.contains("tip:"), "{unknown}");
        assert!(!unknown.contains("Usage:"), "{unknown}");
        assert!(!unknown.contains("For more information"), "{unknown}");
    }

    #[test]
    fn stdin_dash_is_rejected() {
        assert_eq!(
            reason(&usage(&["needle", "-"])),
            "'-' (standard input) is not supported; name a file"
        );
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_pattern_is_rejected() {
        use std::os::unix::ffi::OsStrExt;
        let pattern = OsString::from(std::ffi::OsStr::from_bytes(&[b'n', 0xff]));
        let parsed = parse_from(vec![OsString::from("minigrep"), pattern, OsString::from("f")]);
        assert_eq!(
            parsed.err().map(|e| reason(&e).to_string()),
            Some("PATTERN must be valid UTF-8".to_string())
        );
    }

    #[test]
    fn help_and_version_are_not_usage_errors() {
        for flag in ["--help", "--version"] {
            match parse(&[flag]) {
                Ok(Parsed::Help(error)) => assert!(help_is_help(&error)),
                other => panic!("{flag}: {}", other.is_ok()),
            }
        }
    }

    #[test]
    fn render_is_exactly_two_lines() {
        let mut out = Vec::new();
        render_usage_error(&mut out, &usage(&[])).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            format!("minigrep: missing PATTERN and PATH\n{USAGE_LINE}\n")
        );
    }

    #[test]
    fn render_escapes_control_characters_and_caps() {
        let error = UsageError::new(format!("a\nb\u{7}{}", "c".repeat(500)));
        let mut out = Vec::new();
        render_usage_error(&mut out, &error).unwrap();
        let text = String::from_utf8(out).unwrap();
        let lines: Vec<_> = text.lines().collect();
        assert_eq!(lines.len(), 2, "{text:?}");
        assert!(lines[0].starts_with("minigrep: a\\nb\\u{7}"), "{text:?}");
        assert!(lines[0].ends_with('…'), "{text:?}");
        assert_eq!(lines[1], USAGE_LINE);
    }

    #[test]
    fn clap_reason_falls_back_on_empty_rendering() {
        // Constructing a raw clap error with empty text is not directly possible;
        // pin the helper's fallback through a normal error plus edge strings instead.
        let error = command().error(clap::error::ErrorKind::InvalidValue, "  \n  ");
        assert_eq!(clap_reason(&error), "invalid arguments");
        let error = command().error(clap::error::ErrorKind::InvalidValue, "error: \ntip: x");
        assert_eq!(clap_reason(&error), "invalid arguments");
        let error = command().error(clap::error::ErrorKind::InvalidValue, "error: real reason");
        assert_eq!(clap_reason(&error), "real reason");
    }

    #[test]
    fn parse_success_maps_config() {
        match parse(&["-n", "-i", "-F", "needle", "a", "b"]) {
            Ok(Parsed::Run(config)) => {
                assert_eq!(config.pattern.pattern, "needle");
                assert!(config.pattern.fixed && config.pattern.ignore_case);
                assert!(config.line_numbers);
                assert_eq!(config.roots, [PathBuf::from("a"), PathBuf::from("b")]);
            }
            other => panic!("expected run config: {}", other.is_ok()),
        }
    }
}

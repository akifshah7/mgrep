//! clap wiring and usage-error rendering. The library never sees argv.
//! Usage errors are rendered here per DESIGN.md, never clap's default block.

use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;

use clap::Parser;
use minigrep::{OutputMode, PatternSpec, PrefixMode, RunConfig, SearchConfig, WalkConfig};

/// The one usage line printed for every usage error; also overrides clap's help usage.
pub(crate) const USAGE_LINE: &str = "Usage: minigrep [OPTIONS] [-e] PATTERN [PATH...]";

/// Reason excerpt cap, matching the pattern-diagnostic contract.
const REASON_EXCERPT_CHARS: usize = 160;

#[derive(Parser)]
#[command(
    name = "minigrep",
    version,
    override_usage = "minigrep [OPTIONS] [-e] PATTERN [PATH...]",
    // -h is the no-filename override (grep-style), not help; --help remains.
    disable_help_flag = true,
    about = "Search files or standard input for a pattern",
    long_about = "Search named files, or standard input, for a pattern. Output modes: by \
                  default prints each selected line; with -c/--count it instead prints \
                  one count per input of how many lines were selected; with \
                  -l/--files-with-matches it prints just the name of each input that \
                  selects at least one line, then stops searching that input. -c and -l \
                  are mutually exclusive.\n\n\
                  PATTERN is Rust regex syntax, not a glob; use -F to match it literally.\n\
                  The regex is linear-time; no backreferences or look-around. -i matches \
                  case-insensitively with simple case folding, not full caseless \
                  matching; -v selects lines \
                  that do not match, -n prints 1-based line numbers (ignored with \
                  -c/-l). An empty pattern matches every line (with -v, none are \
                  selected).\n\n\
                  With no PATH, or with '-' as a PATH, standard input is searched \
                  (no tty check: a terminal stdin blocks until EOF). Stdin is named \
                  '(standard input)' in prefixed output, binary reports, count \
                  prefixes, list-mode name lines and errors. Repeated '-' operands \
                  share the one stdin stream: -c reads it to EOF and later ones \
                  print 0; -l may stop at the first selected line and leave the \
                  remainder for a later '-'.\n\n\
                  Matches are bytes: file contents need not be UTF-8, and matching \
                  lines are printed exactly as read (CRLF preserved). A source whose \
                  first 8192 bytes contain NUL is binary: in lines mode no line \
                  bytes are printed and, if any line is selected, the single report \
                  'NAME: binary file matches' is printed and counts as a match; with \
                  -c binary sources are counted like text and no report is printed; \
                  -l does not sniff and stops at the first selection, printing just \
                  the name.\n\n\
                  With -c, after an input reaches a clean EOF exactly one line is \
                  printed: 'N' for a single input, or 'NAME:N' when multiple \
                  inputs/directories require prefixes. N counts selected lines (with \
                  -v, the non-matching ones), not occurrences, and is printed even \
                  when 0. An input that fails emits no count; other inputs still \
                  report theirs, and the error exits 2.\n\n\
                  With -l, an input that selects at least one line has its name \
                  printed exactly once and is then abandoned: 'NAME' (the PATH as \
                  given, or '(standard input)' for stdin), no prefix rule, no line \
                  number, no match text, even for a single input. Duplicate operands \
                  print once per occurrence. Inputs with no selection print nothing. \
                  An input that fails before any selection prints no name; other \
                  inputs still report, and the error exits 2.\n\n\
                  This build does not recurse; directory operands are an error and there \
                  is no recursive skip-list behavior yet. Operands are searched in \
                  order. By default lines/count prefix with NAME when there are \
                  multiple operands or any directory operand, and print no prefix \
                  for a single file/stdin (-n gives LINE:TEXT). -H forces prefixes \
                  on even for a single input (stdin becomes '(standard input):...', \
                  counts '(standard input):N'); -h forces them off even for multiple \
                  inputs/directories (bare lines/counts, indistinguishable by design). \
                  If both are given the last on the command line wins. List mode \
                  ignores both (always just the name); the binary report and \
                  diagnostics always name the source regardless. Duplicate file \
                  operands are searched twice.\n\n\
                  Exit codes: 0 = at least one line printed, a binary report printed, \
                  at least one input reported a count >0 (with -c), or at least one \
                  input's name was printed (with -l); 1 = none and no error; 2 = any \
                  error (invalid pattern or usage, file/stdin, output, or stderr \
                  failure), even if matches/counts/names were printed. A broken pipe \
                  stops the search quietly: exit 0 unless a real error already occurred, \
                  then 2.",
    after_help = "Examples:\n  minigrep needle haystack.txt\n  minigrep -n -i 'error|warn' log.txt other.log\n  minigrep -c -v needle haystack.txt\n  minigrep -H needle haystack.txt      # force prefix on a single file
  minigrep -h needle one.txt two.txt   # force prefixes off
  minigrep -l needle haystack.txt other.txt
  printf 'x\\n' | minigrep x\n  minigrep -F 'a.c+' literal.txt\n  minigrep -e -leading-dash file.txt"
)]
struct Cli {
    /// Treat PATTERN as a fixed string, not a regex
    #[arg(short = 'F', long = "fixed-strings")]
    fixed: bool,
    /// Case-insensitive matching (simple case folding)
    #[arg(short = 'i', long = "ignore-case")]
    ignore_case: bool,
    /// Select lines that do NOT match
    #[arg(short = 'v', long = "invert-match")]
    invert: bool,
    /// Print 1-based line numbers (ignored with -c/-l)
    #[arg(short = 'n', long = "line-number")]
    line_numbers: bool,
    /// Print the count of selected lines per input instead of the lines
    #[arg(short = 'c', long = "count")]
    count: bool,
    /// Print just the name of each input that has at least one selected line
    #[arg(short = 'l', long = "files-with-matches")]
    list: bool,
    /// Force filename prefixes on, even for a single file or stdin (lines/count; -l ignores)
    #[arg(short = 'H', long = "with-filename", overrides_with = "no_filename")]
    with_filename: bool,
    /// Force filename prefixes off, even for multiple files/directories (lines/count; -l ignores)
    #[arg(short = 'h', long = "no-filename", overrides_with = "with_filename")]
    no_filename: bool,
    /// Print help
    #[arg(long = "help", action = clap::ArgAction::Help)]
    help: Option<bool>,
    /// Pattern (use when it begins with '-'); all positional arguments are then PATHs
    #[arg(short = 'e', long = "regexp", value_name = "PATTERN", allow_hyphen_values = true)]
    regexp: Option<String>,
    /// PATTERN followed by optional PATH..., or PATH... when -e is given; no PATH (or '-') reads stdin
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

/// Operand validation is ours, not clap's, so the reason can name what is missing.
/// PATH is optional: none means one implicit stdin operand (handled by `run`).
/// `-` is kept as a PATH operand; `run` treats it as stdin.
fn config_from(cli: Cli) -> Result<RunConfig, UsageError> {
    let mut args = cli.args.into_iter();
    let pattern = match cli.regexp {
        Some(pattern) => pattern,
        None => match args.next() {
            Some(first) => first
                .into_string()
                .map_err(|_| UsageError::new("PATTERN must be valid UTF-8"))?,
            None => return Err(UsageError::new("missing PATTERN")),
        },
    };
    if cli.count && cli.list {
        return Err(UsageError::new(
            "-c/--count and -l/--files-with-matches are mutually exclusive",
        ));
    }
    let roots: Vec<PathBuf> = args.map(PathBuf::from).collect();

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
        prefix: match (cli.with_filename, cli.no_filename) {
            (true, false) => PrefixMode::WithFilename,
            (false, true) => PrefixMode::NoFilename,
            (false, false) => PrefixMode::Auto,
            // overrides_with makes the last occurrence win, so both set should not
            // survive parsing; treat as Auto rather than silently picking one.
            (true, true) => PrefixMode::Auto,
        },
        output: match (cli.count, cli.list) {
            (false, false) => OutputMode::Lines,
            (true, false) => OutputMode::Count,
            (false, true) => OutputMode::FilesWithMatches,
            // Rejected above; kept total so a future edit cannot silently pick one.
            (true, true) => unreachable!("mode conflict checked in config_from"),
        },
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
    fn missing_pattern_is_the_only_operand_error() {
        assert_eq!(reason(&usage(&[])), "missing PATTERN");
        assert_eq!(reason(&usage(&["-F"])), "missing PATTERN");
        assert_eq!(reason(&usage(&["-n", "-i"])), "missing PATTERN");
    }

    #[test]
    fn omitted_path_and_dash_are_accepted_stdin_operands() {
        for (args, expected) in [
            (vec!["needle"], vec![]),
            (vec!["-e", "needle"], vec![]),
            (vec!["-n", "-i", "needle"], vec![]),
            (vec!["needle", "-"], vec![PathBuf::from("-")]),
            (vec!["-e", "needle", "-"], vec![PathBuf::from("-")]),
            (vec!["needle", "--", "-"], vec![PathBuf::from("-")]),
            (vec!["needle", "-", "-"], vec![PathBuf::from("-"), PathBuf::from("-")]),
        ] {
            match parse(&args) {
                Ok(Parsed::Run(config)) => assert_eq!(config.roots, expected, "{args:?}"),
                other => panic!("{args:?}: expected run config, got {}", other.is_ok()),
            }
        }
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
            format!("minigrep: missing PATTERN\n{USAGE_LINE}\n")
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

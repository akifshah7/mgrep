use std::fs;
use std::path::{Path, PathBuf};

use tempfile::TempDir;

struct Fixture {
    dir: TempDir,
}

impl Fixture {
    fn new() -> Self {
        Self {
            dir: TempDir::new().unwrap(),
        }
    }
    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }
    fn write(&self, name: &str, contents: &[u8]) -> PathBuf {
        let path = self.path(name);
        fs::write(&path, contents).unwrap();
        path
    }
}

fn run(args: &[&Path]) -> std::process::Output {
    assert_cmd::cargo::cargo_bin_cmd!("minigrep")
        .args(args)
        .assert()
        .get_output()
        .clone()
}

fn run_str(args: &[&str]) -> std::process::Output {
    assert_cmd::cargo::cargo_bin_cmd!("minigrep")
        .args(args)
        .assert()
        .get_output()
        .clone()
}

#[test]
fn match_exits_zero_and_prints_line() {
    let f = Fixture::new();
    let file = f.write("hay.txt", b"no\nyes please\nno\n");
    let out = run(&[Path::new("yes"), &file]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, b"yes please\n");
    assert!(out.stderr.is_empty());
}

#[test]
fn no_match_exits_one_with_silent_output() {
    let f = Fixture::new();
    let file = f.write("hay.txt", b"no\n");
    let out = run(&[Path::new("absent"), &file]);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    assert!(out.stderr.is_empty());
}

#[test]
fn invalid_regex_exits_two_before_output() {
    let f = Fixture::new();
    let file = f.write("hay.txt", b"x\n");
    // Exact bytes for the minimal pattern `(`; `foo(` is pinned separately below.
    let out = run(&[Path::new("("), &file]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert_eq!(
        stderr,
        "minigrep: invalid pattern \"(\": unclosed group\n",
        "{stderr}"
    );
}

#[test]
fn foo_open_paren_diagnostic_is_exact() {
    let f = Fixture::new();
    let file = f.write("hay.txt", b"x\n");
    // The case from the bug report: the pattern is echoed verbatim.
    let out = run(&[Path::new("foo("), &file]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    assert_eq!(
        out.stderr,
        b"minigrep: invalid pattern \"foo(\": unclosed group\n".as_ref(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Plain-reason file diagnostic: `minigrep: PATH: REASON`, exactly one line,
/// no kind segment and no `(os error N)` tail. Reason wording is OS-provided,
/// so assert a stable substring, never the errno.
fn assert_plain_file_diagnostic(stderr: &[u8], path: &Path, reason_substr: &str) {
    let text = String::from_utf8(stderr.to_vec()).unwrap();
    assert_eq!(text.matches('\n').count(), 1, "{text:?}");
    assert!(text.ends_with('\n'), "{text:?}");
    let line = text.strip_suffix('\n').unwrap();
    assert!(
        line.starts_with(&format!("minigrep: {}: ", path.display())),
        "{line}"
    );
    assert!(line.contains(reason_substr), "{line}");
    assert!(!line.contains("(os error "), "{line}");
    for kind in ["open:", "read:", "sniff:", "directory:"] {
        assert!(!line.contains(kind), "{line} leaked kind {kind}");
    }
}

/// One physical line whose prefix names the excerpt and whose reason contains
/// `reason_substr`; deliberately not full-line equality, since DESIGN.md does not
/// promise regex-version-stable reason wording. Exact bytes are pinned for `(` and
/// `foo(` in their dedicated tests.
fn assert_pattern_diagnostic(stderr: &[u8], pattern_excerpt: &str, reason_substr: &str) {
    let text = String::from_utf8(stderr.to_vec()).unwrap();
    assert_eq!(
        text.matches('\n').count(),
        1,
        "expected exactly one trailing newline: {text:?}"
    );
    assert!(text.ends_with('\n'), "{text:?}");
    let line = text.strip_suffix('\n').unwrap();
    assert!(
        line.starts_with(&format!("minigrep: invalid pattern \"{pattern_excerpt}\": ")),
        "{line}"
    );
    assert!(line.contains(reason_substr), "{line}");
    for leaked in ["regex parse error", "^"] {
        assert!(!line.contains(leaked), "{line} leaked {leaked}");
    }
}

#[test]
fn bad_pattern_diagnostic_is_short_single_line() {
    let f = Fixture::new();
    let file = f.write("hay.txt", b"x\n");
    for (pattern, excerpt, reason) in [
        ("foo(", "foo(", "unclosed group"),
        ("a{2,1}", "a{2,1}", "repetition"),
        ("(?=a)", "(?=a)", "look-around"),
        (r"\1", r"\\1", "backreferences are not supported"),
    ] {
        let out = run(&[Path::new(pattern), &file]);
        assert_eq!(out.status.code(), Some(2), "{pattern}");
        assert!(out.stdout.is_empty(), "{pattern}");
        assert_pattern_diagnostic(&out.stderr, excerpt, reason);
    }
}

#[test]
fn bad_pattern_with_newlines_is_escaped_not_multi_line() {
    let f = Fixture::new();
    let file = f.write("hay.txt", b"x\n");
    let out = run(&[Path::new("foo(\nbar)\n["), &file]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    assert_pattern_diagnostic(&out.stderr, r"foo(\nbar)\n[", "unclosed");
}

#[test]
fn bad_pattern_with_quotes_and_backslash_is_escaped() {
    let f = Fixture::new();
    let file = f.write("hay.txt", b"x\n");
    // Pattern chars: a " b \ ( (  →  the last ( is an unclosed group,
    // and the earlier \( is an escaped literal paren.
    let out = run(&[Path::new("a\"b\\(("), &file]);
    assert_eq!(out.status.code(), Some(2));
    assert_pattern_diagnostic(&out.stderr, r#"a\"b\\(("#, "unclosed group");
}

#[test]
fn long_bad_pattern_is_truncated_to_an_excerpt() {
    let f = Fixture::new();
    let file = f.write("hay.txt", b"x\n");
    let pattern = format!("{}(", "q".repeat(300));
    let out = assert_cmd::cargo::cargo_bin_cmd!("minigrep")
        .arg(&pattern)
        .arg(&file)
        .assert()
        .get_output()
        .clone();
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    let excerpt = format!("{}…", "q".repeat(48));
    assert_pattern_diagnostic(&out.stderr, &excerpt, "unclosed group");
    // Bounded: excerpt cap plus reason cap plus fixed overhead, not 300 chars.
    assert!(out.stderr.len() < 300, "{}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn bad_pattern_via_dash_e_names_the_supplied_pattern() {
    let f = Fixture::new();
    let file = f.write("hay.txt", b"x\n");
    let out = assert_cmd::cargo::cargo_bin_cmd!("minigrep")
        .args(["-e", "-("])
        .arg(&file)
        .assert()
        .get_output()
        .clone();
    assert_eq!(out.status.code(), Some(2));
    assert_pattern_diagnostic(&out.stderr, "-(", "unclosed group");
}

#[test]
fn missing_path_exits_two_with_diagnostic() {
    let f = Fixture::new();
    let missing = f.path("missing.txt");
    let out = run(&[Path::new("x"), &missing]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    #[cfg(unix)]
    assert_plain_file_diagnostic(&out.stderr, &missing, "No such file or directory");
    #[cfg(not(unix))]
    assert_plain_file_diagnostic(&out.stderr, &missing, "");
}

#[cfg(unix)]
#[test]
fn missing_path_diagnostic_is_exact_plain_reason() {
    let f = Fixture::new();
    let missing = f.path("nope.txt");
    let out = run(&[Path::new("needle"), &missing]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(
        String::from_utf8(out.stderr).unwrap(),
        format!("minigrep: {}: No such file or directory\n", missing.display())
    );
}

#[test]
fn matches_plus_an_error_print_matches_but_exit_two() {
    let f = Fixture::new();
    let good = f.write("good.txt", b"needle\n");
    let missing = f.path("missing.txt");
    let out = run(&[Path::new("needle"), &good, &missing]);
    assert_eq!(out.status.code(), Some(2));
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert_eq!(stdout, format!("{}:needle\n", good.display()));
    assert!(!stdout.contains("minigrep:"));
    #[cfg(unix)]
    assert_plain_file_diagnostic(&out.stderr, &missing, "No such file or directory");
    #[cfg(not(unix))]
    assert_plain_file_diagnostic(&out.stderr, &missing, "");
}

#[test]
fn error_before_a_matching_file_does_not_stop_the_run() {
    let f = Fixture::new();
    let missing = f.path("missing.txt");
    let good = f.write("good.txt", b"needle\n");
    let out = run(&[Path::new("needle"), &missing, &good]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        format!("{}:needle\n", good.display())
    );
}

#[test]
fn single_file_line_number_has_no_path() {
    let f = Fixture::new();
    let file = f.write("hay.txt", b"no\nneedle\n");
    let out = assert_cmd::cargo::cargo_bin_cmd!("minigrep")
        .arg("-n")
        .arg("needle")
        .arg(&file)
        .assert()
        .get_output()
        .clone();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, b"2:needle\n");
}

#[test]
fn multiple_files_prefix_with_path_and_line_number() {
    let f = Fixture::new();
    let first = f.write("b.txt", b"no\nneedle\n");
    let second = f.write("a.txt", b"needle\n");
    let out = assert_cmd::cargo::cargo_bin_cmd!("minigrep")
        .arg("-n")
        .arg("needle")
        .arg(&first)
        .arg(&second)
        .assert()
        .get_output()
        .clone();
    assert_eq!(out.status.code(), Some(0));
    // CLI order, not sorted order.
    let expected = format!("{}:2:needle\n{}:1:needle\n", first.display(), second.display());
    assert_eq!(out.stdout, expected.as_bytes());
}

#[test]
fn directory_operand_prefixes_all_output_but_is_an_error() {
    let f = Fixture::new();
    let file = f.write("f.txt", b"needle\n");
    let dir = f.path("sub");
    fs::create_dir(&dir).unwrap();
    let out = run(&[Path::new("needle"), &dir, &file]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        format!("{}:needle\n", file.display())
    );
    // Plain reason, exact synthetic wording on every platform.
    assert_eq!(
        String::from_utf8(out.stderr).unwrap(),
        format!("minigrep: {}: Is a directory\n", dir.display())
    );
}

#[test]
fn invalid_utf8_does_not_hide_later_matches() {
    let f = Fixture::new();
    let file = f.write("bad.log", b"ok\nbad:\xff\xfe\nafter\n");
    let out = run(&[Path::new("after"), &file]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, b"after\n");
    // The invalid line itself, when selected, is emitted byte-for-byte.
    let out = run(&[Path::new("bad"), &file]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, b"bad:\xff\xfe\n");
}

#[test]
fn crlf_line_endings_are_preserved() {
    let f = Fixture::new();
    let file = f.write("crlf.txt", b"foo\r\nbar\r\n");
    let out = run(&[Path::new("foo$"), &file]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, b"foo\r\n");
}

#[test]
fn missing_final_newline_is_terminated() {
    let f = Fixture::new();
    let file = f.write("nonewline.txt", b"x\nlast");
    let out = run(&[Path::new("last"), &file]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, b"last\n");
}

/// A selected final line without a trailing newline is terminated in output,
/// in every mode: single file, `-n`, prefixed multi-file (with/without `-n`),
/// `-v`, invalid UTF-8 passthrough, lone-CR final, and a CRLF line followed by
/// an unterminated final line. Interior CRLF stays CRLF.
#[test]
fn unterminated_final_line_is_terminated_in_all_modes() {
    let f = Fixture::new();
    let file = f.write("u.txt", b"skip\nneedle tail");
    // -n, single file: LINE:TEXT, terminated.
    let out = run_str(&["-n", "needle", file.to_str().unwrap()]);
    assert_eq!(out.stdout, b"2:needle tail\n".as_ref());
    // Prefixed, with and without -n.
    let other = f.write("o.txt", b"needle other");
    let out = run(&[Path::new("needle"), &file, &other]);
    let mut expected = format!("{}:needle tail\n", file.display()).into_bytes();
    expected.extend(format!("{}:needle other\n", other.display()).into_bytes());
    assert_eq!(out.stdout, expected);
    let out = run_str(&["-n", "needle", file.to_str().unwrap(), other.to_str().unwrap()]);
    let mut expected = format!("{}:2:needle tail\n", file.display()).into_bytes();
    expected.extend(format!("{}:1:needle other\n", other.display()).into_bytes());
    assert_eq!(out.stdout, expected);
    // -v selects the unterminated line too (pattern matches nothing).
    let out = run_str(&["-v", "-n", "zzz", file.to_str().unwrap()]);
    assert_eq!(out.stdout, b"1:skip\n2:needle tail\n".as_ref());
    // Invalid UTF-8 passes through; only the terminator is added.
    let inv = f.write("inv.txt", b"needle \xff\xfe tail");
    let out = run(&[Path::new("needle"), &inv]);
    assert_eq!(out.stdout, b"needle \xff\xfe tail\n".as_ref());
    // Lone CR is content, not a terminator; output gains LF only.
    let cr = f.write("cr.txt", b"needle\r");
    let out = run(&[Path::new("needle"), &cr]);
    assert_eq!(out.stdout, b"needle\r\n".as_ref());
    // CRLF earlier in the file is preserved; the unterminated final line is not.
    let mixed = f.write("mix.txt", b"needle\r\nneedle end");
    let out = run_str(&["-n", "needle", mixed.to_str().unwrap()]);
    assert_eq!(out.stdout, b"1:needle\r\n2:needle end\n".as_ref());
}

#[test]
fn invert_selects_non_matching_lines() {
    let f = Fixture::new();
    let file = f.write("hay.txt", b"keep\ndrop\nkeep\n");
    let out = assert_cmd::cargo::cargo_bin_cmd!("minigrep")
        .arg("-v")
        .arg("drop")
        .arg(&file)
        .assert()
        .get_output()
        .clone();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, b"keep\nkeep\n");
}

#[test]
fn invert_on_empty_file_selects_nothing() {
    let f = Fixture::new();
    let file = f.write("empty.txt", b"");
    let out = assert_cmd::cargo::cargo_bin_cmd!("minigrep")
        .arg("-v")
        .arg("x")
        .arg(&file)
        .assert()
        .get_output()
        .clone();
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
}

#[test]
fn fixed_string_flag_treats_metacharacters_literally() {
    let f = Fixture::new();
    let file = f.write("lit.txt", b"a.c+\nabc\n");
    let out = assert_cmd::cargo::cargo_bin_cmd!("minigrep")
        .arg("-F")
        .arg("a.c+")
        .arg(&file)
        .assert()
        .get_output()
        .clone();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, b"a.c+\n");
}

#[test]
fn ignore_case_flag() {
    let f = Fixture::new();
    let file = f.write("case.txt", b"NEEDLE\n");
    let out = assert_cmd::cargo::cargo_bin_cmd!("minigrep")
        .arg("-i")
        .arg("needle")
        .arg(&file)
        .assert()
        .get_output()
        .clone();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, b"NEEDLE\n");
}

#[test]
fn dash_e_allows_leading_dash_pattern() {
    let f = Fixture::new();
    let file = f.write("dash.txt", b"-x marks\nplain\n");
    let out = assert_cmd::cargo::cargo_bin_cmd!("minigrep")
        .args(["-e", "-x"])
        .arg(&file)
        .assert()
        .get_output()
        .clone();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, b"-x marks\n");
}

#[test]
fn empty_pattern_matches_every_line() {
    let f = Fixture::new();
    let file = f.write("all.txt", b"one\ntwo\n");
    let out = run(&[Path::new(""), &file]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, b"one\ntwo\n");
    let out = assert_cmd::cargo::cargo_bin_cmd!("minigrep")
        .arg("-v")
        .arg("")
        .arg(&file)
        .assert()
        .get_output()
        .clone();
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
}

#[test]
fn binary_file_reports_once_and_emits_no_raw_bytes() {
    let f = Fixture::new();
    let file = f.write("bin.dat", b"needle\0binary\nneedle\n");
    let out = run(&[Path::new("needle"), &file]);
    assert_eq!(out.status.code(), Some(0));
    let expected = format!("{}: binary file matches\n", file.display());
    assert_eq!(out.stdout, expected.as_bytes());
    // No selection, no report.
    let out = run(&[Path::new("absent"), &file]);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
}

#[test]
fn nul_after_8192_bytes_is_not_binary() {
    let f = Fixture::new();
    let mut contents = vec![b'a'; 8192];
    contents.extend_from_slice(b"\nneedle\0\n");
    let file = f.write("late-nul.txt", &contents);
    let out = run(&[Path::new("needle"), &file]);
    assert_eq!(out.status.code(), Some(0));
    // Not detected as binary: the matching line is emitted raw.
    assert!(out.stdout.ends_with(b"needle\0\n"), "{:?}", out.stdout);
}

#[test]
fn duplicate_operands_are_searched_twice() {
    let f = Fixture::new();
    let file = f.write("dup.txt", b"needle\n");
    let out = run(&[Path::new("needle"), &file, &file]);
    assert_eq!(out.status.code(), Some(0));
    let expected = format!("{0}:needle\n{0}:needle\n", file.display());
    assert_eq!(out.stdout, expected.as_bytes());
}

#[cfg(unix)]
#[test]
fn explicit_file_symlink_is_searched() {
    let f = Fixture::new();
    let file = f.write("real.txt", b"needle\n");
    let link = f.path("link.txt");
    std::os::unix::fs::symlink(&file, &link).unwrap();
    let out = run(&[Path::new("needle"), &link]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, b"needle\n");
}

#[cfg(unix)]
#[test]
fn root_directory_symlink_is_not_recursed() {
    let f = Fixture::new();
    let dir = f.path("realdir");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("f.txt"), b"needle\n").unwrap();
    let link = f.path("dlink");
    std::os::unix::fs::symlink(&dir, &link).unwrap();
    let out = run(&[Path::new("needle"), &link]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    // The symlink path is named, and the reason is the same synthetic plain one.
    assert_eq!(
        String::from_utf8(out.stderr).unwrap(),
        format!("minigrep: {}: Is a directory\n", link.display())
    );
}

/// Usage errors per DESIGN.md: exactly two physical lines on stderr —
/// `minigrep: REASON` then the one static usage line — exit 2, stdout empty.
/// Never clap’s `error:` block, tips, or `For more information, try '--help'.`
fn assert_usage_error(out: &std::process::Output, reason: &str) {
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(out.stdout.is_empty(), "{:?}", out.stdout);
    let stderr = String::from_utf8(out.stderr.clone()).unwrap();
    assert_eq!(
        stderr,
        format!(
            "minigrep: {reason}\nUsage: minigrep [OPTIONS] [-e] PATTERN PATH...\n"
        ),
        "{stderr:?}"
    );
}

/// Usage errors whose reason comes from clap: pin our two-line shape and a stable
/// substring, never clap’s full wording (not version-stable per DESIGN.md).
fn assert_clap_usage_error(out: &std::process::Output, reason_substr: &str) {
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(out.stdout.is_empty(), "{:?}", out.stdout);
    let stderr = String::from_utf8(out.stderr.clone()).unwrap();
    let mut lines = stderr.lines();
    let first = lines.next().unwrap_or("");
    let second = lines.next().unwrap_or("");
    assert!(
        first.starts_with("minigrep: ") && first.contains(reason_substr),
        "{stderr:?}"
    );
    assert_eq!(
        second, "Usage: minigrep [OPTIONS] [-e] PATTERN PATH...",
        "{stderr:?}"
    );
    assert_eq!(lines.next(), None, "{stderr:?}");
    assert!(stderr.ends_with('\n') && !stderr.ends_with("\n\n"));
    for leaked in ["error:", "tip:", "For more information", "<ARGS>"] {
        assert!(!stderr.contains(leaked), "{stderr:?} leaked {leaked}");
    }
}

#[test]
fn bare_invocation_is_our_two_line_usage_error() {
    assert_usage_error(&run_str(&[]), "missing PATTERN and PATH");
    assert_usage_error(&run_str(&["-F"]), "missing PATTERN and PATH");
    assert_usage_error(&run_str(&["-n", "-i"]), "missing PATTERN and PATH");
}

#[test]
fn missing_path_operand_is_exact_usage_error() {
    assert_usage_error(&run_str(&["needle"]), "missing PATH");
    assert_usage_error(&run_str(&["-n", "-i", "-v", "needle"]), "missing PATH");
    assert_usage_error(&run_str(&["-e", "needle"]), "missing PATH");
    assert_usage_error(&run_str(&["-e", "-leading"]), "missing PATH");
}

#[test]
fn dash_is_rejected_while_stdin_is_undecided() {
    assert_usage_error(
        &run_str(&["needle", "-"]),
        "'-' (standard input) is not supported; name a file",
    );
    // -e does not make '-' a PATH escape hatch either.
    assert_usage_error(
        &run_str(&["-e", "needle", "-"]),
        "'-' (standard input) is not supported; name a file",
    );
}

#[test]
fn unknown_flag_and_missing_option_value_are_two_line_errors() {
    assert_clap_usage_error(&run_str(&["--bogus", "needle", "f"]), "--bogus");
    assert_clap_usage_error(&run_str(&["--regexp"]), "--regexp");
    assert_clap_usage_error(&run_str(&["-e"]), "--regexp");
}

#[test]
fn double_dash_then_dash_is_still_rejected() {
    // `--` is clap syntax, so the operand is a real `-` PATH and must be rejected.
    assert_usage_error(&run_str(&["needle", "--", "-"]), "'-' (standard input) is not supported; name a file");
}

#[cfg(unix)]
#[test]
fn non_utf8_pattern_is_exact_usage_error() {
    use std::os::unix::ffi::OsStrExt;
    let f = Fixture::new();
    let file = f.write("hay.txt", b"x\n");
    let pattern = std::ffi::OsStr::from_bytes(&[b'n', 0xff]);
    let out = assert_cmd::cargo::cargo_bin_cmd!("minigrep")
        .arg(pattern)
        .arg(&file)
        .output()
        .unwrap();
    assert_usage_error(&out, "PATTERN must be valid UTF-8");
}

#[test]
fn help_states_regex_limits_and_exit_codes() {
    let out = run_str(&["--help"]);
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("backreferences"), "{stdout}");
    assert!(stdout.contains("Exit codes:"), "{stdout}");
    assert!(stdout.contains("binary file matches"), "{stdout}");
    // Help is not a usage error: clap output on stdout, and its usage line is ours.
    assert!(
        stdout.contains("Usage: minigrep [OPTIONS] [-e] PATTERN PATH..."),
        "{stdout}"
    );
    assert!(out.stderr.is_empty(), "{:?}", out.stderr);
}

/// Non-broken-pipe output failure: exactly one line, `minigrep: REASON`, no
/// `output:` segment, no errno tail. Reason is OS-provided; assert a stable
/// substring, never the errno.
fn assert_plain_output_diagnostic(stderr: &[u8], reason_substr: &str) {
    let text = String::from_utf8(stderr.to_vec()).unwrap();
    assert_eq!(text.matches('\n').count(), 1, "{text:?}");
    assert!(text.ends_with('\n'), "{text:?}");
    let line = text.strip_suffix('\n').unwrap();
    assert!(line.starts_with("minigrep: "), "{line}");
    assert!(line.contains(reason_substr), "{line}");
    assert!(!line.contains("(os error "), "{line}");
    assert!(!line.contains("output:"), "{line}");
}

#[cfg(unix)]
#[test]
fn stdout_write_and_flush_failures_are_plain_one_line() {
    use std::process::{Command as ProcCommand, Stdio};
    let Ok(full) = std::fs::OpenOptions::new().write(true).open("/dev/full") else {
        // Not available/portable; the typed writer tests cover this path.
        return;
    };
    let f = Fixture::new();
    // Small: output stays buffered and the failure surfaces at flush.
    let small = f.write("small.txt", b"needle\n");
    let out = ProcCommand::new(env!("CARGO_BIN_EXE_minigrep"))
        .arg("needle")
        .arg(&small)
        .stdout(Stdio::from(full.try_clone().unwrap()))
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert_plain_output_diagnostic(&out.stderr, "No space left on device");

    // Large: output exceeds the buffer, so a write fails mid-run.
    let big = f.write("big.txt", "needle\n".repeat(100_000).as_bytes());
    let out = ProcCommand::new(env!("CARGO_BIN_EXE_minigrep"))
        .arg("needle")
        .arg(&big)
        .stdout(Stdio::from(full))
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert_plain_output_diagnostic(&out.stderr, "No space left on device");
}

#[test]
fn version_is_stdout_zero_not_usage_error() {
    let out = run_str(&["--version"]);
    assert_eq!(out.status.code(), Some(0));
    assert!(!out.stdout.is_empty());
    assert!(out.stderr.is_empty(), "{:?}", out.stderr);
}

#[cfg(unix)]
#[test]
fn broken_pipe_stops_quietly() {
    use std::io::Read;
    use std::process::{Command as ProcCommand, Stdio};
    let f = Fixture::new();
    // ~1 MB of matching output, far beyond any pipe buffer.
    let contents = "needle\n".repeat(150_000);
    let file = f.write("big.txt", contents.as_bytes());
    let mut child = ProcCommand::new(env!("CARGO_BIN_EXE_minigrep"))
        .arg("needle")
        .arg(&file)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let mut stderr = Vec::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_end(&mut stderr)
        .unwrap();
    let status = child.wait().unwrap();
    assert_eq!(status.code(), Some(0), "stderr: {}", String::from_utf8_lossy(&stderr));
    assert!(stderr.is_empty(), "broken pipe must be quiet: {}", String::from_utf8_lossy(&stderr));
}

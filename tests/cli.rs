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

/// Run with piped stdin bytes (write_stdin closes the pipe, sending EOF).
fn run_stdin(args: &[&str], stdin: &[u8]) -> std::process::Output {
    assert_cmd::cargo::cargo_bin_cmd!("minigrep")
        .args(args)
        .write_stdin(stdin.to_vec())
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
        "minigrep: invalid pattern \"(\": unclosed group; close every ( with ) (escape a literal parenthesis, or use -F)\n",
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
        b"minigrep: invalid pattern \"foo(\": unclosed group; close every ( with ) (escape a literal parenthesis, or use -F)\n".as_ref(),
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

#[test]
fn no_path_and_dash_read_stdin_single_source_unprefixed() {
    for args in [
        vec!["needle"],
        vec!["-e", "needle"],
        vec!["needle", "-"],
        vec!["-e", "needle", "-"],
    ] {
        let out = run_stdin(&args, b"no\nneedle\n");
        assert_eq!(out.status.code(), Some(0), "{args:?}");
        assert_eq!(out.stdout, b"needle\n", "{args:?}");
        assert!(out.stderr.is_empty(), "{args:?}: {:?}", out.stderr);
    }
    // -n with a single stdin source is LINE:TEXT, no prefix.
    let out = run_stdin(&["-n", "needle"], b"no\nneedle\n");
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, b"2:needle\n");
    // -e with a leading-dash pattern and no PATH reads stdin.
    let out = run_stdin(&["-e", "-leading"], b"-leading\n");
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, b"-leading\n");
}

#[test]
fn stdin_no_match_empty_and_invert_exit_codes() {
    let out = run_stdin(&["absent"], b"no\n");
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty() && out.stderr.is_empty());
    // Empty stdin selects nothing, even with -v (no lines to invert).
    for args in [vec!["x"], vec!["-v", "x"]] {
        let out = run_stdin(&args, b"");
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        assert!(out.stdout.is_empty() && out.stderr.is_empty());
    }
    let out = run_stdin(&["-v", "yes"], b"yes\nno\n");
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, b"no\n");
}

#[test]
fn stdin_output_is_byte_exact() {
    // CRLF preserved, invalid UTF-8 passed through, final line terminated.
    let input = [b'f', b'o', b'o', b'\r', b'\n', b'b', b'a', b'd', b':', 0xff, 0xfe, b'\n', b'l'];
    let out = run_stdin(&["-n", "foo$|bad|l"], &input);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        out.stdout,
        [b'1', b':', b'f', b'o', b'o', b'\r', b'\n', b'2', b':', b'b', b'a', b'd', b':', 0xff, 0xfe, b'\n', b'3', b':', b'l', b'\n']
    );
}

#[test]
fn binary_stdin_reports_label_not_bytes() {
    let out = run_stdin(&["needle"], b"needle\0binary\nneedle\n");
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, b"(standard input): binary file matches\n");
    assert!(out.stderr.is_empty());
    // Single '-' behaves the same; binary report always names stdin.
    let out = run_stdin(&["-n", "needle", "-"], b"needle\0\n");
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, b"(standard input): binary file matches\n");
}

#[test]
fn stdin_prefixes_with_standard_input_among_multiple_operands() {
    let f = Fixture::new();
    let first = f.write("first.txt", b"needle\n");
    let last = f.write("last.txt", b"needle\n");
    let args = [
        "-n".to_string(),
        "needle".to_string(),
        first.to_string_lossy().into_owned(),
        "-".to_string(),
        last.to_string_lossy().into_owned(),
    ];
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let out = run_stdin(&arg_refs, b"needle\n");
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        out.stdout,
        format!("{}:1:needle\n(standard input):1:needle\n{}:1:needle\n", first.display(), last.display()).into_bytes()
    );
    // Directory operand prefixes stdin too; the directory error still exits 2.
    let dir_args = ["needle", f.dir.path().to_str().unwrap(), "-"];
    let out = run_stdin(&dir_args, b"needle\n");
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(out.stdout, b"(standard input):needle\n");
    assert!(String::from_utf8(out.stderr).unwrap().contains("Is a directory"));
}

#[test]
fn repeated_dash_shares_stdin_without_rereading() {
    // Two operands => prefix; the second '-' sees EOF and selects nothing.
    let out = run_stdin(&["needle", "-", "-"], b"needle\n");
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, b"(standard input):needle\n");
    // First '-' drains stdin; a later file is still searched.
    let f = Fixture::new();
    let file = f.write("f.txt", b"needle\n");
    let args = ["needle", "-", "-", file.to_str().unwrap()];
    let out = run_stdin(&args, b"nope\n");
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, format!("{}:needle\n", file.display()).into_bytes());
}

#[test]
fn invalid_pattern_and_usage_errors_do_not_wait_for_stdin() {
    // If these read stdin, write_stdin's bytes would be consumed; more importantly
    // they must fail before searching. assert_cmd closes stdin, so this pins exit/stderr.
    let out = run_stdin(&["("], b"x\n");
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    assert_eq!(String::from_utf8(out.stderr).unwrap(), "minigrep: invalid pattern \"(\": unclosed group; close every ( with ) (escape a literal parenthesis, or use -F)\n");
}

#[cfg(unix)]
#[test]
fn stdin_read_error_is_plain_labeled_diagnostic() {
    use std::process::{Command as ProcCommand, Stdio};
    // A directory as stdin: open succeeds, read fails with EISDIR.
    let dir = std::fs::File::open(".").unwrap();
    let out = ProcCommand::new(env!("CARGO_BIN_EXE_minigrep"))
        .arg("needle")
        .stdin(Stdio::from(dir))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert_eq!(stderr.lines().count(), 1, "{stderr:?}");
    assert!(stderr.starts_with("minigrep: (standard input): "), "{stderr:?}");
    assert!(!stderr.contains("(os error "), "{stderr:?}");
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
            "minigrep: {reason}\nUsage: minigrep [OPTIONS] [-e] PATTERN [PATH...]\n"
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
        second, "Usage: minigrep [OPTIONS] [-e] PATTERN [PATH...]",
        "{stderr:?}"
    );
    assert_eq!(lines.next(), None, "{stderr:?}");
    assert!(stderr.ends_with('\n') && !stderr.ends_with("\n\n"));
    for leaked in ["error:", "tip:", "For more information", "<ARGS>"] {
        assert!(!stderr.contains(leaked), "{stderr:?} leaked {leaked}");
    }
}

#[test]
fn missing_pattern_is_our_two_line_usage_error() {
    // Omitting PATH is no longer an error; only a missing PATTERN is.
    assert_usage_error(&run_str(&[]), "missing PATTERN");
    assert_usage_error(&run_str(&["-F"]), "missing PATTERN");
    assert_usage_error(&run_str(&["-n", "-i"]), "missing PATTERN");
}

#[test]
fn unknown_flag_and_missing_option_value_are_two_line_errors() {
    assert_clap_usage_error(&run_str(&["--bogus", "needle", "f"]), "--bogus");
    assert_clap_usage_error(&run_str(&["--regexp"]), "--regexp");
    assert_clap_usage_error(&run_str(&["-e"]), "--regexp");
}

#[test]
fn double_dash_then_dash_is_stdin() {
    // `--` ends flags; the operand is still the stdin sentinel.
    let out = run_stdin(&["needle", "--", "-"], b"needle\n");
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, b"needle\n");
    assert!(out.stderr.is_empty());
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
fn count_single_file_prints_bare_count_and_uses_selection_exit_codes() {
    let f = Fixture::new();
    let file = f.write("hay.txt", b"no\nyes\nyes\n");
    for args in [
        vec!["-c", "yes", file.to_str().unwrap()],
        vec!["--count", "yes", file.to_str().unwrap()],
        // -n is accepted but ignored in count mode; flag order is irrelevant.
        vec!["-n", "-c", "yes", file.to_str().unwrap()],
        vec!["-cn", "yes", file.to_str().unwrap()],
    ] {
        let out = run_str(&args);
        assert_eq!(out.status.code(), Some(0), "{args:?}");
        assert_eq!(out.stdout, b"2\n", "{args:?}");
        assert!(out.stderr.is_empty(), "{args:?}");
    }
    // Zero is printed, but the run is not a match.
    let out = run_str(&["-c", "absent", file.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(out.stdout, b"0\n");
    // -v counts the lines that do not match.
    let out = run_str(&["-c", "-v", "yes", file.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, b"1\n");
    let out = run_str(&["-vc", "yes", file.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, b"1\n");
    // -v matching every line selects none: 0, exit 1.
    let out = run_str(&["-c", "-v", ".*", file.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(out.stdout, b"0\n");
    // A line selected once counts once, however many times it matches.
    let many = f.write("many.txt", b"yes yes yes\n");
    let out = run_str(&["-c", "yes", many.to_str().unwrap()]);
    assert_eq!(out.stdout, b"1\n");
    // Missing final newline / CRLF / invalid bytes do not change counts.
    let rough = f.write("rough.txt", b"yes\r\nbad:\xff\nlast");
    let out = run_str(&["-c", "yes|last", rough.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, b"2\n");
}

#[test]
fn count_multiple_files_prefix_in_operand_order_and_print_zeros() {
    let f = Fixture::new();
    let first = f.write("first.txt", b"yes\nyes\n");
    let second = f.write("second.txt", b"no\n");
    let args = [
        "-c",
        "yes",
        first.to_str().unwrap(),
        second.to_str().unwrap(),
        first.to_str().unwrap(),
    ];
    let out = run_str(&args);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        out.stdout,
        format!(
            "{0}:2\n{1}:0\n{0}:2\n",
            first.display(),
            second.display()
        )
        .into_bytes()
    );
    // All zero counts: output is printed but exit is 1.
    let out = run_str(&["-c", "absent", first.to_str().unwrap(), second.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        out.stdout,
        format!("{}:0\n{}:0\n", first.display(), second.display()).into_bytes()
    );
}

#[test]
fn count_stdin_single_source_forms_are_unprefixed() {
    for args in [vec!["-c", "yes"], vec!["-c", "yes", "-"], vec!["-c", "--", "yes", "-"]] {
        let out = run_stdin(&args, b"no\nyes\nyes\n");
        assert_eq!(out.status.code(), Some(0), "{args:?}");
        assert_eq!(out.stdout, b"2\n", "{args:?}");
        assert!(out.stderr.is_empty(), "{args:?}");
    }
    // -e with no PATH, -n ignored, -v counts non-matching lines.
    let out = run_stdin(&["-c", "-n", "-e", "yes"], b"yes\nyes\n");
    assert_eq!(out.stdout, b"2\n");
    let out = run_stdin(&["-c", "-v", "yes"], b"yes\nno\n");
    assert_eq!(out.stdout, b"1\n");
    let out = run_stdin(&["-c", "yes"], b"");
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(out.stdout, b"0\n");
    // Invalid pattern/usage errors still read no stdin and emit no count.
    let out = run_stdin(&["-c", "("], b"yes\n");
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
}

#[test]
fn count_stdin_prefixes_and_repeated_dash_reports_remainder() {
    let f = Fixture::new();
    let file = f.write("hay.txt", b"yes\n");
    let args = ["-c", "yes", "-", file.to_str().unwrap()];
    let out = run_stdin(&args, b"yes\nno\nyes\n");
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        out.stdout,
        format!("(standard input):2\n{}:1\n", file.display()).into_bytes()
    );
    // Repeated -: first drains stdin, later one counts what remains (none).
    let out = run_stdin(&["-c", "yes", "-", "-"], b"yes\n");
    assert_eq!(out.stdout, b"(standard input):1\n(standard input):0\n");
    assert_eq!(out.status.code(), Some(0));
    let out = run_stdin(&["-c", "yes", "-", "-"], b"");
    assert_eq!(out.stdout, b"(standard input):0\n(standard input):0\n");
    assert_eq!(out.status.code(), Some(1));
    // A directory operand prefixes stdin's count and still exits 2.
    let out = run_stdin(
        &["-c", "yes", f.dir.path().to_str().unwrap(), "-"],
        b"yes\n",
    );
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(out.stdout, b"(standard input):1\n");
    assert_plain_file_diagnostic(&out.stderr, f.dir.path(), "Is a directory");
}

#[test]
fn count_binary_sources_count_lines_without_a_report() {
    let f = Fixture::new();
    let bin = f.write("bin.dat", b"needle\0binary\nneedle\nlast\n");
    let out = run_str(&["-c", "needle", bin.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, b"2\n");
    // Zero selection on binary: count, no report.
    let out = run_str(&["-c", "absent", bin.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(out.stdout, b"0\n");
    // Binary stdin: bare count when single, labeled count when prefixed, never a report.
    let out = run_stdin(&["-c", "needle"], b"needle\0binary\nneedle\n");
    assert_eq!(out.stdout, b"2\n");
    let file = f.write("t.txt", b"needle\n");
    let out = run_stdin(&["-c", "needle", "-", file.to_str().unwrap()], b"needle\0\nneedle\n");
    assert_eq!(
        out.stdout,
        format!("(standard input):2\n{}:1\n", file.display()).into_bytes()
    );
    // -v counts non-matching lines even in binary sources: of the three lines,
    // only `last` lacks `needle` (the NUL line itself matches).
    let out = run_str(&["-c", "-v", "needle", bin.to_str().unwrap()]);
    assert_eq!(out.stdout, b"1\n");
    // Inverting a pattern no line matches selects every line, NUL line included.
    let out = run_str(&["-c", "-v", "absent", bin.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, b"3\n");
}

#[test]
fn count_errors_suppress_only_that_inputs_count_and_exit_two() {
    let f = Fixture::new();
    let good = f.write("good.txt", b"yes\nyes\n");
    let missing = f.path("missing.txt");
    // Missing first, good second: good still reports; only missing is diagnosed.
    let out = run_str(&["-c", "yes", missing.to_str().unwrap(), good.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(out.stdout, format!("{}:2\n", good.display()).into_bytes());
    assert_plain_file_diagnostic(&out.stderr, &missing, "No such file");
    // Good first, missing second: the printed count stays, error still wins.
    let out = run_str(&["-c", "yes", good.to_str().unwrap(), missing.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(out.stdout, format!("{}:2\n", good.display()).into_bytes());
    // Positive count elsewhere does not rescue exit; zero everywhere with an error is 2.
    let empty = f.write("empty.txt", b"");
    let out = run_str(&["-c", "yes", empty.to_str().unwrap(), missing.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(out.stdout, format!("{}:0\n", empty.display()).into_bytes());
}

#[cfg(unix)]
#[test]
fn count_stdin_read_error_emits_no_count() {
    use std::process::{Command as ProcCommand, Stdio};
    let dir = Fixture::new();
    // Directory as stdin: read fails; count mode must not print a partial/zero count.
    let out = ProcCommand::new(env!("CARGO_BIN_EXE_minigrep"))
        .arg("-c")
        .arg("yes")
        .stdin(Stdio::from(std::fs::File::open(dir.dir.path()).unwrap()))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty(), "{:?}", out.stdout);
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert_eq!(stderr, "minigrep: (standard input): Is a directory\n");
}

#[cfg(unix)]
#[test]
fn count_output_failure_is_plain_one_line_and_exit_two() {
    use std::process::{Command as ProcCommand, Stdio};
    let Ok(full) = std::fs::OpenOptions::new().write(true).open("/dev/full") else {
        return;
    };
    let f = Fixture::new();
    let file = f.write("f.txt", b"yes\nyes\n");
    let out = ProcCommand::new(env!("CARGO_BIN_EXE_minigrep"))
        .arg("-c")
        .arg("yes")
        .arg(&file)
        .stdout(Stdio::from(full))
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert_plain_output_diagnostic(&out.stderr, "No space left on device");
}

#[test]
fn help_states_regex_limits_and_exit_codes() {
    let out = run_str(&["--help"]);
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("backreferences"), "{stdout}");
    // The syntax summary agrees with DESIGN: regex not glob, -F literal, and
    // -i is simple case folding, not full caseless matching.
    assert!(stdout.contains("PATTERN is Rust regex syntax, not a glob; use -F to match it literally."), "{stdout}");
    assert!(stdout.contains("simple case folding, not full caseless matching"), "{stdout}");
    assert!(stdout.contains("Case-insensitive matching (simple case folding)"), "{stdout}");
    assert!(!stdout.contains("Unicode-aware"), "{stdout}");
    assert!(stdout.contains("Exit codes:"), "{stdout}");
    assert!(stdout.contains("binary file matches"), "{stdout}");
    // Stdin contract is documented, not just implemented.
    assert!(stdout.contains("standard input"), "{stdout}");
    assert!(stdout.contains("(standard input)"), "{stdout}");
    assert!(stdout.contains("Repeated '-' operands"), "{stdout}");
    // Count mode is documented, including prefix shape and error suppression.
    assert!(stdout.contains("--count"), "{stdout}");
    assert!(stdout.contains("NAME:N"), "{stdout}");
    assert!(stdout.contains("count >0"), "{stdout}");
    // List mode is documented, including early stop and exit-code rule.
    assert!(stdout.contains("--files-with-matches"), "{stdout}");
    assert!(stdout.contains("stops searching"), "{stdout}");
    assert!(stdout.contains("name was printed"), "{stdout}");
    assert!(stdout.contains("mutually exclusive"), "{stdout}");
    // Prefix overrides are documented, incl. last-wins and report/diagnostic independence.
    assert!(stdout.contains("--with-filename"), "{stdout}");
    assert!(stdout.contains("--no-filename"), "{stdout}");
    assert!(stdout.contains("last on the command line wins"), "{stdout}");
    assert!(!stdout.contains("-h, --help"), "-h is no-filename now: {stdout}");
    // Help is not a usage error: clap output on stdout, and its usage line is ours.
    assert!(
        stdout.contains("Usage: minigrep [OPTIONS] [-e] PATTERN [PATH...]"),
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

#[test]
fn list_flag_forms_print_bare_name_and_use_selection_exit_codes() {
    let f = Fixture::new();
    let file = f.write("hay.txt", b"no\nyes\nyes\n");
    for args in [
        vec!["-l", "yes", file.to_str().unwrap()],
        vec!["--files-with-matches", "yes", file.to_str().unwrap()],
        // -n is accepted but ignored; flag order and combination are irrelevant.
        vec!["-n", "-l", "yes", file.to_str().unwrap()],
        vec!["-ln", "yes", file.to_str().unwrap()],
        vec!["-nl", "yes", file.to_str().unwrap()],
    ] {
        let out = run_str(&args);
        assert_eq!(out.status.code(), Some(0), "{args:?}");
        assert_eq!(out.stdout, format!("{}\n", file.display()).into_bytes(), "{args:?}");
        assert!(out.stderr.is_empty(), "{args:?}");
    }
    // No selection: nothing printed, exit 1. -v selects non-matching lines.
    let out = run_str(&["-l", "absent", file.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    let out = run_str(&["-l", "-v", "yes", file.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, format!("{}\n", file.display()).into_bytes());
    let out = run_str(&["-vl", "yes", file.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0));
    // -v matching every line selects none.
    let out = run_str(&["-l", "-v", ".*", file.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    // CRLF/invalid bytes/missing final newline still select lines; name only.
    let rough = f.write("rough.txt", b"no\r\nbad:\xff\nlast");
    let out = run_str(&["-l", "last", rough.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, format!("{}\n", rough.display()).into_bytes());
}

#[test]
fn list_ignores_prefix_rule_duplicates_print_per_occurrence() {
    let f = Fixture::new();
    let first = f.write("first.txt", b"yes\n");
    let second = f.write("second.txt", b"no\n");
    // Multiple operands would prefix lines/count; list prints bare names.
    let out = run_str(&[
        "-l",
        "yes",
        first.to_str().unwrap(),
        second.to_str().unwrap(),
        first.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        out.stdout,
        format!("{0}\n{0}\n", first.display()).into_bytes()
    );
    // Single file: name still printed (prefix rule does not apply).
    let out = run_str(&["-l", "yes", first.to_str().unwrap()]);
    assert_eq!(out.stdout, format!("{}\n", first.display()).into_bytes());
}

#[test]
fn list_stdin_forms_print_label_and_errors_use_it() {
    for args in [vec!["-l", "yes"], vec!["-l", "yes", "-"], vec!["-l", "--", "yes", "-"]] {
        let out = run_stdin(&args, b"no\nyes\nyes\n");
        assert_eq!(out.status.code(), Some(0), "{args:?}");
        assert_eq!(out.stdout, b"(standard input)\n", "{args:?}");
        assert!(out.stderr.is_empty(), "{args:?}");
    }
    // -e with no PATH, -n ignored, -v selects non-matching lines, empty stdin exits 1.
    let out = run_stdin(&["-l", "-n", "-e", "yes"], b"yes\nyes\n");
    assert_eq!(out.stdout, b"(standard input)\n");
    let out = run_stdin(&["-l", "-v", "yes"], b"yes\nno\n");
    assert_eq!(out.stdout, b"(standard input)\n");
    let out = run_stdin(&["-l", "yes"], b"");
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    // Invalid pattern: no stdin consumed/output, exit 2.
    let out = run_stdin(&["-l", "("], b"yes\n");
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    // Stdin mixed with files: label in operand order, no prefixes anywhere.
    let f = Fixture::new();
    let file = f.write("hay.txt", b"yes\n");
    let out = run_stdin(&["-l", "yes", "-", file.to_str().unwrap()], b"yes\n");
    assert_eq!(
        out.stdout,
        format!("(standard input)\n{}\n", file.display()).into_bytes()
    );
    // Binary stdin: no report, just the label; stops at first selection.
    let out = run_stdin(&["-l", "needle"], b"needle\0binary\nneedle\nlast\n");
    assert_eq!(out.stdout, b"(standard input)\n");
    // Repeated -: first stops at first selection; second sees the remainder.
    let out = run_stdin(&["-l", "yes", "-", "-"], b"yes\nno\nyes\n");
    assert_eq!(out.stdout, b"(standard input)\n(standard input)\n");
    // First reads to EOF with no match; later operand sees nothing.
    let out = run_stdin(&["-l", "yes", "-", "-"], b"no\nno\n");
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
}

#[test]
fn list_repeated_stdin_remainder_survives_buffered_read_ahead() {
    // Real binary, >8192 bytes: first `-` stops at byte 4, but its stdin buffer
    // already holds bytes past that; the second `-` must see the selection at ~4000.
    let mut data = b"yes\n".to_vec();
    while data.len() < 4000 {
        data.extend_from_slice(b"no\n");
    }
    data.extend_from_slice(b"yes\n");
    while data.len() < 10_000 {
        data.extend_from_slice(b"no\n");
    }
    let out = run_stdin(&["-l", "yes", "-", "-"], &data);
    assert_eq!(out.status.code(), Some(0), "{:?}", out.stderr);
    assert_eq!(out.stdout, b"(standard input)\n(standard input)\n");
}

#[test]
fn list_errors_suppress_only_failed_inputs_and_exit_two() {
    let f = Fixture::new();
    let good = f.write("good.txt", b"yes\n");
    let missing = f.path("missing.txt");
    // Missing first: good still lists; error wins exit 2.
    let out = run_str(&["-l", "yes", missing.to_str().unwrap(), good.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(out.stdout, format!("{}\n", good.display()).into_bytes());
    assert_plain_file_diagnostic(&out.stderr, &missing, "No such file");
    // Good first: its name stays printed; later error still exits 2.
    let out = run_str(&["-l", "yes", good.to_str().unwrap(), missing.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(out.stdout, format!("{}\n", good.display()).into_bytes());
    // Directory operand: no name for it; later file lists; exit 2.
    let out = run_str(&["-l", "yes", f.dir.path().to_str().unwrap(), good.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(out.stdout, format!("{}\n", good.display()).into_bytes());
    assert_plain_file_diagnostic(&out.stderr, f.dir.path(), "Is a directory");
    // Directory-fd stdin: list does not sniff, so the read error surfaces
    // from line reading; no name, exit 2, same diagnostic shape.
}

#[cfg(unix)]
#[test]
fn list_stdin_directory_fd_is_read_error_no_name() {
    use std::process::{Command as ProcCommand, Stdio};
    let dir = Fixture::new();
    let out = ProcCommand::new(env!("CARGO_BIN_EXE_minigrep"))
        .arg("-l")
        .arg("yes")
        .stdin(Stdio::from(std::fs::File::open(dir.dir.path()).unwrap()))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty(), "{:?}", out.stdout);
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert_eq!(stderr, "minigrep: (standard input): Is a directory\n");
}

#[test]
fn list_binary_file_lists_name_without_report() {
    let f = Fixture::new();
    let bin = f.write("bin.dat", b"needle\0binary\nneedle\nlast\n");
    let out = run_str(&["-l", "needle", bin.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, format!("{}\n", bin.display()).into_bytes());
    // -v selects non-matching lines; binary still just lists.
    let out = run_str(&["-l", "-v", "needle", bin.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, format!("{}\n", bin.display()).into_bytes());
}

#[test]
fn list_count_conflict_is_stable_two_line_usage_error() {
    let f = Fixture::new();
    let file = f.write("hay.txt", b"yes\n");
    for args in [
        vec!["-c", "-l", "yes", file.to_str().unwrap()],
        vec!["-l", "-c", "yes", file.to_str().unwrap()],
        vec!["-cl", "yes", file.to_str().unwrap()],
        vec!["-lc", "yes", file.to_str().unwrap()],
        vec!["--count", "--files-with-matches", "yes", file.to_str().unwrap()],
    ] {
        let out = run_str(&args);
        assert_usage_error(
            &out,
            "-c/--count and -l/--files-with-matches are mutually exclusive",
        );
    }
    // Missing PATTERN is still reported first when no pattern is given.
    let out = run_str(&["-c", "-l"]);
    assert_usage_error(&out, "missing PATTERN");
}

#[cfg(unix)]
#[test]
fn list_filename_with_newline_is_emitted_raw() {
    use std::os::unix::ffi::OsStrExt;
    let f = Fixture::new();
    let name = std::ffi::OsStr::from_bytes(b"a\nb");
    let path = f.dir.path().join(name);
    std::fs::write(&path, b"yes\n").unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_minigrep"))
        .arg("-l")
        .arg("yes")
        .arg(&path)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let mut expected = path.as_os_str().as_bytes().to_vec();
    expected.push(b'\n');
    assert_eq!(out.stdout, expected);
}

/// Restore permissions on drop so TempDir cleanup cannot trip over chmod-000 fixtures,
/// even when an assertion panics.
#[cfg(unix)]
struct RestorePerms(Vec<(PathBuf, u32)>);
#[cfg(unix)]
impl Drop for RestorePerms {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        for (path, mode) in &self.0 {
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(*mode));
        }
    }
}

/// Real EACCES, not mock readers: a chmod-000 regular file and a file beneath a
/// chmod-000 directory, plus a missing file. For every mode (lines, -c, -l) and every
/// bad-operand position, assert the exact one-line diagnostic, exit 2, and that good
/// operands before and after the bad one — including stdin — are still searched.
#[cfg(unix)]
#[test]
fn missing_and_permission_denied_files_are_real_exact_and_non_fatal() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new();
    let good1 = f.write("good1.txt", b"no\nyes\n");
    let good2 = f.write("good2.txt", b"needle\nyes\nlast\n");
    let denied = f.write("denied.txt", b"secret\nyes\n");
    std::fs::set_permissions(&denied, std::fs::Permissions::from_mode(0o000)).unwrap();
    let locked_dir = f.path("locked");
    std::fs::create_dir(&locked_dir).unwrap();
    let locked_hidden = locked_dir.join("hidden.txt");
    std::fs::write(&locked_hidden, b"yes\n").unwrap();
    std::fs::set_permissions(&locked_dir, std::fs::Permissions::from_mode(0o000)).unwrap();
    let _restore = RestorePerms(vec![(denied.clone(), 0o644), (locked_dir.clone(), 0o755)]);
    // Prove the fixtures are genuinely unreadable to this uid before invoking the binary;
    // a root test runner would make chmod-000 a no-op and silently void the coverage.
    for path in [&denied, &locked_hidden] {
        match std::fs::File::open(path) {
            Err(e) => assert_eq!(
                e.kind(),
                std::io::ErrorKind::PermissionDenied,
                "{path:?}: expected real EACCES, got {e}"
            ),
            Ok(_) => panic!("{path:?}: readable despite chmod 000 (running as root?)"),
        }
    }
    let missing = f.path("missing.txt");
    assert!(!missing.exists());
    let bads: [(&Path, &str); 3] = [
        (&missing, "No such file or directory"),
        (&denied, "Permission denied"),
        (&locked_hidden, "Permission denied"),
    ];
    // Mode index: 0 lines, 1 -c, 2 -l. Only `yes` is selected in good1/good2.
    let file_out = |mode: usize, p: &Path| -> String {
        match mode {
            0 => format!("{}:yes\n", p.display()),
            1 => format!("{}:1\n", p.display()),
            _ => format!("{}\n", p.display()),
        }
    };
    let stdin_out = |mode: usize| -> String {
        match mode {
            0 => "(standard input):yes\n".to_string(),
            1 => "(standard input):1\n".to_string(),
            _ => "(standard input)\n".to_string(),
        }
    };
    for (bad, reason) in bads {
        let exact_err = format!("minigrep: {}: {}\n", bad.display(), reason);
        for (mode, flag) in [(0usize, None), (1, Some("-c")), (2, Some("-l"))] {
            // Bad in the middle: operands on both sides are still searched, in order.
            let mut args: Vec<&str> = flag.into_iter().collect();
            args.extend(["yes", good1.to_str().unwrap(), bad.to_str().unwrap(), good2.to_str().unwrap()]);
            let out = run_str(&args);
            assert_eq!(out.status.code(), Some(2), "{args:?}");
            assert_eq!(
                out.stdout,
                format!("{}{}", file_out(mode, &good1), file_out(mode, &good2)).into_bytes(),
                "{args:?}"
            );
            assert_eq!(String::from_utf8(out.stderr).unwrap(), exact_err, "{args:?}");
            // Bad first: later good operand still searched.
            let mut args: Vec<&str> = flag.into_iter().collect();
            args.extend(["yes", bad.to_str().unwrap(), good2.to_str().unwrap()]);
            let out = run_str(&args);
            assert_eq!(out.status.code(), Some(2), "{args:?}");
            assert_eq!(out.stdout, file_out(mode, &good2).into_bytes(), "{args:?}");
            assert_eq!(String::from_utf8(out.stderr).unwrap(), exact_err, "{args:?}");
            // Bad last: earlier good output remains printed.
            let mut args: Vec<&str> = flag.into_iter().collect();
            args.extend(["yes", good1.to_str().unwrap(), bad.to_str().unwrap()]);
            let out = run_str(&args);
            assert_eq!(out.status.code(), Some(2), "{args:?}");
            assert_eq!(out.stdout, file_out(mode, &good1).into_bytes(), "{args:?}");
            assert_eq!(String::from_utf8(out.stderr).unwrap(), exact_err, "{args:?}");
            // Bad then stdin: stdin is still searched and reported, labeled.
            let mut args: Vec<&str> = flag.into_iter().collect();
            args.extend(["yes", bad.to_str().unwrap(), "-"]);
            let out = run_stdin(&args, b"yes\n");
            assert_eq!(out.status.code(), Some(2), "{args:?}");
            assert_eq!(out.stdout, stdin_out(mode).into_bytes(), "{args:?}");
            assert_eq!(String::from_utf8(out.stderr).unwrap(), exact_err, "{args:?}");
            // Stdin, bad, then good file: all three positions report in order.
            let mut args: Vec<&str> = flag.into_iter().collect();
            args.extend(["yes", "-", bad.to_str().unwrap(), good2.to_str().unwrap()]);
            let out = run_stdin(&args, b"yes\n");
            assert_eq!(out.status.code(), Some(2), "{args:?}");
            assert_eq!(
                out.stdout,
                format!("{}{}", stdin_out(mode), file_out(mode, &good2)).into_bytes(),
                "{args:?}"
            );
            assert_eq!(String::from_utf8(out.stderr).unwrap(), exact_err, "{args:?}");
        }
    }
    // Single bad operand, all modes: no stdout at all, one exact diagnostic, exit 2.
    for (mode, flag) in [(0usize, None), (1, Some("-c")), (2, Some("-l"))] {
        for (bad, reason) in bads {
            let mut args: Vec<&str> = flag.into_iter().collect();
            args.extend(["yes", bad.to_str().unwrap()]);
            let out = run_str(&args);
            assert_eq!(out.status.code(), Some(2), "{args:?}");
            assert!(out.stdout.is_empty(), "{args:?}: {:?}", out.stdout);
            assert_eq!(
                String::from_utf8(out.stderr).unwrap(),
                format!("minigrep: {}: {}\n", bad.display(), reason),
                "{args:?}"
            );
            let _ = mode;
        }
    }
    // A denied file that matches nothing still errors; zero/no output never rescues exit.
    let out = run_str(&["-c", "absent", denied.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    assert_eq!(
        String::from_utf8(out.stderr).unwrap(),
        format!("minigrep: {}: Permission denied\n", denied.display())
    );
    let out = run_str(&["-l", "absent", denied.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
}

#[cfg(unix)]
#[test]
fn list_output_failure_is_plain_one_line_and_exit_two() {
    use std::process::{Command as ProcCommand, Stdio};
    let Ok(full) = std::fs::OpenOptions::new().write(true).open("/dev/full") else {
        return;
    };
    let f = Fixture::new();
    let file = f.write("f.txt", b"yes\nyes\n");
    let out = ProcCommand::new(env!("CARGO_BIN_EXE_minigrep"))
        .arg("-l")
        .arg("yes")
        .arg(&file)
        .stdout(Stdio::from(full))
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert_plain_output_diagnostic(&out.stderr, "No space left on device");
}

#[test]
fn prefix_override_flag_forms_and_last_wins() {
    let f = Fixture::new();
    let file = f.write("hay.txt", b"yes\n");
    let p = file.to_str().unwrap();
    // -H forces prefixes on a single file; -h on multiple forces them off.
    for args in [vec!["-H", "yes", p], vec!["--with-filename", "yes", p]] {
        let out = run_str(&args);
        assert_eq!(out.stdout, format!("{}:yes\n", file.display()).into_bytes(), "{args:?}");
    }
    // Last flag wins, separate or combined, both orders, incl. triples.
    for (args, prefix) in [
        (vec!["-H", "-h", "yes", p, p], false),
        (vec!["-h", "-H", "yes", p, p], true),
        (vec!["-Hh", "yes", p, p], false),
        (vec!["-hH", "yes", p, p], true),
        (vec!["-H", "-h", "-H", "yes", p, p], true),
        (vec!["-h", "-H", "-h", "yes", p, p], false),
        (vec!["--with-filename", "--no-filename", "yes", p, p], false),
        (vec!["--no-filename", "--with-filename", "yes", p, p], true),
    ] {
        let out = run_str(&args);
        let expected: Vec<u8> = if prefix {
            format!("{0}:yes\n{0}:yes\n", file.display()).into_bytes()
        } else {
            b"yes\nyes\n".to_vec()
        };
        assert_eq!(out.status.code(), Some(0), "{args:?}");
        assert_eq!(out.stdout, expected, "{args:?}");
    }
    // -n survives override last-wins; only the prefix decision changes.
    for (args, expected) in [
        (vec!["-Hn", "-h", "yes", p, p], b"1:yes\n1:yes\n".to_vec()),
        (vec!["-nh", "-H", "yes", p], format!("{}:1:yes\n", file.display()).into_bytes()),
    ] {
        let out = run_str(&args);
        assert_eq!(out.stdout, expected, "{args:?}");
    }
    // -n interacts with overrides as documented.
    let out = run_str(&["-nH", "yes", p]);
    assert_eq!(out.stdout, format!("{}:1:yes\n", file.display()).into_bytes());
    let out = run_str(&["-hn", "yes", p, p]);
    assert_eq!(out.stdout, b"1:yes\n1:yes\n");
    // Mode-combined short groups parse.
    let out = run_str(&["-cH", "yes", p]);
    assert_eq!(out.stdout, format!("{}:1\n", file.display()).into_bytes());
    let out = run_str(&["-Hc", "yes", p]);
    assert_eq!(out.stdout, format!("{}:1\n", file.display()).into_bytes());
    let out = run_str(&["-ch", "yes", p, p]);
    assert_eq!(out.stdout, b"1\n1\n");
    let out = run_str(&["-hc", "yes", p, p]);
    assert_eq!(out.stdout, b"1\n1\n");
}

#[test]
fn prefix_override_exact_bytes_lines_and_count() {
    let f = Fixture::new();
    let first = f.write("first.txt", b"yes\nyes\n");
    let second = f.write("second.txt", b"no\nyes\n");
    // Lines: -h suppresses prefixes even with multiple files; output indistinguishable.
    let out = run_str(&["-h", "yes", first.to_str().unwrap(), second.to_str().unwrap()]);
    assert_eq!(out.stdout, b"yes\nyes\nyes\n");
    // -H on single file, incl. -n.
    let out = run_str(&["-H", "-n", "yes", first.to_str().unwrap()]);
    assert_eq!(
        out.stdout,
        format!("{0}:1:yes\n{0}:2:yes\n", first.display()).into_bytes()
    );
    // Counts: -H single named; -h multiple bare in operand order (zero included).
    let out = run_str(&["-cH", "yes", first.to_str().unwrap()]);
    assert_eq!(out.stdout, format!("{}:2\n", first.display()).into_bytes());
    let empty = f.write("empty.txt", b"no\n");
    let out = run_str(&["-ch", "yes", first.to_str().unwrap(), empty.to_str().unwrap()]);
    assert_eq!(out.stdout, b"2\n0\n");
    assert_eq!(out.status.code(), Some(0)); // first count >0
    // -v with overrides unchanged.
    let out = run_str(&["-cvh", "yes", first.to_str().unwrap(), second.to_str().unwrap()]);
    assert_eq!(out.stdout, b"0\n1\n");
}

#[test]
fn prefix_override_stdin_single_mixed_repeated() {
    // Single/implicit stdin: -H forces the label; default and -h do not.
    for args in [vec!["-H", "yes"], vec!["-H", "yes", "-"], vec!["--with-filename", "yes", "-"]] {
        let out = run_stdin(&args, b"yes\nno\n");
        assert_eq!(out.stdout, b"(standard input):yes\n", "{args:?}");
    }
    let out = run_stdin(&["-H", "-n", "yes"], b"no\nyes\n");
    assert_eq!(out.stdout, b"(standard input):2:yes\n");
    let out = run_stdin(&["-Hc", "yes"], b"yes\nyes\n");
    assert_eq!(out.stdout, b"(standard input):2\n");
    for args in [vec!["-h", "yes"], vec!["-h", "yes", "-"]] {
        let out = run_stdin(&args, b"yes\n");
        assert_eq!(out.stdout, b"yes\n", "{args:?}");
    }
    // Mixed: -h strips both file and stdin prefixes; -H forces both even single-ish.
    let f = Fixture::new();
    let file = f.write("hay.txt", b"yes\n");
    let out = run_stdin(&["-h", "yes", file.to_str().unwrap(), "-"], b"yes\n");
    assert_eq!(out.stdout, b"yes\nyes\n");
    let out = run_stdin(&["-ch", "yes", file.to_str().unwrap(), "-"], b"yes\n");
    assert_eq!(out.stdout, b"1\n1\n");
    // Repeated -: -h leaves both counts bare; -H labels each.
    let out = run_stdin(&["-ch", "yes", "-", "-"], b"yes\n");
    assert_eq!(out.stdout, b"1\n0\n");
    let out = run_stdin(&["-cH", "yes", "-", "-"], b"yes\n");
    assert_eq!(out.stdout, b"(standard input):1\n(standard input):0\n");
    let out = run_stdin(&["-H", "yes", "-", "-"], b"yes\n");
    assert_eq!(out.stdout, b"(standard input):yes\n");
    // Invalid pattern still reads no stdin with overrides present.
    let out = run_stdin(&["-H", "("], b"yes\n");
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
}

#[test]
fn prefix_override_directory_report_and_list_interactions() {
    let f = Fixture::new();
    let file = f.write("hay.txt", b"yes\n");
    // -h with a directory operand: lines/counts bare, but diagnostic still names it.
    for (args, stdout) in [
        (vec!["-h", "yes", f.dir.path().to_str().unwrap(), file.to_str().unwrap()], "yes\n".to_string()),
        (vec!["-ch", "yes", f.dir.path().to_str().unwrap(), file.to_str().unwrap()], "1\n".to_string()),
    ] {
        let out = run_str(&args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert_eq!(out.stdout, stdout.into_bytes(), "{args:?}");
        assert_plain_file_diagnostic(&out.stderr, f.dir.path(), "Is a directory");
    }
    // Binary report still names under -h/-H, incl. stdin label.
    let bin = f.write("bin.dat", b"needle\0binary\nneedle\n");
    for flag in ["-h", "-H"] {
        let out = run_str(&[flag, "needle", bin.to_str().unwrap()]);
        assert_eq!(out.stdout, format!("{}: binary file matches\n", bin.display()).into_bytes());
        let out = run_stdin(&[flag, "needle"], b"needle\0\n");
        assert_eq!(out.stdout, b"(standard input): binary file matches\n");
        // -c: no report, override controls count prefix only.
        let out = run_str(&["-c", flag, "needle", bin.to_str().unwrap()]);
        let expected = if flag == "-h" {
            b"2\n".to_vec()
        } else {
            format!("{}:2\n", bin.display()).into_bytes()
        };
        assert_eq!(out.stdout, expected, "{flag}");
    }
    // List mode ignores both overrides.
    for flag in ["-h", "-H"] {
        let out = run_str(&["-l", flag, "yes", file.to_str().unwrap(), file.to_str().unwrap()]);
        assert_eq!(
            out.stdout,
            format!("{0}\n{0}\n", file.display()).into_bytes(),
            "{flag}"
        );
        let out = run_stdin(&["-l", flag, "yes"], b"yes\n");
        assert_eq!(out.stdout, b"(standard input)\n", "{flag}");
    }
    // Missing file under -h: diagnostic still names it; later good file bare.
    let missing = f.path("missing.txt");
    let out = run_str(&["-h", "yes", missing.to_str().unwrap(), file.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(out.stdout, b"yes\n");
    assert_plain_file_diagnostic(&out.stderr, &missing, "No such file");
}

#[test]
fn h_is_no_filename_not_help_anymore() {
    // --help remains help (stdout, exit 0); -h is a flag and now needs a pattern.
    let out = run_str(&["--help"]);
    assert_eq!(out.status.code(), Some(0));
    assert!(out.stdout.starts_with(b"Search named files"), "{:?}", out.stdout);
    let out = run_str(&["-h"]);
    assert_usage_error(&out, "missing PATTERN");
}

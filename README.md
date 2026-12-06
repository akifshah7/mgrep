# minigrep

A small grep-style search tool in Rust. This is the Stage 1 explicit-file slice:
it searches named files only. There is no recursion yet, so directory operands are
an error, and no skip-list behavior should be inferred from `--help`.

Build and test offline (Rust 1.75, only cached crates):

    cargo build --offline
    cargo test --offline

Usage:

    minigrep [OPTIONS] PATTERN PATH...
    minigrep [OPTIONS] -e PATTERN PATH...

    -F  fixed string        -i  case-insensitive (Unicode-aware)
    -v  select non-matches  -n  print 1-based line numbers
    -e  pattern, for patterns beginning with '-'

PATTERN is Rust regex syntax (linear-time; no backreferences or look-around).
An empty pattern matches every line; with `-v` nothing is selected.

Matching is byte-oriented: files need not be UTF-8, and selected lines are printed
exactly as read (CRLF preserved, a missing final newline is terminated). One
Unicode-mode regex is used for every file. A file whose first 8192 bytes contain
NUL is binary: no line bytes are printed; after a clean scan, if any line was
selected, exactly one `PATH: binary file matches` line is printed and counts as a
match. A read error mid-scan prints no binary report for that file and exits 2.

A single file operand prints no path prefix (`-n` gives `LINE:TEXT`). Multiple
operands, or any directory operand, prefix every match with `PATH:` (with `-n`,
`PATH:LINE:TEXT`); the decision is made from the operands up front. Operands are
searched in CLI order and duplicates are searched twice. A named symlink to a file
is searched; symlinks are never recursed into. `-` is rejected; standard input is
not supported yet.

Usage mistakes are two lines on stderr — what is wrong, then one usage line — exit 2,
with stdout empty, never clap’s `error:` block:

```text
$ minigrep needle
minigrep: missing PATH
Usage: minigrep [OPTIONS] [-e] PATTERN PATH...
$ minigrep
minigrep: missing PATTERN and PATH
Usage: minigrep [OPTIONS] [-e] PATTERN PATH...
```

Unknown flags and missing option values keep clap’s reason (first line, `error:` removed)
but get the same two lines; tips and `For more information, try '--help'.` are not printed.
`--help` and `--version` are not errors (stdout, exit 0).

A pattern that fails to compile is one line on stderr, exit 2, before any file is
searched: `minigrep: invalid pattern "foo(": unclosed group`. The pattern is shown as a
quoted, escaped excerpt (48 characters, then `…`); the reason is the regex crate’s failure
without its multi-line caret rendering.

Exit codes: 0 = at least one line selected or a binary match reported; 1 = none and
no error; 2 = any error (invalid pattern or usage, file open/read, output/flush,
stderr), even if matches were printed. Per-file errors are diagnosed on stderr as
`minigrep: PATH: REASON` — the plain OS reason, no errno tail, e.g.
`minigrep: nope.txt: No such file or directory`; a directory operand prints
`minigrep: DIR: Is a directory` — and the run continues. Non-broken-pipe stdout write/flush
failures stop the run and print one line, `minigrep: REASON` with the same stripped reason
(no `output:` prefix). A broken pipe stops the search quietly, with no diagnostic: exit 0
unless a real error already occurred, then 2.

Planned next stages and the full contract live in DESIGN.md and FEATURES.md.

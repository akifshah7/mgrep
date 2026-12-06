# minigrep

A small grep-style search tool in Rust. This is the Stage 1 explicit-file slice:
it searches named files and standard input. There is no recursion yet, so directory
operands are an error, and no skip-list behavior should be inferred from `--help`.

Build and test offline (Rust 1.75, only cached crates):

    cargo build --offline
    cargo test --offline

Usage:

    minigrep [OPTIONS] PATTERN [PATH...]
    minigrep [OPTIONS] -e PATTERN [PATH...]
    printf 'x\n' | minigrep x          # no PATH: search stdin
    minigrep x -                       # '-' is stdin
    minigrep x file.txt - other.txt    # stdin between files, in order

    -F  fixed string        -i  case-insensitive (Unicode simple fold, not full)
    -v  select non-matches  -n  print 1-based line numbers (ignored with -c/-l)
    -c  print the count of selected lines per input instead of the lines
    -l  print just the name of each input with at least one selected line
    -H  force filename prefixes on, even for a single file or stdin (lines/count)
    -h  force filename prefixes off, even for multiple inputs (lines/count; not help)
    -e  pattern, for patterns beginning with '-'
    --help  print help (-h is not help)

PATTERN is Rust regex syntax (linear-time; no backreferences or look-around), not a glob
(`*.txt` is an invalid regex; a dot in `foo.txt` is a wildcard). Matching is per line:
`^`/`$` anchor to each line, and the CRLF terminator’s CR is stripped from matched text
(embedded or lone CR is not; see the contract). Groups only
affect selection; captures are never printed or returned. See DESIGN.md, “Pattern syntax
contract”, for classes (Unicode `\w`/`\d`/`\s`/`\p` vs ASCII POSIX), inline flags, and
Unicode/invalid-byte details. An empty pattern matches every line; with `-v` nothing is selected.

Matching is byte-oriented: inputs need not be UTF-8, and in lines mode selected lines are printed
exactly as read (CRLF preserved, a missing final newline is terminated). One regex is compiled
per run and used unchanged for every input: Unicode mode is its builder default and `-i` enables
simple folding, but an inline flag in PATTERN (e.g. `(?-u)` or `(?-i)`) is allowed Rust syntax and
is the pattern author’s own override, applied uniformly to all inputs. minigrep never sniffs a file
and switches regex semantics; default Unicode-mode matching does not match invalid UTF-8 sequences
with `.` or classes unless the pattern opts out with `(?-u)`. In lines and count modes a source whose first
8192 bytes contain NUL is binary: in lines mode no line bytes are printed; after a clean scan,
if any line was selected, exactly one `NAME: binary file matches` line is printed and counts as a
match (count mode counts binary sources like text, no report). A read error mid-scan prints no
binary report/count for that source and exits 2. Lines/count stdin goes through that same sniff:
on a pipe the first 8192 bytes (or EOF) are read before any output is emitted. List mode
(`-l`) does not sniff and has no binary policy; it stops at the first selected line.

With `-c`/`--count`, nothing about matching or selection changes — `-v` still selects
non-matching lines — but each input reports a count instead of its lines. After an input
reaches a clean EOF, exactly one line is printed: `N` for a single input (no prefix, like
lines mode), or `NAME:N` under the same prefix rule as normal output (`(standard input)` for
stdin); `-H`/`-h` override that rule as described below. `N` counts selected lines, not occurrences: a selected line counts once however often
the pattern matches it. Zero counts are printed (`0`); an empty file or empty stdin prints `0`.
`-n` is ignored. Binary sources are counted like text lines — no line bytes and no
`binary file matches` report. A count is printed only after a clean EOF: if an input fails
(open/sniff/read), it prints no count, is diagnosed as usual, and exits 2; other inputs still
print theirs. Duplicate file operands are counted twice; repeated `-` operands each print a
count, later ones normally `0`. Examples:

```text
$ minigrep -c needle hay.txt
3
$ minigrep -c -v needle hay.txt other.txt   # counts non-matching lines, prefixed
hay.txt:5
other.txt:0
$ printf 'x\nx\n' | minigrep -c x           # stdin, no prefix
2
$ minigrep -H needle hay.txt           # single file, forced prefix: hay.txt:needle
$ minigrep -h needle one.txt two.txt   # multiple files, forced bare lines
$ printf 'x\n' | minigrep -Hc x        # stdin, forced: (standard input):1
$ printf 'x\n' | minigrep -c x - hay.txt    # stdin among operands, prefixed
(standard input):1
hay.txt:3
```

With `-l`/`--files-with-matches`, an input that selects at least one line has its name
printed exactly once — just the name, with none of the lines/count decoration — and is then
abandoned: the search stops at the first selected line. The name is the PATH exactly as given
(`(standard input)` for stdin), even for a single input; the prefix rule, `-H`/`-h` and `-n` do not
apply, and a filename containing a newline is emitted raw. An input with no selection prints
nothing (there is no zero or placeholder). Duplicate operands are searched separately and a
matching one prints its name once per occurrence. `-v` selects non-matching lines as usual, so
a non-matching line qualifies the input. Later lines of a stopped input are never split or matched (the buffer may
already hold bytes past them), so a read error behind the first selection is never observed; an input that fails before any
selection prints no name, is diagnosed as usual, and exits 2, while later inputs still report.
Repeated `-` operands share stdin: an earlier `-l` operand that stops at a selection leaves the
remainder — including bytes its buffer already holds — unconsumed for that operand, for the next `-`, which can print
`(standard input)` again if the remainder selects a line. Binary input is not detected; invalid
bytes are simply line contents. `-c` and `-l` are mutually exclusive (using both is a usage
error). Examples:

```text
$ minigrep -l needle hay.txt other.txt   # only inputs with a selection
hay.txt
$ printf 'x\ny\nx\n' | minigrep -l x - -         # first stops at line 1; second sees y\nx
(standard input)
(standard input)
```

PATH may be `-`, meaning standard input; if PATH is omitted entirely, stdin is
searched as if a single `-` had been given (no tty check—a terminal stdin blocks
until EOF). Stdin has no path and is named `(standard input)` in prefixed output, in the binary report
(`(standard input): binary file matches`), in list-mode name lines, and in diagnostics
(`minigrep: (standard input): REASON`). In lines/count modes the default is: a single file or single stdin
operand prints no prefix (`-n` gives `LINE:TEXT`; `-c` gives `N`); multiple operands, or any
directory operand, prefix every line/count with `NAME:` (lines mode: `NAME:TEXT`, with `-n`
`NAME:LINE:TEXT`; count mode: `NAME:N`); the decision is made from the effective operands up
front, never from what stdin contains or yields.

`-H`/`--with-filename` forces prefixes on even for a single file or stdin
(`(standard input):TEXT`, `(standard input):LINE:TEXT` with `-n`, `(standard input):N` with
`-c`). `-h`/`--no-filename` forces them off even for multiple inputs or a directory operand
(bare lines/counts; output from different sources is indistinguishable, and repeated `-`
counts are just `N` per operand). If both are given, the last one on the command line wins,
including in combined short groups (`-Hh` → off, `-hH` → on), grep-style; it is not a usage
error. The override applies once per run, up front, and replaces the default decision entirely
(no directory stat is needed); it changes nothing about selection, errors, exit codes or
searching. List mode is exempt either way: it always prints just the source name and ignores
both flags. The binary report (`PATH: binary file matches`) and diagnostics
(`minigrep: PATH: REASON`) always name the source regardless of `-h`—a lone report or error
with no match output would otherwise have no source. Operands
are searched in CLI order. Duplicate file operands are searched twice (with `-l`, a matching
duplicate prints its name once per occurrence); repeated `-` operands share the one stdin
stream—lines/count read it to EOF, so later operands see only what remains (normally nothing;
with `-c` they print `0`), while `-l` can stop early and leave a remainder for later ones. A
file named `-` is reached as `./-`. A named symlink to a file is searched; symlinks are never
recursed into.

Usage mistakes are two lines on stderr — what is wrong, then one usage line — exit 2,
with stdout empty, never clap’s `error:` block:

```text
$ minigrep
minigrep: missing PATTERN
Usage: minigrep [OPTIONS] [-e] PATTERN [PATH...]
```

Omitting PATH is not an error; `minigrep needle` searches stdin.

Using both `-c` and `-l` is a usage error (`minigrep: -c/--count and -l/--files-with-matches are
mutually exclusive`). Unknown flags and missing option values keep clap’s reason (first line, `error:` removed)
but get the same two lines; tips and `For more information, try '--help'.` are not printed.
`--help` and `--version` are not errors (stdout, exit 0). `-h` is **not** help: it is the
no-filename override above, so bare `minigrep -h` is a usage error (`missing PATTERN`); use
`--help` for help.

A pattern that fails to compile is one line on stderr, exit 2, before any file is
searched. The pattern is shown as a quoted, escaped excerpt (48 characters, then `…`);
the reason is the regex crate’s failure without its multi-line caret rendering, and
for many compile failures minigrep appends its own guidance after that reason:

```text
minigrep: invalid pattern "foo(": unclosed group; close every ( with ) (escape a literal parenthesis, or use -F)
minigrep: invalid pattern "a{999999999999999999999}": decimal literal invalid; the repetition count is too large to parse; use a smaller number
minigrep: invalid pattern "^(a)\\1$": backreferences are not supported; minigrep does not support backreferences (Rust regex has none); rewrite without them, or use -F to match literally
minigrep: invalid pattern "*.txt": repetition operator missing expression; patterns are Rust regex, not globs (* and ? are quantifiers); -F matches PATTERN literally
minigrep: invalid pattern "(a{1000}){1000}": Compiled regex exceeds size limit of 10485760 bytes.; the pattern is too big to compile; simplify it or reduce repetition counts
```
(The size-limit number is RegexBuilder’s default, not a minigrep setting; no flag raises it.)

These are five separate one-line diagnostics (shown without wrapping). Guidance is
suppressed for `-F`; it never makes `-F` a glob matcher (`-F '*.txt'` matches literal
`*.txt`, not `foo.txt`; use a regex such as `\.txt$` for a suffix). DESIGN.md “Pattern
errors” has the exact guidance table, triggers, and cap.

Exit codes: 0 = at least one line printed or binary report printed (lines mode), at least one
input printed a count >0 (`-c`), or at least one input’s name was printed (`-l`); 1 = none of
those and no error (zero counts may have been printed); 2 = any error (invalid pattern or usage,
file/stdin open/sniff/read — list mode has no sniff error class — output/flush, stderr), even if
matches/counts/names were printed. Per-source errors are diagnosed
on stderr as `minigrep: NAME: REASON` — the plain OS reason, no errno tail, e.g.
`minigrep: nope.txt: No such file or directory` or
`minigrep: (standard input): Is a directory`; a directory operand prints
`minigrep: DIR: Is a directory` — and the run continues. Non-broken-pipe stdout write/flush
failures stop the run and print one line, `minigrep: REASON` with the same stripped reason
(no `output:` prefix). A broken pipe stops the search quietly, with no diagnostic: exit 0
unless a real error already occurred, then 2.

Planned next stages and the full contract live in DESIGN.md and FEATURES.md.

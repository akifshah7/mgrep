# minigrep design

Status: agreed working design for v1, reviewed by the owner. The owner has
confirmed the exit-code contract and the path-prefix rule as written below. Other
sections are working proposals unless marked confirmed; the remaining open
questions section is still unresolved. Changes to settled behavior come through
edits to this file first.

Current implementation status (2026-12-06): the Stage 1 explicit-file slice is
implemented and tested — regex/fixed/case/invert matching, byte lines, binary
reporting, output formatting, `run`, and the clap CLI — stdin is taken up (`-` and
omitted PATH search standard input), and count mode is taken up (`-c/--count`
reports selected-line counts instead of lines), and files-with-matches mode is taken
up (`-l/--files-with-matches` names inputs that have a selection). There is no recursion (directory operands are a per-file error and
do not yet imply the Stage 2 skip-list contract). Several Stage 0 items were settled
for this slice at the owner's request; those decisions are marked below and in
FEATURES.md. Skip-list escape hatches, Windows hidden behavior, and the predicates
dev-dependency remain open. The pattern-syntax contract is settled (2026-12-06, at the owner's request); it documents the existing regex-crate behavior and changes no implementation. Settling the contract is not a claim that every clause has real-binary coverage.

Environment constraints that shape every choice:

- Rust 1.75, edition 2021, `rust-version = "1.75"`.
- Offline machine. Build and test with `--offline`; only crates already in
  `Cargo.lock` are available. Do not `cargo update`, add dependencies, or
  enable features whose crates are not already cached.
- Existing pin worth keeping unless deliberately rechecked: `tempfile = "~3.10"`.
  The former `ignore = "=0.4.23"` pin is moot; ignore is no longer a dependency.
- Repository rules: keep everything inside the repo, build only into `target/`,
  throwaway material in `scratch/`.

## Final calls made by the owner

These are settled unless explicitly reopened:

1. Traversal uses `walkdir` plus a small, documented skip list. We do not use
   the `ignore` crate for v1.
2. The skip list is: skip hidden entries, and skip directories named `target`.
3. Matching is byte-oriented everywhere: one compiled regex is used for all files, with Unicode mode as its builder default. We never switch semantics per file; an inline flag in PATTERN is the user's own uniform override (see the Pattern syntax contract).
4. `clap` is used for argument parsing and lives only in the binary.
5. Errors are typed. No `anyhow` in the search path, and by current decision no
   `anyhow` dependency at all.
6. Broken pipe stops the tool quietly: no panic, no noisy diagnostic.
7. The exit-code contract below is confirmed as written.
8. The path-prefix rule below is confirmed as written.
9. The module split in the architecture section is approved.
10. Pattern syntax is the Rust `regex` crate's syntax under the documented builder
    defaults: not a glob language, not PCRE, and inline flags are allowed as the
    user's own override. The Pattern syntax contract section is settled.

Everything else below is either a working proposal from the design discussion or
explicitly listed as open. Sections now marked confirmed are settled; the rest
remain reviewable, not ratified.

## What minigrep is

A small, predictable grep-style tool: search files for a pattern and print
matching lines. Its value is a small contract that is easy to state and test,
not compatibility with GNU grep or ripgrep, and not clever defaults.

Working CLI proposal:

```text
minigrep [OPTIONS] PATTERN [PATH...]
minigrep [OPTIONS] -e PATTERN [PATH...]
```

- Default matching is Rust `regex` syntax. `-F` treats the pattern as a fixed
  string; `-i` is case-insensitive with simple case folding; `-v` inverts selection; `-n` prints line
  numbers. `-e/--regexp` exists so patterns beginning with `-` are usable.
- `-c/--count` reports counts, not lines (see Count mode).
- `-H/--with-filename` and `-h/--no-filename` force prefixes on/off in lines and count modes
  (see Prefix overrides); last one wins. `-h` is not help; use `--help`.
- `-l/--files-with-matches` names inputs that have a selection (see List mode).
- Later, only if deliberately added: `-w`, `-x`. Each changes output/selection
  behavior and needs its own spec and tests.
- PATH may be `-`, meaning standard input. If PATH is omitted, minigrep searches
  standard input as if a single `-` operand had been given. This is not gated on
  stdin being a pipe: with a terminal stdin it simply blocks waiting for input.

### Non-goals for v1

- GNU grep compatibility: no BRE/ERE emulation, no locale-dependent behavior.
- ripgrep compatibility or “search the repo as git sees it.”
- PCRE features: no backreferences, no look-around. `regex` is linear-time and
  rejects them; `--help`/docs should say so rather than imply otherwise.
- Multiline matching, encoding detection/transcoding, compressed files, in-place
  replacement, context lines (`-A`/`-B`/`-C`).
- mmap, parallel search, config files, smart-case, or any implicit git awareness.
- Following directory symlinks during recursion.
- Color in v1 (deferred; see dependencies).
- Full Windows parity beyond what the documented rules give us (see traversal).

Reasons, briefly: every one of these is either a separate feature with its own
semantics and test surface, or behavior that makes search results depend on
environment rather than on the documented contract. The tool is more useful if
“what will it search and print?” is answerable from this document.

## Search semantics

### Bytes, not Strings

File contents are never required to be valid UTF-8. Lines are read as bytes and
matched as bytes. This is the owner-selected option B from the design discussion.

Why, concretely: with `BufRead::lines()` or `read_line` into a `String`, one
invalid byte makes that line unavailable. The observed std behavior is that
`lines()` yields `Err(InvalidData)` for the bad line and can continue with the
next line, but the bad line’s contents are gone; `read_line` likewise cannot
produce a searchable line. The realistic policies are all bad for a search tool:

- propagate with `?`: one bad byte aborts the file (or, written naively, the
  whole run), leaving already-printed matches but silently unsearched later
  lines/files;
- skip `Err` lines: matches in exactly those lines are lost, and unless counted
  the exit code can wrongly be 0/1 instead of 2;
- `String::from_utf8_lossy`: never fails, but replaces invalid sequences with
  U+FFFD, so output is no longer the file’s bytes, byte offsets shift, and
  matching can false-positive or false-negative;
- `read_to_string`: one bad byte fails the whole file, even if thousands of
  earlier lines matched.

Recursion makes this a practical issue, not a theoretical one: stray log bytes,
Latin-1/Windows-1252 exports, truncated writes, binary files named `.txt`/`.log`,
minified assets, files being written while searched. Losing the remainder of a
mostly-text log over one bad byte was explicitly judged worse than lower-level
code. NUL is valid UTF-8, so String reading would not have protected us from
binary files anyway.

This also preserves future byte offsets for highlighting/columns, avoids
per-line String allocation, and keeps output faithful.

### One regex semantics for all files

Build one `regex::bytes::Regex` per run with `RegexBuilder`: Unicode mode is
enabled explicitly and `case_insensitive` is set from `-i`. Those are the
builder defaults, not a separate minigrep grammar and not a promise that PATTERN
cannot override them (see the Pattern syntax contract). The same compiled regex,
including whatever inline flags it contains, is used unchanged for every file and
every line. We never sniff a file and switch to `(?-u)`, because that would
change `.`, `\w`, `\d`, `\s`, and `\b` from Unicode-aware to ASCII/byte behavior
per file and make results depend on which file happened to contain which bytes.
A `(?-u)` written by the user in PATTERN is not that: it is part of the one
regex and applies uniformly to every input.

### Pattern syntax contract (settled 2026-12-06 at the owner's request)

PATTERN is Rust `regex` syntax, as accepted by the `regex`/`regex-syntax` crates
resolved in `Cargo.lock`, compiled as above. The crates are the authority for
what syntax is accepted, its precedence, and its compile limits; minigrep does
not implement a second grammar, and a dependency upgrade can change those details
and must be re-checked. `-F` is the one exception: it applies
`regex::escape(pattern)` before compiling, so every metacharacter, including
flags and groups, is literal (the diagnostic still names the original PATTERN).
The CLI pattern itself must be valid UTF-8 (validated for positional operands by
the CLI; usage error otherwise); matching its UTF-8 bytes against raw line bytes
is the defined behavior. This is not a glob language and not PCRE: `*.txt` is not
“any name ending in .txt” (it is an invalid regex), `foo.txt`’s dot is a regex
wildcard rather than a literal dot, and `?` is a regex quantifier, not a
one-character glob. `regex` is linear-time and rejects backreferences and
look-around; `--help`/docs should say so rather than imply otherwise. Invalid
patterns get the guidance table under Pattern errors (leading `*`/`?` with no preceding
expression gets the regex-not-glob hint); valid glob-looking patterns still just compile.

Matching is a boolean unanchored search of one line’s `text` at a time: a line
is selected iff the regex finds at least one match in it (then `-v` inverts that
selection in the search layer). It is not a whole-line match unless the pattern
anchors itself, and minigrep never asks for or reports captures, match offsets,
or the matched substring. Consequences:

- **Anchors are per line.** `^` and `$` are the start and end of that line’s
  `text` (after the line-handling rules below), like `\A` and `\z` here; they
  never look at neighboring lines, and `(?m)` is redundant because `text`
  contains no newline. A pattern containing `\n` therefore never matches, and no
  flag makes dot or an anchor cross a line boundary. CR is ordinary text except
  for the one trailing CR stripped with CRLF: `foo$` matches text `foo` from raw
  `foo\r\n`, but not text `foo\r` from raw `foo\r\r\n` or from a final
  unterminated `foo\r`. Anchor-only patterns need no special case: `^`, `$`, and
  `^$` behave as the regex they are, per line.
- **Wildcards and repetition are regex, not glob.** In Unicode mode `.` matches
  one Unicode scalar value, not a byte and not a grapheme/cluster (composed `é`
  is one; decomposed `e`+U+0301 is two; `👍🏽` is two). Repetition applies to the
  preceding atom or group with the crate’s rules (`*`, `+`, `?`, `{m}`, `{m,n}`,
  `{m,}`; malformed ranges are pattern errors). Greedy vs lazy can affect which
  match the crate would return, but minigrep only observes whether one exists,
  so it cannot affect which lines are selected.
- **Classes: know which kind you are writing.** In Unicode mode `\w`, `\d`, and
  `\s` (and their negations) are Unicode-aware, as are `\p{...}`/`\P{...}` and
  ranges of Unicode scalar values in `[...]`. POSIX classes are ASCII-oriented,
  even in Unicode mode: `[[:alpha:]]` is ASCII letters, `[[:digit:]]` ASCII
  digits, `[[:space:]]` ASCII whitespace, and likewise the other `[[:...:]]`
  forms—not a Unicode category. (Use `\p{...}` when Unicode is wanted; note
  `\d` is Unicode decimal digits, not every numeric like `Ⅳ`.) In Unicode mode
  `[\xFF]` means scalar U+00FF, not raw byte `FF`. `.` and classes—including
  negated classes—do not match invalid UTF-8 sequences; ASCII literals still can.
  `\b` is Unicode-aware by default; behavior adjacent to invalid bytes is the
  crate’s, not a separately guaranteed minigrep boundary rule.
- **Alternation and groups follow regex precedence.** `|` is lowest precedence:
  `^cat|dog$` is `(^cat)|(dog$)`, not `^(cat|dog)$`. An empty alternative matches
  empty text and can therefore select every line. Groups—capturing,
  non-capturing, named, nested—only structure the pattern: they affect whether a
  line is selected (precedence, repetition scope, or an inline flag’s scope),
  and capture text is never printed, returned, or otherwise observable. There is
  no capture-group feature beyond that.
- **Inline flags are allowed Rust syntax and are the user’s own override.**
  `(?i)`, `(?-i)`, `(?u)`, `(?-u)`, scoped forms like `(?i:...)`/`(?-u:...)`,
  and other flags the crate accepts (e.g. `(?x)`) are not rejected, rewritten, or
  diagnosed by minigrep; the crate’s scoping rules apply. They are part of
  PATTERN and are applied to the one regex uniformly for every input—never per
  file, never from sniffing. Use them when you mean to override the builder
  default: `(?-u)` opts the affected pattern/portions out of Unicode mode, making
  `.`, classes, and boundaries byte/ASCII-oriented and permitting matches of raw
  invalid bytes (so the Unicode-mode invalid-UTF-8 guarantees above no longer
  apply there); `(?-i)` defeats `-i` for its scope, and `(?i)` enables folding
  without `-i`. This is the user asking for different semantics, not minigrep
  switching semantics; if a run must be Unicode- or case-invariant regardless of
  PATTERN, that would be a separate, deliberately designed restriction, not this
  contract. `-F` literalizes these too.
- **`-i` is simple case folding, not full caseless matching.** It sets
  `RegexBuilder::case_insensitive(true)`: Unicode-aware simple fold, not locale
  behavior and not full string/case folding. `äpfel` matches `ÄPFEL`, `ſ` folds
  with `s`, and Greek sigma forms fold together, but `ß` does not match `ss` and
  `ﬁ` does not match `fi`. PATTERN can override it inline as above.
- Empty pattern (Stage 1 slice decision, chosen to match grep/regex behavior):
  allowed and documented; it matches every line, so every line is selected and
  `-v` selects none. It is not a usage error. This composes with the rest: e.g.
  an empty alternative in PATTERN also matches every line.

The invalid-UTF-8 consequence above is the default Unicode-mode contract, not a
barrier against a user’s `(?-u)`. It is acceptable because binary files are
handled by the binary policy below, and text files with a few bad bytes remain
searchable for ordinary patterns. This section settles syntax semantics only; it
does not add output behavior, captures, or per-file modes.

### Line handling

- Read with `BufRead::read_until(b'\n', &mut Vec<u8>)` into a reused buffer.
- A line’s `raw` bytes include the original terminator; its `text` used for
  matching strips the trailing `\n` and then one trailing `\r`. Matching on
  `text`, outputting `raw`. This matters because Rust regex `$` is end-of-
  haystack here: if `\r` is left in the matched slice, `foo$` fails on every
  CRLF line. Conversely, if we printed the stripped slice plus `\n`, we would
  normalize CRLF to LF; we will not. A lone `\r` is not a terminator and is not
  stripped.
- A final line without a trailing newline is still a line and is still emitted;
  if output would otherwise leave the cursor mid-line, append `\n` (output policy
  below). Invalid bytes and CRLF pass through unchanged.
- Empty file: zero lines; with `-v` there is nothing to select, so the file
  contributes no match (exit 1 if nothing else matches).

### Binary files (Stage 1 slice decision)

Sniff the first 8192 bytes exactly: read up to 8192 bytes into a buffer, then
chain that buffer back in front of the remaining reader so no bytes are lost
(this is robust for pipes/short reads; `fill_buf` alone is not). If any byte is
NUL, treat the file as binary.

Decided behavior for the explicit-file slice: do not emit matching line bytes
(avoid dumping binary into a terminal/pipe). Scan the whole binary file, even
after a line has been selected, so later read errors are still detected; then, in
lines mode (count mode counts selected lines; list mode names the input and stops
at the first selection — see those modes), if at least
one line was selected, emit exactly one report line
`PATH: binary file matches` (path bytes as for other output, then the literal
suffix). That report counts as a match for exit purposes. Because the report is
emitted only after a clean end of file, a read error on a binary file emits no
binary report: any selections from that file do not count as a match, the error
is diagnosed, and the run exits 2. Selections already printed from other files
still count as matches, but 2 wins.

Rationale: grep-like “binary file matches” rather than either corrupting the
terminal or silently treating binary as text. This is detection by NUL only, not
encoding detection; do not describe it as more.

### Count mode (`-c`/`--count`) (settled 2026-12-06 at the owner's request)

`-c` is an output mode, not a matching or selection change. Selection is exactly
as in lines mode: `is_match(text) != invert`, applied per line, so `-v` selects the
lines that do not match and `-c` counts those. Matching still byte-oriented line
selection; `-n` is accepted but ignored in count mode (no line numbers, no raw line
bytes, no match text are printed).

After a clean EOF of one input, print exactly one physical line: `N` for a single
unprefixed input, or `NAME:N` when the prefix rule says prefix (NAME is the PATH as
given, or `(standard input)` for stdin). `N` is the decimal count of lines selected
from that input, no padding/sign, followed by `\n`. The count is always printed on a
clean EOF, including `0`; empty files/stdin print `0` (`-v` on empty input also `0`).
Count selected *lines*, not matching occurrences: a selected line counts once no
matter how many times the pattern matches it. Duplicate file operands are searched
and counted twice, as named; repeated `-` operands each get their own count line in
operand order, later ones normally `0` because the first drains stdin.

Binary interacts by counting, not reporting: in count mode a binary source is scanned
to EOF exactly as in lines mode but selected lines are counted like text lines; no raw
line bytes and no `NAME: binary file matches` report are printed (the report is a
lines-mode output). Detection/NUL policy otherwise unchanged.

A count is emitted only after that input reaches a clean EOF. Any open, metadata,
sniff, line/read, or count failure for an input emits no count for that input: the
error is diagnosed as usual (`minigrep: NAME: REASON`), recorded, and the run
continues with later operands; earlier count lines stay printed. This mirrors the
binary report’s clean-EOF rule and avoids presenting a partial scan as an exact
count. Selections from an input that then fails do not make the report matched;
the error wins (exit 2) regardless.

Exit codes use the same contract, with count output standing in for line output:
with no error, exit 0 iff at least one successfully reported count is >0, else 1 —
printing `0` does not make the run a match. Any real error exits 2 even if other
inputs reported positive counts. A non-broken-pipe output failure while writing a
count stops the run (later inputs are not searched, no more counts) and exits 2; a
broken pipe stops quietly, with no diagnostic, exit 0 unless a real error already
occurred, then 2; counts already written remain written.

### List mode (`-l`/`--files-with-matches`) (settled 2026-12-06 at the owner's request)

`-l` is an output mode, not a matching or selection change. Selection is exactly as in
lines mode: `is_match(text) != invert`, applied per line, so `-v` selects the lines that do
not match and a single such line qualifies the input; an empty input never qualifies.
`-n` is accepted but ignored (no line numbers are printed).

For each input operand that yields at least one selected line, print exactly its name followed
by `\n`, then stop that input immediately: no later line is split, matched or reported, no later
read error is observed, and no binary report or count is produced. The shared buffered reader may
already hold bytes past the selected line (see buffering below); those bytes are not searched for
this operand. ‘Stop reading’ is a search boundary, not a promise about how many bytes the buffer
has pulled from the OS. “The name” is the PATH operand exactly as
given (path bytes on Unix as for prefixes; lossy elsewhere), or `(standard input)` for stdin.
List mode always names the source, even for a single file or a single stdin operand: the prefix
rule does not apply (there is no other text the name could be confused with), and there is no
`NAME:` decoration, line number, match text, or count — just the name. A filename containing a
newline is emitted raw and therefore spans output lines; names are not escaped (same bytes rule
as prefixes).

Report once per *operand occurrence*, not once per distinct file and not deduplicated across the
run: duplicate PATH operands are searched as usual and each matching occurrence prints its name
again (so `minigrep -l x f f` prints `f` twice), and repeated `-` operands each print
`(standard input)` once if what remains of the shared stream yields a selection. Early stop makes
this observable: the first `-` stops at its first selected line and leaves the remainder — including
bytes its buffer already holds — unconsumed for that operand, so a later `-` searches that remainder
and may print `(standard input)` again. An input
with no selection prints nothing (not a zero, not a placeholder). Output order is operand order;
within an operand there is only the one name line.

List mode does not sniff for NUL and has no binary policy: binary output has no distinct form here
(the name is the whole output), and sniffing would only force waiting for 8192 bytes/EOF on a pipe
before the first selected line could stop the scan. Lines are split and matched exactly as usual,
invalid UTF-8 included; selected raw line bytes are never printed. This also means there is no
sniff error class in list mode: a stdin/source read failure surfaces from line reading as a read
error.

An input is *listed* only when its name line is successfully written. If selection happens but the
name write fails, that is an output failure (below), not a listed input. If an input fails
(open/metadata/read/line) before any selection, it prints no name, is diagnosed as usual
(`minigrep: NAME: REASON`), is recorded, and the run continues with later operands; names already
printed stay printed. An error after an earlier operand’s name was printed still exits 2. An error
that would occur only after the first selected line is never seen because the input was abandoned
at that line.

Exit codes use the same contract, with a written name standing in for a match: with no error, exit
0 iff at least one input was listed, else 1. Any real error exits 2 even if names were printed. A
non-broken-pipe output failure while writing a name stops the run (later inputs are not searched)
and exits 2; a broken pipe stops quietly, no diagnostic, exit 0 unless a real error already
occurred, then 2; names already written remain written.

`-c` and `-l` are alternative output modes, not composable: passing both is a usage error
(exactly two lines, exit 2, stdout empty — `minigrep: -c/--count and -l/--files-with-matches are
mutually exclusive` then the static usage line), never a silent precedence rule. Future output
modes join this mutual exclusion unless their own design says otherwise.

Repeated `-` and buffering: stdin is one stream shared across operands (see Standard input). List
mode may leave it unread at early stop, and run keeps one buffered reader across operands so a later
`-` sees every byte the earlier one did not consume, including bytes already read into the buffer.

### Standard input (settled 2026-12-06 at the owner's request)

The PATH operand `-` means standard input. If no PATH operand is given (with or
without `-e`), there is one implicit standard-input operand, so `minigrep needle`
and `minigrep -e needle` both read stdin. There is no tty check or refusal; on a
terminal this blocks until EOF, as grep does. Pattern and usage errors are still
detected before any stdin byte is read. A file literally named `-` is reached as
`./-`; `-` is never treated as a filesystem path.

Standard input is just another byte source. In lines and count modes it goes through
the same sniff/search path as files: the exact 8192-byte NUL sniff (which on a pipe waits
for 8192 bytes or EOF before any line is emitted, per the binary policy), then lines mode
reports after clean EOF and count mode counts selected lines. List mode does not sniff and
stops searching at the first selected line (see List mode), so on a pipe it can emit a name
before stdin reaches EOF and leaves the rest unread. All modes share the same lines/CRLF/
invalid-UTF-8 rules, selection/inversion, and output-error/broken-pipe stopping rules.
Lines and count modes read stdin to EOF before the next operand is processed; list mode may
not (early stop), and run keeps one buffered stdin reader across operands so later `-` operands
see every byte earlier ones did not consume, including bytes already buffered. Sniff/read
failures are per-source errors exactly like file failures: diagnosed, recorded, and the run
continues with later operands; output from earlier inputs still counts, but exit 2 wins;
a failing stdin emits no count (count mode), no binary report (lines mode), and no name unless
it was already listed (list mode).

Stdin has no path, so its display label is the fixed grep-style `(standard input)`.
That label is used for the match prefix, for the binary report
(`(standard input): binary file matches`), for list-mode name lines (just
`(standard input)`), and for diagnostics
(`minigrep: (standard input): REASON`, with the usual plain-reason rule). A single
stdin operand — including the implicit one from an omitted PATH — prints no prefix by default
in lines/count modes (`-n` prints `LINE:TEXT`; `-c` prints `N`); `-H` forces the label as prefix
(`(standard input):TEXT`, `(standard input):N`) and `-h` suppresses prefixes even among multiple
operands; list mode always prints the label itself. The binary report
still names stdin because a pathless report would not say which source matched.
The label is a display name, not a path; a real file named `(standard input)`
prints the same bytes and is not distinguished.

Prefix selection uses the effective operand list: the PATH operands as given, or
one implicit stdin operand when PATH is omitted. By default it is decided once up front from
that list, never from what stdin turns out to contain; `-H`/`-h` override it (see Prefix overrides). `-` is not stat'ed and is
never a directory. Multiple `-` operands share the one stdin stream: they are
processed in operand order, and each later `-` reads only what remains. Lines and
count modes read to EOF or error, so later operands normally see nothing (lines: no
report; count: `0`). List mode stops an operand at its first selected line, so an
earlier `-` may leave a remainder for a later one, which can then list `(standard input)` too. Stdin is not buffered to memory to make a later `-`
re-read it; the Stage 1 “duplicates are searched twice” rule applies to files,
which can be reopened, not to stdin, which cannot.

## Traversal

Use `walkdir` (2.x, already locked). It provides recursive iteration, per-entry
`Result` so traversal errors are reportable rather than fatal, `follow_links`,
`sort_by_file_name`, depth/file-type information, and `filter_entry`. Crucially,
`filter_entry` pruning a directory prevents descending into it, so skipping
`target` does not walk a large build tree and discard it afterwards.

### Skip list (owner-selected)

Applied only to entries discovered during recursion, i.e. depth > 0. Explicitly
named roots at depth 0 are never skipped: `minigrep pat target` and
`minigrep pat .hidden` search what the user named, and an explicitly named
hidden file is searched. Prune children, not the user’s explicit request.

- Hidden entries: skip files and directories whose name is hidden. Skipping only
  hidden directories was rejected because it would still search `.env`,
  `.gitignore`, etc. inside ordinary directories, which is not the usual meaning
  of “skip hidden.” On Unix, hidden means the first name byte is `.` (the `.`
  and `..` entries do not appear). On Windows, hidden should mean a leading dot
  or the `FILE_ATTRIBUTE_HIDDEN` bit (0x2) read via std
  `MetadataExt::file_attributes`; if we do not implement that, document
  dot-only behavior rather than imply parity. Note this also skips `.git`.
- `target`: skip only directories named `target`, at any depth, when they are
  directories. A file named `target` is data and is searched. This is a
  name-based rule, not “Cargo’s target directory”: it will also skip a source
  directory that happens to be named `target`. That is the accepted cost of a
  fixed skip list.

This must be documented as the tool’s search contract, because it means
`minigrep foo .` is not exhaustive: hidden files and target trees are not
searched by default. Silent non-exhaustive search is the main downside of the
skip-list approach and is accepted deliberately, not accidentally.

Still open: escape hatches. Options discussed were `--hidden` (disable hidden
skipping), `--include-target`/`--no-skip` (disable target skipping), or a
repeatable `--skip NAME` with no magic default. None is final; if added they
must toggle exactly what they name and be tested. If no escape hatch is added,
the fixed list is simply the documented v1 contract.

### Other traversal rules (working proposals)

- `follow_links(false)`: do not follow symlinked directories during recursion;
  avoids cycles and surprise escapes from the named tree. A symlink encountered
  during recursion is not descended. Stage 1 slice decision for explicitly named
  roots: a root symlink whose target is a file is searched (opening follows the
  link); a root symlink whose target is a directory is not recursed into. In the
  explicit-file slice it is a per-file error (exit 2); Stage 2 must keep it from
  becoming recursive traversal and test that.
- Deterministic output: `sort_by_file_name()` so repeated runs emit entries in a
  stable order. Accept the per-directory sorting cost; no parallelism.
- Multiple PATH operands are processed in command-line order, each recursively
  sorted. Stage 1 slice decision: duplicate file operands are searched twice, as
  named, and may print duplicate matches; they are not deduplicated. Repeated `-`
  operands are the exception: they share the one stdin stream (see Standard input).
- Traversal and per-file errors never abort the run; see errors/exit codes.
- A file that disappears between traversal and open is a per-file error (exit 2),
  not a panic and not a silent skip.

### Why walkdir + skip list rather than ignore

For the owner’s stated goal — plain recursion, skip hidden entries and target
directories — the manual predicate is sufficient, smaller, and more predictable.
The `ignore` crate is not merely recursion; it is a gitignore-compatible
filtering engine. What it would add, and what we would be giving up by not using
it:

- `.ignore`, `.gitignore`, global `core.excludesFile`/XDG ignores,
  `.git/info/exclude`, with `require_git(true)` default behavior (git rules
  generally only inside git repositories) and parent-directory ignore files.
- Gitignore’s actual grammar and precedence: subtree-scoped nested files,
  last-match-wins, negation (`!keep.log`), directory-only patterns (`build/`),
  anchoring vs basename matching, `**`, escaping/trailing spaces, comments. This
  is not glob matching; reimplementing it is a project and subtle bugs silently
  hide files.
- Applying that stack while descending, plus ignore-file IO/parse errors as a
  new error class, plus hidden/filter interplay and explicit-path behavior.
- Extra machinery we do not want: override globs, file-type selections, parallel
  walker. (Windows hidden-attribute handling is the one concretely useful bit.)

What we do not lose: actual walking (ignore wraps walkdir), symlink default,
sorting, per-entry errors, depth, or cheap pruning. In the locked graph,
`walkdir` pulls only `same-file`; `ignore` pulls `walkdir` plus `globset`,
`regex-automata`, `crossbeam-deque`, `log`, `memchr`, `same-file`. Using ignore
with filters disabled would be walkdir + a hidden check + those crates.

The real trade is user expectation. Manual skipping gives a contract we can state
in one sentence and no results that vary with `.gitignore`, `.ignore`, global git
config, or whether the directory is a git repository. It loses if the desired
semantic is “search the repo the way Git sees it,” where a fixed `{target}` list
is a leaky approximation (node_modules, .venv, dist, build, …) and ignore would
be the right dependency. Deciding later to respect gitignore is a localized
traversal change but user-visible; starting with ignore and removing it would
silently change which files are searched. We choose the smaller, explicit
semantic for now; switching is a design change, not a refactor detail.

## Output

The prefix rule is owner-confirmed; the rest are working proposals.

- Prefix rule (owner-confirmed, extended to stdin 2026-12-06, overrides added
  2026-12-06 at the owner’s request): by default — no prefix flag — prefix lines/count
  output with the source name when there is more than one effective operand or any operand
  is a directory (i.e. recursion may yield multiple files). Effective operands are the
  PATH operands as given, or one implicit stdin operand when PATH is omitted. A single
  explicit file or single stdin operand prints no prefix by default, including with `-n`
  (GNU-style `LINE:TEXT`). Recursive/multi output is `NAME:LINE:TEXT` with `-n` and
  `NAME:TEXT` without. Count mode prints `NAME:N` under the same rule (`N` unprefixed).
  List mode is exempt: it always prints just the name (no prefix rule, no decoration),
  and ignores the prefix flags below. NAME is the PATH as given or `(standard input)` for stdin.
  This is decided once up front from the operands and flags, not from how many files happen
  to be found or whether stdin has bytes.
- Prefix overrides (`-H`/`--with-filename`, `-h`/`--no-filename`), lines and count modes
  including stdin: `-H` forces prefixes on, even for a single file or single/implicit stdin
  operand (`(standard input):TEXT`, `(standard input):LINE:TEXT` with `-n`,
  `(standard input):N` with `-c`). `-h` forces prefixes off, even with multiple operands or a
  directory operand: lines print bare `TEXT`/`LINE:TEXT`, counts print bare `N`, and output from
  different inputs is indistinguishable by design. If both flags are given, the one appearing
  last on the command line wins (grep-style, including within a combined short-flag group such
  as `-Hh`/`-hH`); this is not a usage error. Overrides are per-run, decided once up front; they
  do not change selection, error classification, exit codes, or which operands are searched.
  They have no effect in list mode (always names) and do not affect the binary report (below)
  or diagnostics: a per-source error is always `minigrep: NAME: REASON` and a directory operand
  still errors, whether or not prefixes are suppressed. `-h` is no longer a help flag; `--help`
  remains the only help invocation (stdout, exit 0).
- Separators are `:`. Paths are emitted as bytes on Unix (`OsStrExt`), lossy
  UTF-8 elsewhere; document the difference rather than pretend paths are UTF-8.
- Line numbers are 1-based, counted per file, including lines not selected. `-n` has
  no effect in count or list mode.
- Output the original line bytes in lines mode. Append `\n` only when the final line of a file
  lacks one, so matches never run together or leave the terminal mid-line. Count mode prints
  one `[NAME:]N\n` per clean-EOF input; list mode prints one `NAME\n` per listed operand.
- Binary report (lines mode only; count and list modes never print it) always names the
  source, even for a single explicit file or stdin and even under `-h`
  (grep-style; a pathless “binary file matches” would not say which source):
  `PATH: binary file matches`, with stdin named `(standard input)`. This is
  independent of the match-prefix rule and of its overrides; exact wording is part of the
  contract and must be tested.
- Stdout is buffered/locked by the caller; per-line code must not flush. Color,
  if ever added, belongs only in the output layer.
- Broken pipe (owner decision “stop quietly”; Stage 1 slice mapping chosen at
  the owner's request): if writing to stdout, or flushing it at end of run, fails
  with `BrokenPipe`, stop searching immediately — no panic, no diagnostic, no
  attempt to keep writing to stdout or to process remaining files. Treat it as a
  clean stop with exit 0 if no real error (per-file/walk, non-broken-pipe output,
  stderr failure) has already occurred, even if nothing had been selected yet;
  otherwise exit 2. A broken pipe is not reported in stderr and does not make
  `had_error` true; it is carried in `output_error`.

## Errors and exit codes

Owner-confirmed contract (grep-like).

- `0`: lines mode — at least one line was written, or a binary file reported a
  match; count mode — at least one input reported a clean-EOF count >0; list mode —
  at least one input's name was written.
- `1`: none of those anywhere and no error occurred (zero counts may have been printed).
- `2`: any error occurred — invalid pattern/CLI usage, traversal error, file
  open/sniff/read error, a non-broken-pipe output/flush error, or stderr write
  failure. `2` wins even if matches were already printed.
- Invalid pattern and CLI usage are detected before any file is searched, any
  stdin byte is read, or any match output is written. Usage errors (clap parse failures and our operand validation)
  are rendered by the binary (`cli.rs`), never clap’s default block: exactly two physical lines on stderr,
  exit 2, stdout empty:
  `minigrep: REASON`
  `Usage: minigrep [OPTIONS] [-e] PATTERN [PATH...]`
  REASON says what is wrong, one line: for operand validation it is specific — `missing
  PATTERN` (no operands, or only flags, or a missing `-e` value caught by clap first),
  `PATTERN must be valid UTF-8`, and `-c/--count and -l/--files-with-matches are
  mutually exclusive` when both output-mode flags are given. Omitting PATH is not an error. `-` is a valid operand.
  For clap parse failures it is the first non-empty line of clap’s error text with a leading
  leading `error:` prefixes removed (e.g. `unexpected argument '--bogus' found`, `a value is required for
  '--regexp <PATTERN>' but none was supplied`; if nothing remains, `invalid arguments`); clap’s tips, usage, and `For more information,
  try '--help'.` lines are dropped, and clap’s derived `Usage:` (which shows raw `<ARGS>...`) is
  never printed. REASON has control/line-separator characters escaped as in pattern diagnostics
  and is capped at 160 scalar values with `…`. The usage line is static and identical for every
  usage error; `[-e] PATTERN [PATH...]` covers both forms (with `-e`, PATTERN is the option’s value
  and PATH... the optional positionals). We do not promise clap’s wording is stable across versions; tests
  assert our prefix, the static usage line, exit 2, empty stdout, and stable substrings, not clap’s
  full text. `--help`/`--version` are not errors: clap’s normal output to stdout, exit 0. The
  long help’s syntax summary must carry the regex-not-glob boundary and `-F` escape hatch on one
  short line (`PATTERN is Rust regex syntax, not a glob; use -F to match it literally.`) and must
  describe `-i` as simple case folding, not full caseless matching (the `-i` flag help likewise), not as a
  vague “Unicode-aware”. A stderr
  write failure while rendering a usage error still exits 2.
- Pattern errors: exactly one physical line on stderr, exit 2, before any file
  is searched, any stdin byte is read, or any stdout written. Shape (main adds only the `minigrep: ` prefix):
  `minigrep: invalid pattern "PATTERN": REASON`
  where PATTERN is an excerpt of the pattern the user supplied (for `-F`, the original
  string, not the escaped regex): at most 48 Unicode scalar values, then `…` if truncated,
  wrapped in double quotes with `\\`, `"`, tab/CR/LF and other control or line/paragraph
  separator characters escaped (`\\n`, `\\r`, `\\t`, `\\u{…}`), so the pattern itself can
  never break the line. REASON is the regex crate's failure with its multi-line
  rendering removed: for `Error::Syntax`, the text after the final non-empty line whose
  trimmed form begins `error:` (the trailing reason, e.g. `unclosed group`); a content-free
  `error:` line is skipped; if no such line yields text, the last non-empty non-`error:` line,
  else `regex error`. For any other variant, its Display, trimmed.
  For guided failures, minigrep appends display-time guidance after the extracted
  crate reason: `REASON` is `<crate reason>; <guidance>`. Guidance never replaces,
  reorders, or edits the crate reason (including any trailing period), and never
  enters the preserved `regex::Error` source. It is suppressed entirely for `-F`
  (escaping makes the pattern literal, so regex-syntax advice—including “reduce
  repetition counts”—is nonsense even if an escaped pattern exceeded a size limit).
  Syntax guidance is keyed to the extracted reason by prefix; an upgrade that
  rewords a reason drops its guidance rather than misapplying it. Size-limit
  guidance is keyed to `Error::CompiledTooBig` itself, so rewording does not drop it.
  Any other non-syntax failure gets no hint. All guidance strings are ASCII without
  backslashes (the common reason sanitizer would double them) and, combined with the
  locked crate reason, must fit the cap.

  One non-syntax failure is guided, `Error::CompiledTooBig`: RegexBuilder’s compiled
  program exceeds its size limit (default 10 MiB with the locked crate, but that
  value is not minigrep’s contract and is not pinned by tests). Typical trigger is a
  large nested/counted repetition such as `(a{1000}){1000}`, not a syntax error. REASON
  keeps the crate’s Display (e.g. `Compiled regex exceeds size limit of 10485760 bytes.`)
  then appends `the pattern is too big to compile; simplify it or reduce repetition counts`.
  The diagnostic still names the supplied pattern; the reported limit is the crate’s, not
  a minigrep setting, and there is no flag to raise it.

  The glob exception is evaluated first: a non-`-F` pattern whose first character is
  `*` or `?`, failing with reason beginning `repetition operator missing expression`,
  gets `patterns are Rust regex, not globs (* and ? are quantifiers); -F matches PATTERN literally`.
  It does not make `-F` a glob matcher: `-F '*.txt'` matches literal `*.txt`, not
  `foo.txt` (use a regex such as `\.txt$` for a suffix). Valid patterns that merely
  resemble globs (`foo.txt`, `a*.txt`, `foo?.txt`) compile and get no diagnostic.
  Other patterns with that reason get the quantifier guidance below, including leading
  inline flags such as `(?i)*.txt` (the glob rule looks only at the pattern’s first
  character; minigrep does not parse a second grammar to find a later wildcard).

  Syntax guidance table:

  | extracted crate reason (locked crate; prefix match) | appended guidance |
  |---|---|
  | `repetition operator missing expression` (when not the glob case) | `a quantifier (*, +, ?, {m,n}) needs a preceding atom; add one, or escape the operator` |
  | `invalid repetition count range, the start must be <= the end` | `use {start,end} with start <= end, e.g. {2,4}` |
  | `unclosed counted repetition` | `write a complete {m}, {m,} or {m,n} (escape a literal brace)` |
  | `decimal literal invalid` (only if PATTERN contains `{`) | `the repetition count is too large to parse; use a smaller number` |
  | `repetition quantifier expects a valid decimal` | `use {m}, {m,} or {m,n} with decimal digits; {,n} is not allowed, write {0,n}` |
  | `unclosed character class` | `a class needs at least one item and a closing ] (escape a literal bracket)` |
  | `unclosed group` | `close every ( with ) (escape a literal parenthesis, or use -F)` |
  | `unopened group` | `remove the unmatched ) or escape it (or use -F)` |
  | `duplicate capture group name` | `give each named group a unique name or make one non-capturing (?:...); minigrep never outputs captures` |
  | `backreferences are not supported` | `minigrep does not support backreferences (Rust regex has none); rewrite without them, or use -F to match literally` |
  | `look-around, including look-ahead and look-behind, is not supported` | `minigrep does not support look-around; rewrite the pattern without it` |

  The size-limit row is the separate variant rule above, not a syntax-reason row.
  The decimal rule’s `{` condition keeps an unrelated decimal-literal failure from
  being described as a repetition-count problem; with the locked crate this reason
  is produced by repetition parsing (including `\b{…}`), but the condition is the
  contract, not an assumption that it can never change. Reasons outside this table
  (e.g. `Unicode property not found`, empty/invalid capture-group names) get no
  invented guidance. Guidance is advice, not a promise that the suggested rewrite
  matches the user’s intent; backreference/look-around guidance says plainly that
  minigrep does not support those features, never hints they are typos.
  REASON (including any hint) is sanitized the same way (control characters escaped)
  and truncated to 160 scalar values with `…`. The crate's `regex parse error:` banner,
  caret art, line-number notes, and its own echo of the pattern are never printed.
  Apart from the synthetic guidance above, we do not promise the reason text is stable
  across regex versions; tests assert our prefix, quoting, one-line shape, stable
  substrings such as `unclosed group`, and the exact guidance wording, not the
  crate's full wording. The original `regex::Error` is still preserved as the error
  source and never contains guidance.
- Per-file/per-source errors: exactly one line on stderr of the shape (run adds only the
  `minigrep: ` prefix) `minigrep: NAME: REASON`. NAME is the PATH operand as named, lossy
  UTF-8 (existing path rule), or `(standard input)` for stdin; REASON is the source `io::Error`’s Display with one trailing
  ` (os error N)` suffix removed when present (`N` optional `-` then ASCII digits), so
  `No such file or directory (os error 2)` prints as `No such file or directory`, grep-style.
  The open/sniff/read/directory kind is typed for classification and tests but is not printed —
  no `open:`/`read:` category segment; the path and reason are the diagnostic. The directory-
  operand case synthesizes the reason `Is a directory` (capital I, this exact wording on every
  platform, not OS-derived, because opening a directory succeeds on Unix), so it prints
  `minigrep: DIR: Is a directory`. The source error is preserved unchanged (tail included);
  stripping happens only in Display. Reason text is OS-provided and not stable across platforms;
  tests assert the prefix/path shape, exact wording only for our synthetic directory reason, and
  stable substrings plus absence of `(os error` elsewhere — never the errno number. Record that
  an error occurred and continue with remaining files; one unreadable file never aborts the run.
  Traversal errors (Stage 2) must follow the same REASON rule when they land.

- Output errors are different in control flow, not in diagnostic wording: if stdout is broken
  (other than the quiet broken-pipe case), further output is pointless, so stop the run, record
  it, exit 2. A non-broken-pipe output failure (write or flush; kind not printed) is exactly one
  physical line on stderr:
  `minigrep: REASON`
  with no `output:`/category segment and no path — there is no file this error belongs to — where
  REASON is the source `io::Error`’s Display put through the same one-trailing-suffix-stripping rule
  as file REASON (e.g. `Permission denied (os error 13)` prints `Permission denied`). The source error is preserved unchanged, tail included; stripping
  happens only in Display. Reason wording is OS-provided/not stable; tests assert shape, absence of
  `(os error`, and stable substrings/kind, never the errno. Broken pipe is not diagnosed at all: no
  line, quiet stop, exit 0 unless a real error already occurred, then 2 (unchanged). Stderr failure
  while writing this diagnostic is itself an error and still forces 2.
- `-v` selects lines that do not match; it is applied after matching, in the
  search layer, not in the regex. Exit codes reflect what was *reported*: lines
  mode — a line was written or a binary report printed; count mode — a clean-EOF
  count >0 was written; list mode — a name was written (see those modes). A failing
  input reports neither for itself unless it already did; output already written
  still counts, and the error wins regardless.

Errors are typed, not stringly-typed and not `anyhow`: pattern compilation,
walk, per-file (open/sniff/read), and output are distinct types carrying path
where applicable and preserving the source error. The search loop must never use
`?` in a way that aborts remaining files; the runner distinguishes “this file
failed” (record, continue) from “output failed” (stop). No `process::exit`
outside main; no error is converted to a panic in normal operation.

## Architecture

Owner-approved split. Dependency direction:

```text
main.rs ──▶ lib::run(config, stdin, stdout, stderr) -> Result<RunReport, FatalError>
               └─ run.rs: orchestration, aggregation, display-name/prefix decision
                    ├─ walk.rs   (only module using walkdir)
                    ├─ search.rs (selection, invert, binary policy)
                    │    ├─ matcher.rs (bytes::Regex only)
                    │    └─ input.rs   (line buffer, NUL sniff)
                    └─ output.rs (only module formatting output bytes)
               config.rs: plain structs   error.rs: typed errors
```

Rule of thumb: if a behavior can be wrong without spawning a process, it lives in
the library and is testable with injected readers/writers; if it is about this
process invocation, it lives in main.

### Library (`src/lib.rs` + modules)

Public surface kept minimal: `RunConfig` (and sub-configs), `RunReport`,
`FatalError`, `run`. Everything else `pub(crate)`/private so internals can
change. Modules:

- `config.rs`: plain `PatternSpec`, `SearchConfig`, `WalkConfig`, `OutputMode`
  (`Lines`|`Count`|`FilesWithMatches`; output reporting, not matching), `RunConfig`.
  No clap, no walkdir, no writers.
- `matcher.rs`: build/match only. `Matcher(bytes::Regex)`; invert not here.
- `input.rs`: `LineBuffer` reusing one Vec, yielding borrowed `Line { number,
  raw, text }`; exact 8192-byte sniff + chained reader. Owns the CRLF/terminator
  rules so they are implemented once.
- `walk.rs`: pure skip predicate (depth, name, is_dir, hidden attribute) plus
  `Walker` chaining per-root sorted walkdir iterators, pruning via
  `filter_entry`, converting walkdir errors into our `WalkError`. Yields paths,
  not walkdir types.
- `search.rs`: one buffered-input entry point. Lines/count sniff (stdin chains the
  sniff prefix ahead of the remaining reader); list mode does not sniff. `search_file`
  opens first; run passes its one stdin BufReader in. Selection `is_match != invert`;
  per-mode reporting (lines/binary report after clean EOF; one count after clean EOF;
  or, in list mode, write the name and return at the first selection); returns stats,
  classifies file/source vs output errors.
- `output.rs`: exact bytes: prefix, line number, separator, raw line, missing
  newline, binary report, count line, list-mode name line. No flushing.
- `error.rs`: typed errors + Display, broken-pipe helper.
- `run.rs`: compile matcher first; decide display/prefix once from the effective
  operands (omitted PATH ⇒ one implicit stdin operand; `-` is never stat'ed);
  buffer stdout; iterate, reading stdin through the injected reader for `-`;
  aggregate `RunReport { matched_any, had_error, output_error }`;
  run keeps one BufReader for stdin across operands (required for list mode's early
  stop: a later `-` must see bytes an earlier one buffered but did not consume);
  aggregate `RunReport { matched_any, had_error, output_error }`;
  `RunReport::exit_code()` encodes the contract including broken pipe.

Do not add a `SearchSink` trait/event enum now: generic `Write` plus direct
formatter calls is simpler and tests capture bytes. Introduce events only if a
second consumer appears. Do not expose Matcher/Walker publicly just for tests;
test through `run()` or deliberately promote one pure piece.

### Binary (`src/main.rs`)

Thin entry point: parse argv via binary-side `cli.rs` (clap derive `Args` only),
which maps to `RunConfig` and renders usage errors per the Errors contract; help/
version pass through clap’s own output. `main` locks stdin/stdout/stderr, wraps stdout
in `BufWriter`, calls `run` with the stdin lock, maps `FatalError` to stderr + exit 2,
report to `ExitCode`. No matching, walking, formatting, or error classification in the
library; clap stays out of it. Library never reads argv or process stdin directly,
never writes process stdout/stderr except through injected writers, never exits.

## Dependencies

Current direct dependencies (trimmed 2026-12-06): `clap` (derive), `regex`,
`walkdir`. Dev-dependencies: `assert_cmd`, `predicates` (light use; whether it
stays direct is still open), `tempfile` (`~3.10`). `ignore`, `anyhow`, and
`termcolor` have been removed. The lockfile reflects this and was updated only
from already-cached crates, offline.

- `clap`: argument parsing/help/usage errors are not the project’s value;
  derive is declarative. Hand-rolling argv invites bugs. Confined to main so the
  library stays CLI-agnostic and testable.
- `regex`: real matching semantics, linear-time, Unicode/case handling, good
  compile errors. Hand-rolling search is only acceptable if we permanently
  abandon regex; we are not.
- `walkdir`: sufficient traversal; see above.
- `assert_cmd`: exercises the real binary, especially exit codes/stdout/stderr.
- `predicates`: assertions, used lightly or via assert_cmd; plain contains is
  fine where clearer.
- `tempfile`: isolated filesystem fixtures, auto-cleanup. Keep `~3.10` pin.

Rejected/deferred:

- `ignore`: gitignore engine, not needed for the chosen skip-list semantic; see
  traversal section. Revisit only if the spec changes to repo-ignore behavior.
- `anyhow`: convenient context, wrong shape here. The runner must continue past
  per-file failures and must distinguish file/walk errors (record, continue) from
  output errors (stop) to honor exit codes; collapsing into `anyhow::Error` and
  `?` in the loop loses that. Fatal setup could use it, but typed errors make
  main’s mapping explicit and keep the library free of it; hence dropped.
- `termcolor`: color is deferred, not rejected forever. If added later: only the
  output layer changes; `--color auto|always|never`; auto gated by
  `std::io::IsTerminal` (stable since 1.70) because termcolor does not decide
  tty-ness for you; respect `NO_COLOR`/`TERM=dumb`; never color piped output;
  match highlighting needs match offsets from search, so it is a deliberate
  feature, not a flag. Hand-rolling ANSI leaks escapes into files/pipes and is
  worse on Windows. Until then it is not a dependency.

Rust/crate compatibility noted during review: clap 4.5.61 declares rust-version
1.74; regex 1.13.2 declares 1.65; anyhow 1.0.105 declares 1.68 (dropped anyway);
assert_cmd and predicates 3.1.4 declare 1.74; tempfile 3.10.1 declares 1.63. The
locked graph compiled with `cargo check --offline --all-targets` on this machine.

## Testing strategy

Before implementation is considered done:

- Pure unit tests beside modules: matcher (fixed metachars, case, bad pattern,
  Unicode class on valid UTF-8, invalid-byte haystack), line splitting (`\n`,
  `\r\n` with `foo$`, lone `\r`, missing final newline, empty file, invalid
  bytes preserved, NUL), skip predicate (depth 0 exempt incl. hidden/target root,
  nested hidden file/dir pruned, target dir vs file named target, Windows attr if
  implemented), formatter exact bytes (prefix × `-n` × CRLF × invalid UTF-8 ×
  missing newline × binary report).
- Library `run()` tests with in-memory writers/readers and failing writers:
  selection/invert, empty file, invalid-UTF-8 file searched through bad lines
  (matches after the bad byte still found), broken pipe stops quietly and maps
  per contract, output error stops traversal, aggregation.
- Integration tests (`assert_cmd` + `tempfile`): match/no-match exit 0/1; invalid
  regex and missing path exit 2; mixed case — one file matches, another is
  unreadable — prints matches but exits 2; on Unix this is exercised for real, not via mock
  readers: a chmod-000 regular file and a file under a chmod-000 directory (both proven unreadable
  to the test uid before the run), missing and denied operands in first/middle/last position, in
  lines, `-c` and `-l` modes, asserting the exact stderr bytes (`minigrep: PATH: Permission denied\n`
  / `...: No such file or directory\n`), exit 2, and that good operands before and after the bad one
  (and stdin after it) are still searched and reported; `-v` selects non-matching lines;
  recursion skips hidden entries and target dirs but searches explicitly named
  ones; file named target searched; output order stable across runs; multiple
  operands prefix correctly; binary file does not spew raw bytes; final line
  without newline. Stdin: no-PATH and `-` read the injected stdin (match/no-match
  → 0/1, `-v`, `-n`, CRLF/invalid bytes, binary report label, unterminated final
  line); single stdin prints no prefix; stdin among multiple operands and repeated
  `-` prefix with `(standard input)`; stdin read/sniff error → one plain diagnostic +
  exit 2 with matches preserved; pattern/usage error reads no stdin; empty stdin → 1;
  broken pipe while writing stops reading stdin. Count mode: single/prefixed `N`/`NAME:N`
  incl. stdin label; always-printed zero counts (empty, `-v`, later repeated `-`) and exit 1
  when all zero; multiple selected matches on one line count once; binary counted with no report;
  `-n` ignored; read/sniff/open error emits no count for that input but later inputs still print
  theirs and exit 2; broken pipe while writing a count stops quietly; output error stops the run.
  List mode: always-name output incl. stdin label and single-operand case; duplicate operands and
  repeated `-` report per occurrence (early stop leaves remainder observable); `-v` listing a
  non-matching line; binary input listed with no report/sniff; first selection stops reads (later
  errors never observed, asserted with a fail-after-selection reader); read error before any
  selection emits no name but later inputs still list; error after an earlier listed input still
  exits 2; broken pipe while writing a name stops quietly; names are raw bytes + `\n`.
  Prefix overrides: `-H` forces prefixes for a single file/stdin (incl. `-n`, count, binary stdin label);
  `-h` suppresses them for multiple files/stdin/directory operand (lines bare, counts bare, repeats indistinguishable);
  last-wins both orders incl. combined short groups; list mode ignores both; binary report still names under `-h`;
  diagnostics still name under `-h`; decision up front (override needs no directory stat).
- A fixture like `b"ok\nbad:\xff\xfe\nafter\n"` must assert which lines are
  searched/printed and that later valid lines still match; this is the regression
  that motivated bytes.

Build/test only with `--offline`, into `target/`, Rust 1.75.

## Ruled out, consolidated

| Choice | Decision | Why |
|---|---|---|
| GNU/ripgrep compatibility | No | Enormous semantic surface; not the goal. |
| PCRE/backrefs/look-around | No | `regex` rejects; linear-time contract preferred. |
| gitignore via `ignore` | Not v1 | Owner wants plain recursion + fixed skip list; ignore buys repo-ignore semantics we explicitly don’t want, at cost of surprising, environment-dependent results and extra deps. |
| Hand-rolled gitignore | No | Nested precedence/negation/anchoring are a project; subtle bugs hide files. |
| Plain-strings matching | Rejected | One invalid byte makes lines unsearchable; realistic policies abort rest of file, silently skip, or corrupt via lossy. |
| Lossy UTF-8 conversion | Rejected | Changes output bytes/offsets; false matches. |
| Whole-file reading | Rejected | Memory; one bad byte fails everything; no streaming. |
| Per-file regex semantics switch (`(?-u)` by sniffing) | Rejected | Classes/boundaries change per file; inconsistent results. |
| Hidden-dirs-only skipping | Rejected | Still searches `.env` etc.; not usual “skip hidden.” |
| target skipped as file too / “only Cargo target” magic | Rejected | Rule is directories named target; detecting “real Cargo target” is magic and still name-based. |
| Follow symlinks by default | No | Cycles/escapes. |
| Parallel/mmap/config/smart-case | No | Complexity without a stated need. |
| Color v1 / hand-rolled ANSI | Deferred / no | Needs tty gating and offset plumbing; ANSI leaks into pipes. |
| Context, multiline, replace | No | Separate features/semantics. |
| `anyhow` | Dropped | Blurs per-file-continue vs output-stop distinction needed for exit codes. |
| `SearchSink` trait now | No | Premature abstraction; writers suffice. |
| Public Matcher/Walker API | No | Keep surface minimal; test through run/unit. |

## Open questions to resolve before or during review

Settled for the Stage 1 explicit-file slice (implementation decisions at the
owner's request, not a reopening of owner-confirmed items): binary policy — scan
the whole file, report only after clean EOF, exact `PATH: binary file matches`
wording, counts as a match, read error suppresses that file's report; broken
pipe — quiet immediate stop, exit 0 unless a real error already occurred, then 2;
empty pattern — allowed, matches every line; explicit-root symlink to a file is
searched, root directory symlink is not recursed (a per-file error until Stage 2);
duplicate file operands are searched twice (stdin excepted: repeated `-` shares the
one stream); stdin — `-` and omitted PATH both read stdin with no tty gate, labeled
`(standard input)` for prefix/binary/diagnostics, single stdin unprefixed (see Standard input);
count mode — `-c/--count` reports selected-line counts after clean EOF, zero counts printed,
binary counted not reported, errors suppress that input’s count, exit by positive reported count
(see Count mode); prefix overrides — `-H/--with-filename` forces prefixes (incl. single stdin), `-h/--no-filename` suppresses them (incl. multiple/directory), last flag wins, lines/count only (list exempt), binary report and diagnostics unaffected (see Prefix overrides); list mode — `-l/--files-with-matches` names each operand that selects ≥1 line
once, stops searching it at the first selection, always names (no prefix rule), no sniff/binary policy,
errors before selection emit no name, exit by listed input (see List mode).

Still open:

3. Skip-list escape hatches: none (fixed contract) vs `--hidden` /
   `--include-target` / repeatable `--skip`. Does not block named-file search;
   must be settled before Stage 2 recursion behavior is finalized.
4. Windows hidden behavior: attribute check via std, or document dot-only. Stage 2.
9. Whether `predicates` stays a direct dev-dependency or is used only through
   assert_cmd.

## Implementation order (after this design is approved)

Not authorization to start; just the intended sequence so review can object.

1. Done: Cargo.toml trimmed; offline check/tests pass on Rust 1.75.
2. Done (2026-12-06): Stage 1 explicit-file slice — config/matcher/input/output/
   search + lib `run` for named files, clap CLI, unit and assert_cmd integration
   tests. No recursion; directory operands are per-file errors.
2a. Done (2026-12-06): stdin taken up — `-` operand and omitted-PATH implicit stdin,
   `(standard input)` label, prefix/binary/diagnostic rules, injected-stdin `run`.
2b. Done (2026-12-06): count mode taken up — `-c/--count`, selected-line counts with
   the prefix rule, zero counts printed after clean EOF, binary counted not reported,
   errors suppress that input’s count.
2c. Done (2026-12-06): list mode taken up — `-l/--files-with-matches`, name each operand with a
   selection once, early stop at first selection, always-name output, no sniff/binary policy.
2d. Done (2026-12-06): prefix overrides taken up — `-H/--with-filename` forces prefixes,
   `-h/--no-filename` suppresses them (last wins), lines/count incl. stdin; list exempt;
   report/diagnostics unaffected.
3. Phase 2: walk module + skip predicate + recursion tests. Blocked on the still-open
   skip-list escape-hatch and Windows-hidden Stage 0 items.
4. Phase 3: only then consider deferred flags/color as separate design updates.

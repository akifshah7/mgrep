# minigrep design

Status: agreed working design for v1, reviewed by the owner. The owner has
confirmed the exit-code contract and the path-prefix rule as written below. Other
sections are working proposals unless marked confirmed; the remaining open
questions section is still unresolved. Changes to settled behavior come through
edits to this file first.

Current implementation status (2026-12-06): the Stage 1 explicit-file slice is
implemented and tested — regex/fixed/case/invert matching, byte lines, binary
reporting, output formatting, `run`, and the clap CLI for named file operands.
There is no recursion (directory operands are a per-file error and do not yet
imply the Stage 2 skip-list contract), and no stdin operand. Several Stage 0
items were settled for this slice at the owner's request; those decisions are
marked below and in FEATURES.md. Skip-list escape hatches, Windows hidden
behavior, stdin, and the predicates dev-dependency remain open.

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
3. Matching is byte-oriented everywhere, with one regex semantics for all
   files: Unicode mode enabled. We do not switch semantics per file.
4. `clap` is used for argument parsing and lives only in the binary.
5. Errors are typed. No `anyhow` in the search path, and by current decision no
   `anyhow` dependency at all.
6. Broken pipe stops the tool quietly: no panic, no noisy diagnostic.
7. The exit-code contract below is confirmed as written.
8. The path-prefix rule below is confirmed as written.
9. The module split in the architecture section is approved.

Everything else below is either a working proposal from the design discussion or
explicitly listed as open. Sections now marked confirmed are settled; the rest
remain reviewable, not ratified.

## What minigrep is

A small, predictable grep-style tool: search files for a pattern and print
matching lines. Its value is a small contract that is easy to state and test,
not compatibility with GNU grep or ripgrep, and not clever defaults.

Working CLI proposal:

```text
minigrep [OPTIONS] PATTERN PATH...
minigrep [OPTIONS] -e PATTERN PATH...
```

- Default matching is Rust `regex` syntax. `-F` treats the pattern as a fixed
  string; `-i` is case-insensitive; `-v` inverts selection; `-n` prints line
  numbers. `-e/--regexp` exists so patterns beginning with `-` are usable.
- Later, only if deliberately added: `-w`, `-x`, `-c`, `-l`. Each changes
  output/selection behavior and needs its own spec and tests.
- Working proposal, not final: `-` as a PATH operand means standard input; a
  bare `minigrep PATTERN` with no PATH is not in v1 (avoid blocking on a tty).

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

Use `regex::bytes::Regex` built with Unicode mode enabled (the default; we will
set it explicitly). The same compiled regex is used for every file. We never
sniff a file and switch to `(?-u)`, because that would change `.`, `\w`, `\d`,
`\s`, and `\b` from Unicode-aware to ASCII/byte behavior per file and make
results depend on which file happened to contain which bytes.

Consequences to document for users:

- On valid UTF-8, behavior is effectively that of the normal `&str` API: `.`
  matches a Unicode scalar value, character classes are Unicode-aware.
- On invalid UTF-8, Unicode-mode matching does not match invalid sequences with
  `.` or Unicode classes; ASCII literals can still match. This is acceptable
  because binary files are handled by the binary policy below, and text files
  with a few bad bytes remain searchable for ordinary patterns.
- `-F` is implemented as `regex::escape(pattern)` before building the regex, so
  metacharacters are literal. The CLI pattern itself must be valid UTF-8 (validated
  for positional operands by the CLI; usage error otherwise); matching its UTF-8 bytes
  against raw line bytes is the defined behavior.
- `-i` is `RegexBuilder::case_insensitive(true)` (Unicode-aware).
- Empty pattern (Stage 1 slice decision, chosen to match grep/regex behavior):
  allowed and documented; it matches every line, so every line is selected and
  `-v` selects none. It is not a usage error.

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
after a line has been selected, so later read errors are still detected; then,
if at least one line was selected, emit exactly one report line
`PATH: binary file matches` (path bytes as for other output, then the literal
suffix). That report counts as a match for exit purposes. Because the report is
emitted only after a clean end of file, a read error on a binary file emits no
binary report: any selections from that file do not count as a match, the error
is diagnosed, and the run exits 2. Selections already printed from other files
still count as matches, but 2 wins.

Rationale: grep-like “binary file matches” rather than either corrupting the
terminal or silently treating binary as text. This is detection by NUL only, not
encoding detection; do not describe it as more.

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
  named, and may print duplicate matches; they are not deduplicated.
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

- Prefix rule (owner-confirmed): prefix matches with the path when there is more than one PATH
  operand or any operand is a directory (i.e. recursion may yield multiple
  files); a single explicit file prints no path, including with `-n`
  (GNU-style `LINE:TEXT`). Recursive/multi output is `PATH:LINE:TEXT` with `-n`
  and `PATH:TEXT` without. This is decided once up front from the operands, not
  from how many files happen to be found.
- Separators are `:`. Paths are emitted as bytes on Unix (`OsStrExt`), lossy
  UTF-8 elsewhere; document the difference rather than pretend paths are UTF-8.
- Line numbers are 1-based, counted per file, including lines not selected.
- Output the original line bytes. Append `\n` only when the final line of a file
  lacks one, so matches never run together or leave the terminal mid-line.
- Binary report always names the file, even for a single explicit file
  (grep-style; a pathless “binary file matches” would not say which file):
  `PATH: binary file matches`. This is independent of the match-prefix rule;
  exact wording is part of the contract and must be tested.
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

- `0`: at least one line was selected/output, or a binary file reported a match.
- `1`: no line selected anywhere and no error occurred.
- `2`: any error occurred — invalid pattern/CLI usage, traversal error, file
  open/sniff/read error, a non-broken-pipe output/flush error, or stderr write
  failure. `2` wins even if matches were already printed.
- Invalid pattern and CLI usage are detected before any file is searched or any
  match output is written. Usage errors (clap parse failures and our operand validation)
  are rendered by the binary (`cli.rs`), never clap’s default block: exactly two physical lines on stderr,
  exit 2, stdout empty:
  `minigrep: REASON`
  `Usage: minigrep [OPTIONS] [-e] PATTERN PATH...`
  REASON says what is wrong, one line: for operand validation it is specific — `missing
  PATTERN and PATH` (no operands), `missing PATH` (only a pattern, or `-e PATTERN` with no
  paths), `PATTERN must be valid UTF-8`, `'-' (standard input) is not supported; name a file`.
  For clap parse failures it is the first non-empty line of clap’s error text with a leading
  leading `error:` prefixes removed (e.g. `unexpected argument '--bogus' found`, `a value is required for
  '--regexp <PATTERN>' but none was supplied`; if nothing remains, `invalid arguments`); clap’s tips, usage, and `For more information,
  try '--help'.` lines are dropped, and clap’s derived `Usage:` (which shows raw `<ARGS>...`) is
  never printed. REASON has control/line-separator characters escaped as in pattern diagnostics
  and is capped at 160 scalar values with `…`. The usage line is static and identical for every
  usage error; `[-e] PATTERN PATH...` covers both forms (with `-e`, PATTERN is the option’s value
  and PATH... the positionals). We do not promise clap’s wording is stable across versions; tests
  assert our prefix, the static usage line, exit 2, empty stdout, and stable substrings, not clap’s
  full text. `--help`/`--version` are not errors: clap’s normal output to stdout, exit 0. A stderr
  write failure while rendering a usage error still exits 2.
- Pattern errors: exactly one physical line on stderr, exit 2, before any file
  is searched or any stdout written. Shape (main adds only the `minigrep: ` prefix):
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
  REASON is sanitized the same way (control characters escaped) and truncated to
  160 scalar values with `…`. The crate's `regex parse error:` banner, caret art,
  line-number notes, and its own echo of the pattern are never printed. We do not
  promise the reason text is stable across regex versions; tests assert our prefix,
  quoting, one-line shape, and stable substrings such as `unclosed group`, not the
  crate's full wording. The original `regex::Error` is still preserved as the error source.
- Per-file errors: exactly one line on stderr of the shape (run adds only the
  `minigrep: ` prefix) `minigrep: PATH: REASON`. PATH is the operand as named, lossy
  UTF-8 (existing path rule); REASON is the source `io::Error`’s Display with one trailing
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
  search layer, not in the regex. Selection is what exit codes reflect.

Errors are typed, not stringly-typed and not `anyhow`: pattern compilation,
walk, per-file (open/sniff/read), and output are distinct types carrying path
where applicable and preserving the source error. The search loop must never use
`?` in a way that aborts remaining files; the runner distinguishes “this file
failed” (record, continue) from “output failed” (stop). No `process::exit`
outside main; no error is converted to a panic in normal operation.

## Architecture

Owner-approved split. Dependency direction:

```text
main.rs ──▶ lib::run(config, stdout, stderr) -> Result<RunReport, FatalError>
               └─ run.rs: orchestration, aggregation, path-display decision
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

- `config.rs`: plain `PatternSpec`, `SearchConfig`, `WalkConfig`, `RunConfig`.
  No clap, no walkdir, no writers.
- `matcher.rs`: build/match only. `Matcher(bytes::Regex)`; invert not here.
- `input.rs`: `LineBuffer` reusing one Vec, yielding borrowed `Line { number,
  raw, text }`; exact 8192-byte sniff + chained reader. Owns the CRLF/terminator
  rules so they are implemented once.
- `walk.rs`: pure skip predicate (depth, name, is_dir, hidden attribute) plus
  `Walker` chaining per-root sorted walkdir iterators, pruning via
  `filter_entry`, converting walkdir errors into our `WalkError`. Yields paths,
  not walkdir types.
- `search.rs`: `search_reader`/`search_file`; selection `is_match != invert`;
  binary policy; returns stats, classifies file vs output errors.
- `output.rs`: exact bytes: prefix, line number, separator, raw line, missing
  newline, binary report. No flushing.
- `error.rs`: typed errors + Display, broken-pipe helper.
- `run.rs`: compile matcher first; decide path display once; buffer stdout;
  iterate; aggregate `RunReport { matched_any, had_error, output_error }`;
  `RunReport::exit_code()` encodes the contract including broken pipe.

Do not add a `SearchSink` trait/event enum now: generic `Write` plus direct
formatter calls is simpler and tests capture bytes. Introduce events only if a
second consumer appears. Do not expose Matcher/Walker publicly just for tests;
test through `run()` or deliberately promote one pure piece.

### Binary (`src/main.rs`)

Thin entry point: parse argv via binary-side `cli.rs` (clap derive `Args` only),
which maps to `RunConfig` and renders usage errors per the Errors contract; help/
version pass through clap’s own output. `main` locks stdout/stderr, wraps stdout
in `BufWriter`, calls `run`, maps `FatalError` to stderr + exit 2, report to
`ExitCode`. No matching, walking, formatting, or error classification in the library;
clap stays out of it. Library never reads argv, never writes process stdout/
stderr except through injected writers, never exits.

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
  unreadable — prints matches but exits 2; `-v` selects non-matching lines;
  recursion skips hidden entries and target dirs but searches explicitly named
  ones; file named target searched; output order stable across runs; multiple
  operands prefix correctly; binary file does not spew raw bytes; final line
  without newline.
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
duplicate file operands are searched twice.

Still open:

3. Skip-list escape hatches: none (fixed contract) vs `--hidden` /
   `--include-target` / repeatable `--skip`. Does not block named-file search;
   must be settled before Stage 2 recursion behavior is finalized.
4. Windows hidden behavior: attribute check via std, or document dot-only. Stage 2.
7. Stdin operand/label if `-` is kept (the prefix rule itself is confirmed).
   Not implemented in the Stage 1 slice; the CLI rejects `-` as a PATH operand
   rather than silently treating it as a filename. Bare `minigrep PATTERN` remains out.
9. Whether `predicates` stays a direct dev-dependency or is used only through
   assert_cmd.

## Implementation order (after this design is approved)

Not authorization to start; just the intended sequence so review can object.

1. Done: Cargo.toml trimmed; offline check/tests pass on Rust 1.75.
2. Done (2026-12-06): Stage 1 explicit-file slice — config/matcher/input/output/
   search + lib `run` for named files, clap CLI, unit and assert_cmd integration
   tests. No recursion; directory operands are per-file errors. stdin not taken up.
3. Phase 2: walk module + skip predicate + recursion tests. Blocked on the still-open
   skip-list escape-hatch and Windows-hidden Stage 0 items.
4. Phase 3: only then consider deferred flags/color as separate design updates.

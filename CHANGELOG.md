# Changelog

All notable changes to minigrep are documented here. Format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/); this project does not
yet make releases, so changes accumulate under Unreleased. The design contract is
DESIGN.md; staged work is FEATURES.md.

## [Unreleased]

### Today’s work (2026-12-06)

Session arcs: Stage 1 explicit-file slice built from the skeleton, then owner-driven
hardening of everything that slice prints; then stdin taken up at the owner's request;
then count mode taken up at the owner's request; then prefix overrides taken up at the owner's request; then a wrap-up commit and coverage audit; then pattern contract/diagnostics/help work (uncommitted). All of it is unreleased.

Second arc (stdin): `-` is now a PATH operand meaning standard input, and an omitted PATH
searches stdin (`minigrep needle`, `minigrep -e needle`); no tty gate, so a terminal stdin
blocks until EOF. Both go through the same sniff/search/output path as files. Stdin is named
`(standard input)` in prefixed output, in the binary report, and in diagnostics. One stdin/implicit
operand prints no prefix (`-n` → `LINE:TEXT`); multiple operands or any directory operand prefix it.
Repeated `-` shares the one stream (first reads to EOF, later ones see the remainder). Manual smoke
and full tests below.

- Implemented the slice per the settled Stage 1 decisions: real `regex::bytes` matching
  (`-F`/`-i`/`-v`/`-n`/`-e`), byte lines with CRLF semantics, binary policy, prefix rule,
  exit-code aggregation, broken-pipe mapping, duplicates/symlinks. Details under Added/Changed below.
- Pattern diagnostics collapsed from clap/regex multi-line blocks to one `minigrep: invalid pattern
  "…": REASON` line (contract in DESIGN.md).
- File diagnostics collapsed to plain-reason `minigrep: PATH: REASON` (no `open:` kind segment, no
  `(os error N)` tail; directory operands print `Is a directory`).
- Usage mistakes collapsed from clap’s `error:` block to two lines (`minigrep: REASON` + static
  `Usage:` line); operand validation moved into the binary (`cli.rs`); `--help`/`--version` unchanged at that point (later: `-h` became the no-filename override, `--help` is the only help invocation).
- Output diagnostics unified with files: non-broken-pipe write/flush failure is one plain
  `minigrep: REASON` line; broken pipe stays quiet.
- Final-line newline report turned out to be a stale local build, not a bug: the formatter already
  appends `\n` when a selected line lacks one. No behavior changed; regression coverage added for
  `-n`/prefix/`-v`/invalid-UTF-8/lone-CR/CRLF-then-unterminated final lines.
- Verification (first arc): `cargo test --offline` 117 passed (66 lib, 9 binary, 41 CLI, 1 skeleton);
  `cargo check --offline --all-targets` warning-free; manual smoke (match/no-match, missing
  file/directory/symlink, permission denied, bad-pattern shapes, usage matrix incl. closed stderr,
  `/dev/full` output failures, quiet broken pipe, unterminated final line). `cargo fmt`/`clippy`
  unavailable; non-Unix untested; Stage 2 traversal not started and must adopt the diagnostics rules.
Third arc (count mode): `-c`/`--count` prints one count per input instead of lines — the
count of *selected* lines (with `-v`, the non-matching ones), not occurrences. After a clean EOF
each input prints exactly one line: `N` for a single input, `NAME:N` under the existing prefix
rule (`(standard input)` for stdin). Zero counts are always printed; `-n` is ignored; binary
sources are counted like text lines and print no `binary file matches` report; repeated `-` operands
each print a count (later ones normally `0`). A count is emitted only after a clean EOF: an input
that fails prints no count for itself, is diagnosed as usual, and exits 2 while later inputs still
report theirs. Exit codes are selection-driven with count output standing in for lines: 0 iff at
least one input reported a count >0, 1 if none did and no error occurred (printed zeroes do not
count as a match), 2 on any error. Contract in DESIGN.md “Count mode”; docs/help synced.

- Verification (stdin arc): `cargo test --offline` 137 passed (80 lib, 9 binary, 47 CLI,
  1 skeleton); `cargo check --offline --all-targets` warning-free; manual smoke incl. piped stdin
  (match/no-match exit 0/1, `-n`, `-v`, CRLF/invalid bytes, binary report `(standard input):`,
  repeated `-`, file/stdin prefix mix, invalid pattern with stdin, directory-fd stdin error,
  closed stdout pipe). Non-Unix untested.
- Verification (count arc): `cargo test --offline` 163 passed (98 lib, 9 binary, 55 CLI,
  1 skeleton); `cargo check --offline --all-targets` warning-free; manual smoke incl. single/multi
  prefixed counts and duplicates, zero counts exit 1, `-v`, `-n` ignored, missing-file + good mix
  exit 2 with good count preserved, directory operand + stdin (stdin count printed, exit 2),
  repeated `-` (later `0`), binary incl. `-v`, invalid pattern with held stdin, `/dev/full` count
  output failure → plain one-line diagnostic exit 2, closed stdout pipe → quiet exit 0. Initial
  count-mode integration failure was a wrong test expectation (`-v` on a binary file whose NUL line
  itself matches selects only the trailing non-matching line), fixed before final green run.
  Non-Unix untested.

Fourth arc (list mode): `-l`/`--files-with-matches` prints just the name of each input that selects at least
one line — exactly `NAME\n`, once per operand occurrence, then that input is abandoned (reading stops
at the first selected line). The name is the PATH as given (`(standard input)` for stdin), always,
even for a single input; the prefix rule and `-n` do not apply, and a filename containing a newline is
emitted raw. Inputs with no selection print nothing. `-v` selects non-matching lines as usual. There is
no sniff/binary policy and no sniff error class: NUL is ordinary line content and a read failure
surfaces as Read. Later lines of a stopped input are never split or matched, so an error behind the first selection
is never observed; an input failing before any selection prints no name, is diagnosed as usual, and exits 2
while later inputs still report. Duplicate operands print once per occurrence; repeated `-` operands share
one buffered stdin reader, and an early-stopping operand leaves the remainder — including bytes its buffer
already holds — for later ones, which can print `(standard input)` again. `-c` and `-l` are mutually
exclusive (usage error, two lines). Exit codes are selection-driven with a written name standing in for a
match: 0 iff at least one input was listed, 1 if none was and no error occurred, 2 on any error. Contract
in DESIGN.md “List mode”; docs/help synced. Implementation restructured search around one buffered-input
entry point: run owns one stdin BufReader for the whole run so early stop cannot drop already-buffered bytes.

- Verification (list arc): `cargo test --offline` 190 passed (115 lib, 9 binary, 65 CLI,
  1 skeleton); `cargo check --offline --all-targets` warning-free; manual smoke incl. single/absent/invert/
  `-n` ignored, duplicates printing one name per occurrence, mixed missing/directory + good inputs (names
  preserved, exit 2), binary listed with no report, repeated `-` (2 labels), live-pipe stdin held open —
  `-l` exits 0 after the first selection without EOF (also `-v`), invalid pattern and `-c`/`-l` conflict
  exit 2 without reading held stdin, >8192-byte repeated `-` remainder still selects from the first buffer,
  directory-fd stdin → `minigrep: (standard input): Is a directory` exit 2, `/dev/full` name-write failure →
  plain one-line diagnostic exit 2, closed stdout pipe (incl. multiple operands) → quiet exit 0, invalid bytes/
  CRLF rough input, newline filename emitted raw. Initial list-arc integration failure was a wrong test
  expectation (`-v yes` on `yes\nno\n…` selects at byte 7, not 8), fixed before final green run. Non-Unix
  untested; fmt/clippy unavailable.

Fifth arc (permission/missing coverage, 2026-12-06): no behavior change — real end-to-end coverage for
operand failures that had only been exercised through mock readers. New cfg(unix) assert_cmd matrix
`missing_and_permission_denied_files_are_real_exact_and_non_fatal`: a chmod-000 regular file and a file
beneath a chmod-000 directory, each proven unreadable to the test uid up front (fails loudly if run as
root), plus a missing file; for lines, `-c` and `-l`, with the bad operand first, middle or last, single-operand,
and stdin after the bad operand (also stdin → bad → good file), it asserts the exact one-line stderr bytes
(`minigrep: PATH: Permission denied\n` / `minigrep: PATH: No such file or directory\n`), exit 2, and that
good operands before and after still print lines / counts / names in order (stdin labeled `(standard input)`).
Denied input matching nothing still exits 2 with no count/name. Earlier arcs’ “permission denied” mentions were
unit/mock-level or unverified smoke, not this matrix.

Sixth arc (prefix overrides): `-H`/`--with-filename` and `-h`/`--no-filename` force the lines/count
prefix decision per run, including stdin, at the owner's request. `-H` prefixes even a single file or
stdin operand (`(standard input):TEXT`, `(standard input):LINE:TEXT` with `-n`, `(standard input):N`
with `-c`). `-h` never prefixes, even with multiple operands or a directory operand — bare lines/counts
are produced, indistinguishable across sources by design (repeated `-` counts are just `N` per operand).
When both are given, the last one on the command line wins, grep-style, including combined short groups
(`-Hh` off, `-hH` on) — not a usage error; implemented with clap `overrides_with`. The decision still
happens once, up front; an override replaces the default decision outright and no directory stat is needed.
Selection, errors, exit codes and searching are unchanged. List mode ignores both flags and always prints
just the name. The binary report and diagnostics still name the source regardless of `-h` (a lone report
or error would otherwise have no source). **Breaking CLI change:** `-h` is no longer clap's short help;
`--help` is now the only help invocation (stdout, exit 0), so bare `minigrep -h` is the flag and, with no
pattern, a `missing PATTERN` usage error. Tests and docs updated. Designed in DESIGN.md “Prefix overrides”
first; the default prefix rule is unchanged.

- Verification (prefix arc): `cargo test --offline` 200 passed (119 lib, 9 binary, 71 CLI,
  1 skeleton); `cargo check --offline --all-targets` warning-free; manual smoke of single/multi/repeated
  stdin prefixes and bare output, `-Hh`/`-hH`/triples incl. `-c`/`-n`, directory operand with `-h` (bare
  output, diagnostic still names it), binary report naming under `-h` (incl. stdin label), count binary
  prefix, list ignoring both, missing-file `-h` later operands, `--help` vs bare `-h`. The first flag-forms
  integration run caught one wrong test expectation of mine (`-Hn -h` keeps `-n`; only the prefix decision
  changes), fixed before final green. Non-Unix untested; fmt/clippy unavailable.

- Verification (permission arc): `cargo test --offline` 191 passed (115 lib, 9 binary, 66 CLI,
  1 skeleton); `cargo check --offline --all-targets` warning-free; manual real-binary smoke of chmod-000 file,
  locked-directory file, missing file across all modes incl. mixed operands/stdin → exact diagnostics, exit 2,
  later operands searched. Non-Unix untested; fmt/clippy unavailable.

Seventh arc (wrap-up, coverage audit): the owner approved last-wins and `-h` taking over
short help as written. All pending arcs were committed as **534775c** “Add stdin, count and list
modes, and prefix overrides” (one commit: the arcs share run.rs/search.rs/tests/docs and had no
clean intermediate snapshots; Stage 1 was already committed in a272f71). A real-binary coverage
audit then cross-checked every checked FEATURES box in the multiple-inputs/stdin/prefix/`-c`/`-v`/
`-l`/file-error areas against tests that actually spawn minigrep. Outcome: every headline feature
has some real-binary test, but many checkmarks rest on unit/run tests or manual smoke for parts of
their text. No unchecked Stage 1/4 feature item was fully done, so none was newly ticked; partials
were annotated instead (broken pipe real only in Lines; File errors real for open failures, not
mid-read/sniff; edge pass partial; Output-mode cross-product claim downgraded). Fourteen unchecked
“Real-binary coverage gaps” items were added to FEATURES.md — named-file read/sniff failures
(incl. binary report suppression), List error-after-selection and live-pipe early stop, Count/List
broken pipe, multi-operand output-error stop incl. stdin unread, stderr failure, stdin held-open
no-read and error classification, permission × override matrix, output-mode × override cross-products,
Unix path bytes in prefixes, systematic unterminated matrix, prefix-decision internals, and turning
manual smoke into automated tests. These are test/coverage gaps, not behavior changes and not yet
closed; the Stage 3 edge pass (unreadable directory operand still deferred by the owner) and Stage 2
recursion remain open as before.

- Verification (wrap-up): `cargo test --offline` at 534775c — 200 passed (119 lib, 9 binary,
  71 CLI, 1 skeleton); `cargo check --offline --all-targets` warning-free. No code changed in the
  audit/checklist edits; the gap items are unimplemented and intentionally unverified. Non-Unix
  untested; fmt/clippy unavailable; clean-target build not done.

Pattern work (2026-12-06; owner’s requests; uncommitted): manual real-binary audit first found DESIGN
under-specifying syntax, not a selection behavior bug. Settled and implemented diagnostics on top of that.

- **Contract (DESIGN “Pattern syntax contract”)**: PATTERN is the locked Rust `regex`/`regex-syntax`
  crates’ syntax, not a glob and not PCRE; boolean unanchored search of one line’s text; anchors per line
  incl. CRLF text rules; `.` is one Unicode scalar; crate repetition rules; `-i` is Unicode simple case
  folding, not full caseless matching; `\w`/`\d`/`\s`/`\p` are Unicode while POSIX `[[:…:]]` classes are
  ASCII-oriented; groups only structure selection (captures never printed/returned); inline flags such as
  `(?-u)`/`(?-i)` are allowed Rust syntax and the pattern author’s own override, applied uniformly to every
  input (never per-file/sniffed); `-F` literalizes flags/groups and never makes a glob matcher. README and
  FEATURES matching wording synced (bare “Unicode-aware” class wording dropped). No matching, selection,
  output-mode, line-splitting, or exit-code behavior changed anywhere in this work.
- **Tests**: new tests/pattern_syntax.rs (19 real-binary tests) turns the audit into table-driven selection
  coverage (byte-exact `-n` stdout vs original raw lines incl. CRLF/CR/invalid UTF-8/unterminated; exit from
  selection), Unicode wildcards/classes, repetition (incl. invalid-byte limits), boundaries, alternation,
  groups, folding, inline-flag overrides across heterogeneous file/stdin operands, cross-mode selection, and
  exit-2/one-line diagnostics incl. every error-table row on file and stdin. Locked-crate behavior, not an
  exhaustive proof of grammar/limits; invalid-byte `\b` not asserted.
- **Guidance** (`src/error.rs`, display-time only; `regex::Error` source never contains it): crate reason
  always first after `invalid pattern "…": `, then `; ` + our ASCII hint; still exactly one stderr line,
  exit 2, empty stdout, before search; PATTERN excerpt 48 scalars; REASON sanitized/capped 160 (all pinned
  hints fit). `-F` suppresses every hint; unknown reasons get none. Glob rule evaluated first: leading `*`/`?`
  with `repetition operator missing expression` → “patterns are Rust regex, not globs (* and ? are quantifiers);
  -F matches PATTERN literally”. Other such failures get “a quantifier … needs a preceding atom”. Syntax table
  (reason-prefix keyed): invalid range, unclosed counted repetition, `decimal literal invalid` → “the repetition
  count is too large to parse; use a smaller number” (only when PATTERN contains `{`), quantifier-expects-decimal
  (`{0,n}`), unclosed class, unclosed/unopened group, duplicate capture name, backreferences → plainly “minigrep
  does not support backreferences … rewrite without them”, look-around → plainly “minigrep does not support
  look-around; rewrite the pattern without it”. A reason rewording drops Syntax guidance. Separately,
  `Error::CompiledTooBig` (e.g. `(a{1000}){1000}`, which failed with `Compiled regex exceeds size limit of
  10485760 bytes.`) → “the pattern is too big to compile; simplify it or reduce repetition counts”; variant-keyed,
  so rewording does not drop it. The 10 MiB default is the locked crate’s, not a minigrep contract/setting. DESIGN
  “Pattern errors” has the full table/trigger contract; README shows real diagnostics. Existing exact `foo(`/`(`
  diagnostics updated to group guidance. (Evolution: glob-only hint → generalized Syntax table → size-limit variant;
  intermediate suite totals 222 → 227 → 228.)
- **Help**: `--help` now carries one short line, “PATTERN is Rust regex syntax, not a glob; use -F to match it
  literally.”; `-i` described as “case-insensitively with simple case folding, not full caseless matching” (flag
  help likewise), replacing “Unicode-aware”. DESIGN CLI contract pins this; CLI/pattern_syntax help tests pin it.
- **Verification (final, Rust 1.75)**: `cargo test --offline` 228 passed — 128 lib (incl. guidance units forcing
  `size_limit(0)`), 9 binary, 71 CLI, 19 pattern_syntax, 1 skeleton; `cargo check --offline --all-targets`
  warning-free; `git diff --check` ok; fmt/clippy unavailable; clean-target build not done; non-Unix untested.
  Selection behavior was not re-audited beyond the committed coverage.
- **Not done / new gaps** (FEATURES): no process test forces `-F` to fail compilation, so DESIGN’s “diagnostic
  names the original PATTERN, not the escaped regex” and guidance suppression are unit-pinned only; route is a
  literal large enough to exceed the size limit, not in suite. Crate limits/grammar beyond the table unpinned:
  exact default threshold/behavior, decimal overflow boundaries, other builder limits, reason rewording on upgrade.

### Added
- DESIGN.md: v1 design and rationale — byte-oriented matching with one
  Unicode-mode regex semantics, CRLF/line handling, binary policy proposal,
  walkdir traversal with a documented skip list (hidden entries, directories
  named `target`; explicit roots exempt), owner-confirmed exit-code contract
  (0 selected/match, 1 none, 2 any error with 2 winning; per-file errors diagnose
  and continue; output errors stop) and prefix rule (multiple operands or any
  directory operand → path prefix; single file → no prefix incl. `-n`),
  clap-in-main/typed-error architecture, testing strategy, explicitly ruled-out
  alternatives, and open questions.
- FEATURES.md: staged build checklist (Stage 0 decisions/repo readiness through
  Stage 8 performance), with later count/list modes, context lines, color,
  ignore rules, and speed work marked as requiring design amendments.
- Stage 0 module skeleton under src/: config/error/run type shapes (`RunConfig`
  family, `RunReport`, placeholder `FatalError`/`OutputError`) and empty
  matcher/input/output/search (Stage 1) and walk (Stage 2) modules. (Superseded below: the Stage 1 slice now implements search.)
- tests/skeleton.rs: one integration test proving the skeleton links and the
  designed shapes construct; passes with `cargo test --offline` on Rust 1.75.
- Stage 1 explicit-file slice (no recursion): `run(config, stdin, stdout, stderr)` searches
  named files and stdin in CLI order and returns `RunReport` (`exit_code()`: 2 any error incl.
  stderr failure and non-broken-pipe output, else 0 if any selection/report, else 1).
  `-F`/`-i`/`-v`/`-n`/`-e` clap CLI; byte-oriented Unicode-mode `regex::bytes` matching;
  CRLF-safe line splitting with raw output preserved and missing final newlines terminated;
  exact 8192-byte NUL sniff chained without byte loss; binary sources scanned to EOF then one
  `NAME: binary file matches` report if any line selected (read error suppresses that source’s
  report, exit 2); owner-confirmed prefix rule (multiple operands or any directory operand →
  `NAME:` prefix decided up front; single file or stdin none, `-n` is `LINE:TEXT`); diagnostics
  `minigrep: NAME: …` on stderr with per-source errors continuing the run; output errors stop it.
- List mode (2026-12-06): `OutputMode` gains `FilesWithMatches`; formatter gains `write_name` emitting
  exactly `NAME\n` (raw path bytes, no prefix rule/line number); search gains `search_buffered` (one
  buffered-input entry point: lines/count sniff then search the chained prefix without another buffer;
  list mode skips sniff) and returns at the first selection after writing the name; `run` owns one stdin
  `BufReader` across operands so early stop cannot discard bytes a later `-` needs; `-l`/`--files-with-matches`
  clap flag; `-c` + `-l` rejected as a usage error; help/README document the contract; tests incl. early-stop
  positions, poisoned tails, buffered-remainder repeated `-`, and output failure after an earlier listed input.
- FEATURES.md real-binary coverage-gap checklist (2026-12-06): originally 14 unchecked items from the
  audit, scoped as process-level evidence gaps; checked items annotated where real coverage is
  partial. Pattern wrap-up added two more (`-F` diagnostic clause not process-forced; crate compile
  limits/grammar beyond the pinned table) → 16. No DESIGN.md behavior change.
- Prefix overrides (2026-12-06): `PrefixMode::{Auto, WithFilename, NoFilename}` on `RunConfig.prefix`
  (default Auto), re-exported; run's up-front prefix decision matches on it (List mode always false;
  overrides skip the directory stat); formatter/search unchanged; `-H`/`--with-filename` and
  `-h`/`--no-filename` clap flags using `overrides_with` for last-wins; custom long-only `--help`
  (`ArgAction::Help`) since `disable_help_flag` removes clap's; help text/examples rewritten.
- Count mode (2026-12-06): `RunConfig.output: OutputMode` (`Lines` default | `Count` | `FilesWithMatches`),
  re-exported; formatter owns mode and emits exact `[NAME:]N\n` (prefix per the match rule,
  no line number, u64 decimal); search counts selected lines in a checked local counter and, only
  after clean EOF, prints one count per input or (lines mode) the binary report; `-c`/`--count` clap
  flag; help/README document the contract; `FileStats` unchanged (exits still use `selected_any`,
  now “a count >0 was written” in count mode). Tests incl. mode × prefix × `-n` × `-v` × binary ×
  error × stdin/repeated `-`, output failure/broken pipe leaving later operands and stdin unread.
- stdin operand (2026-12-06): `-` PATH operand and omitted-PATH implicit stdin (list mode later exempts sniff), shared, `(standard input)` label, prefix/binary/diagnostic rules, repeated `-`
  semantics, injected-stdin `run`; tests incl. byte fidelity, sniff vs read failures, later
  operands continue, broken pipe stops before consuming the rest of stdin.
- tests/cli.rs: assert_cmd integration coverage for exit codes, exact stdout bytes,
  stderr diagnostics, CRLF/invalid-UTF-8 fidelity, binary reports, duplicates, `-e`,
  directory operands, and a Unix broken-pipe smoke test; unit tests beside each module.

### Changed
- Output-error diagnostics now follow the same plain-reason rule: a non-broken-pipe stdout
  write/flush failure prints exactly one line `minigrep: REASON` — no `output:` category segment,
  no path, source tail stripped in Display (source preserved). Broken pipe remains quiet and is
  not diagnosed; exit mapping unchanged.
- Usage errors are now two physical stderr lines — `minigrep: REASON` then the single static
  line `Usage: minigrep [OPTIONS] [-e] PATTERN [PATH...]` (PATH became optional when stdin landed)
  — exit 2, stdout empty, replacing clap’s
  multi-line `error:` block (tips, `Usage: minigrep ... <ARGS>...`, and `For more information,
  try '--help'.` are gone). Operand validation is ours so reasons say what is missing: `missing
  PATTERN` (no PATH is no longer an error; `-e PATTERN` with no files searches stdin),
  `PATTERN must be valid UTF-8`; `-` is a valid stdin operand. Clap parse failures keep clap’s reason condensed to its first line (kind not
  printed; tips/usage dropped). `--help`/`--version` unchanged (stdout, exit 0) but help’s usage
  line now matches the static one. Rendering failures still exit 2. Argument wiring moved to
  binary-side `cli.rs`.
- File diagnostics are now plain-reason, grep-style: `minigrep: PATH: REASON`, one line,
  exit behavior unchanged. The open/sniff/read/directory kind stays typed internally but is
  no longer printed; one trailing ` (os error N)` suffix is stripped from the source’s Display
  (`No such file or directory (os error 2)` → `No such file or directory`). A directory operand
  synthesizes exactly `Is a directory` on every platform (Unix open succeeds on directories).
  Source errors are preserved unchanged; only Display strips. Stage 2 traversal errors must adopt the rule.
- Pattern compile errors are now one physical stderr line (guidance rules detailed in the pattern
  entry above): `minigrep: invalid pattern
  "PATTERN": REASON`, exit 2 before any file is searched or stdout written. PATTERN is the
  supplied pattern (for `-F`, before escaping), a 48-scalar excerpt with `…` when truncated,
  escaped inside quotes so newlines/control characters cannot break the line. REASON is the
  regex crate’s trailing failure (`Error::Syntax` text after the final `error:` line, else its
  Display trimmed), sanitized and capped at 160 scalars; the crate’s `regex parse error:` banner,
  caret art, and its own pattern echo are never printed. Original `regex::Error` preserved as source.
- Cargo.toml: removed `ignore`, `anyhow`, and `termcolor`; direct dependencies are
  now clap (derive), regex, walkdir. Kept dev-dependencies assert_cmd,
  predicates (Stage 0 still decides whether it stays direct), and tempfile
  (`~3.10`). Cargo.lock updated offline from cached crates.
- Broken-pipe mapping settled for the Stage 1 slice (DESIGN.md): quiet immediate stop,
  no diagnostic; exit 0 unless a real error already occurred, then 2. Output errors other
  than broken pipe are diagnosed and exit 2.
- Empty pattern settled for Stage 1: allowed, matches every line (`-v` selects none).
- Explicit-root symlinks settled for Stage 1: file symlinks searched; directory symlinks
  are a per-file error, never recursed. Duplicate file operands searched twice; repeated
  `-` operands share the one stdin stream (first reads to EOF, later ones see the remainder).
- List mode settled 2026-12-06 at the owner’s request (DESIGN.md “List mode”): `-l/--files-with-matches`
  names each operand with ≥1 selection exactly once per occurrence (`NAME\n`, always the source, prefix
  rule/`-n` exempt) and stops reading it at the first selection (later read errors never observed); no sniff/
  binary policy; failure before selection emits no name (later inputs still report; exit 2); exit 0 iff ≥1
  name written, errors win. `-c` and `-l` are mutually exclusive usage errors. Lines/count behavior is unchanged.
- Count mode settled 2026-12-06 at the owner’s request (DESIGN.md “Count mode”): `-c/--count`
  reports selected-line counts after clean EOF, `N`/`NAME:N` per the prefix rule, zeroes always
  printed, binary counted not reported, errors suppress that input’s count (later inputs still
  report; exit 2; selections from the failed input are not a match), exit 0 iff ≥1 reported count >0.
  Lines-mode behavior (match lines, binary report-after-EOF) is unchanged.
- stdin settled 2026-12-06 (DESIGN.md “Standard input”): `-` and omitted PATH read stdin,
  no tty gate; label `(standard input)` for prefix/binary/diagnostics; single stdin unprefixed;
  pattern/usage errors read no stdin; stdin sniff/read errors are per-source (run continues,
  exit 2 wins). `run` now takes an injected stdin reader before stdout/stderr.
- README.md documents the explicit-file slice contract incl. stdin, `-c` count mode and `-l` list mode; help
  long_about and after_help examples updated for all three modes.

### Notes
- These are Stage 1 implementation decisions recorded at the owner’s request, not a broader
  ratification of every proposal in DESIGN.md. Skip-list escape hatches and Windows hidden
  behavior remain open and gate Stage 2; predicates remains a dev-dependency pending that decision.
- Directory operands are a per-file error (exit 2) in this slice; recursion/skip list is Stage 2.

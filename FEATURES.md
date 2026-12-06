# minigrep features

Checklist of planned work, in build order. Checked boxes reflect work actually
done and verified; unchecked boxes are not done. DESIGN.md is the contract; this
file is the work plan. If they disagree, DESIGN.md wins until deliberately
amended.

Current status (2026-12-06): the Stage 1 explicit-file slice is implemented and
`cargo test --offline` is green on Rust 1.75 (unit + assert_cmd integration), including
stdin: `-` is a PATH operand meaning standard input and omitting PATH searches stdin,
labeled `(standard input)`. Count mode is taken up: `-c/--count` prints one
selected-line count per input (`N`, or `NAME:N` under the prefix rule) after a clean EOF
instead of lines. List mode is taken up: `-l/--files-with-matches` prints just the name of each
input with at least one selection, once per operand, and stops searching it at the first selection.
Prefix overrides are taken up: `-H/--with-filename` and `-h/--no-filename` force the lines/count
prefix decision on or off (last one on the command line wins); default unchanged; `-h` is no longer
help (`--help` is).
The pattern-syntax contract is settled in DESIGN.md “Pattern syntax contract”
(2026-12-06, owner’s request): Rust-regex syntax per line, per-line anchors, no globs,
selection-only groups, ASCII POSIX vs Unicode `\w`/`\d`/`\s`/`\p` classes, simple (not full)
case folding, and inline flags as the pattern author’s uniform override. The contract is
implemented behavior, not new syntax; tests/pattern_syntax.rs now exercises it through the real
binary (table-driven line selection with byte-exact `-n` stdout, invalid-byte inputs, inline-flag
overrides incl. heterogeneous file/stdin operands, cross-mode selection, and exit-2 pattern/usage
diagnostics). This is locked-crate behavior coverage, not an exhaustive proof of the crate’s
grammar/limits. The compiled-limit case is now asserted (real-binary size-overflow table row +
`size_limit(0)` units); the default threshold/value and other limits remain deliberately unpinned (gaps).
Pattern-error guidance (glob → general Syntax table → CompiledTooBig) and the regex-not-glob/`-F` +
simple-fold `--help` wording are done and pinned.
Named files and stdin are searched with real
matching/line/output/run/CLI behavior; recursion is not.
The Stage 0 items that block named-file behavior were settled for this slice and are
recorded in DESIGN.md (binary policy, broken-pipe mapping, empty pattern, explicit-root
symlinks, duplicates, stdin). Skip-list escape hatches and Windows hidden behavior still block
Stage 2; the predicates dev-dependency decision remains open. Stage 2 has not started. All implemented
diagnostics follow DESIGN.md: pattern errors are one line (`minigrep: invalid pattern "…":
REASON`; guided Syntax reasons and `CompiledTooBig` append minigrep guidance after the
crate reason, `-F` suppresses all guidance), file/source errors are plain-reason `minigrep: NAME: REASON` (no errno tail; stdin is
`(standard input)`), non-broken-pipe
output errors are plain-reason `minigrep: REASON` (broken pipe stays quiet), and usage errors are
two lines (`minigrep: REASON` + static `Usage:` line, exit 2).

Committed as 534775c (2026-12-06), one commit covering the stdin → count → list →
permission-coverage → prefix-override arcs on top of the already-committed Stage 1 slice.
The pattern syntax/diagnostics/help work below (2026-12-06) is not committed; the 534775c
commitment covers only the stdin/count/list/permission/prefix arcs. A real-binary coverage audit followed: headline features all have some assert_cmd/process
coverage, but several checkmarks rest on unit/run tests or manual smoke for parts of their
text. Those gaps are tracked, unchecked, under “Real-binary coverage gaps from the
2026-12-06 audit” after Stage 3; a checkmark is not a claim that every clause is
process-tested.

How to read this:

- Stages 0–3 are the v1 path. Complete them in order; each stage ends with its
  tests passing offline (`cargo test --offline`) before the next begins.
- Stages 4+ are later, optional work, shown so we can see where each lands. They
  are not v1 commitments. Every one of them changes user-visible behavior or the
  dependency/build setup and needs a DESIGN.md amendment plus tests *before* code.
- “Design gate” items are decisions/amendments, not code; don't start the stage
  they block until checked off.
- Module names refer to the owner-approved architecture in DESIGN.md.
- Owner review has confirmed the exit-code contract and the path-prefix rule as
  written in DESIGN.md. Other proposals/open questions there still need decisions.

## Stage 0 — decisions and repo readiness

Originally gated all code. The decisions blocking the explicit-file slice are settled
(marked below); the still-open items gate Stage 2 recursion (skip-list hatches, Windows
hidden behavior) or are deferred dev questions (predicates). Do not start
Stage 2 until its items are checked off.

- [x] Resolve binary-file policy and record it in DESIGN.md: scan the whole file vs stop at first selected line; confirm `PATH: binary file matches` wording and that it counts as a match; decide what happens on a read error after a binary match. **Settled for Stage 1:** scan whole file, report only after clean EOF, exact `PATH: binary file matches`, counts as match, read error suppresses that file’s report (exit 2).
- [x] Confirm broken-pipe exit mapping (DESIGN proposal: quiet stop; exit 0 unless a real error already occurred, then 2) or amend DESIGN.md to the chosen rule. **Settled for Stage 1:** exactly that proposal.
- [ ] Decide skip-list escape hatches: fixed v1 contract vs `--hidden` / `--include-target` / repeatable `--skip NAME`; if any are added, specify exactly what each toggles.
- [ ] Decide Windows hidden behavior: `FILE_ATTRIBUTE_HIDDEN` via std `MetadataExt` vs documented dot-only; align DESIGN.md and walk.rs plan.
- [x] Decide explicit-root symlink behavior: root symlink to a file searched vs rejected; root symlink to a directory not recursed; specify tests. **Settled for Stage 1:** root file symlink searched; root directory symlink is a per-file error, never recursed. Stage 2 must keep and test this.
- [x] Decide empty-pattern behavior: allow and document “matches every line” (`-v` selects none) vs reject at CLI/pattern validation with exit 2. **Settled for Stage 1:** allow; matches every line, `-v` selects none.
- [x] Confirm or drop the stdin operand (originally proposed keeping bare `minigrep PATTERN` out to avoid tty blocking). **Settled 2026-12-06 at the owner's request:** both `-` and an omitted PATH read stdin (no tty gate; a terminal stdin blocks). Label is grep-style `(standard input)` for prefix, binary report and diagnostics; single stdin/implicit operand prints no prefix (`-n` → `LINE:TEXT`); effective-operand prefix rule decided up front; repeated `-` shares the one stream (first reads to EOF, later ones see the remainder); pattern/usage errors read no stdin; stdin errors are per-source (`minigrep: (standard input): REASON`, exit 2, run continues). Contract in DESIGN.md “Standard input”.
- [x] Decide duplicate file operands: searched twice as named vs deduplicated. **Settled for Stage 1:** searched twice.
- [ ] Decide whether `predicates` remains a direct dev-dependency or is used only through assert_cmd.
- [x] Sync DESIGN.md status sections with the owner’s confirmations (exit codes, prefix rule, module split) so review state is accurate.
- [x] Trim Cargo.toml to the v1 direct set — clap (derive), regex, walkdir — and dev-deps assert_cmd, predicates (kept for now; Stage 0 still decides), tempfile; remove ignore, anyhow, termcolor.
- [x] Verify the trimmed manifest resolves/builds/tests offline on Rust 1.75 with `--offline` (`cargo check --offline --all-targets`, `cargo test --offline`: 1 passed); kept `tempfile = "~3.10"`; Cargo.lock updated only from cached crates; not committed at the time (committed later, 534775c).
- [x] Create the Stage 0 module skeleton from DESIGN.md (all stage files, type shapes only, no behavior) plus one passing offline integration test; this does not check off any Stage 1 behavior item.
- [x] Confirm README/DESIGN/FEATURES agree on scope before coding. **Done with the slice, not before it:** README now documents the named-file contract and all three agree; directories are a per-file error, recursion is Stage 2.

## Stage 1 — core: explicit files, bytes, exit codes

Vertical slice for named files only (no recursion yet). Most of this is library;
main stays thin. Includes the owner-confirmed exit-code and prefix contracts. Checked
items below mix unit/run evidence with real-binary (assert_cmd) coverage; see the
coverage-gap section before treating any checkmark as exhaustive end-to-end proof.

### Scaffolding and contracts
- [x] Add lib target with private modules and minimal public surface: `run`, `RunConfig` + sub-configs, `RunReport`, `FatalError` (lib.rs, config.rs, error.rs).
- [x] Define typed errors: pattern, walk (unused until Stage 2), per-file open/sniff/read, output; path + source preserved; Display suitable for `minigrep: PATH: …` diagnostics; broken-pipe helper. No anyhow.
- [x] Define `RunReport { matched_any, had_error, output_error }` and `exit_code()`: 2 if any error (invalid pattern/usage, traversal, file, non-broken-pipe output/flush, stderr failure) and 2 wins over matches/counts/names; else 0 if any reported match/count >0 (lines mode: line/report; count mode: clean-EOF count >0; list mode: name written); else 1. Broken pipe per Stage 0 decision.
- [x] Encode the confirmed prefix rule in config/run: more than one PATH operand or any operand is a directory → prefix; single explicit file → no prefix, including `-n` (`LINE:TEXT`); recursive/multi `PATH:LINE:TEXT` with `-n`, `PATH:TEXT` without; count mode prints `PATH:N` under the same rule (`N` unprefixed); list mode is exempt and always prints just the name; decided up front from operands, not files found. Prefix overrides `-H`/`-h` (below) replace this default per run when given.

### Matcher (matcher.rs)
- [x] Build `regex::bytes::Regex` with Unicode mode explicitly enabled; one compiled regex for all files; never per-file `(?-u)` switching.
- [x] `-F` via `regex::escape`; `-i` via case_insensitive; invalid pattern → typed pattern error before any walking/output.
- [x] Unit tests: literal metacharacters under `-F`, case-insensitivity, bad pattern, Unicode class on valid UTF-8, invalid-byte haystack (ASCII literal matches; `.`/classes do not match invalid sequences), empty pattern per Stage 0.

### Line input (input.rs)
- [x] `LineBuffer` reusing one Vec; `read_until(b'\n')`; yield borrowed `Line { number, raw, text }`; 1-based per-file numbering including unselected lines.
- [x] `text` strips trailing `\n` then one trailing `\r`; `raw` preserved for output; lone `\r` not stripped; final unterminated line emitted.
- [x] Exact 8192-byte NUL sniff that chains the consumed prefix back (no byte loss on short reads); returns binary flag + reader.
- [x] Unit tests: LF, CRLF with `foo$` matching and raw CRLF preserved on output, lone `\r`, missing final newline, empty file, invalid UTF-8 bytes preserved verbatim, NUL detection incl. NUL beyond/within boundary, line longer than buffer.

### Output (output.rs)
- [x] Exact-byte formatter: optional path prefix as bytes (Unix `OsStrExt`; lossy elsewhere, documented), `:` separators, optional 1-based line number, raw line bytes, append `\n` only when missing; no per-line String, no flushing/locking (caller buffers).
- [x] Binary report formatter always naming the file per Stage 0 decision.
- [x] List formatter (`-l`): `NAME\n` — the PATH exactly as given (Unix bytes like prefixes),
  `(standard input)` for stdin, no prefix rule/separator suffix/line number, raw even when the
  filename contains a newline. Unit-tested incl. Unix path bytes.
- [x] Count formatter (`-c`): `[NAME:]N\n` — prefix per the match-prefix rule (unlike the binary report, a lone count needs no source), no line number even when `-n` is set, `u64` decimal without padding, zero is a real output line. Unit-tested incl. Unix path bytes.
- [x] Unit tests: prefix × `-n` × CRLF × invalid-UTF-8 line × missing newline × binary report × empty match line; Unix path bytes and (if gated) non-Unix lossy behavior.

### Search (search.rs)
- [x] `search_buffered`: one buffered-input entry point taking `BufRead` (files are wrapped after
  open/metadata; `run` owns one stdin `BufReader` for the whole run and lends it per operand, so
  bytes an early-stopping list-mode operand buffered but did not consume remain for a later `-`).
  Lines/count sniff then search the chained prefix directly; list mode skips sniff.
- [x] `search_reader`/`search_file`: select `is_match(text) != invert` (invert here, not in regex); emit via output; classification: file/open/sniff/read errors vs writer failures.
- [x] Binary behavior per Stage 0 (lines mode): no raw line dump; one report if any selected; counts as match; error handling per decision. Count mode supersedes the report: selected lines counted like text, no raw bytes, no report.
- [x] Stats sufficient for exit codes (`selected_any`), mode-aware: list mode sets it only when the name is actually written. Count mode did not grow `FileStats`: search counts selected lines in a local checked `u64` and sets `selected_any` only when a clean-EOF count >0 is actually written; a failing input emits no count and contributes nothing (text lines already written still set it in lines mode).
- [x] Tests with in-memory readers/writers: selection, invert incl. empty file → no selection, invalid-UTF-8 file still searched past bad bytes (matches after `\xff` found), mid-file read error after a match → Err with output already written, binary file emits no raw bytes, output error propagates distinctly.

### Runner and CLI (run.rs, main.rs)
- [x] run(): compile matcher first (pattern failure aborts before any output/walk); decide prefix once; BufWriter stdout; per-file errors → stderr diagnostic + record + continue; output error → stop; aggregate report; flush and treat flush errors as output errors; stderr failure handled per contract.
- [x] stdin operand per Stage 0: `-` and omitted-PATH implicit stdin read bytes through the same sniff/search/output path with the documented `(standard input)` label/prefix; `run` takes an injected stdin reader (never process stdin); repeated `-` shares the stream; errors classify as file/source (sniff/read) vs output. Covered by run tests (implicit/single/multi/repeated, byte fidelity, binary label + report suppression on read error, sniff vs read failure, later operands continue, broken pipe leaves the rest of stdin unread) and assert_cmd tests (exit codes, exact bytes, prefix order, repeated `-`, directory-fd stdin error). Real-binary gaps (held-stdin no-read, classification, error-after-match, BP-unread, >8192 Lines/Count): see coverage-gap section.
- [x] List mode (`-l/--files-with-matches`): selection unchanged; the first selected line writes exactly `NAME\n` (always the source name — no prefix rule, `-n` ignored; stdin is `(standard input)`) and returns immediately, leaving later lines/read errors unobserved; no sniff/binary policy (NUL is ordinary line content; a read failure surfaces as Read, never Sniff); inputs with no selection print nothing; an input failing before any selection prints no name and later inputs still report, exit 2 wins; output failure writing a name is an output error (not a match) and stops the run; exit 0 iff ≥1 input listed, errors win; duplicate operands print once per occurrence; repeated `-` later operands search the remainder including buffered bytes. `-c` and `-l` are mutually exclusive usage errors. Designed in DESIGN.md “List mode” first. Covered by search/run tests (exact stop positions incl. invert/leading nonmatching lines, poisoned tail after a selection never observed, no-selection EOF silence, ignored binary flag, sniff-failure-as-read, name-write failure, prefix irrelevance incl. directory operand, duplicates/order, repeated `-` with a >8192-byte buffered-remainder case asserting no refill, later-operand tail error after an earlier listing, binary stdin, output errors incl. broken pipe after an earlier listed input) and assert_cmd tests (flag forms/order incl. `--files-with-matches`/`-ln`/`-vl`, exit codes, stdin labels incl. repeated `-` real-binary >8192 remainder, binary no-report, missing/directory mix exit 2 with names preserved, directory-fd stdin Read error, `-c`/`-l` conflict exact two lines incl. `-cl`, newline filename raw, `/dev/full` failure).
- [x] Prefix overrides (`-H`/`--with-filename`, `-h`/`--no-filename`): new
  `RunConfig.prefix: PrefixMode::{Auto, WithFilename, NoFilename}` (re-exported; Auto default keeps
  this contract). Lines/count incl. stdin: `-H` forces prefixes on even for a single file/stdin
  (`(standard input):TEXT`, `(standard input):LINE:TEXT` with `-n`, `(standard input):N`);
  `-h` forces them off even for multiple operands/directory (bare lines/counts, indistinguishable
  by design). Both given → last on the command line wins, grep-style incl. combined short groups
  (`-Hh` off, `-hH` on), via clap `overrides_with`, not a usage error. Decision once up front,
  replacing Auto entirely (no directory stat when overridden); selection/errors/exits/searching
  unchanged; List mode ignores both (always just the name); binary report and diagnostics always
  name the source regardless of `-h`. `-h` is no longer clap's short help: `--help` is the only
  help invocation (still stdout, exit 0); bare `-h` is now the flag (with no pattern, a usage
  error). Designed in DESIGN.md “Prefix overrides” first. Covered by run tests (mode × override ×
  operand shape incl. directory + exact diagnostic, stdin implicit/mixed/repeated incl. `-n`,
  binary report naming under `-h` incl. stdin label, count binary prefix, diagnostics under `-h`)
  and assert_cmd tests (flag forms/order/combined groups/triples, exact bytes incl. `-n`, `-v`,
  counts incl. zero, stdin labels/repeated, directory + binary + list interactions, help asserting
  `--help` only and `-h` not help). Manual smoke below.
- [x] Count mode (`-c/--count`): selection unchanged (`is_match != invert`, `-v` counts non-matching lines); search counts selected lines and, only after a clean EOF, emits one count per input via the formatter (`N` single, `NAME:N` prefixed incl. `(standard input)`), always printing zeroes; errors suppress that input’s count, diagnose, exit 2 and later inputs still report; exit 0 iff some reported count >0, errors win; binary counted not reported; `-n` ignored; repeated `-` later operands report remainder (normally 0); output failures stop the run as usual (quiet broken pipe). Designed in DESIGN.md “Count mode” first. Covered by search/run tests (byte-exact counts, zero/invert/duplicate lines, binary incl. invert, read/sniff error suppression, prefix order, repeated `-`, directory operand, output error/broken pipe leaving later operands and stdin unread) and assert_cmd tests (flag forms/order, `--count`, exit codes incl. all-zero vs mixed, invalid bytes/CRLF/unterminated, missing-file mix, directory-fd stdin error, `/dev/full` output failure).
- [x] Binary wiring (`main.rs` + `cli.rs`): clap derive Args only (`-e`, `-F`, `-i`, `-v`, `-n`, `-c`, `-l`, `-H`/`-h`, [PATH...]), map to RunConfig (`-c`/`-l` flags → `OutputMode`, conflict rejected), render usage errors per contract, lock stdin/streams, BufWriter stdout, call run, FatalError → stderr + 2, report → ExitCode. No matching/walking/formatting; no process::exit elsewhere; clap stays out of the library.
- [x] Library tests with failing writers: broken pipe stops quietly and maps per Stage 0; non-broken-pipe output error stops traversal and exits 2; error-after-match still yields 2; aggregation across multiple named files including one unreadable.
- [x] Integration tests (assert_cmd + tempfile): match/no-match → 0/1; invalid regex and missing path → 2; mixed match + unreadable file → matches printed, exit 2; `-v` incl. empty-file case → 1; single-file `-n` prints `LINE:TEXT` without path; multiple named files prefix `PATH:...`; invalid-UTF-8 file matched through bad bytes; final line without newline; diagnostics on stderr not stdout.
- [x] Regression fixture `b"ok\nbad:\xff\xfe\nafter\n"`: later valid lines still searched/printed; exact behavior asserted.
- [x] `--help` states regex-not-glob/`-F` and `-i` simple (not full) case folding, plus regex syntax limits (and all three output modes incl. list’s early stop and the mode conflict) (no backrefs/look-around), skip list is Stage 2 (don’t claim it yet), and exit codes; help is `--help` only now (`-h` is the no-filename flag; `--help`/`--version` pass through clap, stdout exit 0) and help’s Usage line is the static one.

### Pattern syntax and diagnostics (2026-12-06)
- [x] Pattern syntax contract settled in DESIGN.md (Rust regex per line; per-line anchors incl. CRLF;
  scalar dot; crate repetition rules; Unicode classes vs ASCII POSIX; groups selection-only; inline flags
  are the author’s uniform override incl. `(?-u)`; `-i` simple fold; no globs; diagnostics syntax-only).
  README/FEATURES matching wording fixed (POSIX no longer “Unicode-aware”; `-F` never makes a glob matcher).
- [x] tests/pattern_syntax.rs: 19 real-binary tests covering the testable contract clauses and every error-table row incl.
  invalid bytes, heterogeneous file/stdin operands, inline-flag overrides, cross-mode selection, exact
  guidance suffixes, one-line/exit-2/empty-stdout/cap, help wording; self-contained (no scratch audit files).
- [x] Pattern compile-error guidance: crate reason preserved first, minigrep hint appended after `; `,
  never replaces/edits source; suppressed for `-F`; unknown reasons get none. Glob hint for leading `*`/`?`
  repetition-missing; Syntax table for quantifier/range/counted/decimal-too-large/class/group/duplicate/
  backreference/look-around (reason-prefix keyed); `CompiledTooBig` → “the pattern is too big to compile …”
  (variant keyed). See the detailed Pattern compile errors item under Diagnostics.
- [x] `--help`: regex-not-glob/`-F` short line; `-i` simple case folding, not full caseless (long + flag).

### Diagnostics
- [x] Pattern compile errors: exactly one physical stderr line, exit 2 before any file/output: `minigrep: invalid pattern "PATTERN": REASON`. PATTERN is the supplied pattern (`-F`: original), 48-scalar escaped excerpt + `…`; REASON strips the regex crate’s multi-line rendering (Syntax → text after final `error:` line, else trimmed Display), sanitized, ≤160 scalars; crate banner/caret/pattern echo never printed; source `regex::Error` preserved. Guidance (never replacing the crate reason, suppressed for `-F`) is pinned exactly in error.rs units
and tests/pattern_syntax.rs real-binary table: glob hint for leading `*`/`?` repetition-missing,
quantifier/range/unclosed-counted/decimal-too-large/quantifier-decimal, class, group, duplicate-name,
backreference and look-around rules (Syntax, reason-prefix keyed), plus `Error::CompiledTooBig` →
“the pattern is too big to compile …” (variant-keyed; default limit not pinned; table row uses
`(a{1000}){1000}` on file and stdin). Other non-syntax failures and unknown reasons get none. DESIGN
“Pattern errors” is the table; crate wording stays substring/prefix-level beyond that.
- [x] File errors: `minigrep: PATH: REASON`, one line, exit behavior unchanged; kind (open/sniff/read/directory) typed but never printed; one trailing ` (os error N)` stripped in Display (source preserved incl. tail); directory operand synthesizes exactly `Is a directory` (platform-independent); traversal errors (Stage 2) must adopt the rule. Covered by CLI exact-byte (Unix): real EACCES end-to-end, not mock readers — chmod-000 regular file and file under chmod-000 directory (both proven unreadable to the test uid) plus missing file, each in first/middle/last position and single-operand, in lines, `-c` and `-l`, asserting exact one-line `minigrep: PATH: Permission denied` / `...: No such file or directory`, exit 2, and good operands before/after (and stdin after) still searched/reported; symlink-directory and unit Display/source tests. Real CLI covers open failures only; named-file mid-read/sniff errors are unit/run, not process-tested (gap section). Non-Unix untested.
- [x] Usage errors: exactly two stderr lines — `minigrep: REASON` then static `Usage: minigrep [OPTIONS] [-e] PATTERN [PATH...]` — exit 2, stdout empty; never clap’s `error:` block/tips/derived `<ARGS>...` usage/help line. Operand validation is ours: `missing PATTERN` (PATH is optional now), `PATTERN must be valid UTF-8`; `-` is a valid stdin operand; `-c/--count and -l/--files-with-matches are mutually exclusive` when both mode flags are given. Clap failures condensed to first non-empty line (`error:` stripped, fallback `invalid arguments`), control chars escaped, ≤160 scalars. Covered exact-byte for the validation cases + prefix/substring for clap reasons, `--` + `-` (stdin), non-UTF-8 operand (Unix), help/version stdout+0. Real smoke incl. closed-stderr → exit 2.
- [x] Output errors: non-broken-pipe write/flush failure prints exactly one line `minigrep: REASON` — no `output:` segment, no path — source tail stripped in Display (source preserved); run stops, exit 2; stderr failure while diagnosing still forces 2; broken pipe stays quiet (no line), exit 0 unless a real error already occurred, then 2. Unit exact bytes (`nope`, `flush failed`) + real `/dev/full` flush and mid-run write failures (Unix, device-gated).
- [x] Unterminated final line terminated in output in every mode (formatter appends `\n` only when raw lacks one): single/`-n`/prefixed multi/`-v`/invalid UTF-8/lone-CR final/CRLF-then-unterminated; regression coverage added after a stale-build false alarm (behavior was already correct; user confirmed after rebuild).
- Note (not done): traversal/walk diagnostics don’t exist yet; DESIGN.md requires them to follow these REASON rules when Stage 2 lands.

Stage gate: `cargo test --offline` green on Rust 1.75 (latest 228: 128 lib, 9 binary, 71 CLI, 19 pattern_syntax integration, 1 skeleton; earlier gate 200) and `cargo check --offline --all-targets` warning-free; manual smoke `cargo run --offline -- PATTERN [FILE]` incl. piped stdin (match/no-match, `-n`/`-v`, binary report, repeated `-`, prefix mix, invalid pattern with stdin, closed stdout pipe) and count mode (single/multi/prefix incl. stdin label, duplicates, zero counts vs exit 1, `-v`, `-n` ignored, missing-file mix exit 2 with counts preserved, directory operand + stdin, binary incl. `-v`, invalid pattern with held stdin, `/dev/full` output failure, closed stdout pipe), and list mode (single/absent/invert/`-n` ignored, duplicates per occurrence, missing/directory mix exit 2 with names preserved, binary listed no report, repeated `-`, live-pipe stdin held open → exits 0 at first selection, >8192-byte buffered-remainder repeated `-`, directory-fd stdin Read error, `/dev/full` name-write failure, closed stdout pipe incl. later operands), and real permission/missing matrix (chmod-000 file + locked-directory file proven unreadable; exact stderr, exit 2, first/middle/last positions, all modes, stdin after bad operand), and prefix overrides (`-H`/`-h` single/multi/repeated stdin, `-Hh`/`-hH`/triples, directory operand overridden with diagnostic preserved, binary report naming under `-h`, list ignoring both, `-h` no longer help). Earlier slice manual smoke: missing file/directory/symlink, permission denied, invalid pattern shapes, usage matrix incl. closed stderr, `/dev/full` output failures, broken-pipe quiet, unterminated final line. `cargo fmt`/`clippy` are not installed on this machine. DESIGN.md synced. Not a full v1 gate: recursion absent, Stage 0 Stage-2 items open, Stage 3 partial (see below). Manual smoke is not preserved as tests; automated real-binary gaps are tracked unchecked under “Real-binary coverage gaps from the 2026-12-06 audit” (after Stage 3).

### Real-binary coverage gaps from the 2026-12-06 audit (Stage 3 hardening)

Found by cross-checking every checked box in the multiple-inputs / stdin / prefix / `-c` /
`-v` / `-l` / file-error areas against tests that actually spawn minigrep (tests/cli.rs,
71 tests, Unix-gated where noted). No behavior change is implied and nothing here blocks
the committed Stage 1 behavior; these are missing *process-level* evidence, mostly for
error timing and cross-products already covered by unit/run tests. Close each with an
assert_cmd/process test (or deliberately amend the checkmarked item’s wording); complements,
does not duplicate, the Stage 3 edge pass (163) and Stage 2 recursion items. Pattern-syntax
contract clauses are no longer only manual-audit evidence: tests/pattern_syntax.rs (19 tests)
covers them at process level, including the size-overflow row; crate grammar/limit details beyond that
table are not exhaustive, and `-F`’s diagnostic clause is not process-forced (gaps below).

- [ ] `-F` diagnostic clause through the real binary when the *escaped* pattern still fails
  compilation: DESIGN requires PATTERN in the diagnostic to be the supplied string before escaping
  (not the regex `regex::escape` produced), and guidance to be suppressed. Today’s tests pin this only
  by constructing `PatternError { fixed: true, … }` at unit level (incl. forced `CompiledTooBig` source);
  no process test makes `-F` fail. The obvious route is a literal long enough to exceed RegexBuilder’s
  default size limit (escaping cannot make it a syntax error), but that needs a very large generated literal whose compiled
  program exceeds the 10 MiB limit, plus a potentially slow/memory-heavy compile, and is deliberately not in the suite; until then the clause is contract/unit, not E2E.
  (`-F '(a{1000}){1000}'` just matches those literal bytes and exits 1.)
- [ ] Crate compile limits/grammar beyond the pinned table: default `size_limit` value/behavior (10 MiB /
  10485760 with locked regex 1.13.2, intentionally not a minigrep contract nor pinned), behavior near the
  threshold and across regex upgrades, other builder limits/options we never set, `CompiledTooBig` Display
  wording (variant-keyed selection survives rewording; other non-syntax variants still get no hint),
  Syntax-reason rewording/dropping (guidance is reason-prefix keyed and must be re-checked on upgrade),
  decimal-literal overflow boundaries (only “is decimal invalid” rows pinned, not the exact threshold;
  `u64::MAX` probes invalid), nested-repetition compile time/memory beyond the one row, and crate behavior
  not exercised by tests/pattern_syntax.rs (e.g. invalid-byte `\b`; unrecognized `\k<…>`/`(?P=…)`; other
  parse reasons). Do not treat the guidance table as exhaustive crate semantics.
- [ ] Named-file mid-read and sniff failures: a file that opens successfully then fails
  reading/sniffing (not just missing/EACCES/directory open errors). Assert exact one-line
  `minigrep: PATH: REASON`, exit 2, no count/report/name for the failed input, earlier output
  preserved, later operands (incl. stdin) still searched. Include Lines binary-read-error
  report suppression and Count sniff/read suppression currently proven only by unit/run tests.
- [ ] List error-after-selection: a real input that yields a selection then fails reading;
  prove List already returned and the later error is never observed/diagnosed (poisoned-tail
  behavior), incl. after an earlier listed operand and with repeated `-` remainder. Current
  evidence is unit/run only.
- [ ] List live-pipe early stop: stdin pipe held open (not closed/EOF); `-l` exits 0 after
  the first selection without waiting for EOF (incl. `-v`), while Lines/Count do wait. Manual
  smoke only today.
- [ ] Count and List broken pipe through the real binary: quiet stop, empty stderr, exit 0;
  already-printed output preserved; prior real error → 2; failing stderr → 2; broken pipe
  before any selection → 0. Lines BP is real (Unix ~1 MB, tests/cli.rs:1074); Count/List BP
  and BP with overrides/stdin are run-only. Include multi-operand stop and stdin-unread.
- [ ] Output-error aggregation across operands through the real binary: `/dev/full` (or
  equivalent) failing on a later operand stops the run, preserves earlier output, emits exactly
  one plain diagnostic line, exit 2; later operands and the rest of stdin are not consumed.
  Real `/dev/full` coverage is single-operand Lines (mid-run + flush, :1032), Count (:963),
  List (:1459); multi-operand/stdin-unread is run-only. Also test a regular-file redirect
  failure if a portable fixture exists, or amend 162’s note.
- [ ] stderr failure through the real binary: diagnostics/output path sees a failing stderr and
  still exits 2 (incl. broken pipe + stderr failure → 2). Unit only; closed-stderr was smoke.
- [ ] Stdin held-open / no-read behavior through the real binary: pattern and usage errors
  exit without reading or waiting for stdin EOF (spawn with stdin pipe held open, not
  assert_cmd write_stdin which closes it); file operands never read stdin; `-` is never stat’ed
  as a path. Run-only today (`invalid_pattern_reads_no_stdin`, `file_operands_never_read_stdin`).
- [ ] Stdin real error matrix beyond directory-fd: sniff-failure vs read-failure classification
  reaches the right per-source diagnostic (directory-fd stdin only proves an error/label;
  Lines assertion is substring, Count/List exact), error after a match keeps already-written
  output and exits 2, later operands still searched, and broken pipe leaves the rest of stdin
  unread. Run/unit only today.
- [ ] Permission/error × prefix overrides through the real binary: rerun the chmod-000 /
  locked-directory / missing matrix with `-H` and `-h` (Lines/Count/List where applicable),
  asserting diagnostics still name the source and match-prefix decisions follow the override;
  include binary source read errors under `-H`/`-h`. Today’s permission matrix passes no
  override flags; override CLI error tests cover missing files only.
- [ ] Output-mode × override cross product through the real binary: Lines `-v` × `-H`/`-h`
  (Count `-v` is covered, Lines is not); empty pattern × Count/List incl. `-v` (Lines is real,
  :469); invalid-byte/CRLF and unterminated lines × overrides; prefix override × stdin
  read/sniff errors; >8192-byte repeated `-` remainder for Lines/Count (List-only today,
  :1202); prefix × binary stdin label with later operands.
- [ ] Unix path bytes through the real binary for prefixes: non-UTF-8 filename bytes are emitted
  raw in Lines/Count prefixes and binary reports (Unix `OsStrExt`), not just List names
  (newline filename real, :1295); lossy behavior elsewhere remains documented-not-tested.
- [ ] Unterminated final line systematic all-mode matrix through the real binary: Lines/Count/
  List × stdin/file × single/prefix/override × `-n`/`-v` × CRLF/invalid bytes. Current real
  coverage is Lines-focused (:361) plus incidental Count/List rough fixtures (:769,:1102).
- [ ] Prefix-decision internals if we want them process-visible: override needs no directory
  stat (currently code inspection/run behavior, not observable/tested); decision made once up
  front from operands incl. the recursion/files-found case once Stage 2 exists (run test only
  today). Otherwise leave as code-reviewed design, not a test gap.
- [ ] Turn stage-gate manual smoke into automated real-binary tests or reword the gate:
  held-stdin invalid pattern, live-pipe early stop, closed-stderr exit 2, closed-stdout-pipe
  Count/List and multi-operand cases, broken pipe Lines/Count/List with stdin. Gate currently
  lists these as manual, so a fresh checkout cannot rerun them.

## Stage 2 — recursion: walkdir + documented skip list

- [ ] walk.rs: pure skip predicate (depth 0 exempt; hidden entries skipped incl. files; `target` skipped only when a directory; file named `target` searched), cfg Windows attribute behavior per Stage 0.
- [ ] Walker: per-root `WalkDir::new(root).follow_links(false).sort_by_file_name()`, `filter_entry` pruning, chain roots in CLI order, yield paths (not walkdir types), convert walkdir errors to typed WalkError with path.
- [ ] Entry policy per Stage 0: regular files searched; directories descended; symlinks not followed; root symlink behavior implemented/tested or rejected.
- [ ] Integrate with run(): prefix computed from operands incl. directory detection; traversal errors diagnose + record + continue; vanished file between walk and open → per-file error exit 2, no panic/skip.
- [ ] Unit tests: predicate table (depth 0 hidden/target root exempt, nested hidden file/dir pruned, target dir vs file, dot-only names like `.`/`..` impossible, Windows attr if implemented).
- [ ] Integration tests: recursive search finds nested matches in order; hidden entries and `target` dirs skipped; explicitly named `target`/hidden root searched; `.git` skipped via hidden rule; unreadable subdirectory → diagnostic + exit 2 while other files still searched; symlinked dir not followed; repeated runs byte-identical output; duplicate operands per Stage 0; directory operand among files prefixes all output.
- [ ] Document in README/`--help` the exact non-exhaustive contract: recursion skips hidden entries and directories named `target`; explicit roots are searched; no gitignore awareness.
- [ ] If Stage 0 chose skip-list escape hatches, implement them here with tests that they toggle only what they name.

Stage gate: Stage 1+2 green; `cargo run --offline -- PATTERN DIR` deterministic; docs match behavior.

## Stage 3 — v1 hardening and release readiness

No new search behavior; make the promised contract trustworthy.

- [x] Broken-pipe behavior tested through the real binary (Unix, **Lines mode only**: stdout reader dropped, ~1 MB of matches): no panic/backtrace, stderr empty, exit 0 with no prior error; unit tests cover BP after a prior error → 2, BP with failing stderr, and BP before any selection → 0. Count/List BP and Lines BP with overrides/stdin are not real-binary tested (gap section). Non-Unix untested.
- [x] Output to a pipe (assert_cmd captures) contains no ANSI (none exists) and exact bytes: CRLF preserved, invalid UTF-8 passed through, unterminated final line terminated — verified byte-for-byte (incl. new all-modes regression); real `/dev/full` write/flush failures print the plain one-line diagnostic. Regular-file redirect not separately tested (same `Write` path; gap section); non-Unix untested.
- [ ] Edge pass: empty pattern per decision (Lines incl. `-v` real at tests/cli.rs:469; Count/List empty-pattern and `-v` cross cases open), empty file (Lines invert real :410; Count zero incidental; List empty-file not real), only-newlines file (not real), very long line (input unit only), file vanishing mid-run (best-effort; not real), directory operand that is unreadable (still open per owner deferral; permission-*file* and locked-directory-child matrix real, :1333), many operands (not real). Keep open.
- [x] Error-message review of every implemented surface (2026-12-06, DESIGN.md): pattern, file, output, usage. Shapes: `minigrep: invalid pattern "…": REASON`; `minigrep: PATH: REASON`; `minigrep: REASON`; two-line usage. No Debug dumps; no internal paths beyond the named operand; tests assert shape/substrings and never errno. Traversal/walk diagnostics don’t exist yet (Stage 2 must adopt the rule); Windows wording untested.
- [ ] `cargo test --offline`, `cargo clippy` if available offline (else note), `cargo fmt --check` if available; fix warnings; verify Rust 1.75 build from clean target. (2026-12-06 rerun at 534775c: 200 passed, check warning-free; clippy/fmt still not installed; clean-target build not done. Keep open.)
- [ ] README: install/build offline, usage examples, regex limits, skip-list contract with examples, binary behavior, exit codes, prefix rule, platform notes. (Build/test, usage, regex limits, binary, exit codes and prefix incl. overrides now documented; skip-list contract awaits Stage 2; no platform notes. Keep open.)
- [ ] DESIGN.md/FEATURES.md final sync: mark v1 behavior as built (separate checkboxes here), move any behavior change through design amendment first.
- [ ] Tag/release decision with owner (no tagging/pushing without approval).

## Stage 4 — selection and output modes (later)

Design gate: amend DESIGN.md for each mode’s exact output, interaction with `-v`/binary/errors, and exit codes. (Count mode used a local checked line counter, not a FileStats field; later modes may differ.)

- [ ] `-w` word match: define word semantics on bytes/Unicode (regex `\b` is Unicode-aware; pattern edges that aren’t word chars make naive wrapping wrong); tests incl. Unicode words and invalid bytes.
- [ ] `-x` whole-line match: selection becomes “entire line text matches”; interaction with `-F`, `-i`, CRLF stripping; tests.
- [x] `-c`/`--count`: per-input selected-line counts. **Settled 2026-12-06 at the owner’s request:** selection unchanged; after a clean EOF print exactly one line — `N` single/unprefixed, `NAME:N` under the existing prefix rule (`(standard input)` for stdin); always print zeroes; count selected lines not occurrences; `-v` counts non-matching lines; `-n` ignored; binary counted like text, no report (lines-mode policy otherwise unchanged); a count is emitted only after clean EOF — open/sniff/read/count failure emits none for that input, is diagnosed, later inputs still report, exit 2 (selections from the failed input are not a match); exit 0 iff ≥1 reported count >0, else 1, errors win; output failure stops the run as usual (broken pipe quiet). Contract in DESIGN.md “Count mode”.
- [x] `-l`/`--files-with-matches`: print each file with ≥1 selection once, no line content. **Settled 2026-12-06 at the owner’s request:** exactly `NAME\n` once per operand occurrence (duplicates print again; repeated `-` later operands can print `(standard input)` for the remainder), then stop searching that input; always names the source incl. single operand (prefix rule exempt), `-n` ignored; no sniff/binary policy and selection stops at first selected line (later read errors never observed); an input failing before any selection prints no name, diagnosed, exit 2, later inputs still report; exit 0 iff ≥1 name written else 1, errors win; output failure stops the run as usual (broken pipe quiet). `-c` and `-l` mutually exclusive. Contract in DESIGN.md “List mode”.
- [ ] Consider `-L`/files-without-match and `-q` quiet only as separate amendments if actually wanted; not currently planned.
- [x] Prefix decision in config/run rather than formatter flags: `PrefixMode` on `RunConfig`, one up-front decision in run (List ignores); formatter/search unchanged.
- [x] Output-mode enum in config/output rather than boolean creep: `OutputMode::{Lines, Count, FilesWithMatches}` on `RunConfig`, formatter owns mode and exact bytes (count line, list name); search dispatches reporting per mode. Run/search unit matrices cover many cells; real-binary CLI covers each mode’s core but not the full cross product (override × EACCES/sniff/read, Lines `-v` × override, invalid-byte/CRLF × override, >8192 Lines/Count remainder, prefix × binary read error, List fail-after-selection) — see coverage-gap section. `-c`/`-l` interaction settled as a usage error.

## Stage 5 — context lines (later)

Design gate: amend DESIGN.md; this changes selection/output substantially though exit-code meaning (selection) should not change.

- [ ] `-A`/`-B`/`-C` parsing and validation (non-negative; `-C` sets both); interaction with `-v` (context around selected non-matching lines), `-c`/`-l` (context irrelevant/forbidden — decide), binary (no context dump), stdin.
- [ ] Line buffer becomes a window: retain before-context, emit after-context, merge overlapping/adjacent groups, no duplicate lines.
- [ ] Group separators (`--`) and context line prefix (`-` vs `:`) per chosen grep convention; prefix/path rule interaction; line numbers.
- [ ] Streaming memory bound (context size only), including invalid-UTF-8 context lines preserved raw.
- [ ] Tests: overlapping groups merge, adjacent groups, context at file start/end, zero context, context with invert, max context, byte-exact output, exit codes unchanged by context (only selection counts).

## Stage 6 — color and highlighting (later)

Design gate: amend DESIGN.md; output layer + search match offsets change; termcolor re-added offline if locked.

- [ ] Re-add termcolor (verify locked version/MSRV offline); `--color auto|always|never`; auto gated by `std::io::IsTerminal` on stdout; respect NO_COLOR and TERM=dumb; never color non-tty/piped output.
- [ ] Decide what is colored: path/line-number prefix and/or match highlighting; highlighting needs regex match byte offsets within line text mapped to raw output bytes (CRLF/stripping), zero-length matches, invalid UTF-8 segments (no invalid sequences inside escapes), invert (no matches to highlight — prefix only).
- [ ] Windows behavior via termcolor vs ANSI; document.
- [ ] Tests: always → exact escapes; never/auto-piped → byte-identical to Stage 3 output; NO_COLOR/TERM=dumb; matches at line edges/zero-length; colored output still faithful raw bytes between escapes; exit codes unchanged.
- [ ] Performance check: no per-line allocation regression for non-color path.

## Stage 7 — ignore rules and richer scope control (later)

Design gate: this reverses the v1 “plain recursion, fixed skip list” decision; requires explicit owner amendment because it changes which files are searched, adds an error class, and makes results depend on repo state. Implement as an alternative/augmented traversal, not a silent default change.

- [ ] Decide semantic: replace fixed skip list vs opt-in flag (e.g. `--gitignore`) vs new default; how it interacts with hidden/target skips and explicit depth-0 roots; document non-exhaustiveness either way.
- [ ] Re-add `ignore = "=0.4.23"` offline (or locked newer if deliberately rechecked); remove/keep walkdir strategy deliberately; verify MSRV/features.
- [ ] Respect `.ignore`/`.gitignore`/global `core.excludesFile`/XDG/`.git/info/exclude`; decide `require_git`, parent files, and exact precedence; surface ignore-file IO/parse errors as typed diagnostics (exit 2, continue).
- [ ] Skip-list escape hatches from Stage 0, if not already done, unified with ignore flags (e.g. `--hidden`, `--no-ignore`); each toggles exactly what it names.
- [ ] Tests: nested ignore files scoped to subtree, last-match-wins, negation `!keep.log`, dir-only `build/`, anchored vs basename, `**`, comments/escapes/trailing spaces, global excludes, outside-git behavior, explicit ignored file searched, target skipped via gitignore vs fixed rule, ignore-file parse error → 2 + continue, deterministic order.
- [ ] Migration/compat notes: results change vs v1; README/help updated prominently; consider keeping v1 behavior behind a flag if users depend on it.

## Stage 8 — performance and scale (later)

Only after correctness is locked; every optimization keeps the Stage 3 contract and tests green, and any output-order change is a design amendment (deterministic output is currently promised).

- [ ] Benchmarks first: representative tree (many small files, few huge files, deep nesting, target-heavy), hyperfine-like timing via std or scripted runs (no new crates offline), record baseline; correctness fixtures double as regression.
- [ ] Profile before changing: where time goes (walk, open, regex, output, allocation); fix the actual hotspot.
- [ ] Likely wins, in rough order: larger/reused read buffers and output buffering; avoid re-searching binary files fully if Stage 0 chose early-stop (revisit policy with data); skip sorting when order doesn’t matter only if design drops determinism or adds `--sort`; literal prefilter for `-F`/common literal prefixes via regex’s existing optimizations (verify, don’t hand-roll unproven); reduce per-line overhead.
- [ ] Parallel traversal/search (walkdir has no parallel API; would mean std threads + work queue or re-adopting ignore’s parallel walker): requires decision on deterministic output (sort/collect vs unordered), error aggregation, broken-pipe stop across threads, memory bounds.
- [ ] mmap or reading whole files: only with measured evidence and a design decision (unsafe/libc concerns, invalidation if file changes, huge-file memory); not presumed.
- [ ] Regex size/compile limits tuning if real patterns hit them; document.
- [ ] Re-run full correctness suite + byte-exact output comparisons before/after; benchmark report committed or noted in DESIGN/README.

## Not planned (see DESIGN.md “Ruled out”)

Not checklist items; listed so they aren’t mistaken for backlog: GNU/ripgrep
compatibility, PCRE/backrefs/look-around, hand-rolled gitignore, String-based or
lossy matching, per-file regex-semantics switching, hidden-dirs-only skipping,
“only real Cargo target” magic, following symlinks by default, config files,
smart-case, multiline, in-place replacement, and a public Matcher/Walker API.
Any of these returning goes through a DESIGN.md amendment, not straight into code.

# minigrep features

Checklist of planned work, in build order. Checked boxes reflect work actually
done and verified; unchecked boxes are not done. DESIGN.md is the contract; this
file is the work plan. If they disagree, DESIGN.md wins until deliberately
amended.

Current status (2026-12-06): the Stage 1 explicit-file slice is implemented and
`cargo test --offline` is green on Rust 1.75 (unit + assert_cmd integration). Named
files are searched with real matching/line/output/run/CLI behavior; recursion is not.
The Stage 0 items that block named-file behavior were settled for this slice and are
recorded in DESIGN.md (binary policy, broken-pipe mapping, empty pattern, explicit-root
symlinks, duplicates). Skip-list escape hatches and Windows hidden behavior still block
Stage 2; stdin and the predicates dev-dependency decision remain open. Stage 1 stays
partially unchecked where stdin was not taken up; Stage 2 has not started. All implemented
diagnostics follow DESIGN.md: pattern errors are one line (`minigrep: invalid pattern "…":
REASON`), file errors are plain-reason `minigrep: PATH: REASON` (no errno tail), non-broken-pipe
output errors are plain-reason `minigrep: REASON` (broken pipe stays quiet), and usage errors are
two lines (`minigrep: REASON` + static `Usage:` line, exit 2).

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
hidden behavior) or are deferred CLI/dev questions (stdin, predicates). Do not start
Stage 2 until its items are checked off.

- [x] Resolve binary-file policy and record it in DESIGN.md: scan the whole file vs stop at first selected line; confirm `PATH: binary file matches` wording and that it counts as a match; decide what happens on a read error after a binary match. **Settled for Stage 1:** scan whole file, report only after clean EOF, exact `PATH: binary file matches`, counts as match, read error suppresses that file’s report (exit 2).
- [x] Confirm broken-pipe exit mapping (DESIGN proposal: quiet stop; exit 0 unless a real error already occurred, then 2) or amend DESIGN.md to the chosen rule. **Settled for Stage 1:** exactly that proposal.
- [ ] Decide skip-list escape hatches: fixed v1 contract vs `--hidden` / `--include-target` / repeatable `--skip NAME`; if any are added, specify exactly what each toggles.
- [ ] Decide Windows hidden behavior: `FILE_ATTRIBUTE_HIDDEN` via std `MetadataExt` vs documented dot-only; align DESIGN.md and walk.rs plan.
- [x] Decide explicit-root symlink behavior: root symlink to a file searched vs rejected; root symlink to a directory not recursed; specify tests. **Settled for Stage 1:** root file symlink searched; root directory symlink is a per-file error, never recursed. Stage 2 must keep and test this.
- [x] Decide empty-pattern behavior: allow and document “matches every line” (`-v` selects none) vs reject at CLI/pattern validation with exit 2. **Settled for Stage 1:** allow; matches every line, `-v` selects none.
- [ ] Confirm or drop the stdin operand: `-` means standard input with a documented output label/prefix behavior; bare `minigrep PATTERN` remains out of v1 (no tty blocking).
- [x] Decide duplicate file operands: searched twice as named vs deduplicated. **Settled for Stage 1:** searched twice.
- [ ] Decide whether `predicates` remains a direct dev-dependency or is used only through assert_cmd.
- [x] Sync DESIGN.md status sections with the owner’s confirmations (exit codes, prefix rule, module split) so review state is accurate.
- [x] Trim Cargo.toml to the v1 direct set — clap (derive), regex, walkdir — and dev-deps assert_cmd, predicates (kept for now; Stage 0 still decides), tempfile; remove ignore, anyhow, termcolor.
- [x] Verify the trimmed manifest resolves/builds/tests offline on Rust 1.75 with `--offline` (`cargo check --offline --all-targets`, `cargo test --offline`: 1 passed); kept `tempfile = "~3.10"`; Cargo.lock updated only from cached crates; not committed (commit when the owner asks).
- [x] Create the Stage 0 module skeleton from DESIGN.md (all stage files, type shapes only, no behavior) plus one passing offline integration test; this does not check off any Stage 1 behavior item.
- [x] Confirm README/DESIGN/FEATURES agree on scope before coding. **Done with the slice, not before it:** README now documents the named-file contract and all three agree; directories are a per-file error, recursion is Stage 2.

## Stage 1 — core: explicit files, bytes, exit codes

Vertical slice for named files only (no recursion yet). Most of this is library;
main stays thin. Includes the owner-confirmed exit-code and prefix contracts.

### Scaffolding and contracts
- [x] Add lib target with private modules and minimal public surface: `run`, `RunConfig` + sub-configs, `RunReport`, `FatalError` (lib.rs, config.rs, error.rs).
- [x] Define typed errors: pattern, walk (unused until Stage 2), per-file open/sniff/read, output; path + source preserved; Display suitable for `minigrep: PATH: …` diagnostics; broken-pipe helper. No anyhow.
- [x] Define `RunReport { matched_any, had_error, output_error }` and `exit_code()`: 2 if any error (invalid pattern/usage, traversal, file, non-broken-pipe output/flush, stderr failure) and 2 wins over matches; else 0 if any selected/reported match; else 1. Broken pipe per Stage 0 decision.
- [x] Encode the confirmed prefix rule in config/run: more than one PATH operand or any operand is a directory → prefix; single explicit file → no prefix, including `-n` (`LINE:TEXT`); recursive/multi `PATH:LINE:TEXT` with `-n`, `PATH:TEXT` without; decided up front from operands, not files found.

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
- [x] Unit tests: prefix × `-n` × CRLF × invalid-UTF-8 line × missing newline × binary report × empty match line; Unix path bytes and (if gated) non-Unix lossy behavior.

### Search (search.rs)
- [x] `search_reader`/`search_file`: select `is_match(text) != invert` (invert here, not in regex); emit via output; classification: file/open/sniff/read errors vs writer failures.
- [x] Binary behavior per Stage 0: no raw line dump; one report if any selected; counts as match; error handling per decision.
- [x] Stats sufficient for exit codes now (`selected_any`), without building count/list yet.
- [x] Tests with in-memory readers/writers: selection, invert incl. empty file → no selection, invalid-UTF-8 file still searched past bad bytes (matches after `\xff` found), mid-file read error after a match → Err with output already written, binary file emits no raw bytes, output error propagates distinctly.

### Runner and CLI (run.rs, main.rs)
- [x] run(): compile matcher first (pattern failure aborts before any output/walk); decide prefix once; BufWriter stdout; per-file errors → stderr diagnostic + record + continue; output error → stop; aggregate report; flush and treat flush errors as output errors; stderr failure handled per contract.
- [ ] stdin operand per Stage 0, if kept: read stdin as bytes through the same path with its documented label/prefix.
- [x] Binary wiring (`main.rs` + `cli.rs`, grown during usage-error work): clap derive Args only (`-e`, `-F`, `-i`, `-v`, `-n`, PATH...), map to RunConfig, render usage errors per contract, lock streams, BufWriter stdout, call run, FatalError → stderr + 2, report → ExitCode. No matching/walking/formatting; no process::exit elsewhere; clap stays out of the library.
- [x] Library tests with failing writers: broken pipe stops quietly and maps per Stage 0; non-broken-pipe output error stops traversal and exits 2; error-after-match still yields 2; aggregation across multiple named files including one unreadable.
- [x] Integration tests (assert_cmd + tempfile): match/no-match → 0/1; invalid regex and missing path → 2; mixed match + unreadable file → matches printed, exit 2; `-v` incl. empty-file case → 1; single-file `-n` prints `LINE:TEXT` without path; multiple named files prefix `PATH:...`; invalid-UTF-8 file matched through bad bytes; final line without newline; diagnostics on stderr not stdout.
- [x] Regression fixture `b"ok\nbad:\xff\xfe\nafter\n"`: later valid lines still searched/printed; exact behavior asserted.
- [x] `--help` states regex syntax limits (no backrefs/look-around), skip list is Stage 2 (don’t claim it yet), and exit codes; help/version pass through clap (stdout, exit 0) and help’s Usage line is the static one.

### Diagnostics (surfaced and pinned while hardening the slice)
- [x] Pattern compile errors: exactly one physical stderr line, exit 2 before any file/output: `minigrep: invalid pattern "PATTERN": REASON`. PATTERN is the supplied pattern (`-F`: original), 48-scalar escaped excerpt + `…`; REASON strips the regex crate’s multi-line rendering (Syntax → text after final `error:` line, else trimmed Display), sanitized, ≤160 scalars; crate banner/caret/pattern echo never printed; source `regex::Error` preserved. Tests assert exact bytes for `(` and `foo(`, substrings elsewhere.
- [x] File errors: `minigrep: PATH: REASON`, one line, exit behavior unchanged; kind (open/sniff/read/directory) typed but never printed; one trailing ` (os error N)` stripped in Display (source preserved incl. tail); directory operand synthesizes exactly `Is a directory` (platform-independent); traversal errors (Stage 2) must adopt the rule. Covered by CLI exact-byte (Unix `No such file or directory`), mixed match+error, symlink-directory, and unit Display/source tests; real permission-denied smoke (uid 1000) → `Permission denied`.
- [x] Usage errors: exactly two stderr lines — `minigrep: REASON` then static `Usage: minigrep [OPTIONS] [-e] PATTERN PATH...` — exit 2, stdout empty; never clap’s `error:` block/tips/derived `<ARGS>...` usage/help line. Operand validation is ours: `missing PATTERN and PATH`, `missing PATH` (incl. `-e PATTERN` with no files), `PATTERN must be valid UTF-8`, `'-' …`; clap failures condensed to first non-empty line (`error:` stripped, fallback `invalid arguments`), control chars escaped, ≤160 scalars. Covered exact-byte for the validation cases + prefix/substring for clap reasons, `--` + `-`, non-UTF-8 operand (Unix), help/version stdout+0. Real smoke incl. closed-stderr → exit 2.
- [x] Output errors: non-broken-pipe write/flush failure prints exactly one line `minigrep: REASON` — no `output:` segment, no path — source tail stripped in Display (source preserved); run stops, exit 2; stderr failure while diagnosing still forces 2; broken pipe stays quiet (no line), exit 0 unless a real error already occurred, then 2. Unit exact bytes (`nope`, `flush failed`) + real `/dev/full` flush and mid-run write failures (Unix, device-gated).
- [x] Unterminated final line terminated in output in every mode (formatter appends `\n` only when raw lacks one): single/`-n`/prefixed multi/`-v`/invalid UTF-8/lone-CR final/CRLF-then-unterminated; regression coverage added after a stale-build false alarm (behavior was already correct; user confirmed after rebuild).
- Note (not done): traversal/walk diagnostics don’t exist yet; DESIGN.md requires them to follow these REASON rules when Stage 2 lands.

Stage gate: `cargo test --offline` green on Rust 1.75 (117 tests incl. integration: 66 lib, 9 binary, 41 CLI, 1 skeleton) and `cargo check --offline --all-targets` warning-free; manual smoke `cargo run --offline -- PATTERN FILE` performed for match/no-match, missing file/directory/symlink, permission denied, invalid pattern shapes, usage matrix incl. closed stderr, `/dev/full` output failures, broken-pipe quiet, unterminated final line with/without `-n`. `cargo fmt`/`clippy` are not installed on this machine. DESIGN.md synced. Not a full v1 gate: stdin undecided, recursion absent, Stage 0 Stage-2 items open, Stage 3 partial (see below).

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

- [x] Broken-pipe behavior tested through the real binary (Unix: stdout reader dropped, ~1 MB of matches): no panic/backtrace, stderr empty, exit 0 with no prior error; unit tests cover BP after a prior error → 2, BP with failing stderr, and BP before any selection → 0. Non-Unix untested.
- [x] Output to a pipe (assert_cmd captures) contains no ANSI (none exists) and exact bytes: CRLF preserved, invalid UTF-8 passed through, unterminated final line terminated — verified byte-for-byte (incl. new all-modes regression); real `/dev/full` write/flush failures print the plain one-line diagnostic. Regular-file redirect not separately tested (same `Write` path); non-Unix untested.
- [ ] Edge pass: empty pattern per decision, empty file, only-newlines file, very long line, file vanishing mid-run (best-effort), directory operand that is unreadable, permission-denied file, many operands.
- [x] Error-message review of every implemented surface (2026-12-06, DESIGN.md): pattern, file, output, usage. Shapes: `minigrep: invalid pattern "…": REASON`; `minigrep: PATH: REASON`; `minigrep: REASON`; two-line usage. No Debug dumps; no internal paths beyond the named operand; tests assert shape/substrings and never errno. Traversal/walk diagnostics don’t exist yet (Stage 2 must adopt the rule); Windows wording untested.
- [ ] `cargo test --offline`, `cargo clippy` if available offline (else note), `cargo fmt --check` if available; fix warnings; verify Rust 1.75 build from clean target.
- [ ] README: install/build offline, usage examples, regex limits, skip-list contract with examples, binary behavior, exit codes, prefix rule, platform notes.
- [ ] DESIGN.md/FEATURES.md final sync: mark v1 behavior as built (separate checkboxes here), move any behavior change through design amendment first.
- [ ] Tag/release decision with owner (no tagging/pushing without approval).

## Stage 4 — selection and output modes (later)

Design gate: amend DESIGN.md for each mode’s exact output, interaction with `-v`/binary/errors, and exit codes; FileStats likely grows counts.

- [ ] `-w` word match: define word semantics on bytes/Unicode (regex `\b` is Unicode-aware; pattern edges that aren’t word chars make naive wrapping wrong); tests incl. Unicode words and invalid bytes.
- [ ] `-x` whole-line match: selection becomes “entire line text matches”; interaction with `-F`, `-i`, CRLF stripping; tests.
- [ ] `-c`/`--count`: per-file selected-line counts; exact output (`PATH:N` vs `N` single-file), zero-count files printed or not (grep prints 0), exit 0/1 by selection not count printing, errors still 2, binary interaction (count lines vs report once), `-v` counts selected non-matching lines.
- [ ] `-l`/`--files-with-matches`: print each file with ≥1 selection once, no line content; ordering, prefix rule interaction (paths always), binary files, errors still print diagnostics + exit 2, exit 0 if any listed else 1.
- [ ] Consider `-L`/files-without-match and `-q` quiet only as separate amendments if actually wanted; not currently planned.
- [ ] Output-mode enum in config/output rather than boolean creep; tests for mode × prefix × `-n` × binary × error combinations.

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

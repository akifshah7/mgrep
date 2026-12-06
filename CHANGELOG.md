# Changelog

All notable changes to minigrep are documented here. Format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/); this project does not
yet make releases, so changes accumulate under Unreleased. The design contract is
DESIGN.md; staged work is FEATURES.md.

## [Unreleased]

### Today’s work (2026-12-06)

One session arc: Stage 1 explicit-file slice built from the skeleton, then owner-driven
hardening of everything that slice prints. All of it is unreleased and uncommitted.

- Implemented the slice per the settled Stage 1 decisions: real `regex::bytes` matching
  (`-F`/`-i`/`-v`/`-n`/`-e`), byte lines with CRLF semantics, binary policy, prefix rule,
  exit-code aggregation, broken-pipe mapping, duplicates/symlinks. Details under Added/Changed below.
- Pattern diagnostics collapsed from clap/regex multi-line blocks to one `minigrep: invalid pattern
  "…": REASON` line (contract in DESIGN.md).
- File diagnostics collapsed to plain-reason `minigrep: PATH: REASON` (no `open:` kind segment, no
  `(os error N)` tail; directory operands print `Is a directory`).
- Usage mistakes collapsed from clap’s `error:` block to two lines (`minigrep: REASON` + static
  `Usage:` line); operand validation moved into the binary (`cli.rs`); `--help`/`--version` unchanged.
- Output diagnostics unified with files: non-broken-pipe write/flush failure is one plain
  `minigrep: REASON` line; broken pipe stays quiet.
- Final-line newline report turned out to be a stale local build, not a bug: the formatter already
  appends `\n` when a selected line lacks one. No behavior changed; regression coverage added for
  `-n`/prefix/`-v`/invalid-UTF-8/lone-CR/CRLF-then-unterminated final lines.
- Verification: `cargo test --offline` 117 passed (66 lib, 9 binary, 41 CLI, 1 skeleton);
  `cargo check --offline --all-targets` warning-free; manual smoke (match/no-match, missing
  file/directory/symlink, permission denied, bad-pattern shapes, usage matrix incl. closed stderr,
  `/dev/full` output failures, quiet broken pipe, unterminated final line). `cargo fmt`/`clippy`
  unavailable; non-Unix untested; Stage 2 traversal not started and must adopt the diagnostics rules.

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
- Stage 1 explicit-file slice (no recursion): `run(config, stdout, stderr)` searches
  named files in CLI order and returns `RunReport` (`exit_code()`: 2 any error incl.
  stderr failure and non-broken-pipe output, else 0 if any selection/report, else 1).
  `-F`/`-i`/`-v`/`-n`/`-e` clap CLI; byte-oriented Unicode-mode `regex::bytes` matching;
  CRLF-safe line splitting with raw output preserved and missing final newlines terminated;
  exact 8192-byte NUL sniff chained without byte loss; binary files scanned to EOF then one
  `PATH: binary file matches` report if any line selected (read error suppresses that file’s
  report, exit 2); owner-confirmed prefix rule (multiple operands or any directory operand →
  `PATH:` prefix decided up front; single file none, `-n` is `LINE:TEXT`); diagnostics
  `minigrep: PATH: …` on stderr with per-file errors continuing the run; output errors stop it.
- tests/cli.rs: assert_cmd integration coverage for exit codes, exact stdout bytes,
  stderr diagnostics, CRLF/invalid-UTF-8 fidelity, binary reports, duplicates, `-e`,
  directory operands, and a Unix broken-pipe smoke test; unit tests beside each module.

### Changed
- Output-error diagnostics now follow the same plain-reason rule: a non-broken-pipe stdout
  write/flush failure prints exactly one line `minigrep: REASON` — no `output:` category segment,
  no path, source tail stripped in Display (source preserved). Broken pipe remains quiet and is
  not diagnosed; exit mapping unchanged.
- Usage errors are now two physical stderr lines — `minigrep: REASON` then the single static
  line `Usage: minigrep [OPTIONS] [-e] PATTERN PATH...` — exit 2, stdout empty, replacing clap’s
  multi-line `error:` block (tips, `Usage: minigrep ... <ARGS>...`, and `For more information,
  try '--help'.` are gone). Operand validation is ours so reasons say what is missing: `missing
  PATTERN and PATH`, `missing PATH` (incl. `-e PATTERN` with no files), `PATTERN must be valid
  UTF-8`, `'-' …`. Clap parse failures keep clap’s reason condensed to its first line (kind not
  printed; tips/usage dropped). `--help`/`--version` unchanged (stdout, exit 0) but help’s usage
  line now matches the static one. Rendering failures still exit 2. Argument wiring moved to
  binary-side `cli.rs`.
- File diagnostics are now plain-reason, grep-style: `minigrep: PATH: REASON`, one line,
  exit behavior unchanged. The open/sniff/read/directory kind stays typed internally but is
  no longer printed; one trailing ` (os error N)` suffix is stripped from the source’s Display
  (`No such file or directory (os error 2)` → `No such file or directory`). A directory operand
  synthesizes exactly `Is a directory` on every platform (Unix open succeeds on directories).
  Source errors are preserved unchanged; only Display strips. Stage 2 traversal errors must adopt the rule.
- Pattern compile errors are now one physical stderr line: `minigrep: invalid pattern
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
  are a per-file error, never recursed. Duplicate operands searched twice.
- README.md now documents the explicit-file slice contract instead of the pre-design state.

### Notes
- These are Stage 1 implementation decisions recorded at the owner’s request, not a broader
  ratification of every proposal in DESIGN.md. Skip-list escape hatches and Windows hidden
  behavior remain open and gate Stage 2; stdin is undecided and `-` is rejected for now;
  predicates remains a dev-dependency pending that decision.
- Directory operands are a per-file error (exit 2) in this slice; recursion/skip list is Stage 2.

# Changelog

All notable changes to minigrep are documented here. Format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/); this project does not
yet make releases, so changes accumulate under Unreleased. The design contract is
DESIGN.md; staged work is FEATURES.md.

## [Unreleased]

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
  matcher/input/output/search (Stage 1) and walk (Stage 2) modules. main.rs still
  only prints `minigrep`. No search behavior.
- tests/skeleton.rs: one integration test proving the skeleton links and the
  designed shapes construct; passes with `cargo test --offline` on Rust 1.75.

### Changed
- Cargo.toml: removed `ignore`, `anyhow`, and `termcolor`; direct dependencies are
  now clap (derive), regex, walkdir. Kept dev-dependencies assert_cmd,
  predicates (Stage 0 still decides whether it stays direct), and tempfile
  (`~3.10`). Cargo.lock updated offline from cached crates.

### Notes
- Broken-pipe behavior is decided only as “stop quietly”; the exact exit mapping
  (proposed: 0 unless a real error already occurred, then 2) is still an open
  Stage 0 question.
- README.md still describes the pre-design state (“crates … are ones I am
  considering”) and has not been updated.

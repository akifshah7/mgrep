use minigrep::{PrefixMode, OutputMode, PatternSpec, RunConfig, RunReport, SearchConfig, WalkConfig};
use std::path::PathBuf;

#[test]
fn library_skeleton_exposes_designed_shapes() {
    let config = RunConfig {
        pattern: PatternSpec {
            pattern: "needle".to_string(),
            fixed: false,
            ignore_case: false,
        },
        search: SearchConfig { invert: false },
        walk: WalkConfig {
            skip_hidden: true,
            skip_target: true,
        },
        line_numbers: false,
        prefix: PrefixMode::Auto,
        output: OutputMode::Lines,
        roots: vec![PathBuf::from("haystack.txt")],
    };
    let report = RunReport::default();

    assert_eq!(config.roots, [PathBuf::from("haystack.txt")]);
    assert!(!report.matched_any);
    assert!(!report.had_error);
    assert!(report.output_error.is_none());
}

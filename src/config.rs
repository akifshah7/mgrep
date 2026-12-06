//! Plain configuration structs; no clap, walkdir, or writers.

use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatternSpec {
    pub pattern: String,
    pub fixed: bool,
    pub ignore_case: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchConfig {
    pub invert: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WalkConfig {
    pub skip_hidden: bool,
    pub skip_target: bool,
}

/// How a search reports what it selected. This changes reporting only; selection
/// (`is_match != invert`, per line) is identical in every mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OutputMode {
    /// Print each selected line (lines mode); binary sources report once at EOF.
    #[default]
    Lines,
    /// After a source reaches clean EOF, print one line per input reporting how
    /// many lines were selected: `N`, or `NAME:N` under the prefix rule. No line
    /// bytes and no binary report are printed; `-n` is ignored. A source that
    /// fails emits no count. Zero counts are printed on a clean EOF.
    Count,
    /// Print just the name of each operand that selects at least one line, once per
    /// operand, then stop reading that input. Always names the source (no prefix
    /// rule, no decoration); `-n` is ignored. No sniff/binary policy. An input that
    /// fails before any selection prints no name. See DESIGN.md “List mode”.
    FilesWithMatches,
}

/// Whether lines/count output prefixes each line/count with the source name.
/// Auto applies the design prefix rule (more than one effective operand, or any
/// directory operand ⇒ prefix); the overrides force it on or off regardless of
/// operands. List mode ignores this and always prints just the name. The binary
/// report and diagnostics always name the source regardless. See DESIGN.md
/// “Prefix overrides”.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PrefixMode {
    /// Design prefix rule, decided up front from the effective operands.
    #[default]
    Auto,
    /// `-H`/`--with-filename`: prefix even a single file or stdin operand.
    WithFilename,
    /// `-h`/`--no-filename`: never prefix, even with multiple/directory operands.
    NoFilename,
}

/// One search invocation.
///
/// `roots` are the PATH operands in order. The operand `-` is standard input,
/// not a file; an empty `roots` is the omitted-PATH case and means one implicit
/// stdin operand. Repeated `-` operands share the single stdin stream passed to
/// [`crate::run`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunConfig {
    pub pattern: PatternSpec,
    pub search: SearchConfig,
    pub walk: WalkConfig,
    /// Print line numbers in lines mode. Ignored in count/list modes.
    pub line_numbers: bool,
    /// Force prefixes on/off in lines/count modes, or apply the design Prefix rule.
    pub prefix: PrefixMode,
    /// Lines (default), per-input counts, or names of inputs with a selection.
    pub output: OutputMode,
    pub roots: Vec<PathBuf>,
}

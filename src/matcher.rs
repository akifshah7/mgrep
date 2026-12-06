//! Byte-oriented regex construction and matching.

use regex::bytes::{Regex, RegexBuilder};

use crate::config::PatternSpec;
use crate::error::PatternError;

/// One compiled pattern, reused unchanged for every file and line.
pub(crate) struct Matcher {
    regex: Regex,
}

impl Matcher {
    pub(crate) fn new(spec: &PatternSpec) -> Result<Self, PatternError> {
        let pattern = if spec.fixed {
            regex::escape(&spec.pattern)
        } else {
            spec.pattern.clone()
        };
        let regex = RegexBuilder::new(&pattern)
            .unicode(true)
            .case_insensitive(spec.ignore_case)
            .build()
            .map_err(|source| PatternError {
                pattern: spec.pattern.clone(),
                source,
                fixed: spec.fixed,
            })?;
        Ok(Self { regex })
    }

    pub(crate) fn is_match(&self, text: &[u8]) -> bool {
        self.regex.is_match(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matcher(pattern: &str, fixed: bool, ignore_case: bool) -> Matcher {
        Matcher::new(&PatternSpec {
            pattern: pattern.into(),
            fixed,
            ignore_case,
        })
        .unwrap()
    }

    #[test]
    fn fixed_string_treats_metacharacters_literally() {
        let m = matcher("a.c+", true, false);
        assert!(m.is_match(b"xxa.c+yy"));
        assert!(!m.is_match(b"abc"));
        let regex = matcher("a.c+", false, false);
        assert!(regex.is_match(b"abc"));
    }

    #[test]
    fn case_insensitive_is_unicode_aware() {
        let m = matcher("äpfel", false, true);
        assert!(m.is_match("ÄPFEL".as_bytes()));
        let sensitive = matcher("äpfel", false, false);
        assert!(!sensitive.is_match("ÄPFEL".as_bytes()));
    }

    #[test]
    fn invalid_pattern_is_typed_error() {
        let result = Matcher::new(&PatternSpec {
            pattern: "(".into(),
            fixed: false,
            ignore_case: false,
        });
        assert!(result.is_err());
    }

    #[test]
    fn unicode_classes_apply_to_valid_utf8() {
        let m = matcher(r"^\w+$", false, false);
        assert!(m.is_match("é日".as_bytes()));
    }

    #[test]
    fn invalid_bytes_are_not_matched_by_dot_or_classes() {
        let dot = matcher("^.$", false, false);
        assert!(!dot.is_match(&[0xff]));
        let class = matcher(r"^\w$", false, false);
        assert!(!class.is_match(&[0xff]));
        let literal = matcher("a", false, false);
        assert!(literal.is_match(&[0xff, b'a', 0xfe]));
    }

    #[test]
    fn empty_pattern_matches_every_line() {
        let m = matcher("", false, false);
        assert!(m.is_match(b""));
        assert!(m.is_match(b"anything"));
        assert!(m.is_match(&[0xff]));
    }
}

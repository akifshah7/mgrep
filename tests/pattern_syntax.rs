//! Real-binary coverage for DESIGN.md, “Pattern syntax contract”.
//! Every selection expectation is exact `-n` stdout for a single implicit stdin
//! operand: `LINE:RAW`, where RAW is the original line bytes and a missing final
//! newline is terminated. This is deliberately independent of the implementation’s
//! matcher: the table states which input lines must be selected.

use std::fs;

use tempfile::TempDir;

struct Sel {
    name: &'static str,
    extra: &'static [&'static str],
    pattern: &'static str,
    input: &'static [u8],
    selected: &'static [u64],
}

fn sel(
    name: &'static str,
    extra: &'static [&'static str],
    pattern: &'static str,
    input: &'static [u8],
    selected: &'static [u64],
) -> Sel {
    Sel { name, extra, pattern, input, selected }
}

fn run_stdin(args: &[&str], input: &[u8]) -> std::process::Output {
    assert_cmd::cargo::cargo_bin_cmd!("minigrep")
        .args(args)
        .write_stdin(input.to_vec())
        .assert()
        .get_output()
        .clone()
}

fn lines(input: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut start = 0;
    for (i, b) in input.iter().enumerate() {
        if *b == b'\n' {
            out.push(&input[start..=i]);
            start = i + 1;
        }
    }
    if start < input.len() {
        out.push(&input[start..]);
    }
    out
}

fn expected_stdout(input: &[u8], selected: &[u64]) -> Vec<u8> {
    let ls = lines(input);
    let mut out = Vec::new();
    for n in selected {
        let raw = ls[(*n - 1) as usize];
        out.extend(n.to_string().as_bytes());
        out.push(b':');
        out.extend(raw);
        if !raw.ends_with(b"\n") {
            out.push(b'\n');
        }
    }
    out
}

fn assert_sel(c: &Sel) {
    let mut args = vec!["-n"];
    args.extend_from_slice(c.extra);
    args.push(c.pattern);
    let out = run_stdin(&args, c.input);
    let want = expected_stdout(c.input, c.selected);
    let want_code = if c.selected.is_empty() { 1 } else { 0 };
    assert_eq!(
        out.status.code(),
        Some(want_code),
        "{}: args={args:?} input={:?} stdout={:?} stderr={:?}",
        c.name,
        c.input,
        out.stdout,
        out.stderr
    );
    assert_eq!(
        out.stdout, want,
        "{}: args={args:?} input={:?} stderr={:?}",
        c.name, c.input, out.stderr
    );
    assert_eq!(out.stderr, b"", "{}: args={args:?}", c.name);
}

fn assert_sels(cases: &[Sel]) {
    for c in cases {
        assert_sel(c);
    }
}

#[test]
fn boolean_unanchored_search_and_inversion() {
    let input = b"abc\nbbb\ncab\nno\n\nb\n";
    assert_sels(&[
        // A line is selected iff the regex finds at least one match; it need not match all.
        sel("unanchored finds one match", &[], "b", input, &[1, 2, 3, 6]),
        sel("not a whole-line match unless anchored", &[], "^b$", input, &[6]),
        sel("anchoring start removes earlier context", &[], "^b", input, &[2, 6]),
        sel("anchoring end removes later context", &[], "b$", input, &[2, 3, 6]),
        sel("anchored whole line", &[], "^abc$", input, &[1]),
        // -v inverts the search-layer selection, including empty/nonmatching lines.
        sel("invert selects every nonmatching line", &["-v"], "b", input, &[4, 5]),
        sel("invert of match-everything selects none", &["-v"], "", input, &[]),
        sel("multiple matches still select the line once (lines mode output)",
            &[], "b|c", b"bcb c b\n", &[1]),
        // Groups contribute no output: the formatter receives the whole raw line.
        sel("captures are never printed", &[], "(a)(b)(c)", b"abc\n", &[1]),
        sel("named captures are never printed", &[], "(?P<x>a)(?<y>bc)", b"abc\n", &[1]),
    ]);
}

#[test]
fn anchors_are_per_line() {
    // 1 foo | 2 ' foo' | 3 'foo ' | 4 CRLF | 5 double-CR CRLF |
    // 6 barfoo | 7 foobar | 8 foo<CR>bar | 9 empty
    let input = b"foo\n foo\nfoo \nfoo\r\nfoo\r\r\nbarfoo\nfoobar\nfoo\rbar\n\n";
    assert_sels(&[
        sel("caret per line", &[], "^foo", input, &[1, 3, 4, 5, 7, 8]),
        sel("dollar per line", &[], "foo$", input, &[1, 2, 4, 6]),
        sel("exact per line", &[], "^foo$", input, &[1, 4]),
        sel("A is start of line text", &[], r"\Afoo", input, &[1, 3, 4, 5, 7, 8]),
        sel("z is end of line text", &[], r"foo\z", input, &[1, 2, 4, 6]),
        sel("A...z exact", &[], r"\Afoo\z", input, &[1, 4]),
        sel("multiline flag is redundant", &[], "(?m)^foo$", input, &[1, 4]),
        sel("multiline scoped flag is redundant", &[], "(?m:^foo$)", input, &[1, 4]),
        sel("only one trailing CR is stripped", &[], "^foo\\r$", input, &[5]),
        sel("CR before dollar is ordinary remaining text", &[], "foo\\r$", input, &[5]),
        sel("interior CR is text; foobar also ends in bar", &[], "bar$", input, &[7, 8]),
        sel("interior CR matched by dot", &[], "^foo.bar$", input, &[8]),
        sel("caret-only selects every line incl empty", &[], "^", input, &[1, 2, 3, 4, 5, 6, 7, 8, 9]),
        sel("dollar-only selects every line incl empty", &[], "$", input, &[1, 2, 3, 4, 5, 6, 7, 8, 9]),
        sel("empty-line anchor", &[], "^$", input, &[9]),
    ]);

    // A final unterminated line ending in CR does not get CR stripped.
    let final_cr = b"lastfoo\r";
    assert_sels(&[
        sel("final lone CR defeats dollar", &[], "^lastfoo$", final_cr, &[]),
        sel("final lone CR is matchable text", &[], "^lastfoo\\r$", final_cr, &[1]),
        sel("final lone CR unanchored", &[], "lastfoo\\r$", final_cr, &[1]),
    ]);

    // No pattern sees a neighboring line, even with dot-all; literal newline cannot match.
    let cross = b"a\nb\naXb\n";
    assert_sels(&[
        sel("dot-all cannot cross lines", &[], "(?s)a.b", cross, &[3]),
        sel("literal newline never matches", &[], "a\nb", cross, &[]),
        sel("anchors do not see neighbors", &[], "^b", cross, &[2]),
        sel("dollar does not see neighbors", &[], "a$", cross, &[1]),
    ]);
}

#[test]
fn wildcards_are_unicode_scalars_not_bytes_or_graphemes() {
    // 1 a | 2 composed é | 3 decomposed é | 4 日 | 5 thumb | 6 thumb+skin |
    // 7 combining mark | 8 raw FF | 9 A FE B | 10 a FF b | 11 … | 12 aXb
    let input = b"a\n\xc3\xa9\ne\xcc\x81\n\xe6\x97\xa5\n\xf0\x9f\x91\x8d\n\xf0\x9f\x91\x8d\xf0\x9f\x8f\xbd\n\xcc\x81\n\xff\nA\xfeB\na\xffb\n\xe2\x80\xa6\naXb\n";
    assert_sels(&[
        sel("dot is one scalar", &[], "^.$", input, &[1, 2, 4, 5, 7, 11]),
        sel("dot counts scalars not graphemes", &[], "^..$", input, &[3, 6]),
        sel("dot-star matches valid UTF-8 lines only", &[], "^.*$", input, &[1, 2, 3, 4, 5, 6, 7, 11, 12]),
        sel("dot cannot bridge an invalid sequence", &[], "a.b", input, &[12]),
        sel("composed é is one repetition atom", &[], "^é{1}$", input, &[2]),
        sel("decomposed é is two scalars", &[], "^e\\u{301}$", input, &[3]),
        // A ZWJ grapheme cluster is multiple scalars to dot.
        sel("ZWJ family is not one dot", &[], "^.$", "👨‍👩‍👧‍👦\n".as_bytes(), &[]),
        sel("ZWJ family scalar count", &[], "^.......$", "👨‍👩‍👧‍👦\n".as_bytes(), &[1]),
        // Glob lookalikes are regex: dot is a wildcard, ? quantifies the prior atom.
        sel("foo.txt dot is wildcard", &[], "^foo.txt$", b"foo.txt\nfooXtxt\nfootxt\n", &[1, 2]),
        sel("fixed string makes foo.txt literal", &["-F"], "foo.txt", b"foo.txt\nfooXtxt\n", &[1]),
        sel("question is quantifier not one-char glob", &[], "^ab?c$", b"ac\nabc\nabbc\naXc\n", &[1, 2]),
    ]);

    // Default Unicode-mode classes/dot reject invalid sequences, but ASCII literals match.
    let invalid = b"\xff\xfea\xfe\n\xff\nA\xfeB\n";
    assert_sels(&[
        sel("ASCII literal matches inside invalid bytes", &[], "a", invalid, &[1]),
        sel("dot does not match invalid-only line", &[], "^.$", invalid, &[]),
        sel("dot-star does not match mixed invalid line", &[], "^.*$", invalid, &[]),
        sel("negated class is not a raw-byte escape hatch", &[], "^[^a]+$", invalid, &[]),
    ]);
}

#[test]
fn repetition_and_unicode_atoms() {
    // 1 empty | 2 a | 3 aa | 4 aaa | 5 aaaa | 6 aaaaa | 7 b | 8 ab | 9 aab | 10 aaab | 11 abab
    let input = b"\na\naa\naaa\naaaa\naaaaa\nb\nab\naab\naaab\nabab\n";
    assert_sels(&[
        sel("star includes zero", &[], "^a*$", input, &[1, 2, 3, 4, 5, 6]),
        sel("plus requires one", &[], "^a+$", input, &[2, 3, 4, 5, 6]),
        sel("question is zero or one", &[], "^a?$", input, &[1, 2]),
        sel("exact count", &[], "^a{3}$", input, &[4]),
        sel("bounded range", &[], "^a{2,4}$", input, &[3, 4, 5]),
        sel("open range", &[], "^a{2,}$", input, &[3, 4, 5, 6]),
        sel("zero-zero", &[], "^a{0,0}$", input, &[1]),
        sel("repetition binds to preceding atom", &[], "^ab*$", input, &[2, 8]),
        sel("group repetition", &[], "^(?:ab)+$", input, &[8, 11]),
        sel("group exact repetition", &[], "^(?:ab){2}$", input, &[11]),
        sel("lazy star has same line selection", &[], "^a*?$", input, &[1, 2, 3, 4, 5, 6]),
        sel("lazy plus has same line selection", &[], "^a+?$", input, &[2, 3, 4, 5, 6]),
        sel("lazy bounded range has same line selection", &[], "^a{2,4}?$", input, &[3, 4, 5]),
        sel("unanchored greedy prefix", &[], "^a+", input, &[2, 3, 4, 5, 6, 8, 9, 10, 11]),
        sel("unanchored lazy prefix selects identically", &[], "^a+?", input, &[2, 3, 4, 5, 6, 8, 9, 10, 11]),
    ]);

    // 1 éé | 2 ééé | 3 日日 | 4 é日 | 5 decomposed é twice
    let unicode = b"\xc3\xa9\xc3\xa9\n\xc3\xa9\xc3\xa9\xc3\xa9\n\xe6\x97\xa5\xe6\x97\xa5\n\xc3\xa9\xe6\x97\xa5\ne\xcc\x81e\xcc\x81\n";
    assert_sels(&[
        sel("Unicode literal repetition", &[], "^é{2}$", unicode, &[1]),
        sel("group Unicode alternation repetition", &[], "^(?:é|日){2}$", unicode, &[1, 3, 4]),
        sel("decomposed sequence is not composed-é repetition", &[], "^é{2}$", unicode, &[1]),
    ]);
}

#[test]
fn classes_unicode_posix_and_invalid_bytes() {
    // 1 a | 2 A | 3 é | 4 É | 5 日 | 6 ٣ | 7 Ⅳ | 8 _ | 9 - | 10 SP | 11 TAB |
    // 12 NBSP | 13 EM SP | 14 ς | 15 Σ | 16 ﬁ (U+FB01) | 17 raw FF | 18 A FE B | 19 3
    let input = b"a\nA\n\xc3\xa9\n\xc3\x89\n\xe6\x97\xa5\n\xd9\xa3\n\xe2\x85\xa3\n_\n-\n \n\t\n\xc2\xa0\n\xe2\x80\x83\n\xcf\x82\n\xce\xa3\n\xef\xac\x81\n\xff\nA\xfeB\n3\n";
    assert_sels(&[
        sel("literal class", &[], "^[abc]$", input, &[1]),
        sel("negated class excludes invalid lines", &[], "^[^abc]$", input,
            &[2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 19]),
        sel("ASCII scalar range", &[], "^[a-c]$", input, &[1]),
        // é=U+00E9 through 日=U+65E5: includes ٣, Ⅳ, EM space, Greek; excludes É(00C9), NBSP(00A0), _, -
        sel("Unicode scalar range spans intermediate scalars", &[], "^[é-日]$", input, &[3, 5, 6, 7, 13, 14, 15]),
        sel("d is Unicode decimal digits not all numerics", &[], r"^\d$", input, &[6, 19]),
        sel("D is Unicode complement and rejects invalid", &[], r"^\D$", input,
            &[1, 2, 3, 4, 5, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]),
        sel("w is Unicode-aware", &[], r"^\w$", input,
            &[1, 2, 3, 4, 5, 6, 7, 8, 14, 15, 16, 19]),
        sel("W is Unicode complement and rejects invalid", &[], r"^\W$", input, &[9, 10, 11, 12, 13]),
        sel("s includes Unicode whitespace", &[], r"^\s$", input, &[10, 11, 12, 13]),
        sel("S is Unicode complement and rejects invalid", &[], r"^\S$", input,
            &[1, 2, 3, 4, 5, 6, 7, 8, 9, 14, 15, 16, 19]),
        sel("Unicode property", &[], r"^\p{Alphabetic}$", input, &[1, 2, 3, 4, 5, 7, 14, 15, 16]),
        sel("negated Unicode property", &[], r"^\P{Alphabetic}$", input, &[6, 8, 9, 10, 11, 12, 13, 19]),
        sel("Number property includes Nl", &[], r"^\p{Number}$", input, &[6, 7, 19]),
        sel("POSIX alpha is ASCII", &[], "^[[:alpha:]]$", input, &[1, 2]),
        sel("POSIX digit is ASCII", &[], "^[[:digit:]]$", input, &[19]),
        sel("POSIX space is ASCII", &[], "^[[:space:]]$", input, &[10, 11]),
        sel("POSIX alnum is ASCII", &[], "^[[:alnum:]]$", input, &[1, 2, 19]),
        sel("POSIX upper is ASCII", &[], "^[[:upper:]]$", input, &[2]),
        sel("POSIX lower is ASCII", &[], "^[[:lower:]]$", input, &[1]),
        sel("POSIX xdigit is ASCII", &[], "^[[:xdigit:]]$", input, &[1, 2, 19]),
        sel("POSIX word is ASCII", &[], "^[[:word:]]$", input, &[1, 2, 8, 19]),
        sel("POSIX punct is ASCII", &[], "^[[:punct:]]$", input, &[8, 9]),
        sel("POSIX blank is ASCII", &[], "^[[:blank:]]$", input, &[10, 11]),
        sel("POSIX cntrl is ASCII", &[], "^[[:cntrl:]]$", input, &[11]),
        sel("POSIX graph is ASCII", &[], "^[[:graph:]]$", input, &[1, 2, 8, 9, 19]),
        sel("POSIX print is ASCII", &[], "^[[:print:]]$", input, &[1, 2, 8, 9, 10, 19]),
        sel("POSIX ascii is ASCII", &[], "^[[:ascii:]]$", input, &[1, 2, 8, 9, 10, 11, 19]),
        sel("hex escape is scalar not raw byte", &[], "^[\\xFF]$", b"\xff\n\xc3\xbf\n", &[2]),
    ]);
}

#[test]
fn word_boundaries_are_unicode_aware_on_valid_utf8() {
    // 1 foo | 2 food | 3 foo_ | 4 é | 5 éx | 6 xé | 7 日 | 8 日x | 9 x日 | 10 ٣ | 11 ٣٣ | 12 _٣
    let input = "foo\nfood\nfoo_\né\néx\nxé\n日\n日x\nx日\n٣\n٣٣\n_٣\n".as_bytes();
    assert_sels(&[
        sel("ASCII boundaries", &[], r"\bfoo\b", input, &[1]),
        sel("accented letter boundary", &[], r"\bé\b", input, &[4]),
        sel("CJK boundary", &[], r"\b日\b", input, &[7]),
        sel("Arabic digit boundary", &[], r"\b٣\b", input, &[10]),
    ]);
}

#[test]
fn alternation_precedence_and_empty_alternatives() {
    // 1 cat | 2 dog | 3 bird | 4 catdog | 5 xcat | 6 dogx | 7 catx | 8 xdog | 9 CAT | 10 empty | 11 cat dog cat
    let input = b"cat\ndog\nbird\ncatdog\nxcat\ndogx\ncatx\nxdog\nCAT\n\ncat dog cat\n";
    assert_sels(&[
        sel("plain alternation finds either", &[], "cat|dog", input, &[1, 2, 4, 5, 6, 7, 8, 11]),
        sel("bar is lowest precedence", &[], "^cat|dog$", input, &[1, 2, 4, 7, 8, 11]),
        sel("capturing group bounds alternation", &[], "^(cat|dog)$", input, &[1, 2]),
        sel("noncapturing group bounds alternation", &[], "^(?:cat|dog)$", input, &[1, 2]),
        sel("trailing empty alternative matches all", &[], "cat|dog|", input, &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]),
        sel("leading empty alternative matches all", &[], "|cat", input, &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]),
        sel("double bar empty alternative matches all", &[], "cat||dog", input, &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]),
        sel("anchored empty alternative is whole-line only", &[], "^(cat|dog|)$", input, &[1, 2, 10]),
        sel("fixed string treats bar literally", &["-F"], "cat|dog", input, &[]),
        sel("fixed string literal bar line", &["-F"], "cat|dog", b"cat|dog\ncatdog\n", &[1]),
    ]);
}

#[test]
fn groups_structure_selection_only() {
    // 1 cat | 2 cats | 3 dog | 4 dogs | 5 catdog | 6 literal (cat|dog) | 7 empty | 8 AA | 9 CAT
    let input = b"cat\ncats\ndog\ndogs\ncatdog\n(cat|dog)\n\nAA\nCAT\n";
    assert_sels(&[
        sel("capturing group scopes alternation and optional", &[], "^(cat|dog)s?$", input, &[1, 2, 3, 4]),
        sel("noncapturing group", &[], "^(?:cat|dog)s?$", input, &[1, 2, 3, 4]),
        sel("nested groups", &[], "^((cat|dog)s?)$", input, &[1, 2, 3, 4]),
        sel("named group P", &[], "^(?P<animal>cat|dog)s?$", input, &[1, 2, 3, 4]),
        sel("named group angle", &[], "^(?<animal>cat|dog)s?$", input, &[1, 2, 3, 4]),
        sel("empty group matches empty text everywhere", &[], "()", input, &[1, 2, 3, 4, 5, 6, 7, 8, 9]),
        sel("anchored empty group only empty line", &[], "^()$", input, &[7]),
        sel("anchored empty noncapturing group", &[], "^(?:)$", input, &[7]),
        sel("groups do not implicitly anchor", &[], "(cat|dog)", input, &[1, 2, 3, 4, 5, 6]),
        sel("fixed string literalizes groups", &["-F"], "(cat|dog)", input, &[6]),
    ]);
}

#[test]
fn inline_flags_are_user_overrides_with_crate_scoping() {
    // 1 cat | 2 CAT | 3 catdog | 4 CATDOG | 5 catDOG
    let input = b"cat\nCAT\ncatdog\nCATDOG\ncatDOG\n";
    assert_sels(&[
        sel("i flag enables fold without -i", &[], "(?i)^cat$", input, &[1, 2]),
        sel("scoped i flag", &[], "^(?i:cat)$", input, &[1, 2]),
        sel("i flag applies to remainder", &[], "^(?i)cat$", input, &[1, 2]),
        sel("-i defeated by inline -i flag", &["-i"], "(?-i)^cat$", input, &[1]),
        sel("scoped -i defeats outer -i", &["-i"], "^((?-i)cat)$", input, &[1]),
        sel("scoped i folds only its group", &[], "^(?i:cat)dog$", input, &[3]),
        sel("outer -i plus scoped i folds rest too", &["-i"], "^(?i:cat)dog$", input, &[3, 4, 5]),
        sel("verbose flag is accepted crate syntax", &[], "^(?x) c a t $", input, &[1]),
    ]);

    // Default Unicode vs user opt-out: raw invalid bytes and raw-byte hex classes.
    // 1 raw FF | 2 A | 3 é (2 bytes) | 4 ÿ U+00FF (C3 BF)
    let invalid = b"\xff\nA\n\xc3\xa9\n\xc3\xbf\n";
    assert_sels(&[
        sel("default Unicode dot", &[], "^.$", invalid, &[2, 3, 4]),
        sel("u flag keeps Unicode default", &[], "(?u)^.$", invalid, &[2, 3, 4]),
        sel("-u opts whole pattern out", &[], "(?-u)^.$", invalid, &[1, 2]),
        sel("scoped -u opts only its group", &[], "^(?-u:.)$", invalid, &[1, 2]),
        sel("Unicode hex class is scalar", &[], "^[\\xFF]$", invalid, &[4]),
        sel("-u hex class is raw byte", &[], "(?-u)^[\\xFF]$", invalid, &[1]),
        sel("scoped -u hex class is raw byte", &[], "^(?-u:[\\xFF])$", invalid, &[1]),
        sel("-u dot permits invalid but is byte-oriented", &[], "(?-u)^.*$", invalid, &[1, 2, 3, 4]),
    ]);

    // -F literalizes flags instead of interpreting them as overrides.
    let literal_flags = b"(?-u)\n(?i)cat\n\xff\ncat\nCAT\n";
    assert_sels(&[
        sel("fixed literalizes -u", &["-F"], "(?-u)", literal_flags, &[1]),
        sel("fixed literalizes i", &["-F"], "(?i)cat", literal_flags, &[2]),
        sel("fixed literalizes scoped i", &["-F"], "(?i:cat)", b"(?i:cat)\ncat\n", &[1]),
    ]);
}

#[test]
fn minus_i_is_simple_fold_not_full_caseless() {
    // 1 ÄPFEL | 2 äpfel | 3 s | 4 S | 5 ſ | 6 STRASSE | 7 Straße | 8 FI | 9 ﬁ (U+FB01) |
    // 10 Σ | 11 ς | 12 σ
    let input = b"\xc3\x84PFEL\n\xc3\xa4pfel\ns\nS\n\xc5\xbf\nSTRASSE\nStra\xc3\x9fe\nFI\n\xef\xac\x81\n\xce\xa3\n\xcf\x82\n\xcf\x83\n";
    assert_sels(&[
        sel("case-sensitive default", &[], "äpfel", input, &[2]),
        sel("Unicode simple fold uppercase", &["-i"], "äpfel", input, &[1, 2]),
        sel("long s is case-sensitive distinct", &[], "^ſ$", input, &[5]),
        sel("long s folds with s", &["-i"], "^ſ$", input, &[3, 4, 5]),
        sel("s folds with long s", &["-i"], "^s$", input, &[3, 4, 5]),
        sel("sharp s does not full-fold to ss", &["-i"], "straße", input, &[7]),
        sel("ligature does not full-fold to fi", &["-i"], "ﬁ", input, &[9]),
        sel("Greek sigma forms fold", &["-i"], "^[σ]$", input, &[10, 11, 12]),
        sel("class fold is simple not full", &["-i"], "^[ﬁ]$", input, &[9]),
    ]);
}

#[test]
fn empty_pattern_and_empty_alternatives() {
    let input = b"\xff\n\nA\n";
    assert_sels(&[
        sel("empty matches every line incl invalid", &[], "", input, &[1, 2, 3]),
        sel("empty invert selects none", &["-v"], "", input, &[]),
        sel("empty anchored impossible mismatch", &[], "^$", input, &[2]),
    ]);
    // Empty alternative has the same match-everywhere behavior, including invalid bytes.
    assert_sel(&sel("empty alternative matches invalid lines", &[], "a|", input, &[1, 2, 3]));
    assert_sel(&sel("empty alternative invert selects none", &["-v"], "a|", input, &[]));
}

/// One compiled regex, including user inline flags, is applied unchanged to every
/// real file operand and to stdin—never switched per source.
#[test]
fn inline_flag_override_is_uniform_across_file_operands_and_stdin() {
    let dir = TempDir::new().unwrap();
    let f1 = dir.path().join("one.txt");
    let f2 = dir.path().join("two.txt");
    fs::write(&f1, b"\xff\nA\ncat\nCAT\n").unwrap();
    fs::write(&f2, b"\xff\nA\ncat\nCAT\n").unwrap();

    // Default Unicode: raw FF line is not selected in either file.
    let out = assert_cmd::cargo::cargo_bin_cmd!("minigrep")
        .args(["-n", "^.$"])
        .arg(&f1)
        .arg(&f2)
        .assert()
        .get_output()
        .clone();
    let mut want = Vec::new();
    for f in [&f1, &f2] {
        for (n, raw) in [(2usize, &b"A\n"[..])] {
            want.extend(format!("{}:{}:", f.display(), n).into_bytes());
            want.extend(raw);
        }
    }
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, want);
    assert_eq!(out.stderr, b"");

    // User -u: the same regex now selects raw FF in both files, with prefixes.
    let out = assert_cmd::cargo::cargo_bin_cmd!("minigrep")
        .args(["-n", "(?-u)^.$"])
        .arg(&f1)
        .arg(&f2)
        .write_stdin(b"\xff\nA\n".to_vec()) // ignored: no '-' operand
        .assert()
        .get_output()
        .clone();
    let mut want = Vec::new();
    for f in [&f1, &f2] {
        for (n, raw) in [(1usize, &b"\xff\n"[..]), (2, &b"A\n"[..])] {
            want.extend(format!("{}:{}:", f.display(), n).into_bytes());
            want.extend(raw);
        }
    }
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, want);
    assert_eq!(out.stderr, b"");

    // Heterogeneous inputs catch a per-file sniff/switch: one file is only invalid
    // bytes, the other only valid UTF-8. The one regex must not change between them.
    let bad = dir.path().join("bad-only.txt");
    let good = dir.path().join("good-only.txt");
    fs::write(&bad, b"\xff\n").unwrap();
    fs::write(&good, b"A\n\xc3\xa9\n").unwrap();
    for (pattern, bad_lines, good_lines) in [
        // Default Unicode: invalid-only file selects nothing, valid file selects both.
        ("^.$", &[][..], &[1usize, 2][..]),
        // User -u: invalid FF is one byte; é is two and no longer one dot.
        ("(?-u)^.$", &[1usize][..], &[1usize][..]),
    ] {
        let out = assert_cmd::cargo::cargo_bin_cmd!("minigrep")
            .arg("-n")
            .arg(pattern)
            .arg(&bad)
            .arg(&good)
            .assert().get_output().clone();
        let mut want = Vec::new();
        for n in bad_lines {
            want.extend(format!("{}:{}:", bad.display(), n).into_bytes());
            want.extend(b"\xff\n");
        }
        for n in good_lines {
            want.extend(format!("{}:{}:", good.display(), n).into_bytes());
            want.extend(if *n == 1 { &b"A\n"[..] } else { &b"\xc3\xa9\n"[..] });
        }
        assert_eq!(out.stdout, want, "pattern {pattern}: stdout");
        assert_eq!(out.stderr, b"", "pattern {pattern}: stderr");
        assert_eq!(out.status.code(), Some(0), "pattern {pattern}");
    }
    // Order swap must not matter either: good first, bad second.
    let out = assert_cmd::cargo::cargo_bin_cmd!("minigrep")
        .arg("-n")
        .arg("^.$")
        .arg(&good)
        .arg(&bad)
        .assert().get_output().clone();
    let mut want = Vec::new();
    for (n, raw) in [(1usize, &b"A\n"[..]), (2, &b"\xc3\xa9\n"[..])] {
        want.extend(format!("{}:{}:", good.display(), n).into_bytes());
        want.extend(raw);
    }
    assert_eq!(out.stdout, want);
    assert_eq!(out.status.code(), Some(0));

    // Mixed file and stdin operands: flags apply identically to both.
    let out = assert_cmd::cargo::cargo_bin_cmd!("minigrep")
        .args(["-n", "(?-u)^.$"])
        .arg(&f1)
        .arg("-")
        .write_stdin(b"\xff\nA\n".to_vec())
        .assert()
        .get_output()
        .clone();
    let mut want = Vec::new();
    for (n, raw) in [(1usize, &b"\xff\n"[..]), (2, &b"A\n"[..])] {
        want.extend(format!("{}:{}:", f1.display(), n).into_bytes());
        want.extend(raw);
    }
    for (n, raw) in [(1usize, &b"\xff\n"[..]), (2, &b"A\n"[..])] {
        want.extend(format!("(standard input):{}:", n).into_bytes());
        want.extend(raw);
    }
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, want);
    assert_eq!(out.stderr, b"");

    // User -i override defeats CLI -i uniformly across files, not just stdin.
    let out = assert_cmd::cargo::cargo_bin_cmd!("minigrep")
        .args(["-i", "-n", "(?-i)^cat$"])
        .arg(&f1)
        .arg(&f2)
        .assert()
        .get_output()
        .clone();
    let mut want = Vec::new();
    for f in [&f1, &f2] {
        want.extend(format!("{}:3:", f.display()).into_bytes());
        want.extend(b"cat\n");
    }
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, want);
    assert_eq!(out.stderr, b"");
}

#[test]
fn selection_is_identical_across_lines_count_and_list_on_real_files() {
    let dir = TempDir::new().unwrap();
    let file = dir.path().join("invalid.txt");
    // 1 raw FF | 2 A FE B | 3 é | 4 日 | 5 emoji
    fs::write(&file, b"\xff\nA\xfeB\n\xc3\xa9\n\xe6\x97\xa5\n\xf0\x9f\x98\x80\n").unwrap();
    let pattern = "^(?:é|日)+$";

    // Lines: exact raw selected lines, original numbering, no prefix for one file.
    let out = assert_cmd::cargo::cargo_bin_cmd!("minigrep")
        .args(["-n", pattern])
        .arg(&file)
        .assert().get_output().clone();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, b"3:\xc3\xa9\n4:\xe6\x97\xa5\n");
    assert_eq!(out.stderr, b"");

    // Invert: raw invalid bytes are passed through untouched in lines mode.
    let out = assert_cmd::cargo::cargo_bin_cmd!("minigrep")
        .args(["-v", "-n", pattern])
        .arg(&file)
        .assert().get_output().clone();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, b"1:\xff\n2:A\xfeB\n5:\xf0\x9f\x98\x80\n");

    // Count: selected lines, not occurrences; binary/invalid policy does not alter selection.
    let out = assert_cmd::cargo::cargo_bin_cmd!("minigrep")
        .args(["-c", pattern])
        .arg(&file)
        .assert().get_output().clone();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, b"2\n");
    let out = assert_cmd::cargo::cargo_bin_cmd!("minigrep")
        .args(["-v", "-c", pattern])
        .arg(&file)
        .assert().get_output().clone();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, b"3\n");

    // List: name only, once; invert qualifies too.
    for extra in [&[][..], &["-v"][..]] {
        let out = assert_cmd::cargo::cargo_bin_cmd!("minigrep")
            .args(extra)
            .arg("-l")
            .arg(pattern)
            .arg(&file)
            .assert().get_output().clone();
        assert_eq!(out.status.code(), Some(0));
        assert_eq!(out.stdout, format!("{}\n", file.display()).into_bytes());
        assert_eq!(out.stderr, b"");
    }

    // A line with repeated matches counts once.
    let many = dir.path().join("many.txt");
    fs::write(&many, b"cat dog cat\nno\ncats dogs\n").unwrap();
    let out = assert_cmd::cargo::cargo_bin_cmd!("minigrep")
        .args(["-c", "(cat|dog)"])
        .arg(&many)
        .assert().get_output().clone();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, b"2\n");
}

/// -F escapes before compiling: patterns that are regex syntax errors raw must
/// compile and match literally. (This does not prove diagnostic wording.)
#[test]
fn fixed_string_compiles_patterns_that_are_raw_syntax_errors() {
    for (pattern, literal_line) in [("a{2,1}", "a{2,1}"), ("(", "("), ("[", "[")] {
        let out = run_stdin(&["-F", pattern], format!("{literal_line}\n").as_bytes());
        assert_eq!(out.status.code(), Some(0), "-F {pattern}: {out:?}");
        assert_eq!(out.stdout, format!("{literal_line}\n").into_bytes());
        assert_eq!(out.stderr, b"");
    }
}

struct ErrCase {
    name: &'static str,
    pattern: &'static str,
    excerpt: &'static str,
    /// Stable crate-reason substring/prefix, never the crate’s full text unless noted.
    reason: &'static str,
    /// Our exact guidance suffix, when this row pins one; `reason` is then its prefix.
    guidance: Option<&'static str>,
}

fn err(name: &'static str, pattern: &'static str, excerpt: &'static str, reason: &'static str) -> ErrCase {
    ErrCase { name, pattern, excerpt, reason, guidance: None }
}

fn err_guidance(name: &'static str, pattern: &'static str, excerpt: &'static str, reason: &'static str, guidance: &'static str) -> ErrCase {
    ErrCase { name, pattern, excerpt, reason, guidance: Some(guidance) }
}

#[test]
fn pattern_compile_errors_are_one_line_exit_two_before_output() {
    let dir = TempDir::new().unwrap();
    let file = dir.path().join("must-not-print.txt");
    fs::write(&file, b"x\n").unwrap();
    let cases = [
        // Globs are not regex syntax.
        err("star gets glob guidance", "*", "*", "patterns are Rust regex, not globs"),
        err("question gets glob guidance", "?", "?", "patterns are Rust regex, not globs"),
        err("star-dot-txt gets glob guidance", "*.txt", "*.txt", "patterns are Rust regex, not globs"),
        // Repetition malformed ranges/forms are pattern errors.
        err("reversed repetition range", "a{2,1}", "a{2,1}", "repetition"),
        err("unclosed counted repetition", "a{", "a{", "unclosed counted repetition"),
        err("overflowing repetition literal", "a{999999999999999999999}", "a{999999999999999999999}", "decimal literal invalid"),
        err("comma range without start is rejected", "a{,2}", "a{,2}", "repetition"),
        // Not a syntax error: RegexBuilder’s default compiled-program size limit. The
        // numeric limit is crate/version-dependent, so pin only the crate prefix and our
        // exact hint suffix; diagnostics still name the original pattern.
        err_guidance("compiled pattern exceeds builder size limit",
            "(a{1000}){1000}", "(a{1000}){1000}",
            "Compiled regex exceeds size limit of ",
            "the pattern is too big to compile; simplify it or reduce repetition counts"),
        // Classes/groups malformed.
        err("unclosed class", "^[]$", "^[]$", "unclosed character class"),
        err("unclosed group", "(", "(", "unclosed group"),
        err("unopened group", ")", ")", "unopened group"),
        err("unclosed noncapturing group", "(?:a", "(?:a", "unclosed group"),
        // PCRE-only features are rejected, not emulated.
        err("backreference", r"^(a)\1$", r"^(a)\\1$", "backreferences are not supported"),
        err("look-ahead", "^(?=a)a$", "^(?=a)a$", "look-around"),
        err("negative look-ahead", "^(?!a)a$", "^(?!a)a$", "look-around"),
        err("look-behind", "^(?<=a)b$", "^(?<=a)b$", "look-around"),
        err("duplicate capture name", "(?P<n>a)(?P<n>b)", "(?P<n>a)(?P<n>b)", "duplicate capture group name"),
    ];
    for c in cases {
        // Both a real file operand and stdin: compilation fails before either is read/searched.
        for operand in [Some(file.as_path()), None] {
            let mut cmd = assert_cmd::cargo::cargo_bin_cmd!("minigrep");
            cmd.arg(c.pattern);
            if let Some(f) = operand {
                cmd.arg(f);
            } else {
                cmd.write_stdin(b"x\n".to_vec());
            }
            let out = cmd.assert().get_output().clone();
            assert_eq!(out.status.code(), Some(2), "{}: {out:?}", c.name);
            assert_eq!(out.stdout, b"", "{}: stdout must be empty", c.name);
            assert_eq!(out.stderr.iter().filter(|b| **b == b'\n').count(), 1,
                "{}: stderr must be one physical line: {:?}", c.name, out.stderr);
            let prefix = format!("minigrep: invalid pattern \"{}\": ", c.excerpt);
            assert!(out.stderr.starts_with(prefix.as_bytes()),
                "{}: want prefix {prefix:?}, got {:?}", c.name, out.stderr);
            assert!(out.stderr.windows(c.reason.len()).any(|w| w == c.reason.as_bytes()),
                "{}: want reason containing {:?}, got {:?}", c.name, c.reason, out.stderr);
            if let Some(hint) = c.guidance {
                let stderr = String::from_utf8(out.stderr.clone()).unwrap();
                let line = stderr.strip_suffix('\n').unwrap();
                let reason = line.strip_prefix(&prefix).unwrap();
                assert!(reason.starts_with(c.reason),
                    "{}: want crate reason prefix {:?}, got {reason:?}", c.name, c.reason);
                let suffix = format!("; {hint}");
                assert!(reason.ends_with(&suffix),
                    "{}: want exact hint suffix {suffix:?}, got {reason:?}", c.name);
                assert_eq!(reason.matches(hint).count(), 1, "{}: {reason}", c.name);
                assert!(reason.chars().count() <= 160,
                    "{}: reason is {} scalars: {reason}", c.name, reason.chars().count());
            }
        }
    }
}

/// Every syntax-failure category in the error table gets display guidance after the
/// crate reason; the non-syntax size-limit row is pinned separately in the table above.
/// Real-binary checks pin our prefix, the base-reason prefix needed to
/// trigger guidance, and our exact hint suffix—not the crate’s full wording beyond that.
/// Shape/cap/exit/output are asserted for both a file operand and stdin.
#[test]
fn pattern_errors_append_guidance_after_crate_reason() {
    const CASES: &[(&str, &str, &str, &str)] = &[
        // pattern, excerpt, base reason, hint
        ("*", "*", "repetition operator missing expression", "patterns are Rust regex, not globs (* and ? are quantifiers); -F matches PATTERN literally"),
        ("?", "?", "repetition operator missing expression", "patterns are Rust regex, not globs (* and ? are quantifiers); -F matches PATTERN literally"),
        ("*.txt", "*.txt", "repetition operator missing expression", "patterns are Rust regex, not globs (* and ? are quantifiers); -F matches PATTERN literally"),
        ("+", "+", "repetition operator missing expression", "a quantifier (*, +, ?, {m,n}) needs a preceding atom; add one, or escape the operator"),
        ("(?i)*.txt", "(?i)*.txt", "repetition operator missing expression", "a quantifier (*, +, ?, {m,n}) needs a preceding atom; add one, or escape the operator"),
        ("a{2,1}", "a{2,1}", "invalid repetition count range, the start must be <= the end", "use {start,end} with start <= end, e.g. {2,4}"),
        ("a{", "a{", "unclosed counted repetition", "write a complete {m}, {m,} or {m,n} (escape a literal brace)"),
        ("a{999999999999999999999}", "a{999999999999999999999}", "decimal literal invalid", "the repetition count is too large to parse; use a smaller number"),
        ("a{,2}", "a{,2}", "repetition quantifier expects a valid decimal", "use {m}, {m,} or {m,n} with decimal digits; {,n} is not allowed, write {0,n}"),
        ("^[]$", "^[]$", "unclosed character class", "a class needs at least one item and a closing ] (escape a literal bracket)"),
        ("(", "(", "unclosed group", "close every ( with ) (escape a literal parenthesis, or use -F)"),
        (")", ")", "unopened group", "remove the unmatched ) or escape it (or use -F)"),
        ("(?:a", "(?:a", "unclosed group", "close every ( with ) (escape a literal parenthesis, or use -F)"),
        (r"^(a)\1$", r"^(a)\\1$", "backreferences are not supported", "minigrep does not support backreferences (Rust regex has none); rewrite without them, or use -F to match literally"),
        ("^(?=a)a$", "^(?=a)a$", "look-around, including look-ahead and look-behind, is not supported", "minigrep does not support look-around; rewrite the pattern without it"),
        ("^(?!a)a$", "^(?!a)a$", "look-around, including look-ahead and look-behind, is not supported", "minigrep does not support look-around; rewrite the pattern without it"),
        ("^(?<=a)b$", "^(?<=a)b$", "look-around, including look-ahead and look-behind, is not supported", "minigrep does not support look-around; rewrite the pattern without it"),
        ("^(?<!a)b$", "^(?<!a)b$", "look-around, including look-ahead and look-behind, is not supported", "minigrep does not support look-around; rewrite the pattern without it"),
        ("(?P<n>a)(?P<n>b)", "(?P<n>a)(?P<n>b)", "duplicate capture group name", "give each named group a unique name or make one non-capturing (?:...); minigrep never outputs captures"),
    ];
    let dir = TempDir::new().unwrap();
    let file = dir.path().join("must-not-print.txt");
    fs::write(&file, b"x\n").unwrap();
    for &(pattern, excerpt, base, hint) in CASES {
        for operand in [Some(file.as_path()), None] {
            let mut cmd = assert_cmd::cargo::cargo_bin_cmd!("minigrep");
            cmd.arg(pattern);
            if let Some(f) = operand {
                cmd.arg(f);
            } else {
                cmd.write_stdin(b"x\n".to_vec());
            }
            let out = cmd.assert().get_output().clone();
            assert_eq!(out.status.code(), Some(2), "{pattern}");
            assert_eq!(out.stdout, b"", "{pattern}");
            let stderr = String::from_utf8(out.stderr).unwrap();
            assert_eq!(stderr.matches('\n').count(), 1, "{pattern}: {stderr:?}");
            assert!(stderr.ends_with('\n'), "{pattern}: {stderr:?}");
            let prefix = format!("minigrep: invalid pattern \"{excerpt}\": ");
            assert!(stderr.starts_with(&prefix), "{pattern}: want {prefix:?}, got {stderr:?}");
            let reason = stderr.strip_prefix(&prefix).unwrap().strip_suffix('\n').unwrap();
            assert!(reason.starts_with(&format!("{base}; ")), "{pattern}: {reason}");
            assert!(reason.ends_with(hint), "{pattern}: {reason}");
            assert!(reason.chars().count() <= 160, "{pattern} ({}): {reason}", reason.chars().count());
        }
    }
    // Unknown reasons get no invented guidance.
    let out = run_stdin(&[r"\p{QQQ}"], b"x\n");
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(!stderr.contains(';'), "{stderr}");
    // -F makes a glob-looking pattern literal, so there is no error to guide.
    let out = run_stdin(&["-F", "*.txt"], b"*.txt\nfoo.txt\n");
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, b"*.txt\n");
}

/// Fixed-string mode escapes metacharacters, so patterns that would be syntax
/// errors raw must compile; invalid raw patterns remain errors (covered above).
#[test]
fn fixed_string_escapes_repetition_and_glob_syntax() {
    for pattern in ["*", "?", "*.txt", "a{2,1}", "(", "[", "a|b"] {
        let out = run_stdin(&["-F", pattern], format!("{pattern}\n").as_bytes());
        assert_eq!(out.status.code(), Some(0), "-F {pattern}: {out:?}");
        assert_eq!(out.stdout, format!("{pattern}\n").into_bytes());
    }
}

/// The contract requires the CLI pattern itself to be valid UTF-8; this is a usage
/// error before regex compilation, distinct from invalid bytes in input lines.
#[cfg(unix)]
#[test]
fn cli_pattern_must_be_utf8_even_with_fixed_string() {
    use std::os::unix::ffi::OsStrExt;
    for extra in [&[][..], &["-F"][..]] {
        let out = assert_cmd::cargo::cargo_bin_cmd!("minigrep")
            .args(extra)
            .arg(std::ffi::OsStr::from_bytes(&[b'a', 0xff]))
            .write_stdin(b"a\xff\n".to_vec())
            .assert().get_output().clone();
        assert_eq!(out.status.code(), Some(2));
        assert_eq!(out.stdout, b"");
        assert_eq!(out.stderr,
            b"minigrep: PATTERN must be valid UTF-8\nUsage: minigrep [OPTIONS] [-e] PATTERN [PATH...]\n");
    }
}

/// Help is the user-facing syntax summary. It must state the regex limits, give
/// the regex-not-glob/-F line, and describe -i as simple case folding rather than
/// full caseless matching (DESIGN “Pattern syntax contract”).
#[test]
fn help_states_syntax_limits_glob_boundary_and_simple_fold() {
    let out = assert_cmd::cargo::cargo_bin_cmd!("minigrep")
        .arg("--help")
        .assert().get_output().clone();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stderr, b"");
    let help = String::from_utf8(out.stdout).unwrap();
    for phrase in [
        "linear-time",
        "backreferences",
        "look-around",
        // One concise line: regex, not glob; -F is the literal escape hatch.
        "PATTERN is Rust regex syntax, not a glob; use -F to match it literally.",
        "simple case folding",
        "not full caseless matching",
        // The concise flag help agrees with the long help.
        "Case-insensitive matching (simple case folding)",
    ] {
        assert!(help.contains(phrase), "--help must mention {phrase:?}: {help}");
    }
    assert!(!help.contains("Unicode-aware"), "-i is simple folding, not the 'Unicode-aware' shorthand: {help}");
}

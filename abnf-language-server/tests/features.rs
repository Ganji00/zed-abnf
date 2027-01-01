//! `|` marks the cursor. It is not part of ABNF.

use abnf_language_server::document::{Document, Encoding};
use abnf_language_server::features;
use lsp_types::{
    CompletionTextEdit, HoverContents, Position, Range, TextDocumentContentChangeEvent,
};

fn open(text: &str) -> (Document, Position) {
    let cursor = text.find('|').expect("a cursor");
    let document = Document::new(text.replacen('|', "", 1), 0, Encoding::Utf16);
    let position = document.position(cursor as u32);
    (document, position)
}

/// Ranges as `line:start-end`.
fn show(ranges: Vec<Range>) -> Vec<String> {
    let show = |r: Range| format!("{}:{}-{}", r.start.line, r.start.character, r.end.character);
    ranges.into_iter().map(show).collect()
}

fn hover(text: &str) -> Option<String> {
    let (document, position) = open(text);
    features::hover(&document, position).map(|hover| match hover.contents {
        HoverContents::Markup(markup) => markup.value,
        other => panic!("{other:?}"),
    })
}

fn diagnostics(text: &str) -> Vec<String> {
    let document = Document::new(text.into(), 0, Encoding::Utf16);
    let uri = "file:///a.abnf".parse().unwrap();
    let list = features::diagnostics(&document, &uri, true);
    list.into_iter().map(|d| format!("{}: {}", d.range.start.line, d.message)).collect()
}

fn complete(text: &str) -> Vec<String> {
    let (document, position) = open(text);
    features::completions(&document, position).into_iter().map(|item| item.label).collect()
}

#[test]
fn goes_to_every_definition() {
    let (document, position) = open("a = |B\nb = \"x\"\nb =/ \"y\"");
    assert_eq!(show(features::definitions(&document, position)), ["1:0-1", "2:0-1"]);
    // The cursor may be right after the name.
    let (document, position) = open("a = bc| d\nbc = \"x\"");
    assert_eq!(show(features::definitions(&document, position)), ["1:0-2"]);
    let (document, position) = open("a = DIGIT|");
    assert!(features::definitions(&document, position).is_empty());
}

#[test]
fn finds_references() {
    let (document, position) = open("a = b B\n|b = a");
    assert_eq!(show(features::references(&document, position, false)), ["0:4-5", "0:6-7"]);
    assert_eq!(features::references(&document, position, true).len(), 3);
    assert_eq!(features::highlights(&document, position).len(), 3);
}

#[test]
fn counts_utf16_units() {
    // `😀` is two units of UTF-16 and four bytes of UTF-8.
    let text = "a = <😀> b\nb = a";
    for (encoding, column) in [(Encoding::Utf16, 9), (Encoding::Utf8, 11)] {
        let document = Document::new(text.into(), 0, encoding);
        let position = Position::new(0, column);
        assert_eq!(show(features::definitions(&document, position)), ["1:0-1"]);
        assert_eq!(document.position(document.offset(position)), position);
    }
}

#[test]
fn renames() {
    let (document, position) = open("a = |b\nB = a");
    let edits = features::rename(&document, position, "new-name").unwrap();
    assert_eq!(show(edits.into_iter().map(|edit| edit.range).collect()), ["0:4-5", "1:0-1"]);
    for taken_or_invalid in ["a", "A", "digit", "1x", "x_y", ""] {
        assert!(features::rename(&document, position, taken_or_invalid).is_err());
    }
    // Only the case changes.
    assert!(features::rename(&document, position, "B").is_ok());

    let (document, position) = open("a = |DIGIT");
    assert!(features::prepare_rename(&document, position).is_none());
}

#[test]
fn reports_undefined_and_duplicate_rules() {
    assert_eq!(diagnostics("a = DIGIT alpha a"), [""; 0]);
    assert_eq!(diagnostics("a = b"), ["0: Rule `b` is not defined in this file"]);
    assert_eq!(
        diagnostics("a = \"x\"\nA = \"y\""),
        ["1: Rule `a` is already defined. Use `=/` to add alternatives"]
    );
    assert_eq!(diagnostics("a =/ a"), ["0: `a` is extended with `=/` but never defined with `=`"]);
    // A core rule may be extended or redefined.
    assert_eq!(diagnostics("DIGIT =/ \"x\"\nSP = %x20"), [""; 0]);
}

#[test]
fn hovers_rules() {
    let text = "; The *first* rule.\n  a = \"x\" /\n      \"y\"\n  b = |a";
    assert_eq!(
        hover(text).unwrap(),
        "```abnf\na = \"x\" /\n    \"y\"\n```\nThe \\*first\\* rule.\n\n*1 reference*"
    );
    assert!(hover("a = |crlf").unwrap().starts_with("```abnf\nCRLF = CR LF\n```"));
    assert_eq!(hover("a = |undefined"), None);
}

#[test]
fn hovers_terminals() {
    assert_eq!(
        hover("a = |%x41-5A").unwrap(),
        "`A` (`0x41`, 65) to `Z` (`0x5A`, 90)\n\n*26 values*"
    );
    assert_eq!(hover("a = |%d13.10").unwrap(), "CR (`0x0D`, 13)  \nLF (`0x0A`, 10)");
    assert_eq!(hover("a = |%x0-FFFFFFFF").unwrap().lines().last(), Some("*4294967296 values*"));
    assert!(hover("a = |\"Get\"").unwrap().contains("`get` and `GET`"));
    assert!(hover("a = |%s\"Get\"").unwrap().contains("Case-sensitive"));
    for nothing in ["a = |\"1\"", "a = |%x", "a = |%x5-1", "a = |%xFFFFFFFFFF", "a = |%s", "|"] {
        assert_eq!(hover(nothing), None, "{nothing}");
    }
}

#[test]
fn completes_references() {
    let labels = complete("abc = \"x\"\nb = ab|");
    assert!(labels.contains(&"abc".into()) && labels.contains(&"ALPHA".into()));
    assert!(!labels.contains(&"ab".into()), "the word being typed is not a rule");
    assert!(complete("abc = 1*|").contains(&"abc".into()));

    for nowhere in ["a = b ; x|", "a = \"x|", "a = <x|", "a = <x|>", "a = %x4|1"] {
        assert!(complete(nowhere).is_empty(), "{nowhere}");
    }
}

#[test]
fn completes_rules_still_to_be_defined() {
    assert_eq!(complete("a = b-c DIGIT\n|"), ["b-c"]);
    assert_eq!(complete("a = b-c DIGIT\nb|"), ["b-c"]);
    assert!(!complete("a = b-c DIGIT\n  b|").contains(&"b-c".into()), "column 0 only");
}

#[test]
fn completion_replaces_the_whole_name() {
    let (document, position) = open("foo-bar = \"x\"\nb = foo-b|");
    let item = features::completions(&document, position).remove(0);
    let Some(CompletionTextEdit::Edit(edit)) = item.text_edit else { panic!() };
    assert_eq!(show(vec![edit.range]), ["1:4-9"]);
}

#[test]
fn applies_edits() {
    let change = |range, text: &str| TextDocumentContentChangeEvent {
        range,
        range_length: None,
        text: text.into(),
    };
    let at =
        |line, start, end| Some(Range::new(Position::new(line, start), Position::new(line, end)));
    let mut document = Document::new("a = b\r\nb = é c".into(), 0, Encoding::Utf16);
    assert_eq!(document.syntax().rules.len(), 2);
    document.apply(change(at(1, 4, 5), "\"x\""));
    document.apply(change(at(0, 5, 5), "\r\n  / d\r\nd = a"));
    assert_eq!(document.slice(&(0..30)), "a = b\r\n  / d\r\nd = a\r\nb = \"x\" c");
    assert_eq!(document.syntax().rules.len(), 3);
    // Out of range is clamped.
    document.apply(change(at(99, 0, 9), "\n"));
    document.apply(change(None, "x = y"));
    assert_eq!(document.syntax().rules.len(), 1);
}

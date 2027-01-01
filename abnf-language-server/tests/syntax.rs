use abnf_language_server::syntax::{Role, Syntax};

/// Each error as `text: message`.
fn errors(text: &str) -> Vec<String> {
    let syntax = Syntax::parse(text);
    let describe = |error: &abnf_language_server::syntax::SyntaxError| {
        format!("{}: {}", &text[error.span.start as usize..error.span.end as usize], error.message)
    };
    syntax.errors.iter().map(describe).collect()
}

fn rules(text: &str) -> Vec<&str> {
    let syntax = Syntax::parse(text);
    let name = |rule: &abnf_language_server::syntax::Rule| {
        &text[rule.name.start as usize..rule.name.end as usize]
    };
    syntax.rules.iter().map(name).collect()
}

#[test]
fn accepts_every_construct() {
    let text = "\
; comment with UTF-8: é
a = b / (c d) [e] ; trailing
b =/ *c 1*d *2e 1*2f 3g #h 1#i 1#2j
c = \"text\" %s\"Text\" %i\"text\" %S\"T\" \"\"
d = %x41 %x41-5A %d13.10 %b1010 %X0d.0A
e = <any prose, with = and \"quotes\">
f = *(a / 2(b)) 1*[c]
";
    assert_eq!(errors(text), [""; 0]);
    assert_eq!(rules(text), ["a", "b", "c", "d", "e", "f"]);
}

#[test]
fn finds_rule_boundaries() {
    // Continuations, past comments and blank lines.
    assert_eq!(rules("a = b /\n    c\n; note\n\n    d\ne = f"), ["a", "e"]);
    // A list indented as a whole, with CRLF.
    let indented = "   a = b /\r\n       c\r\n\r\n   d = e\r\n";
    assert_eq!(rules(indented), ["a", "d"]);
    assert_eq!(errors(indented), [""; 0]);
    // The `=` may be on the next line.
    assert_eq!(rules("a\n  = b\nc = d"), ["a", "c"]);
}

#[test]
fn names_ignore_case() {
    let syntax = Syntax::parse("Foo = bar\nBAR = fOO");
    assert_eq!(syntax.symbols.len(), 2);
    assert_eq!(syntax.symbol("foo").unwrap().occurrences.len(), 2);
    let long = "x".repeat(100);
    let syntax = Syntax::parse(&format!("{long} = {}", long.to_uppercase()));
    assert_eq!(syntax.symbols.len(), 1);
}

#[test]
fn tells_definitions_from_references() {
    let syntax = Syntax::parse("a = b\na =/ a");
    let roles: Vec<Role> = syntax.occurrences.iter().map(|o| o.role).collect();
    assert_eq!(roles, [Role::Define, Role::Reference, Role::Extend, Role::Reference]);
}

#[test]
fn reports_missing_elements() {
    assert_eq!(errors("a ="), ["=: Expected an element after `=`"]);
    assert_eq!(errors("a = b /"), ["/: Expected an element after `/`"]);
    assert_eq!(errors("a = / b"), ["=: Expected an element after `=`"]);
    assert_eq!(errors("a = ()"), ["(: Expected an element after `(`"]);
    assert_eq!(errors("a = 1* b").len(), 1);
    assert_eq!(errors("a = b 3").len(), 1);
}

#[test]
fn reports_unbalanced_brackets() {
    assert_eq!(errors("a = (b [c"), ["(: Missing closing `)`", "[: Missing closing `]`"]);
    assert_eq!(errors("a = b)"), ["): Unexpected `)`"]);
    // The next rule is not swallowed.
    assert_eq!(rules("a = (b\nc = d"), ["a", "c"]);
}

#[test]
fn reports_bad_terminals() {
    for text in [
        "a = %x",
        "a = %x4G",
        "a = %x41-",
        "a = %x41-%x5A",
        "a = %x41.",
        "a = %d1-2-3",
        "a = %q1",
        "a = %x5A-41",
        "a = 2*1b",
        "a = \"open",
        "a = <open",
        "a = 'x'",
        "a = \"é\"",
        "a = %s b",
        "a = b_c",
        "a = b | c",
        "a = é",
    ] {
        assert_eq!(errors(text).len(), 1, "{text}: {:?}", errors(text));
    }
    // Compared as numbers, whatever the width or case.
    assert_eq!(errors("a = %x0a-F %x00-10FFFF 007*8b"), [""; 0]);
}

#[test]
fn reports_stray_lines() {
    assert_eq!(errors("a = b\nfoo"), ["foo: Expected `=` after the rule name"]);
    assert_eq!(
        errors("a = b /\nc d"),
        [
            "/: Expected an element after `/`",
            "c d: Expected a rule. A line that continues one must be indented"
        ]
    );
}

#[test]
fn never_panics() {
    // Every slice of a line that uses all of the syntax, cut at every byte.
    let text = "r-1 =/ *2(%x41-5A / %s\"é\") [<p>] 1#b ; c\r\n  'q' %d1.2\n= ) é_";
    let bounds: Vec<usize> = (0..=text.len()).filter(|&i| text.is_char_boundary(i)).collect();
    for &start in &bounds {
        for &end in bounds.iter().filter(|&&end| end >= start) {
            Syntax::parse(&text[start..end]);
        }
    }
    // Nesting is limited by memory and not by the stack.
    Syntax::parse(&format!("a = {}", "(".repeat(1_000_000)));
}

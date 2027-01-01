//! The core rules of RFC 5234, appendix B.1. Any grammar may use them without
//! defining them.

pub struct CoreRule {
    pub name: &'static str,
    pub definition: &'static str,
    pub description: &'static str,
}

const fn rule(name: &'static str, definition: &'static str, description: &'static str) -> CoreRule {
    CoreRule { name, definition, description }
}

pub const CORE_RULES: [CoreRule; 16] = [
    rule("ALPHA", "%x41-5A / %x61-7A", "`A`-`Z` / `a`-`z`"),
    rule("BIT", "\"0\" / \"1\"", "Binary digit"),
    rule("CHAR", "%x01-7F", "Any 7-bit US-ASCII character, excluding NUL"),
    rule("CR", "%x0D", "Carriage return"),
    rule("CRLF", "CR LF", "Internet standard newline"),
    rule("CTL", "%x00-1F / %x7F", "Control characters"),
    rule("DIGIT", "%x30-39", "`0`-`9`"),
    rule("DQUOTE", "%x22", "`\"` (double quote)"),
    rule(
        "HEXDIG",
        "DIGIT / \"A\" / \"B\" / \"C\" / \"D\" / \"E\" / \"F\"",
        "Hexadecimal digit. Strings ignore case, so `a`-`f` match too",
    ),
    rule("HTAB", "%x09", "Horizontal tab"),
    rule("LF", "%x0A", "Line feed"),
    rule(
        "LWSP",
        "*(WSP / CRLF WSP)",
        "Linear white space, past newlines. Lines of white space alone are not legal in mail \
         headers, so avoid this rule there",
    ),
    rule("OCTET", "%x00-FF", "8 bits of data"),
    rule("SP", "%x20", "Space"),
    rule("VCHAR", "%x21-7E", "Visible (printing) characters"),
    rule("WSP", "SP / HTAB", "White space"),
];

pub fn find(name: &str) -> Option<&'static CoreRule> {
    CORE_RULES.iter().find(|rule| rule.name.eq_ignore_ascii_case(name))
}

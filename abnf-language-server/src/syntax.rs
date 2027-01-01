//! Lexer and parser. Both run in one pass over the bytes and never recurse, so
//! the cost is linear and deeply nested groups cannot overflow the stack.

use std::collections::HashMap;
use std::ops::Range;

pub type Span = Range<u32>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    Name,
    /// `=`
    Define,
    /// `=/`
    Extend,
    Slash,
    OpenGroup,
    CloseGroup,
    OpenOption,
    CloseOption,
    Repeat,
    /// A string, with the `%s` or `%i` prefix if there is one.
    String,
    Number,
    Prose,
    /// Anything that is not ABNF. Already reported by the lexer.
    Invalid,
}

#[derive(Clone, Debug)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
    /// The token is at the very start of a line, where no continuation may be.
    at_margin: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// The name before `=`.
    Define,
    /// The name before `=/`.
    Extend,
    Reference,
}

#[derive(Clone, Debug)]
pub struct Occurrence {
    pub span: Span,
    pub symbol: usize,
    pub role: Role,
    /// Index into [`Document::rules`].
    pub rule: usize,
}

/// Every rule that goes by one (case-insensitive) name.
#[derive(Debug, Default)]
pub struct Symbol {
    /// Indices into [`Document::occurrences`], in source order.
    pub occurrences: Vec<usize>,
    pub defined: bool,
    pub extended: bool,
}

#[derive(Clone, Debug)]
pub struct Rule {
    pub name: Span,
    /// From the name to the end of the last element.
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyntaxError {
    pub span: Span,
    pub message: String,
}

#[derive(Debug, Default)]
pub struct Syntax {
    pub tokens: Vec<Token>,
    pub comments: Vec<Span>,
    pub rules: Vec<Rule>,
    pub occurrences: Vec<Occurrence>,
    pub symbols: Vec<Symbol>,
    pub errors: Vec<SyntaxError>,
    names: HashMap<Box<str>, usize>,
}

impl Syntax {
    pub fn parse(text: &str) -> Self {
        let mut syntax = Self::default();
        Lexer { text, bytes: text.as_bytes(), pos: 0, syntax: &mut syntax }.run();
        let tokens = std::mem::take(&mut syntax.tokens);
        Parser { text, tokens: &tokens, syntax: &mut syntax }.run();
        syntax.tokens = tokens;
        syntax.errors.sort_by_key(|error| error.span.start);
        syntax
    }

    /// The token that contains `offset` or ends at it.
    pub fn token_at(&self, offset: u32) -> Option<&Token> {
        let next = self.tokens.partition_point(|token| token.span.start <= offset);
        self.tokens[..next].last().filter(|token| offset <= token.span.end)
    }

    pub fn occurrence_at(&self, offset: u32) -> Option<&Occurrence> {
        let next = self.occurrences.partition_point(|o| o.span.start <= offset);
        self.occurrences[..next].last().filter(|o| offset <= o.span.end)
    }

    pub fn in_comment(&self, offset: u32) -> bool {
        let next = self.comments.partition_point(|comment| comment.start < offset);
        self.comments[..next].last().is_some_and(|comment| offset <= comment.end)
    }

    pub fn symbol(&self, name: &str) -> Option<&Symbol> {
        self.names.get(name.to_ascii_lowercase().as_str()).map(|&index| &self.symbols[index])
    }

    fn intern(&mut self, name: &str) -> usize {
        // Most names repeat, so look up before allocating a key to insert.
        let mut buffer = [0u8; 64];
        let lower = match buffer.get_mut(..name.len()) {
            Some(lower) => {
                lower.copy_from_slice(name.as_bytes());
                lower.make_ascii_lowercase();
                std::str::from_utf8(lower).ok()
            }
            None => None,
        };
        if let Some(&index) = lower.and_then(|lower| self.names.get(lower)) {
            return index;
        }
        let next = self.symbols.len();
        let index = *self.names.entry(name.to_ascii_lowercase().into()).or_insert(next);
        if index == next {
            self.symbols.push(Symbol::default());
        }
        index
    }

    fn error(&mut self, span: Span, message: impl Into<String>) {
        self.errors.push(SyntaxError { span, message: message.into() });
    }
}

struct Lexer<'a> {
    text: &'a str,
    bytes: &'a [u8],
    pos: usize,
    syntax: &'a mut Syntax,
}

impl Lexer<'_> {
    fn run(mut self) {
        let mut at_margin = true;
        while let Some(&byte) = self.bytes.get(self.pos) {
            let start = self.pos;
            match byte {
                b'\n' | b'\r' => {
                    self.pos += 1;
                    at_margin = true;
                    continue;
                }
                b' ' | b'\t' => {
                    self.pos += 1;
                    at_margin = false;
                    continue;
                }
                b';' => {
                    self.skip_until(|byte| matches!(byte, b'\n' | b'\r'));
                    self.syntax.comments.push(span(start, self.pos));
                    continue;
                }
                _ => {}
            }
            let kind = self.token(byte);
            self.syntax.tokens.push(Token { kind, span: span(start, self.pos), at_margin });
            at_margin = false;
        }
    }

    fn token(&mut self, byte: u8) -> TokenKind {
        let start = self.pos;
        self.pos += 1;
        match byte {
            b'=' if self.peek() == Some(b'/') => {
                self.pos += 1;
                TokenKind::Extend
            }
            b'=' => TokenKind::Define,
            b'/' => TokenKind::Slash,
            b'(' => TokenKind::OpenGroup,
            b')' => TokenKind::CloseGroup,
            b'[' => TokenKind::OpenOption,
            b']' => TokenKind::CloseOption,
            b'"' => self.string(start),
            b'<' => {
                self.skip_until(|byte| matches!(byte, b'>' | b'\n' | b'\r'));
                if self.peek() == Some(b'>') {
                    self.pos += 1;
                } else {
                    self.error(start, "Missing closing `>`");
                }
                TokenKind::Prose
            }
            b'%' => self.terminal(start),
            b'0'..=b'9' | b'*' | b'#' => {
                self.pos = start;
                self.repeat(start)
            }
            b'a'..=b'z' | b'A'..=b'Z' => {
                self.skip_while(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'));
                if self.bytes[start..self.pos].contains(&b'_') {
                    self.error(start, "Rule names may contain only letters, digits and `-`");
                }
                TokenKind::Name
            }
            b'\'' => {
                self.skip_until(|byte| matches!(byte, b'\'' | b'\n' | b'\r'));
                if self.peek() == Some(b'\'') {
                    self.pos += 1;
                }
                self.error(start, "Strings use double quotes");
                TokenKind::String
            }
            _ => {
                // Step over the whole character, which may be several bytes.
                while !self.text.is_char_boundary(self.pos) {
                    self.pos += 1;
                }
                let character = &self.text[start..self.pos];
                self.error(start, format!("Unexpected `{character}`"));
                TokenKind::Invalid
            }
        }
    }

    fn string(&mut self, start: usize) -> TokenKind {
        let content = self.pos;
        self.skip_until(|byte| matches!(byte, b'"' | b'\n' | b'\r'));
        if !self.bytes[content..self.pos].iter().all(|byte| matches!(byte, b' '..=b'~')) {
            self.error(
                start,
                "Strings may contain only printable ASCII. Use a numeric value such as `%xE9`",
            );
        }
        if self.peek() == Some(b'"') {
            self.pos += 1;
        } else {
            self.error(start, "Missing closing `\"`");
        }
        TokenKind::String
    }

    /// Everything that starts with `%`.
    fn terminal(&mut self, start: usize) -> TokenKind {
        let base = self.peek().map(|byte| byte.to_ascii_lowercase());
        let is_digit: fn(u8) -> bool = match base {
            Some(b's' | b'i') => {
                self.pos += 1;
                if self.peek() == Some(b'"') {
                    self.pos += 1;
                    return self.string(start);
                }
                self.error(start, "Expected a string right after the prefix");
                return TokenKind::String;
            }
            Some(b'b') => |byte| matches!(byte, b'0' | b'1'),
            Some(b'd') => |byte| byte.is_ascii_digit(),
            Some(b'x') => |byte| byte.is_ascii_hexdigit(),
            _ => {
                self.error(start, "Expected `b`, `d`, `x`, `s` or `i` after `%`");
                return TokenKind::Invalid;
            }
        };
        self.pos += 1;

        let first = self.pos;
        self.skip_while(is_digit);
        let mut complete = self.pos > first;
        if complete && self.peek() == Some(b'-') {
            let low = first..self.pos;
            self.pos += 1;
            let high = self.pos;
            self.skip_while(is_digit);
            complete = self.pos > high;
            if complete && compare(&self.bytes[low], &self.bytes[high..self.pos]).is_gt() {
                self.error(start, "The range is empty: its start is greater than its end");
            }
        } else {
            while complete && self.peek() == Some(b'.') {
                self.pos += 1;
                let digits = self.pos;
                self.skip_while(is_digit);
                complete = self.pos > digits;
            }
        }

        // Take in what is stuck to the value, so `%x4G` is one error and not two.
        let end = self.pos;
        self.skip_while(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'%'));
        if !complete || self.pos > end {
            self.error(start, "Invalid numeric value. Examples: `%x41`, `%x41-5A`, `%d13.10`");
        }
        TokenKind::Number
    }

    fn repeat(&mut self, start: usize) -> TokenKind {
        self.skip_while(|byte| byte.is_ascii_digit());
        let low = start..self.pos;
        if matches!(self.peek(), Some(b'*' | b'#')) {
            self.pos += 1;
            let high = self.pos;
            self.skip_while(|byte| byte.is_ascii_digit());
            let high = &self.bytes[high..self.pos];
            if !high.is_empty() && compare(&self.bytes[low], high).is_gt() {
                self.error(start, "The minimum is greater than the maximum");
            }
        }
        TokenKind::Repeat
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_while(&mut self, matches: impl Fn(u8) -> bool) {
        let rest = &self.bytes[self.pos..];
        self.pos += rest.iter().position(|&byte| !matches(byte)).unwrap_or(rest.len());
    }

    fn skip_until(&mut self, matches: impl Fn(u8) -> bool) {
        self.skip_while(|byte| !matches(byte));
    }

    fn error(&mut self, start: usize, message: impl Into<String>) {
        self.syntax.error(span(start, self.pos), message);
    }
}

struct Parser<'a> {
    text: &'a str,
    tokens: &'a [Token],
    syntax: &'a mut Syntax,
}

impl<'a> Parser<'a> {
    fn run(mut self) {
        let mut index = 0;
        while index < self.tokens.len() {
            let start = index;
            if self.starts_rule(index) {
                index += 2;
            }
            while index < self.tokens.len()
                && !self.starts_rule(index)
                && (index == start || !self.tokens[index].at_margin)
            {
                index += 1;
            }
            if self.starts_rule(start) {
                self.rule(start, index);
            } else {
                self.stray(start, index);
            }
        }
    }

    /// `=` cannot occur inside a definition, so a name before it starts a rule
    /// even on an indented line, as in rule lists copied out of an RFC.
    fn starts_rule(&self, index: usize) -> bool {
        self.tokens[index].kind == TokenKind::Name
            && self
                .tokens
                .get(index + 1)
                .is_some_and(|next| matches!(next.kind, TokenKind::Define | TokenKind::Extend))
    }

    fn rule(&mut self, start: usize, end: usize) {
        let tokens = self.tokens;
        let name = &tokens[start];
        let role = match tokens[start + 1].kind {
            TokenKind::Extend => Role::Extend,
            _ => Role::Define,
        };
        let rule = self.syntax.rules.len();
        self.syntax.rules.push(Rule {
            name: name.span.clone(),
            span: name.span.start..tokens[end - 1].span.end,
        });
        self.occurrence(name, role, rule);
        self.definition(&tokens[start + 1..end], rule);
    }

    /// Tokens that belong to no rule.
    fn stray(&mut self, start: usize, end: usize) {
        let first = &self.tokens[start];
        if first.kind == TokenKind::Invalid {
            return;
        }
        let message = match first.kind {
            TokenKind::Name if end - start == 1 => "Expected `=` after the rule name",
            _ if self.syntax.rules.is_empty() => "Expected a rule: `name = elements`",
            _ => "Expected a rule. A line that continues one must be indented",
        };
        self.syntax.error(first.span.start..self.tokens[end - 1].span.end, message);
    }

    /// `tokens` starts at the `=` or `=/`.
    fn definition(&mut self, tokens: &[Token], rule: usize) {
        let mut open: Vec<&Token> = Vec::new();
        // The token that still needs an element after it.
        let mut pending = Some(&tokens[0]);

        for (index, token) in tokens.iter().enumerate().skip(1) {
            match token.kind {
                TokenKind::Name => {
                    self.occurrence(token, Role::Reference, rule);
                    pending = None;
                }
                TokenKind::String | TokenKind::Number | TokenKind::Prose | TokenKind::Invalid => {
                    pending = None;
                }
                TokenKind::Repeat => {
                    let attached = tokens.get(index + 1).is_some_and(|next| {
                        next.span.start == token.span.end
                            && !matches!(
                                next.kind,
                                TokenKind::Slash | TokenKind::CloseGroup | TokenKind::CloseOption
                            )
                    });
                    if !attached {
                        self.syntax.error(
                            token.span.clone(),
                            "A repeat must be directly followed by an element, with no space",
                        );
                    }
                    pending = None;
                }
                TokenKind::Slash => {
                    self.expect_element(pending);
                    pending = Some(token);
                }
                TokenKind::OpenGroup | TokenKind::OpenOption => {
                    open.push(token);
                    pending = Some(token);
                }
                TokenKind::CloseGroup | TokenKind::CloseOption => {
                    self.expect_element(pending);
                    pending = None;
                    let expected = match token.kind {
                        TokenKind::CloseGroup => TokenKind::OpenGroup,
                        _ => TokenKind::OpenOption,
                    };
                    if open.last().is_some_and(|last| last.kind == expected) {
                        open.pop();
                    } else {
                        self.unexpected(token);
                    }
                }
                TokenKind::Define | TokenKind::Extend => self.unexpected(token),
            }
        }

        self.expect_element(pending);
        for token in open {
            let close = if token.kind == TokenKind::OpenGroup { ")" } else { "]" };
            self.syntax.error(token.span.clone(), format!("Missing closing `{close}`"));
        }
    }

    fn expect_element(&mut self, pending: Option<&Token>) {
        if let Some(token) = pending {
            let text = self.source(token);
            self.syntax.error(token.span.clone(), format!("Expected an element after `{text}`"));
        }
    }

    fn unexpected(&mut self, token: &Token) {
        let text = self.source(token);
        self.syntax.error(token.span.clone(), format!("Unexpected `{text}`"));
    }

    fn occurrence(&mut self, token: &Token, role: Role, rule: usize) {
        let symbol = self.syntax.intern(self.source(token));
        let index = self.syntax.occurrences.len();
        self.syntax.occurrences.push(Occurrence { span: token.span.clone(), symbol, role, rule });
        let entry = &mut self.syntax.symbols[symbol];
        entry.occurrences.push(index);
        entry.defined |= role == Role::Define;
        entry.extended |= role == Role::Extend;
    }

    fn source(&self, token: &Token) -> &'a str {
        &self.text[token.span.start as usize..token.span.end as usize]
    }
}

/// Compares two unsigned numbers of any length, given as digits of one base.
fn compare(left: &[u8], right: &[u8]) -> std::cmp::Ordering {
    let trim = |digits: &[u8]| {
        let zeros = digits.iter().take_while(|&&digit| digit == b'0').count();
        digits[zeros..].to_ascii_lowercase()
    };
    let (left, right) = (trim(left), trim(right));
    left.len().cmp(&right.len()).then_with(|| left.cmp(&right))
}

fn span(start: usize, end: usize) -> Span {
    start as u32..end as u32
}

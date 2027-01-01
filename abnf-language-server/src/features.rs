//! What the editor can ask about a document.

use crate::core_rules::{self, CORE_RULES};
use crate::document::Document;
use crate::syntax::{Occurrence, Role, Rule, Span, Syntax, TokenKind};
use lsp_types::{
    CompletionItem, CompletionItemKind, CompletionTextEdit, Diagnostic,
    DiagnosticRelatedInformation, DiagnosticSeverity, DocumentHighlight, DocumentHighlightKind,
    Documentation, Hover, HoverContents, Location, MarkupContent, MarkupKind, Position, Range,
    TextEdit, Uri,
};
use std::fmt::Write;

/// A hover shows at most this many lines of ABNF.
const MAX_HOVER_LINES: usize = 30;

pub fn diagnostics(document: &Document, uri: &Uri, undefined_rules: bool) -> Vec<Diagnostic> {
    let syntax = document.syntax();
    let mut diagnostics: Vec<Diagnostic> = syntax
        .errors
        .iter()
        .map(|error| {
            diagnostic(document, &error.span, DiagnosticSeverity::ERROR, error.message.clone())
        })
        .collect();

    for symbol in &syntax.symbols {
        let occurrences = || symbol.occurrences.iter().map(|&index| &syntax.occurrences[index]);
        let first = &syntax.occurrences[symbol.occurrences[0]];
        let name = document.slice(&first.span);

        if !symbol.defined && core_rules::find(name).is_none() {
            // A rule that only has `=/` is at fault where it is extended, and
            // not wherever it is used.
            let (role, message) = if symbol.extended {
                (Role::Extend, format!("`{name}` is extended with `=/` but never defined with `=`"))
            } else {
                (Role::Reference, format!("Rule `{name}` is not defined in this file"))
            };
            if undefined_rules || symbol.extended {
                diagnostics.extend(occurrences().filter(|o| o.role == role).map(|o| {
                    diagnostic(document, &o.span, DiagnosticSeverity::WARNING, message.clone())
                }));
            }
        }

        let mut definitions = occurrences().filter(|o| o.role == Role::Define);
        if let Some(original) = definitions.next() {
            for duplicate in definitions {
                let mut diagnostic = diagnostic(
                    document,
                    &duplicate.span,
                    DiagnosticSeverity::WARNING,
                    format!("Rule `{name}` is already defined. Use `=/` to add alternatives"),
                );
                diagnostic.related_information = Some(vec![DiagnosticRelatedInformation {
                    location: Location::new(uri.clone(), document.range(&original.span)),
                    message: "First defined here".into(),
                }]);
                diagnostics.push(diagnostic);
            }
        }
    }
    diagnostics
}

fn diagnostic(
    document: &Document,
    span: &Span,
    severity: DiagnosticSeverity,
    message: String,
) -> Diagnostic {
    Diagnostic {
        range: document.range(span),
        severity: Some(severity),
        source: Some("abnf".into()),
        message,
        ..Diagnostic::default()
    }
}

/// Every place that defines or extends the rule under the cursor.
pub fn definitions(document: &Document, position: Position) -> Vec<Range> {
    related(document, position)
        .filter(|occurrence| occurrence.role != Role::Reference)
        .map(|occurrence| document.range(&occurrence.span))
        .collect()
}

pub fn references(document: &Document, position: Position, with_definitions: bool) -> Vec<Range> {
    related(document, position)
        .filter(|occurrence| with_definitions || occurrence.role == Role::Reference)
        .map(|occurrence| document.range(&occurrence.span))
        .collect()
}

pub fn highlights(document: &Document, position: Position) -> Vec<DocumentHighlight> {
    related(document, position)
        .map(|occurrence| DocumentHighlight {
            range: document.range(&occurrence.span),
            kind: Some(match occurrence.role {
                Role::Reference => DocumentHighlightKind::READ,
                Role::Define | Role::Extend => DocumentHighlightKind::WRITE,
            }),
        })
        .collect()
}

/// The name that a rename would replace. Core rules that the file does not
/// define belong to RFC 5234 and keep their name.
pub fn prepare_rename(document: &Document, position: Position) -> Option<Range> {
    let syntax = document.syntax();
    let occurrence = syntax.occurrence_at(document.offset(position))?;
    let symbol = &syntax.symbols[occurrence.symbol];
    let is_core = core_rules::find(document.slice(&occurrence.span)).is_some();
    (symbol.defined || symbol.extended || !is_core).then(|| document.range(&occurrence.span))
}

pub fn rename(
    document: &Document,
    position: Position,
    new_name: &str,
) -> Result<Vec<TextEdit>, String> {
    if prepare_rename(document, position).is_none() {
        return Err("There is no rule to rename here".into());
    }
    let valid = new_name.starts_with(|c: char| c.is_ascii_alphabetic())
        && new_name.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
    if !valid {
        return Err(format!(
            "`{new_name}` is not a valid rule name. Use letters, digits and `-`, starting with a letter"
        ));
    }

    let syntax = document.syntax();
    let same_rule = related(document, position)
        .next()
        .is_some_and(|o| document.slice(&o.span).eq_ignore_ascii_case(new_name));
    if !same_rule && (syntax.symbol(new_name).is_some() || core_rules::find(new_name).is_some()) {
        return Err(format!("A rule named `{new_name}` already exists. Rule names ignore case"));
    }
    Ok(references(document, position, true)
        .into_iter()
        .map(|range| TextEdit::new(range, new_name.into()))
        .collect())
}

fn related(document: &Document, position: Position) -> impl Iterator<Item = &Occurrence> {
    let syntax = document.syntax();
    syntax
        .occurrence_at(document.offset(position))
        .map(|occurrence| syntax.symbols[occurrence.symbol].occurrences.as_slice())
        .unwrap_or_default()
        .iter()
        .map(|&index| &syntax.occurrences[index])
}

pub fn hover(document: &Document, position: Position) -> Option<Hover> {
    let syntax = document.syntax();
    let token = syntax.token_at(document.offset(position))?;
    let source = document.slice(&token.span);
    let value = match token.kind {
        TokenKind::Name => describe_rule(document, syntax, source)?,
        TokenKind::Number => describe_number(source)?,
        TokenKind::String => describe_string(source)?,
        _ => return None,
    };
    Some(Hover {
        contents: HoverContents::Markup(MarkupContent { kind: MarkupKind::Markdown, value }),
        range: Some(document.range(&token.span)),
    })
}

fn describe_rule(document: &Document, syntax: &Syntax, name: &str) -> Option<String> {
    let symbol = syntax.symbol(name);
    let rules: Vec<&Rule> = symbol
        .into_iter()
        .flat_map(|symbol| &symbol.occurrences)
        .map(|&index| &syntax.occurrences[index])
        .filter(|occurrence| occurrence.role != Role::Reference)
        .map(|occurrence| &syntax.rules[occurrence.rule])
        .collect();

    if rules.is_empty() {
        let core = core_rules::find(name)?;
        return Some(format!(
            "```abnf\n{} = {}\n```\n{}\n\n*Core rule, RFC 5234, appendix B.1*",
            core.name, core.definition, core.description
        ));
    }

    let mut lines: Vec<&str> = Vec::new();
    for rule in &rules {
        let (first, last) = (document.line_of(rule.span.start), document.line_of(rule.span.end));
        lines.extend((first..=last).map(|line| document.line(line)));
        if lines.len() > MAX_HOVER_LINES {
            break;
        }
    }
    let truncated = lines.len() > MAX_HOVER_LINES;
    lines.truncate(MAX_HOVER_LINES);

    // Rule lists are often indented as a whole. Continuation lines stay aligned.
    let indent = lines.iter().map(|line| line.len() - line.trim_start().len()).min().unwrap_or(0);
    let mut value = String::from("```abnf\n");
    for line in lines {
        value.push_str(line.get(indent..).unwrap_or(line));
        value.push('\n');
    }
    if truncated {
        value.push_str("; ...\n");
    }
    value.push_str("```");

    if let Some(comment) = leading_comment(document, rules[0]) {
        let _ = write!(value, "\n{comment}");
    }
    let uses = symbol.map_or(0, |symbol| symbol.occurrences.len()) - rules.len();
    let plural = if uses == 1 { "" } else { "s" };
    let _ = write!(value, "\n\n*{uses} reference{plural}*");
    Some(value)
}

/// The block of whole-line comments right above a rule.
fn leading_comment(document: &Document, rule: &Rule) -> Option<String> {
    let line = document.line_of(rule.name.start);
    let first = (0..line)
        .rev()
        .take(MAX_HOVER_LINES)
        .take_while(|&line| document.line(line).trim_start().starts_with(';'))
        .last()?;
    let mut comment = String::new();
    for line in first..line {
        let text = document.line(line).trim().trim_start_matches(';').trim();
        // A plain newline would join the lines, and `text` may hold Markdown.
        for character in text.chars() {
            if matches!(character, '\\' | '`' | '*' | '_' | '<' | '>' | '[' | ']' | '#' | '|') {
                comment.push('\\');
            }
            comment.push(character);
        }
        comment.push_str("  \n");
    }
    let comment = comment.trim();
    (!comment.is_empty()).then(|| comment.to_owned())
}

fn describe_number(source: &str) -> Option<String> {
    let radix = match source.as_bytes().get(1)?.to_ascii_lowercase() {
        b'b' => 2,
        b'd' => 10,
        b'x' => 16,
        _ => return None,
    };
    let digits = source.get(2..)?;
    let parse = |digits: &str| u32::from_str_radix(digits, radix).ok();

    if let Some((low, high)) = digits.split_once('-') {
        let (low, high) = (parse(low)?, parse(high)?);
        let count = u64::from(high.checked_sub(low)?) + 1;
        return Some(format!(
            "{} to {}\n\n*{count} values*",
            describe_value(low),
            describe_value(high)
        ));
    }
    let values: Vec<u32> = digits.split('.').map(parse).collect::<Option<_>>()?;
    Some(values.into_iter().map(describe_value).collect::<Vec<_>>().join("  \n"))
}

fn describe_value(value: u32) -> String {
    const CONTROLS: [&str; 33] = [
        "NUL", "SOH", "STX", "ETX", "EOT", "ENQ", "ACK", "BEL", "BS", "HTAB", "LF", "VT", "FF",
        "CR", "SO", "SI", "DLE", "DC1", "DC2", "DC3", "DC4", "NAK", "SYN", "ETB", "CAN", "EM",
        "SUB", "ESC", "FS", "GS", "RS", "US", "SP",
    ];
    let name = match char::from_u32(value) {
        Some('`') => "`` ` ``".to_owned(),
        Some('\x7F') => "DEL".to_owned(),
        Some(character) => match CONTROLS.get(value as usize) {
            Some(name) => (*name).to_owned(),
            None if character.is_control() => "control".to_owned(),
            None => format!("`{character}`"),
        },
        None => "not a character".to_owned(),
    };
    format!("{name} (`0x{value:02X}`, {value})")
}

fn describe_string(source: &str) -> Option<String> {
    let sensitive = source.get(..2).is_some_and(|prefix| prefix.eq_ignore_ascii_case("%s"));
    let (_, text) = source.split_once('"')?;
    if !text.bytes().any(|byte| byte.is_ascii_alphabetic()) {
        return None;
    }
    Some(if sensitive {
        "Case-sensitive string (RFC 7405)".into()
    } else {
        format!(
            "Case-insensitive string: also matches `{}` and `{}`.\n\nUse `%s\"...\"` to match case (RFC 7405).",
            text.trim_end_matches('"').to_ascii_lowercase(),
            text.trim_end_matches('"').to_ascii_uppercase()
        )
    })
}

pub fn completions(document: &Document, position: Position) -> Vec<CompletionItem> {
    let syntax = document.syntax();
    let cursor = document.offset(position);
    if syntax.in_comment(cursor) {
        return Vec::new();
    }
    let token = syntax.token_at(cursor).filter(|token| token.span.start < cursor);
    let start = match token {
        Some(token) if token.kind == TokenKind::Name => token.span.start,
        // Right after a repeat, as in `1*`, comes an element.
        Some(token) if token.span.end == cursor && token.kind != TokenKind::Prose => cursor,
        Some(_) => return Vec::new(),
        None => cursor,
    };
    // Inside an unfinished string the token runs to the end of the line.
    if token.is_some_and(|token| token.kind == TokenKind::String) {
        return Vec::new();
    }
    let range = document.range(&(start..cursor));
    let item = |name: &str, kind, detail: String, documentation: Option<&str>| CompletionItem {
        label: name.to_owned(),
        kind: Some(kind),
        detail: Some(detail),
        documentation: documentation.map(|text| {
            Documentation::MarkupContent(MarkupContent {
                kind: MarkupKind::Markdown,
                value: text.to_owned(),
            })
        }),
        text_edit: Some(CompletionTextEdit::Edit(TextEdit::new(range, name.to_owned()))),
        ..CompletionItem::default()
    };

    // The start of a line names a new rule, so offer the ones still to be written.
    let defines = range.start.character == 0;
    let mut items = Vec::new();
    for symbol in &syntax.symbols {
        let occurrences = || symbol.occurrences.iter().map(|&index| &syntax.occurrences[index]);
        let first = occurrences().find(|o| o.role != Role::Reference).or(occurrences().next());
        let Some(first) = first else { continue };
        let name = document.slice(&first.span);
        // Skip the word being typed: it is no rule yet.
        if first.span.start == start && symbol.occurrences.len() == 1 {
            continue;
        }
        let known = symbol.defined || symbol.extended;
        if defines && !known && core_rules::find(name).is_none() {
            items.push(item(name, CompletionItemKind::FUNCTION, "not defined yet".into(), None));
        } else if !defines && known {
            let line = document.line(document.line_of(first.span.start)).trim();
            items.push(item(name, CompletionItemKind::FUNCTION, line.to_owned(), None));
        }
    }
    if !defines {
        items.extend(
            CORE_RULES
                .iter()
                .filter(|core| !syntax.symbol(core.name).is_some_and(|symbol| symbol.defined))
                .map(|core| {
                    let detail = format!("{} = {}", core.name, core.definition);
                    item(core.name, CompletionItemKind::CONSTANT, detail, Some(core.description))
                }),
        );
    }
    items
}

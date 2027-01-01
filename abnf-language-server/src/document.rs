//! An open file: its text, a line index, and the syntax parsed from them.

use crate::syntax::{Span, Syntax};
use lsp_types::{Position, Range, TextDocumentContentChangeEvent};
use std::cell::OnceCell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    Utf16,
}

pub struct Document {
    pub version: i32,
    text: String,
    line_starts: Vec<u32>,
    encoding: Encoding,
    /// Parsed on first use, so a burst of edits costs one parse.
    syntax: OnceCell<Syntax>,
}

impl Document {
    pub fn new(text: String, version: i32, encoding: Encoding) -> Self {
        let line_starts = line_starts(&text);
        Self { version, text, line_starts, encoding, syntax: OnceCell::new() }
    }

    pub fn syntax(&self) -> &Syntax {
        self.syntax.get_or_init(|| Syntax::parse(&self.text))
    }

    pub fn apply(&mut self, change: TextDocumentContentChangeEvent) {
        match change.range {
            Some(range) => {
                let start = self.offset(range.start) as usize;
                let end = (self.offset(range.end) as usize).max(start);
                self.text.replace_range(start..end, &change.text);
            }
            None => self.text = change.text,
        }
        self.line_starts = line_starts(&self.text);
        self.syntax.take();
    }

    pub fn slice(&self, span: &Span) -> &str {
        &self.text[span.start as usize..span.end as usize]
    }

    /// The line that holds `offset`, counted from 0.
    pub fn line_of(&self, offset: u32) -> usize {
        self.line_starts.partition_point(|&start| start <= offset) - 1
    }

    /// A line without its line ending.
    pub fn line(&self, line: usize) -> &str {
        self.text[self.line_span(line)].trim_end_matches(['\n', '\r'])
    }

    pub fn position(&self, offset: u32) -> Position {
        let line = self.line_of(offset);
        let before = &self.text[self.line_starts[line] as usize..offset as usize];
        let character = match self.encoding {
            Encoding::Utf16 if !before.is_ascii() => before.encode_utf16().count(),
            _ => before.len(),
        };
        Position::new(line as u32, character as u32)
    }

    pub fn range(&self, span: &Span) -> Range {
        Range::new(self.position(span.start), self.position(span.end))
    }

    /// The byte offset of a position. One past the end of its line, or inside a
    /// character, is moved back to the nearest valid offset.
    pub fn offset(&self, position: Position) -> u32 {
        let index = position.line as usize;
        if index >= self.line_starts.len() {
            return self.text.len() as u32;
        }
        let line = self.line(index);
        let character = position.character as usize;
        let column = match self.encoding {
            Encoding::Utf16 if !line.is_ascii() => {
                let mut units = 0;
                line.char_indices()
                    .find(|(_, c)| {
                        units += c.len_utf16();
                        units > character
                    })
                    .map_or(line.len(), |(column, _)| column)
            }
            _ => {
                let mut column = character.min(line.len());
                while !line.is_char_boundary(column) {
                    column -= 1;
                }
                column
            }
        };
        self.line_starts[index] + column as u32
    }

    fn line_span(&self, line: usize) -> std::ops::Range<usize> {
        let end = self.line_starts.get(line + 1).map_or(self.text.len(), |&end| end as usize);
        self.line_starts[line] as usize..end
    }
}

fn line_starts(text: &str) -> Vec<u32> {
    std::iter::once(0).chain(text.match_indices('\n').map(|(index, _)| index as u32 + 1)).collect()
}

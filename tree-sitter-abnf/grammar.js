/**
 * @file ABNF grammar for tree-sitter (RFC 5234, RFC 7405, and the RFC 9110 list operator)
 * @license MIT
 */

/// <reference types="tree-sitter-cli/dsl" />
// @ts-check

const CORE_RULES = [
  "ALPHA", "BIT", "CHAR", "CR", "CRLF", "CTL", "DIGIT", "DQUOTE",
  "HEXDIG", "HTAB", "LF", "LWSP", "OCTET", "SP", "VCHAR", "WSP",
];

/**
 * A numeric value: one number, a dotted concatenation, or a range.
 *
 * @param {string} base
 * @param {string} digit
 */
const numeric = (base, digit) =>
  new RegExp(`%[${base}${base.toUpperCase()}]${digit}+((\\.${digit}+)+|-${digit}+)?`);

// Terminals are single tokens, so a tree holds a handful of nodes per rule and
// not one per character. A rule has no closing delimiter: the scanner finds its
// end, which keeps the grammar LR(1) with no conflicts to resolve at run time.
//
// The end of a rule also closes what is open, and elements may be missing. So a
// half-typed rule stays a rule, and does not disturb the ones after it. Telling
// the user what is missing is up to the language server.
module.exports = grammar({
  name: "abnf",

  externals: $ => [$._rule_end, $._error_sentinel],

  extras: $ => [/\s/, $.comment],

  rules: {
    source_file: $ => repeat($.rule),

    rule: $ => seq(
      // Names are case-insensitive, and a grammar may define the core rules itself.
      field("name", choice($.rulename, alias($.core_rulename, $.rulename))),
      optional(seq(
        field("operator", choice("=", "=/")),
        optional(field("definition", $._alternation)),
      )),
      $._rule_end,
    ),

    _alternation: $ => choice($._concatenation, $.alternation),
    alternation: $ => seq($._concatenation, repeat1(seq("/", optional($._concatenation)))),

    _concatenation: $ => choice($._repetition, $.concatenation),
    concatenation: $ => seq($._repetition, repeat1($._repetition)),

    _repetition: $ => choice($._element, $.repetition),
    repetition: $ => prec.right(seq($.repeat, optional($._element))),

    // `*`, `1*`, `*2`, `1*2`, `3`, and the `#` list forms of RFC 9110, section 5.6.1.
    repeat: _ => token(choice(/[0-9]+/, /[0-9]*[*#][0-9]*/)),

    _element: $ => choice(
      $.rulename,
      $.core_rulename,
      $.group,
      $.option,
      $.string,
      $.number,
      $.prose,
    ),

    group: $ => seq("(", optional($._alternation), choice(")", $._rule_end)),
    option: $ => seq("[", optional($._alternation), choice("]", $._rule_end)),

    string: $ => seq(
      optional(field("prefix", $.string_prefix)),
      field("value", $.quoted_string),
    ),
    string_prefix: _ => /%[sSiI]/,
    quoted_string: _ => /"[^"\r\n]*"/,

    number: $ => choice($.binary, $.decimal, $.hexadecimal),
    binary: _ => numeric("b", "[01]"),
    decimal: _ => numeric("d", "[0-9]"),
    hexadecimal: _ => numeric("x", "[0-9a-fA-F]"),

    prose: _ => /<[^>\r\n]*>/,

    // Both match `DIGIT`, and the token listed first wins a tie. Precedence would
    // not do: it beats length, and would split `digit1-9` after `digit`.
    core_rulename: _ => new RustRegex(`(?i)${CORE_RULES.join("|")}`),
    // Underscores are not valid, but common enough in the wild to keep whole.
    rulename: _ => /[a-zA-Z][a-zA-Z0-9_-]*/,

    comment: _ => /;[^\r\n]*/,
  },
});

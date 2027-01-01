// Finds the end of a rule, the one thing in ABNF that needs more than one token
// of lookahead: `a = b c` continues a rule, but `a = b` followed by `c =` on the
// next line starts a new one.

#include "tree_sitter/parser.h"

enum TokenType {
  RULE_END,
  ERROR_SENTINEL,
};

static inline bool is_blank(int32_t c) { return c == ' ' || c == '\t'; }

static inline bool is_newline(int32_t c) { return c == '\n' || c == '\r'; }

static inline bool is_alpha(int32_t c) {
  return (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z');
}

static inline bool is_name(int32_t c) {
  return is_alpha(c) || (c >= '0' && c <= '9') || c == '-' || c == '_';
}

static inline void skip_blanks(TSLexer *lexer) {
  while (is_blank(lexer->lookahead)) lexer->advance(lexer, false);
}

void *tree_sitter_abnf_external_scanner_create(void) { return NULL; }

void tree_sitter_abnf_external_scanner_destroy(void *payload) { (void)payload; }

unsigned tree_sitter_abnf_external_scanner_serialize(void *payload, char *buffer) {
  (void)payload;
  (void)buffer;
  return 0;
}

void tree_sitter_abnf_external_scanner_deserialize(void *payload, const char *buffer,
                                                   unsigned length) {
  (void)payload;
  (void)buffer;
  (void)length;
}

bool tree_sitter_abnf_external_scanner_scan(void *payload, TSLexer *lexer,
                                            const bool *valid_symbols) {
  (void)payload;

  // Every external token is valid during error recovery. Leave that to the parser.
  if (!valid_symbols[RULE_END] || valid_symbols[ERROR_SENTINEL]) return false;

  // The token is empty: everything read from here on is lookahead.
  lexer->result_symbol = RULE_END;
  lexer->mark_end(lexer);

  skip_blanks(lexer);
  if (lexer->eof(lexer)) return true;
  // Something else on this line. A trailing comment still belongs to the rule.
  if (!is_newline(lexer->lookahead)) return false;

  // Look past blank lines and whole-line comments for the next line of ABNF.
  bool indented;
  for (;;) {
    while (is_newline(lexer->lookahead)) lexer->advance(lexer, false);
    indented = is_blank(lexer->lookahead);
    skip_blanks(lexer);
    if (lexer->eof(lexer)) return true;
    if (lexer->lookahead == ';') {
      while (!lexer->eof(lexer) && !is_newline(lexer->lookahead)) lexer->advance(lexer, false);
    } else if (!is_newline(lexer->lookahead)) {
      break;
    }
  }

  // A continuation line has to be indented.
  if (!indented) return true;

  // Rule lists copied out of an RFC are indented as a whole, so an indented line
  // that reads `name =` starts a rule too. `=` cannot appear inside a definition.
  if (!is_alpha(lexer->lookahead)) return false;
  while (is_name(lexer->lookahead)) lexer->advance(lexer, false);
  skip_blanks(lexer);
  return lexer->lookahead == '=';
}

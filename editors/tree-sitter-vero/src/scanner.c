#include "tree_sitter/parser.h"

// Newlines are normally trivia. When a statement or declaration can end,
// emit a separator unless the grammar lets the next line continue it.
enum TokenType { LINE_BREAK, ELSE_LINE, SIGNATURE_LINE, FIELD_COMMA_LINE, HEAD_OPERAND_END };

void *tree_sitter_vero_external_scanner_create(void) { return NULL; }
void tree_sitter_vero_external_scanner_destroy(void *payload) { (void)payload; }
unsigned tree_sitter_vero_external_scanner_serialize(void *payload, char *buffer) {
  (void)payload;
  (void)buffer;
  return 0;
}
void tree_sitter_vero_external_scanner_deserialize(void *payload,
                                                   const char *buffer,
                                                   unsigned length) {
  (void)payload;
  (void)buffer;
  (void)length;
}

static bool identifier_byte(int32_t c) {
  return (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') ||
         (c >= '0' && c <= '9') || c == '_';
}

static bool keyword(TSLexer *lexer, const char *word) {
  for (; *word; ++word) {
    if (lexer->lookahead != *word) return false;
    lexer->advance(lexer, false);
  }
  return !identifier_byte(lexer->lookahead);
}

bool tree_sitter_vero_external_scanner_scan(void *payload, TSLexer *lexer,
                                           const bool *valid) {
  (void)payload;
  // Recovery asks for every external token at once.
  if (valid[LINE_BREAK] && valid[ELSE_LINE] && valid[SIGNATURE_LINE] &&
      valid[FIELD_COMMA_LINE] && valid[HEAD_OPERAND_END]) return false;
  while (lexer->lookahead == ' ' || lexer->lookahead == '\t')
    lexer->advance(lexer, true);
  int32_t next = lexer->lookahead;
  if (valid[HEAD_OPERAND_END] && (next == '{' || next == '\r' || next == '\n')) {
    // A bare transfer or open range in a control head leaves the body brace
    // (or the newline before it) for the enclosing rule.
    lexer->mark_end(lexer);
    lexer->result_symbol = HEAD_OPERAND_END;
    return true;
  }
  if (next != '\r' && next != '\n') return false;
  if (lexer->lookahead == '\r') lexer->advance(lexer, false);
  if (lexer->lookahead == '\n') lexer->advance(lexer, false);
  lexer->mark_end(lexer);

  if (valid[ELSE_LINE] || valid[SIGNATURE_LINE] || valid[FIELD_COMMA_LINE]) {
    // Look past blank lines and comments, but leave them in the input.
    for (;;) {
      switch (lexer->lookahead) {
        case ' ': case '\t': case '\r': case '\n':
          lexer->advance(lexer, false);
          continue;
        case '#':
          do lexer->advance(lexer, false);
          while (!lexer->eof(lexer) && lexer->lookahead != '\r' && lexer->lookahead != '\n');
          continue;
      }
      break;
    }
    int32_t next = lexer->lookahead;
    if (valid[ELSE_LINE] && next == 'e' && keyword(lexer, "else")) {
      lexer->result_symbol = ELSE_LINE;
      return true;
    }
    if (valid[SIGNATURE_LINE] && (next == '{' ||
        (next == 'f' && keyword(lexer, "from")) ||
        (next == 'w' && keyword(lexer, "where")) ||
        (next == 'v' && keyword(lexer, "via")) ||
        (next == 'r' && keyword(lexer, "requires")) ||
        (next == '-' && keyword(lexer, "-") && lexer->lookahead == '>'))) {
      lexer->result_symbol = SIGNATURE_LINE;
      return true;
    }
    if (valid[FIELD_COMMA_LINE] && next == ',') {
      lexer->result_symbol = FIELD_COMMA_LINE;
      return true;
    }
  }
  if (!valid[LINE_BREAK]) return false;
  // A pipe at the start of the next line continues the expression:
  // suppress the separator so the parser sees the operator instead.
  while (lexer->lookahead == ' ' || lexer->lookahead == '\t')
    lexer->advance(lexer, false);
  if (lexer->lookahead == '|') {
    lexer->advance(lexer, false);
    if (lexer->lookahead == '>') return false;
  }
  lexer->result_symbol = LINE_BREAK;
  return true;
}

#include "tree_sitter/parser.h"
#include <string.h>

// Newlines are normally trivia. When a statement or declaration can end,
// emit a separator unless the grammar lets the next line continue it.
enum TokenType {
  LINE_BREAK,
  ELSE_LINE,
  SIGNATURE_LINE,
  FIELD_COMMA_LINE,
  HEAD_OPERAND_END,
  BLOCK_END,
  IMPL_TAIL,
  CLOSURE_TAIL,
  BROKEN_CALL,
  BROKEN_GROUP,
  BAR_GAP,
  ARROW_GAP,
  BROKEN_CONST,
  OPEN_ARGUMENTS,
  EQUALS_GAP,
  IN_GAP,
  RECORD_END,
  CALL_END,
  GROUP_END,
  SOFT_BREAK,
  BLOCK_CLOSE,
  GROUP_CLOSE,
  CAPTURE_TAKE
};

void *tree_sitter_vero_external_scanner_create(void) { return NULL; }
void tree_sitter_vero_external_scanner_destroy(void *payload) { (void)payload; }
unsigned tree_sitter_vero_external_scanner_serialize(void *payload,
                                                     char *buffer) {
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
    if (lexer->lookahead != *word)
      return false;
    lexer->advance(lexer, false);
  }
  return !identifier_byte(lexer->lookahead);
}

static void step(TSLexer *l) { l->advance(l, false); }

static bool emit(TSLexer *l, enum TokenType type) {
  l->result_symbol = type;
  return true;
}

static void trivia(TSLexer *l) {
  for (;;) {
    if (l->lookahead == '#') {
      while (!l->eof(l) && l->lookahead != '\n')
        step(l);
    } else if (l->lookahead == ' ' || l->lookahead == '\t' ||
               l->lookahead == '\r' || l->lookahead == '\n')
      step(l);
    else
      return;
  }
}

// Lookahead never consumes the inspected body. Tree-sitter tracks the
// furthest byte read, so edits to a balancing delimiter invalidate the opener.
static void quoted(TSLexer *l) {
  step(l);
  while (!l->eof(l) && l->lookahead != '\n') {
    int c = l->lookahead;
    step(l);
    if (c == '"')
      break;
    if (c == '\\' && !l->eof(l))
      step(l);
  }
}

// A disposable token cursor for lookahead. No scanner state survives an edit.
// Never count delimiters or operators in comments, strings or byte literals.
enum {
  NAME = 256,
  LIT,
  ARROW,
  RESULT,
  CATCH,
  BIND,
  IF,
  SELF,
  TAKE,
  MODE,
  OP,
  RANGE,
  PREFIX
};
typedef struct {
  TSLexer *l;
  int token;
  bool line;
  bool type_prefix;
  bool member;
  enum { OTHER, TYPE_NAME, TYPE_PREFIX, BOOLEAN, CONSTANT } role;
} Cursor;

// Reserved words that otherwise scan as NAME. `view` is a legal member.
static bool reserved_name(const char *word) {
  static const char *const reserved[] = {
      "as", "break", "comptime", "const", "continue", "defer", "dyn", "else",
      "enum", "extern", "fail", "false", "fn", "for", "impl", "import", "in",
      "kernel", "match", "opaque", "portable", "pub", "region", "return",
      "scope", "some", "struct", "trait", "true", "type", "unsafe"};
  for (unsigned i = 0; i < sizeof reserved / sizeof *reserved; i++)
    if (!strcmp(word, reserved[i]))
      return true;
  return false;
}

static bool builtin_type(const char *word) {
  static const char *const types[] = {
      "Self", "bool", "void", "never", "int", "uint", "i8", "i16", "i32",
      "i64", "u8", "u16", "u32", "u64", "f32", "f64"};
  for (unsigned i = 0; i < sizeof types / sizeof *types; i++)
    if (!strcmp(word, types[i]))
      return true;
  return false;
}

static void next_token(Cursor *p) {
  TSLexer *l = p->l;
  p->line = false;
  p->type_prefix = false;
  p->member = false;
  p->role = OTHER;
  while (!l->eof(l)) {
    int c = l->lookahead;
    if (c == '#') {
      while (!l->eof(l) && l->lookahead != '\n')
        step(l);
      continue;
    }
    if (c == '\n' || c == '\r')
      p->line = true;
    else if (c != ' ' && c != '\t')
      break;
    step(l);
  }
  int c = l->lookahead;
  if (l->eof(l)) {
    p->token = 0;
    return;
  }
  if (c == '"') {
    quoted(l);
    p->token = LIT;
    return;
  }
  if (c == '\'') {
    step(l);
    while (!l->eof(l) && l->lookahead != '\n') {
      int ch = l->lookahead;
      step(l);
      if (ch == '\'')
        break;
      if (ch == '\\' && !l->eof(l))
        step(l);
    }
    p->token = LIT;
    return;
  }
  if (identifier_byte(c)) {
    char word[16] = {0};
    unsigned i = 0;
    bool after_dot = p->token == '.';
    bool index = after_dot && c >= '0' && c <= '9', separator = false;
    do {
      if (index) {
        int ch = l->lookahead;
        index = (ch >= '0' && ch <= '9') || (ch == '_' && !separator);
        separator = ch == '_';
      }
      if (i < sizeof word - 1)
        word[i++] = (char)l->lookahead;
      step(l);
    } while (identifier_byte(l->lookahead));
    p->token = c >= '0' && c <= '9' ? LIT : NAME;
    p->type_prefix = !strcmp(word, "dyn") || !strcmp(word, "some") ||
                     !strcmp(word, "opaque") || !strcmp(word, "read") ||
                     !strcmp(word, "pure") || !strcmp(word, "unsafe") ||
                     !strcmp(word, "fn") || !strcmp(word, "fnptr");
    if (!strcmp(word, "catch"))
      p->token = CATCH;
    if (!strcmp(word, "let") || !strcmp(word, "var"))
      p->token = BIND;
    if (!strcmp(word, "if"))
      p->token = IF;
    if (!strcmp(word, "self"))
      p->token = SELF;
    if (!strcmp(word, "not") || !strcmp(word, "deref") || !strcmp(word, "move"))
      p->token = PREFIX;
    if (!strcmp(word, "take"))
      p->token = TAKE;
    if (!strcmp(word, "mut") || !strcmp(word, "own") || !strcmp(word, "once") ||
        !strcmp(word, "ref"))
      p->token = MODE;
    if (!strcmp(word, "and") || !strcmp(word, "or") ||
        !strcmp(word, "implements"))
      p->token = OP;
    bool name = p->token == NAME && !reserved_name(word);
    p->member = (index && !separator) || (after_dot && name && !builtin_type(word));
    if (!strcmp(word, "const"))
      p->role = CONSTANT;
    else if (!strcmp(word, "true") || !strcmp(word, "false"))
      p->role = BOOLEAN;
    else if (p->type_prefix || p->token == MODE || p->token == TAKE ||
             !strcmp(word, "view"))
      p->role = TYPE_PREFIX;
    else if (name)
      p->role = TYPE_NAME;
    return;
  }
  step(l);
  p->token = c;
  if ((c == '=' || c == '-') && l->lookahead == '>') {
    step(l);
    p->token = c == '=' ? ARROW : RESULT;
  } else if (c == '.' && l->lookahead == '.') {
    step(l);
    if (l->lookahead == '=')
      step(l);
    p->token = RANGE;
  } else if ((c == '?' || c == '<' || c == '>') && l->lookahead == c) {
    step(l);
    p->token = OP;
  } else if (c < 128 && strchr("=!<>", c) && l->lookahead == '=') {
    step(l);
    p->token = OP;
  }
}

static bool accept(Cursor *p, int t) {
  if (p->token != t)
    return false;
  next_token(p);
  return true;
}
static int closer(int t) {
  return t == '(' ? ')' : t == '[' ? ']' : t == '{' ? '}' : 0;
}
static bool balanced(Cursor *p, unsigned depth) {
  int end = closer(p->token);
  if (!end || !depth)
    return false;
  next_token(p);
  while (p->token && p->token != ')' && p->token != ']' && p->token != '}') {
    if (closer(p->token)) {
      if (!balanced(p, depth - 1))
        return false;
    } else
      next_token(p);
  }
  return accept(p, end);
}

// Only a receiver-free suffix can cross a missing impl close. Inspect the
// complete signature and bodies, leaving any written container brace intact.
static bool ambiguous_member(TSLexer *l) {
  Cursor p = {.l = l};
  next_token(&p);
  if (!accept(&p, NAME))
    return false;
  if (p.token == '[' && !balanced(&p, 256))
    return false;
  if (!accept(&p, '('))
    return false;
  while (p.token && p.token != ')') {
    if (p.token == SELF || p.token == '}')
      return false;
    if (closer(p.token)) {
      if (!balanced(&p, 256))
        return false;
    } else
      next_token(&p);
  }
  if (!accept(&p, ')'))
    return false;
  while (p.token && p.token != '{') {
    if (p.token == '}' || p.token == ';')
      return false;
    if (closer(p.token)) {
      if (!balanced(&p, 256))
        return false;
    } else
      next_token(&p);
  }
  return balanced(&p, 256) && !p.token;
}

static bool pattern(Cursor *p, unsigned depth) {
  if (!depth)
    return false;
  do {
    while (accept(p, MODE) || accept(p, TAKE)) {
    }
    if (accept(p, '-')) {
      if (!accept(p, LIT))
        return false;
    } else if (p->token != '(' && !accept(p, LIT) && !accept(p, RANGE)) {
      accept(p, '.');
      if (!accept(p, NAME))
        return false;
      while (accept(p, '.'))
        if (!accept(p, NAME))
          return false;
    }
    if (p->token == '(' || p->token == '{') {
      int end = closer(p->token);
      next_token(p);
      while (p->token != end) {
        if (end == '}' && accept(p, NAME)) {
          if (accept(p, ':') && !pattern(p, depth - 1))
            return false;
        } else if (!pattern(p, depth - 1))
          return false;
        if (!accept(p, ','))
          break;
      }
      if (!accept(p, end))
        return false;
    }
  } while (accept(p, '|') || accept(p, RANGE));
  return true;
}

static bool binary_operator(int t) {
  return t == OP || (t > 0 && t < 128 && strchr("+-*/%&|^<>", t));
}

static bool guard(Cursor *p, unsigned depth, bool statement);

static bool scan_type_expr(Cursor *p, unsigned depth);

// Bare paths are types. Only `const` opens expression grammar here.
static bool scan_type_args(Cursor *p, unsigned depth) {
  if (!depth || !accept(p, '['))
    return false;
  do {
    trivia(p->l);
    if (p->role == TYPE_NAME && p->l->lookahead == '=') {
      step(p->l);
      next_token(p);
    }
    if (p->role == CONSTANT) {
      next_token(p);
      if (!guard(p, depth - 1, false))
        return false;
    } else if (p->token == LIT || p->role == BOOLEAN)
      next_token(p);
    else if (!scan_type_expr(p, depth - 1))
      return false;
  } while (accept(p, ','));
  return accept(p, ']');
}

static bool scan_type_expr(Cursor *p, unsigned depth) {
  if (!depth)
    return false;
  while (p->role == TYPE_PREFIX)
    next_token(p);
  if (accept(p, '(')) {
    if (p->token != ')') {
      do {
        if (!scan_type_expr(p, depth - 1))
          return false;
      } while (accept(p, ','));
    }
    if (!accept(p, ')'))
      return false;
    if (accept(p, RESULT))
      return scan_type_expr(p, depth - 1);
  } else if (accept(p, '[')) {
    if (!scan_type_expr(p, depth - 1) || !accept(p, ']'))
      return false;
  } else {
    do {
      if (p->role != TYPE_NAME)
        return false;
      next_token(p);
      if (p->token == '[' && !scan_type_args(p, depth - 1))
        return false;
    } while (accept(p, '.'));
  }
  accept(p, '?');
  return !accept(p, '!') || scan_type_expr(p, depth - 1);
}

// A block starts a new statement layout, even inside a parenthesized guard.
// Require complete initializers and expressions on both sides of separators.
static bool guard_block(Cursor *p, unsigned depth) {
  if (!depth || !accept(p, '{'))
    return false;
  do {
    if (accept(p, BIND)) {
      if (!pattern(p, depth))
        return false;
      if (accept(p, ':') && !scan_type_expr(p, depth))
        return false;
      if (!accept(p, '='))
        return false;
    }
    if (!guard(p, depth, true))
      return false;
    if (p->token != '}' && !accept(p, ';') && !p->line)
      return false;
  } while (p->token != '}');
  return accept(p, '}');
}

// Lookahead needs complete operands, not precedence. In particular a balanced
// group with an unfinished comparison must not turn an arrow into a fence.
static bool guard(Cursor *p, unsigned depth, bool statement) {
  if (!depth)
    return false;
  bool operand = true;
  while (p->token && p->token != ARROW && p->token != ',' && p->token != ')' &&
         p->token != ']') {
    int t = p->token;
    if (statement && (t == '}' || t == ';' || (!operand && p->line)))
      break;
    if (t == '{' && operand) {
      if (!guard_block(p, depth - 1))
        return false;
      operand = false;
    } else if (t == '(' || t == '[') {
      int end = closer(t);
      next_token(p);
      while (p->token != end) {
        if (!guard(p, depth - 1, false))
          return false;
        if (!accept(p, ','))
          break;
      }
      if (!accept(p, end))
        return false;
      operand = false;
    } else if (accept(p, '.')) {
      if (!operand && p->token == '[') {
        if (!scan_type_args(p, depth))
          return false;
      } else if (p->member && (!operand || p->token == NAME))
        next_token(p);
      else
        return false;
      operand = false;
    } else if (operand) {
      if (accept(p, PREFIX) || accept(p, MODE) || accept(p, TAKE) ||
          accept(p, '-') || accept(p, '~'))
        continue;
      if (!accept(p, NAME) && !accept(p, LIT) && !accept(p, SELF))
        return false;
      operand = false;
    } else if (!accept(p, '?')) {
      if (!binary_operator(t) && t != RANGE)
        return false;
      next_token(p);
      operand = true;
    }
  }
  return !operand;
}

static bool arm_head(Cursor *p) {
  return pattern(p, 256) && (!accept(p, IF) || guard(p, 256, false)) &&
         p->token == ARROW;
}

static bool parameters(Cursor *p, bool partial);

static bool callback_head(Cursor *p) {
  if (accept(p, TAKE) && (p->token != '(' || !balanced(p, 256)))
    return false;
  while (accept(p, MODE)) {
  }
  if (!parameters(p, false))
    return false;
  if (accept(p, RESULT)) {
    // Consume the result header only. An expression operator starts the
    // body; a later brace cannot retroactively make it a block callback.
    accept(p, '!');
    do {
      while (p->type_prefix || p->token == MODE || p->token == TAKE)
        next_token(p);
      if (p->token == '(') {
        if (!balanced(p, 256))
          return false;
      } else {
        do {
          if (!accept(p, NAME))
            return false;
          if (p->token == '[' && !balanced(p, 256))
            return false;
        } while (accept(p, '.'));
      }
      accept(p, '?');
    } while (accept(p, RESULT) || accept(p, '!'));
  }
  return true;
}

static bool parameters(Cursor *p, bool partial) {
  bool open = accept(p, '|');
  if (!open && !partial)
    return false;
  bool written = false;
  while (p->token != '|') {
    while (accept(p, MODE) || accept(p, TAKE)) {
    }
    if (!accept(p, NAME))
      return false;
    written = true;
    if (accept(p, ':')) {
      if (p->token == ',' || p->token == '|')
        return false;
      // balanced skips nested arrows. At top level only a callable's
      // parameter tuple can introduce a type arrow; leave others for BAR_GAP.
      bool tuple = false;
      while (p->token && p->token != ',' && p->token != '|') {
        if (p->token == RESULT && !tuple)
          break;
        tuple = p->token == '(';
        if (p->token == '}' || p->token == ')' || p->token == ']')
          return false;
        if (closer(p->token)) {
          if (!balanced(p, 256))
            return false;
        } else
          next_token(p);
      }
    }
    if (!accept(p, ','))
      break;
  }
  bool close = accept(p, '|');
  return partial ? written && open != close && p->token == RESULT
                 : open && close;
}

static bool parens(TSLexer *l, const bool *valid) {
  bool call = valid[BROKEN_CALL];
  if (!call) {
    step(l);
    l->mark_end(l);
  }
  Cursor p = {.l = l};
  next_token(&p);
  bool handler = false, first = true;
  bool expression_callback = false;
  while (p.token && p.token != '}' && p.token != ']' && p.token != ')') {
    bool body = false;
    if (call && first) {
      if (callback_head(&p)) {
        body = p.token == '{';
        expression_callback |= !body;
      }
      first = false;
      if (!p.token || p.token == ')' || p.token == '}')
        break;
    }
    if (!call && handler && p.line && arm_head(&p))
      return emit(l, BROKEN_GROUP);
    if (!call && accept(&p, CATCH)) {
      if (!pattern(&p, 256) || !accept(&p, ARROW))
        return false;
      handler = true;
      // The handler itself may start on its own line.
      p.line = false;
      continue;
    }
    if (accept(&p, ',')) {
      first = true;
      continue;
    }
    if (closer(p.token)) {
      if (!balanced(&p, 256)) {
        if (call && body && accept(&p, ')') && p.token == '?')
          return emit(l, BROKEN_CALL);
        return false;
      }
      if (call && body && accept(&p, '?') &&
          (p.line || !p.token || p.token == '}'))
        return emit(l, BROKEN_CALL);
    } else
      next_token(&p);
  }
  return call && expression_callback &&
         p.token != ')' && valid[OPEN_ARGUMENTS] && emit(l, OPEN_ARGUMENTS);
}

bool tree_sitter_vero_external_scanner_scan(void *payload, TSLexer *lexer,
                                            const bool *valid) {
  (void)payload;
  // In recovery, retain real synchronization tokens, never gap markers.
  bool recovery = valid[LINE_BREAK] && valid[ELSE_LINE] &&
                  valid[SIGNATURE_LINE] && valid[FIELD_COMMA_LINE] &&
                  valid[HEAD_OPERAND_END];
  while (lexer->lookahead == ' ' || lexer->lookahead == '\t')
    lexer->advance(lexer, true);
  int32_t next = lexer->lookahead;
  lexer->mark_end(lexer);
  if (recovery) {
    if (next != '\r' && next != '\n')
      return false;
    step(lexer);
    lexer->mark_end(lexer);
    return emit(lexer, LINE_BREAK);
  }
  // Parentheses after `take` always open a capture list. Keep the
  // intervening trivia outside the token, including across a line break.
  if (valid[CAPTURE_TAKE] && next == 't') {
    if (!keyword(lexer, "take"))
      return false;
    lexer->mark_end(lexer);
    trivia(lexer);
    return lexer->lookahead == '(' && emit(lexer, CAPTURE_TAKE);
  }
  // A newline at a fence is not trivia. Leave it for the enclosing list
  // so recovery can insert the missing closer without eating a sibling.
  if (valid[BLOCK_CLOSE] || valid[GROUP_CLOSE]) {
    if (next != (valid[BLOCK_CLOSE] ? '}' : ')'))
      return false;
    step(lexer);
    lexer->mark_end(lexer);
    return emit(lexer, valid[BLOCK_CLOSE] ? BLOCK_CLOSE : GROUP_CLOSE);
  }
  if (valid[CALL_END] && next == '?')
    return emit(lexer, CALL_END);
  if (valid[GROUP_END] && (next == '\r' || next == '\n'))
    return emit(lexer, GROUP_END);
  if (valid[BROKEN_CALL] && next != '\n' && next != '\r')
    return parens(lexer, valid);
  if (next == '(' && valid[BROKEN_GROUP])
    return parens(lexer, valid);
  if (valid[CLOSURE_TAIL] && next == '{') {
    step(lexer);
    lexer->mark_end(lexer);
    Cursor body = {.l = lexer, .token = '{'};
    return balanced(&body, 256) && !body.token && emit(lexer, CLOSURE_TAIL);
  }
  if (valid[BAR_GAP] && next != '\n' && next != '\r') {
    Cursor p = {.l = lexer};
    next_token(&p);
    return parameters(&p, true) && emit(lexer, BAR_GAP);
  }
  if (valid[ARROW_GAP] &&
      (next == '>' || next == '=' || identifier_byte(next))) {
    if (next == '>' || next == '=') {
      step(lexer);
      if (next == '=' && lexer->lookahead == '>')
        return false;
      lexer->mark_end(lexer);
    }
    return emit(lexer, ARROW_GAP);
  }
  if (valid[BROKEN_CONST] && next == 'c' && keyword(lexer, "const")) {
    lexer->mark_end(lexer);
    Cursor p = {.l = lexer};
    next_token(&p);
    bool trailing_op = false;
    while (p.token && p.token != ',' && p.token != ']') {
      int t = p.token;
      if (t == '}' || t == ')')
        return false;
      trailing_op = binary_operator(t);
      if (closer(t)) {
        if (!balanced(&p, 256))
          return false;
      } else
        next_token(&p);
    }
    return trailing_op && p.token && emit(lexer, BROKEN_CONST);
  }
  if (valid[EQUALS_GAP] && identifier_byte(next))
    return emit(lexer, EQUALS_GAP);
  if (valid[IN_GAP] && identifier_byte(next)) {
    // A condition can continue after a name without a missing `in`.
    Cursor p = {.l = lexer};
    next_token(&p);
    return p.token != OP && p.token != CATCH &&
           (p.token != NAME || p.role == TYPE_NAME) && emit(lexer, IN_GAP);
  }
  if (valid[RECORD_END] && next == 'i')
    return keyword(lexer, "in") && emit(lexer, RECORD_END);
  if (valid[IMPL_TAIL] && next == 'f' && keyword(lexer, "fn")) {
    return ambiguous_member(lexer) && emit(lexer, IMPL_TAIL);
  }
  if (valid[BLOCK_END] && (lexer->eof(lexer) || next == ')'))
    return emit(lexer, BLOCK_END);
  if (valid[HEAD_OPERAND_END] &&
      (next == '{' || next == '\r' || next == '\n')) {
    // A bare transfer or open range in a control head leaves the body brace
    // (or the newline before it) for the enclosing rule.
    lexer->mark_end(lexer);
    lexer->result_symbol = HEAD_OPERAND_END;
    return true;
  }
  if (next != '\r' && next != '\n')
    return false;
  if (lexer->lookahead == '\r')
    lexer->advance(lexer, false);
  if (lexer->lookahead == '\n')
    lexer->advance(lexer, false);
  lexer->mark_end(lexer);

  if (valid[BLOCK_END]) {
    trivia(lexer);
    if (lexer->eof(lexer) || keyword(lexer, "fn") || keyword(lexer, "pub"))
      return emit(lexer, BLOCK_END);
  }
  if (valid[ELSE_LINE] || valid[SIGNATURE_LINE] || valid[FIELD_COMMA_LINE]) {
    trivia(lexer);
    int32_t next = lexer->lookahead;
    if (valid[ELSE_LINE] && next == 'e' && keyword(lexer, "else")) {
      lexer->result_symbol = ELSE_LINE;
      return true;
    }
    if (valid[SIGNATURE_LINE] &&
        (next == '{' || (next == 'l' && keyword(lexer, "lends")) ||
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
  if (!valid[LINE_BREAK])
    return valid[SOFT_BREAK] && emit(lexer, SOFT_BREAK);
  // A pipe at the start of the next line continues the expression:
  // suppress the separator so the parser sees the operator instead.
  while (lexer->lookahead == ' ' || lexer->lookahead == '\t')
    lexer->advance(lexer, false);
  if (lexer->lookahead == '|') {
    lexer->advance(lexer, false);
    if (lexer->lookahead == '>')
      return emit(lexer, SOFT_BREAK);
  }
  lexer->result_symbol = LINE_BREAK;
  return true;
}

use curvebook_transform_core::TransformError;

use super::{MAX_STRING_LITERAL_BYTES, MAX_TOKENS};

#[derive(Debug, Clone, PartialEq)]
pub(super) enum TokenKind {
    Number(f64),
    Text(String),
    BracketIdent(String),
    Ident(String),
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Caret,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
    Bang,
    LParen,
    RParen,
    Comma,
}

#[derive(Debug, Clone)]
pub(super) struct Token {
    pub(super) pos: usize,
    pub(super) end: usize,
    pub(super) kind: TokenKind,
}

struct Lexer<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
    base_offset: usize,
}

impl<'a> Lexer<'a> {
    fn new(src: &'a str, base_offset: usize) -> Self {
        Self { src, bytes: src.as_bytes(), pos: 0, base_offset }
    }

    fn err(&self, rel: usize, msg: impl Into<String>) -> TransformError {
        TransformError::ParseError { position: self.base_offset + rel, message: msg.into() }
    }

    fn peek_byte(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn next_char(&self) -> Option<char> {
        self.src.get(self.pos..).and_then(|s| s.chars().next())
    }

    fn skip_whitespace(&mut self) {
        while let Some(b) = self.peek_byte() {
            if b.is_ascii_whitespace() {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn lex_number(&mut self) -> Result<Token, TransformError> {
        let start = self.pos;
        while let Some(b) = self.peek_byte() {
            if b.is_ascii_digit() || b == b'.' {
                self.pos += 1;
            } else {
                break;
            }
        }
        if matches!(self.peek_byte(), Some(b'e' | b'E')) {
            let exp_pos = self.pos;
            let next = self.bytes.get(exp_pos + 1).copied();
            let after = self.bytes.get(exp_pos + 2).copied();
            let has_digits =
                next.is_some_and(|c| c.is_ascii_digit()) || (matches!(next, Some(b'+' | b'-')) && after.is_some_and(|c| c.is_ascii_digit()));
            if has_digits {
                self.pos += 1;
                if matches!(self.peek_byte(), Some(b'+' | b'-')) {
                    self.pos += 1;
                }
                while let Some(b) = self.peek_byte() {
                    if b.is_ascii_digit() {
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
            }
        }
        let slice = self.src.get(start..self.pos).ok_or_else(|| self.err(start, "invalid numeric literal span"))?;
        let val = slice.parse::<f64>().map_err(|_| self.err(start, format!("invalid numeric literal `{slice}`")))?;
        if !val.is_finite() {
            return Err(self.err(start, format!("numeric literal `{slice}` overflows IEEE-754 f64")));
        }
        Ok(Token { pos: self.base_offset + start, end: self.base_offset + self.pos, kind: TokenKind::Number(val) })
    }

    fn lex_string(&mut self, quote: u8) -> Result<Token, TransformError> {
        let start = self.pos;
        self.pos += 1;
        let mut out = String::new();
        while let Some(ch) = self.next_char() {
            if ch == quote as char {
                self.pos += ch.len_utf8();
                return Ok(Token { pos: self.base_offset + start, end: self.base_offset + self.pos, kind: TokenKind::Text(out) });
            }
            if ch == '\\' {
                self.pos += 1;
                let Some(esc) = self.next_char() else {
                    return Err(self.err(start, "unterminated escape sequence in string literal"));
                };
                self.pos += esc.len_utf8();
                let mapped = match esc {
                    'n' => '\n',
                    't' => '\t',
                    'r' => '\r',
                    other => other,
                };
                out.push(mapped);
            } else {
                self.pos += ch.len_utf8();
                out.push(ch);
            }
            if out.len() > MAX_STRING_LITERAL_BYTES {
                return Err(self.err(start, format!("string literal exceeds maximum length ({MAX_STRING_LITERAL_BYTES} bytes)")));
            }
        }
        Err(self.err(start, "unterminated string literal"))
    }

    fn lex_bracket_ident(&mut self) -> Result<Token, TransformError> {
        let start = self.pos;
        self.pos += 1;
        let inner_start = self.pos;
        while let Some(ch) = self.next_char() {
            if ch == ']' {
                let name =
                    self.src.get(inner_start..self.pos).ok_or_else(|| self.err(start, "invalid bracketed column reference span"))?.trim().to_owned();
                self.pos += 1;
                if name.is_empty() {
                    return Err(self.err(start, "empty bracketed column reference `[]`"));
                }
                return Ok(Token { pos: self.base_offset + start, end: self.base_offset + self.pos, kind: TokenKind::BracketIdent(name) });
            }
            self.pos += ch.len_utf8();
        }
        Err(self.err(start, "unclosed `[` in column reference"))
    }

    fn lex_ident(&mut self) -> Result<Token, TransformError> {
        let start = self.pos;
        if self.peek_byte() == Some(b'$') {
            self.pos += 1;
        }
        while let Some(ch) = self.next_char() {
            if ch.is_alphanumeric() || ch == '_' {
                self.pos += ch.len_utf8();
            } else {
                break;
            }
        }
        let ident = self.src.get(start..self.pos).unwrap_or("");
        if ident.is_empty() {
            let ch = self.next_char().unwrap_or('?');
            return Err(self.err(start, format!("unexpected character `{ch}`")));
        }
        if ident == "$" {
            return Err(self.err(start, "expected variable name after `$`"));
        }
        Ok(Token { pos: self.base_offset + start, end: self.base_offset + self.pos, kind: TokenKind::Ident(ident.to_owned()) })
    }

    fn lex_operator(&mut self) -> Result<Token, TransformError> {
        let start = self.pos;
        let Some(b0) = self.peek_byte() else {
            return Err(self.err(start, "unexpected end of formula"));
        };
        let b1 = self.bytes.get(self.pos + 1).copied();
        let (kind, advance) = match (b0, b1) {
            (b'=', Some(b'=')) => (TokenKind::Eq, 2),
            (b'=', _) => (TokenKind::Eq, 1),
            (b'!', Some(b'=')) | (b'<', Some(b'>')) => (TokenKind::Ne, 2),
            (b'!', _) => (TokenKind::Bang, 1),
            (b'<', Some(b'=')) => (TokenKind::Le, 2),
            (b'<', _) => (TokenKind::Lt, 1),
            (b'>', Some(b'=')) => (TokenKind::Ge, 2),
            (b'>', _) => (TokenKind::Gt, 1),
            (b'&', Some(b'&')) => (TokenKind::And, 2),
            (b'|', Some(b'|')) => (TokenKind::Or, 2),
            (b'+', _) => (TokenKind::Plus, 1),
            (b'-', _) => (TokenKind::Minus, 1),
            (b'*', _) => (TokenKind::Star, 1),
            (b'/', _) => (TokenKind::Slash, 1),
            (b'%', _) => (TokenKind::Percent, 1),
            (b'^', _) => (TokenKind::Caret, 1),
            (b'(', _) => (TokenKind::LParen, 1),
            (b')', _) => (TokenKind::RParen, 1),
            (b',', _) => (TokenKind::Comma, 1),
            _ => {
                let ch = self.next_char().unwrap_or('?');
                return Err(self.err(start, format!("unexpected character `{ch}`")));
            }
        };
        self.pos += advance;
        Ok(Token { pos: self.base_offset + start, end: self.base_offset + self.pos, kind })
    }
}

pub(super) fn tokenize(src: &str, base_offset: usize) -> Result<Vec<Token>, TransformError> {
    let mut lexer = Lexer::new(src, base_offset);
    let mut tokens = Vec::new();
    loop {
        lexer.skip_whitespace();
        let Some(b) = lexer.peek_byte() else {
            break;
        };
        if tokens.len() >= MAX_TOKENS {
            return Err(lexer.err(lexer.pos, "formula exceeds maximum token limit"));
        }
        let next_is_digit = lexer.bytes.get(lexer.pos + 1).is_some_and(|c| c.is_ascii_digit());
        let tok = if b.is_ascii_digit() || (b == b'.' && next_is_digit) {
            lexer.lex_number()?
        } else if b == b'"' || b == b'\'' {
            lexer.lex_string(b)?
        } else if b == b'[' {
            lexer.lex_bracket_ident()?
        } else if b == b'$'
            || b == b'_'
            || b.is_ascii_alphabetic()
            || (!b.is_ascii() && lexer.next_char().is_some_and(|ch| ch.is_alphabetic() || ch == '_'))
        {
            lexer.lex_ident()?
        } else {
            lexer.lex_operator()?
        };
        tokens.push(tok);
    }
    Ok(tokens)
}

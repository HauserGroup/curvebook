//! Iterative operator-stack expression parser with depth and node limits.
//!
//! Uses an explicit operator/operand stack so arbitrarily deep inputs never consume call-stack
//! frames (safe on small worker and `wasm32` stacks) while enforcing [`MAX_PARSE_DEPTH`] and
//! [`MAX_AST_NODES`].
//!
//! References:
//! - Aho, A. V., Lam, M. S., Sethi, R. & Ullman, J. D. (2006). *Compilers: Principles, Techniques, and
//!   Tools*, 2nd ed. Addison-Wesley.

use std::collections::HashMap;

use crate::dsl::ast::{BinaryOp, Expr, Token, TokenKind, UnaryOp};
use crate::dsl::lexer::tokenize_with_diagnostic;
use crate::dsl::limits::{MAX_AST_NODES, MAX_PARSE_DEPTH};
use crate::error::{DslDiagnostic, DslSpan, FitError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DelimKind {
    Paren,
    Bracket,
    Brace,
}

impl DelimKind {
    fn open_str(self) -> &'static str {
        match self {
            Self::Paren => "(",
            Self::Bracket => "[",
            Self::Brace => "{",
        }
    }

    fn close_str(self) -> &'static str {
        match self {
            Self::Paren => ")",
            Self::Bracket => "]",
            Self::Brace => "}",
        }
    }
}

struct ParseError {
    line: usize,
    column: usize,
    diagnostic: DslDiagnostic,
}

impl ParseError {
    fn new(line: usize, column: usize, diagnostic: DslDiagnostic) -> Self {
        Self { line, column, diagnostic }
    }

    fn into_fit_error(self) -> FitError {
        self.diagnostic.into_fit_error(self.line, self.column)
    }
}

enum ParseOp {
    UnaryPlus,
    Unary(UnaryOp),
    Binary(BinaryOp),
    Paren { delim: DelimKind, line: usize, col: usize, span: DslSpan },
    CallStart { tok: Token, open_span: DslSpan, arg_count: usize, bracket: bool },
}

impl ParseOp {
    /// Returns `(precedence, left_associative)` for operators, or `None` for open delimiters.
    fn precedence(&self) -> Option<(u8, bool)> {
        match self {
            Self::Binary(BinaryOp::Or) => Some((1, true)),
            Self::Binary(BinaryOp::And) => Some((2, true)),
            Self::Binary(BinaryOp::Eq | BinaryOp::Ne | BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge) => Some((3, true)),
            Self::Binary(BinaryOp::Add | BinaryOp::Sub) => Some((4, true)),
            Self::Binary(BinaryOp::Mul | BinaryOp::Div | BinaryOp::Rem) => Some((5, true)),
            Self::UnaryPlus | Self::Unary(_) => Some((6, false)),
            Self::Binary(BinaryOp::Pow) => Some((7, false)),
            Self::Paren { .. } | Self::CallStart { .. } => None,
        }
    }

    fn counts_toward_depth(&self) -> bool {
        matches!(self, Self::UnaryPlus | Self::Unary(_) | Self::Binary(BinaryOp::Pow) | Self::Paren { .. } | Self::CallStart { .. })
    }
}

fn infix_binary_op(kind: TokenKind) -> Option<(BinaryOp, u8, bool)> {
    match kind {
        TokenKind::OrOr => Some((BinaryOp::Or, 1, true)),
        TokenKind::AndAnd => Some((BinaryOp::And, 2, true)),
        TokenKind::EqEq | TokenKind::Eq => Some((BinaryOp::Eq, 3, true)),
        TokenKind::NotEq => Some((BinaryOp::Ne, 3, true)),
        TokenKind::Lt => Some((BinaryOp::Lt, 3, true)),
        TokenKind::Le => Some((BinaryOp::Le, 3, true)),
        TokenKind::Gt => Some((BinaryOp::Gt, 3, true)),
        TokenKind::Ge => Some((BinaryOp::Ge, 3, true)),
        TokenKind::Plus => Some((BinaryOp::Add, 4, true)),
        TokenKind::Minus => Some((BinaryOp::Sub, 4, true)),
        TokenKind::Star => Some((BinaryOp::Mul, 5, true)),
        TokenKind::Slash => Some((BinaryOp::Div, 5, true)),
        TokenKind::Percent => Some((BinaryOp::Rem, 5, true)),
        TokenKind::Caret => Some((BinaryOp::Pow, 7, false)),
        _ => None,
    }
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
    line: usize,
    source_len: usize,
    depth: usize,
    nodes: usize,
    ops: Vec<ParseOp>,
    vals: Vec<Expr>,
}

impl<'a> Parser<'a> {
    fn new(tokens: &'a [Token], line: usize, source_len: usize) -> Self {
        Self { tokens, pos: 0, line, source_len, depth: 0, nodes: 0, ops: Vec::new(), vals: Vec::new() }
    }

    fn eof_span(&self) -> DslSpan {
        DslSpan::point(self.source_len)
    }

    fn track_node(&mut self, line: usize, col: usize, span: DslSpan) -> Result<(), ParseError> {
        self.nodes = self.nodes.saturating_add(1);
        if self.nodes > MAX_AST_NODES {
            return Err(ParseError::new(line, col, DslDiagnostic::new(span, format!("Expression AST exceeds maximum nodes ({MAX_AST_NODES})"))));
        }
        Ok(())
    }

    fn check_depth(&self, line: usize, col: usize, span: DslSpan) -> Result<(), ParseError> {
        if self.depth >= MAX_PARSE_DEPTH {
            return Err(ParseError::new(
                line,
                col,
                DslDiagnostic::new(span, format!("Expression nesting exceeds maximum depth ({MAX_PARSE_DEPTH})")),
            ));
        }
        Ok(())
    }

    fn push_op(&mut self, op: ParseOp, line: usize, col: usize, span: DslSpan) -> Result<(), ParseError> {
        if op.counts_toward_depth() {
            self.check_depth(line, col, span)?;
            self.depth += 1;
        }
        self.ops.push(op);
        Ok(())
    }

    fn pop_op(&mut self) -> Option<ParseOp> {
        let op = self.ops.pop()?;
        if op.counts_toward_depth() {
            self.depth = self.depth.saturating_sub(1);
        }
        Some(op)
    }

    fn apply_op(&mut self, op: ParseOp) -> Result<(), ParseError> {
        match op {
            ParseOp::UnaryPlus => Ok(()),
            ParseOp::Unary(uop) => {
                let rhs = self.vals.pop().ok_or_else(|| {
                    ParseError::new(
                        self.line,
                        self.eof_span().start.saturating_add(1),
                        DslDiagnostic::new(self.eof_span(), "Unexpected end of expression"),
                    )
                })?;
                self.vals.push(Expr::Unary { op: uop, rhs: Box::new(rhs) });
                Ok(())
            }
            ParseOp::Binary(bop) => {
                let (Some(rhs), Some(lhs)) = (self.vals.pop(), self.vals.pop()) else {
                    return Err(ParseError::new(
                        self.line,
                        self.eof_span().start.saturating_add(1),
                        DslDiagnostic::new(self.eof_span(), "Unexpected end of expression"),
                    ));
                };
                self.vals.push(Expr::Binary { op: bop, lhs: Box::new(lhs), rhs: Box::new(rhs) });
                Ok(())
            }
            ParseOp::Paren { delim, line, col, span } => Err(ParseError::new(
                line,
                col,
                DslDiagnostic::new(self.eof_span(), format!("Expected `{}`", delim.close_str()))
                    .with_secondary(span, format!("unclosed `{}` opened here", delim.open_str()))
                    .with_hint(format!("Add a matching `{}` to close `{}`.", delim.close_str(), delim.open_str())),
            )),
            ParseOp::CallStart { tok, open_span, bracket, .. } => {
                let (open, close) = if bracket { ("[", "]") } else { ("(", ")") };
                Err(ParseError::new(
                    tok.line,
                    tok.col,
                    DslDiagnostic::new(self.eof_span(), format!("Expected `{close}` after call to `{}`", tok.text))
                        .with_secondary(open_span, format!("unclosed `{open}` for call to `{}` opened here", tok.text))
                        .with_hint(format!("Add a matching `{close}` to close the call to `{}`.", tok.text)),
                ))
            }
        }
    }

    fn pop_ops_above(&mut self, min_prec: u8, left_assoc: bool) -> Result<(), ParseError> {
        while let Some((top_prec, _)) = self.ops.last().and_then(ParseOp::precedence) {
            if top_prec > min_prec || (left_assoc && top_prec == min_prec) {
                if let Some(op) = self.pop_op() {
                    self.apply_op(op)?;
                }
            } else {
                break;
            }
        }
        Ok(())
    }

    fn build_call_expr(tok: Token, args: Vec<Expr>) -> Result<Expr, ParseError> {
        let upper = tok.text.to_ascii_uppercase();
        if upper == "IF" {
            if args.len() != 3 {
                return Err(ParseError::new(
                    tok.line,
                    tok.col,
                    DslDiagnostic::new(tok.span, "`IF(cond, then, else)` requires 3 arguments")
                        .with_hint("Provide condition, then-branch, and else-branch expressions separated by commas."),
                ));
            }
            let mut it = args.into_iter();
            if let (Some(c), Some(t_br), Some(e_br)) = (it.next(), it.next(), it.next()) {
                Ok(Expr::If { cond: Box::new(c), then_br: Box::new(t_br), else_br: Box::new(e_br) })
            } else {
                Err(ParseError::new(tok.line, tok.col, DslDiagnostic::new(tok.span, "Invalid IF arguments")))
            }
        } else if upper == "AND" {
            if args.len() < 2 {
                return Err(ParseError::new(
                    tok.line,
                    tok.col,
                    DslDiagnostic::new(tok.span, "`AND(...)` requires at least 2 arguments")
                        .with_hint("Pass two or more boolean expressions to `AND(a, b, ...)`."),
                ));
            }
            let mut it = args.into_iter();
            let Some(mut acc) = it.next() else {
                return Err(ParseError::new(tok.line, tok.col, DslDiagnostic::new(tok.span, "Invalid AND arguments")));
            };
            for rhs in it {
                acc = Expr::Binary { op: BinaryOp::And, lhs: Box::new(acc), rhs: Box::new(rhs) };
            }
            Ok(acc)
        } else if upper == "OR" {
            if args.len() < 2 {
                return Err(ParseError::new(
                    tok.line,
                    tok.col,
                    DslDiagnostic::new(tok.span, "`OR(...)` requires at least 2 arguments")
                        .with_hint("Pass two or more boolean expressions to `OR(a, b, ...)`."),
                ));
            }
            let mut it = args.into_iter();
            let Some(mut acc) = it.next() else {
                return Err(ParseError::new(tok.line, tok.col, DslDiagnostic::new(tok.span, "Invalid OR arguments")));
            };
            for rhs in it {
                acc = Expr::Binary { op: BinaryOp::Or, lhs: Box::new(acc), rhs: Box::new(rhs) };
            }
            Ok(acc)
        } else if upper == "NOT" && args.len() == 1 {
            if let Some(a) = args.into_iter().next() {
                Ok(Expr::Unary { op: UnaryOp::Not, rhs: Box::new(a) })
            } else {
                Err(ParseError::new(tok.line, tok.col, DslDiagnostic::new(tok.span, "Invalid NOT argument")))
            }
        } else {
            Ok(Expr::Call { name: tok.text, args })
        }
    }

    fn handle_prefix(&mut self) -> Result<bool, ParseError> {
        let tok = &self.tokens[self.pos];
        match tok.kind {
            TokenKind::Plus => {
                self.push_op(ParseOp::UnaryPlus, tok.line, tok.col, tok.span)?;
                self.pos += 1;
                Ok(true)
            }
            TokenKind::Minus => {
                self.track_node(tok.line, tok.col, tok.span)?;
                self.push_op(ParseOp::Unary(UnaryOp::Neg), tok.line, tok.col, tok.span)?;
                self.pos += 1;
                Ok(true)
            }
            TokenKind::Bang => {
                self.track_node(tok.line, tok.col, tok.span)?;
                self.push_op(ParseOp::Unary(UnaryOp::Not), tok.line, tok.col, tok.span)?;
                self.pos += 1;
                Ok(true)
            }
            TokenKind::LParen => {
                self.push_op(ParseOp::Paren { delim: DelimKind::Paren, line: tok.line, col: tok.col, span: tok.span }, tok.line, tok.col, tok.span)?;
                self.pos += 1;
                Ok(true)
            }
            TokenKind::LBracket => {
                self.push_op(
                    ParseOp::Paren { delim: DelimKind::Bracket, line: tok.line, col: tok.col, span: tok.span },
                    tok.line,
                    tok.col,
                    tok.span,
                )?;
                self.pos += 1;
                Ok(true)
            }
            TokenKind::LBrace => {
                self.push_op(ParseOp::Paren { delim: DelimKind::Brace, line: tok.line, col: tok.col, span: tok.span }, tok.line, tok.col, tok.span)?;
                self.pos += 1;
                Ok(true)
            }
            TokenKind::Number => {
                self.track_node(tok.line, tok.col, tok.span)?;
                self.vals.push(Expr::Num(tok.num));
                self.pos += 1;
                Ok(false)
            }
            TokenKind::Ident => self.handle_ident_prefix(),
            _ => Err(ParseError::new(
                tok.line,
                tok.col,
                DslDiagnostic::new(tok.span, format!("Unexpected token `{}`", tok.text))
                    .with_hint("Expected a number, identifier, function call, or opening delimiter here."),
            )),
        }
    }

    fn handle_ident_prefix(&mut self) -> Result<bool, ParseError> {
        let tok = self.tokens[self.pos].clone();
        self.track_node(tok.line, tok.col, tok.span)?;
        let next_kind = self.tokens.get(self.pos + 1).map(|t| t.kind);
        if tok.text.eq_ignore_ascii_case("NOT") && next_kind != Some(TokenKind::LParen) && next_kind.is_some() {
            // Prefix `NOT expr` (only when followed by a prefix token, not when standalone identifier).
            let starts_expr = matches!(
                next_kind,
                Some(
                    TokenKind::Ident
                        | TokenKind::Number
                        | TokenKind::LParen
                        | TokenKind::LBracket
                        | TokenKind::LBrace
                        | TokenKind::Plus
                        | TokenKind::Minus
                        | TokenKind::Bang
                )
            );
            if starts_expr {
                self.push_op(ParseOp::Unary(UnaryOp::Not), tok.line, tok.col, tok.span)?;
                self.pos += 1;
                return Ok(true);
            }
        }
        if next_kind == Some(TokenKind::LParen) {
            if self.tokens.get(self.pos + 2).is_some_and(|t| t.kind == TokenKind::RParen) {
                self.check_depth(tok.line, tok.col, tok.span)?;
                let expr = Self::build_call_expr(tok, Vec::new())?;
                self.vals.push(expr);
                self.pos += 3;
                Ok(false)
            } else {
                let open_span = self.tokens.get(self.pos + 1).map_or(tok.span, |t| t.span);
                self.push_op(ParseOp::CallStart { tok: tok.clone(), open_span, arg_count: 1, bracket: false }, tok.line, tok.col, tok.span)?;
                self.pos += 2;
                Ok(true)
            }
        } else if next_kind == Some(TokenKind::LBracket) {
            let curve_fn = if tok.text.eq_ignore_ascii_case("Y") {
                "__curve_y"
            } else if tok.text.eq_ignore_ascii_case("X") {
                "__curve_x"
            } else {
                return Err(ParseError::new(
                    tok.line,
                    tok.col,
                    DslDiagnostic::new(tok.span, format!("Bracket evaluation `{}[...]` is only supported for `Y[x]` and `X[y]`", tok.text))
                        .with_hint("Use parentheses `(...)` for function calls or `Y[x]` / `X[y]` in `[Transforms]`."),
                ));
            };
            if self.tokens.get(self.pos + 2).is_some_and(|t| t.kind == TokenKind::RBracket) {
                return Err(ParseError::new(tok.line, tok.col, DslDiagnostic::new(tok.span, format!("`{}[...]` requires 1 argument", tok.text))));
            }
            let open_span = self.tokens.get(self.pos + 1).map_or(tok.span, |t| t.span);
            let call_tok = Token { text: curve_fn.to_owned(), ..tok };
            self.push_op(ParseOp::CallStart { tok: call_tok, open_span, arg_count: 1, bracket: true }, tok.line, tok.col, tok.span)?;
            self.pos += 2;
            Ok(true)
        } else {
            self.vals.push(Expr::Ident(tok.text));
            self.pos += 1;
            Ok(false)
        }
    }

    fn handle_infix(&mut self) -> Result<bool, ParseError> {
        let tok = &self.tokens[self.pos];
        let infix_op = infix_binary_op(tok.kind).or_else(|| {
            if tok.kind == TokenKind::Ident {
                if tok.text.eq_ignore_ascii_case("mod") {
                    Some((BinaryOp::Rem, 5, true))
                } else if tok.text.eq_ignore_ascii_case("and") {
                    Some((BinaryOp::And, 2, true))
                } else if tok.text.eq_ignore_ascii_case("or") {
                    Some((BinaryOp::Or, 1, true))
                } else {
                    None
                }
            } else {
                None
            }
        });
        if let Some((bop, prec, left_assoc)) = infix_op {
            let (line, col, span) = (tok.line, tok.col, tok.span);
            self.track_node(line, col, span)?;
            self.pop_ops_above(prec, left_assoc)?;
            self.push_op(ParseOp::Binary(bop), line, col, span)?;
            self.pos += 1;
            return Ok(true);
        }
        match tok.kind {
            TokenKind::Comma => {
                self.pop_ops_above(1, true)?;
                match self.ops.last_mut() {
                    Some(ParseOp::CallStart { arg_count, bracket: false, .. }) => {
                        *arg_count += 1;
                        self.pos += 1;
                        Ok(true)
                    }
                    _ => Err(ParseError::new(
                        tok.line,
                        tok.col,
                        DslDiagnostic::new(tok.span, format!("Unexpected trailing token `{}`", tok.text))
                            .with_hint("Commas are only allowed to separate arguments inside a function call."),
                    )),
                }
            }
            TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => {
                let expected_delim = match tok.kind {
                    TokenKind::RParen => DelimKind::Paren,
                    TokenKind::RBracket => DelimKind::Bracket,
                    _ => DelimKind::Brace,
                };
                let (line, col, span, text) = (tok.line, tok.col, tok.span, tok.text.clone());
                self.pop_ops_above(1, true)?;
                match self.pop_op() {
                    Some(ParseOp::Paren { delim, .. }) if delim == expected_delim => {
                        self.pos += 1;
                        Ok(false)
                    }
                    Some(ParseOp::CallStart { tok: call_tok, open_span, arg_count, bracket })
                        if (bracket && expected_delim == DelimKind::Bracket) || (!bracket && expected_delim == DelimKind::Paren) =>
                    {
                        if self.vals.len() < arg_count {
                            let (open, close) = if bracket { ("[", "]") } else { ("(", ")") };
                            return Err(ParseError::new(
                                call_tok.line,
                                call_tok.col,
                                DslDiagnostic::new(span, format!("Expected `{close}` after call to `{}`", call_tok.text))
                                    .with_secondary(open_span, format!("opening `{open}` for `{}` here", call_tok.text)),
                            ));
                        }
                        let args = self.vals.split_off(self.vals.len() - arg_count);
                        let expr = Self::build_call_expr(call_tok, args)?;
                        self.vals.push(expr);
                        self.pos += 1;
                        Ok(false)
                    }
                    Some(ParseOp::Paren { delim, span: open_span, .. }) => Err(ParseError::new(
                        line,
                        col,
                        DslDiagnostic::new(span, format!("Mismatched closing delimiter `{text}`; expected `{}`", delim.close_str()))
                            .with_secondary(open_span, format!("opening `{}` here", delim.open_str()))
                            .with_hint(format!("Replace `{text}` with `{}` to match `{}`.", delim.close_str(), delim.open_str())),
                    )),
                    Some(ParseOp::CallStart { tok: call_tok, open_span, bracket, .. }) => {
                        let (open, close) = if bracket { ("[", "]") } else { ("(", ")") };
                        Err(ParseError::new(
                            line,
                            col,
                            DslDiagnostic::new(span, format!("Mismatched closing delimiter `{text}`; expected `{close}` after `{}`", call_tok.text))
                                .with_secondary(open_span, format!("opening `{open}` for `{}` here", call_tok.text))
                                .with_hint(format!("Replace `{text}` with `{close}` to close `{}`.", call_tok.text)),
                        ))
                    }
                    _ => Err(ParseError::new(
                        line,
                        col,
                        DslDiagnostic::new(span, format!("Unexpected trailing token `{text}`"))
                            .with_hint(format!("Remove the extra `{text}` or add a matching opening delimiter.")),
                    )),
                }
            }
            _ => Err(ParseError::new(
                tok.line,
                tok.col,
                DslDiagnostic::new(tok.span, format!("Unexpected trailing token `{}`", tok.text))
                    .with_hint("Insert a binary operator (such as `*` or `+`) between expressions."),
            )),
        }
    }

    fn parse(mut self) -> Result<Expr, ParseError> {
        if self.tokens.is_empty() {
            return Err(ParseError::new(
                self.line,
                self.eof_span().start.saturating_add(1),
                DslDiagnostic::new(self.eof_span(), "Unexpected end of expression"),
            ));
        }
        let mut expect_prefix = true;
        while self.pos < self.tokens.len() {
            expect_prefix = if expect_prefix { self.handle_prefix()? } else { self.handle_infix()? };
        }
        if expect_prefix {
            let mut diag = DslDiagnostic::new(self.eof_span(), "Unexpected end of expression");
            if let Some(op) = self.ops.last() {
                match op {
                    ParseOp::Paren { delim, span, .. } => {
                        diag = diag.with_secondary(*span, format!("unclosed `{}` opened here", delim.open_str())).with_hint(format!(
                            "Complete the expression and close `{}` with `{}`.",
                            delim.open_str(),
                            delim.close_str()
                        ));
                    }
                    ParseOp::CallStart { tok, open_span, bracket, .. } => {
                        let (open, close) = if *bracket { ("[", "]") } else { ("(", ")") };
                        diag = diag
                            .with_secondary(*open_span, format!("unclosed `{open}` for `{}` opened here", tok.text))
                            .with_hint(format!("Provide the missing argument and close `{}` with `{close}`.", tok.text));
                    }
                    _ => {}
                }
            }
            return Err(ParseError::new(self.line, self.eof_span().start.saturating_add(1), diag));
        }
        while let Some(op) = self.pop_op() {
            self.apply_op(op)?;
        }
        if self.vals.len() == 1
            && let Some(expr) = self.vals.pop()
        {
            Ok(expr)
        } else {
            Err(ParseError::new(
                self.line,
                self.eof_span().start.saturating_add(1),
                DslDiagnostic::new(self.eof_span(), "Unexpected end of expression"),
            ))
        }
    }
}

pub(crate) fn parse_expr_collecting_locs(
    input: &str,
    line: usize,
    col_offset: usize,
    ident_locs: Option<&mut HashMap<String, (usize, usize)>>,
) -> Result<Expr, FitError> {
    // `input` starts at `col_offset` within its line, so shift reported positions back onto the line.
    let tokens = tokenize_with_diagnostic(input, line).map_err(|diag| {
        let diag = diag.offset_by(col_offset);
        diag.into_fit_error(line, diag.primary_span.start.saturating_add(1))
    })?;
    if let Some(locs) = ident_locs {
        for (idx, tok) in tokens.iter().enumerate() {
            if tok.kind == TokenKind::Ident
                && !tokens.get(idx + 1).is_some_and(|next| matches!(next.kind, TokenKind::LParen | TokenKind::LBracket))
                && !tok.text.eq_ignore_ascii_case("and")
                && !tok.text.eq_ignore_ascii_case("or")
                && !tok.text.eq_ignore_ascii_case("not")
                && !tok.text.eq_ignore_ascii_case("mod")
            {
                locs.entry(tok.text.clone()).or_insert((tok.line, col_offset + tok.col));
            }
        }
    }
    Parser::new(&tokens, line, input.len()).parse().map_err(|err| {
        ParseError { line: err.line, column: err.column.saturating_add(col_offset), diagnostic: err.diagnostic.offset_by(col_offset) }
            .into_fit_error()
    })
}

pub(in crate::dsl) fn parse_expr_with_diagnostic(input: &str, line: usize) -> Result<(Expr, Vec<Token>), DslDiagnostic> {
    let tokens = tokenize_with_diagnostic(input, line)?;
    let expr = Parser::new(&tokens, line, input.len()).parse().map_err(|err| err.diagnostic)?;
    Ok((expr, tokens))
}

pub(in crate::dsl) enum LocalResolver<'a> {
    Flat(&'a HashMap<String, usize>),
    Scoped { any: &'a HashMap<String, (usize, usize)>, specific: Option<&'a HashMap<String, (usize, usize)>> },
}

impl LocalResolver<'_> {
    pub(in crate::dsl) fn slot(&self, name: &str) -> Option<usize> {
        match self {
            Self::Flat(map) => map.get(name).copied(),
            Self::Scoped { any, specific } => match (any.get(name), specific.and_then(|s| s.get(name))) {
                (Some(&(s1, o1)), Some(&(s2, o2))) => Some(if o2 >= o1 { s2 } else { s1 }),
                (Some(&(s, _)), None) | (None, Some(&(s, _))) => Some(s),
                (None, None) => None,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_op_counts_toward_depth_matches_nesting_operators_only() {
        let span = DslSpan::point(0);
        let tok = Token { kind: TokenKind::Ident, text: "sin".to_owned(), num: 0.0, line: 1, col: 1, span };

        assert!(ParseOp::UnaryPlus.counts_toward_depth());
        assert!(ParseOp::Unary(UnaryOp::Neg).counts_toward_depth());
        assert!(ParseOp::Unary(UnaryOp::Not).counts_toward_depth());
        assert!(ParseOp::Binary(BinaryOp::Pow).counts_toward_depth());
        assert!(ParseOp::Paren { delim: DelimKind::Paren, line: 1, col: 1, span }.counts_toward_depth());
        assert!(ParseOp::CallStart { tok, open_span: span, arg_count: 1, bracket: false }.counts_toward_depth());

        assert!(!ParseOp::Binary(BinaryOp::Add).counts_toward_depth());
        assert!(!ParseOp::Binary(BinaryOp::Sub).counts_toward_depth());
        assert!(!ParseOp::Binary(BinaryOp::Mul).counts_toward_depth());
        assert!(!ParseOp::Binary(BinaryOp::Div).counts_toward_depth());
        assert!(!ParseOp::Binary(BinaryOp::And).counts_toward_depth());
        assert!(!ParseOp::Binary(BinaryOp::Or).counts_toward_depth());

        // Long flat addition chain exceeding MAX_PARSE_DEPTH must still parse because Add does not count toward depth.
        let flat_sum = vec!["1"; MAX_PARSE_DEPTH + 10].join(" + ");
        assert!(parse_expr_collecting_locs(&flat_sum, 1, 0, None).is_ok());

        // Deeply nested parentheses exceeding MAX_PARSE_DEPTH must fail with a depth error.
        let deep_parens = format!("{}1{}", "(".repeat(MAX_PARSE_DEPTH + 2), ")".repeat(MAX_PARSE_DEPTH + 2));
        assert!(parse_expr_collecting_locs(&deep_parens, 1, 0, None).is_err());
    }
}

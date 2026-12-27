use curvebook_transform_core::TransformError;

use super::ast::{BinaryOp, Expr, FrameBound, NullsOrder, OrderByExpr, SortDirection, UnaryOp, VarRef, WindowFrame, WindowSpec};
use super::lexer::{Token, TokenKind, tokenize};
use super::rewrite::{ColRefKind, ColRefSpan, CollectedSpans, LevelCompareKind, LevelCompareSpan};
use super::{MAX_FORMULA_BYTES, MAX_PARSE_DEPTH};
use crate::agg::is_condition_ast;

/// Parse a formula string into an [`Expr`] AST.
///
/// Strips any leading `=`, enforces nesting and token bounds, and rejects trailing tokens.
pub fn parse_formula(input: &str) -> Result<Expr, TransformError> {
    parse_formula_internal(input, false).map(|(expr, _)| expr)
}

pub(super) fn parse_formula_internal(input: &str, collect_refs: bool) -> Result<(Expr, CollectedSpans), TransformError> {
    if input.len() > MAX_FORMULA_BYTES {
        return Err(TransformError::ParseError {
            position: MAX_FORMULA_BYTES,
            message: format!("formula length ({} bytes) exceeds maximum limit ({MAX_FORMULA_BYTES} bytes)", input.len()),
        });
    }
    let after_leading_ws = input.trim_start();
    let after_eq = after_leading_ws.strip_prefix('=').unwrap_or(after_leading_ws);
    let body_with_tail = after_eq.trim_start();
    let body = body_with_tail.trim_end();
    if body.is_empty() {
        return Err(TransformError::ParseError { position: 0, message: String::from("empty formula") });
    }
    let offset = input.len() - body_with_tail.len();
    let tokens = tokenize(body, offset)?;
    let mut parser =
        Parser { tokens, cursor: 0, depth: 0, in_clause_expr: 0, ref_spans: collect_refs.then(Vec::new), level_spans: collect_refs.then(Vec::new) };
    let expr = parser.parse_expr(0)?;
    if let Some(tok) = parser.peek() {
        return Err(TransformError::ParseError { position: tok.pos, message: format!("unexpected trailing token `{:?}`", tok.kind) });
    }
    Ok((expr, CollectedSpans { refs: parser.ref_spans.unwrap_or_default(), levels: parser.level_spans.unwrap_or_default() }))
}

struct Parser {
    tokens: Vec<Token>,
    cursor: usize,
    depth: usize,
    in_clause_expr: usize,
    ref_spans: Option<Vec<ColRefSpan>>,
    level_spans: Option<Vec<LevelCompareSpan>>,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.cursor)
    }

    fn peek_next_kind(&self) -> Option<&TokenKind> {
        self.tokens.get(self.cursor + 1).map(|t| &t.kind)
    }

    fn advance(&mut self) -> Option<&Token> {
        let tok = self.tokens.get(self.cursor)?;
        self.cursor += 1;
        Some(tok)
    }

    fn current_pos(&self) -> usize {
        self.peek().map_or_else(|| self.tokens.last().map_or(0, |t| t.pos + 1), |t| t.pos)
    }

    fn parse_expr(&mut self, min_bp: u8) -> Result<Expr, TransformError> {
        if self.depth >= MAX_PARSE_DEPTH {
            return Err(TransformError::ParseError { position: self.current_pos(), message: String::from("formula nesting exceeds maximum depth") });
        }
        self.depth += 1;
        let res = self.parse_expr_inner(min_bp);
        self.depth -= 1;
        res
    }

    fn single_text_token_span(&self, start_cursor: usize) -> Option<(usize, usize)> {
        let mut slice = self.tokens.get(start_cursor..self.cursor)?;
        while slice.first().is_some_and(|t| matches!(t.kind, TokenKind::LParen)) && slice.last().is_some_and(|t| matches!(t.kind, TokenKind::RParen))
        {
            slice = slice.get(1..slice.len() - 1)?;
        }
        if slice.len() == 1
            && let Some(tok) = slice.first()
            && matches!(tok.kind, TokenKind::Text(_))
        {
            return Some((tok.pos, tok.end));
        }
        None
    }

    fn record_level_compare(
        &mut self,
        lhs: &Expr,
        lhs_span: Option<(usize, usize)>,
        op: BinaryOp,
        rhs: &Expr,
        rhs_span: Option<(usize, usize)>,
        expr_span: Option<(usize, usize)>,
    ) {
        let Some(spans) = &mut self.level_spans else {
            return;
        };
        let kind = match op {
            BinaryOp::Eq => LevelCompareKind::Eq,
            BinaryOp::Ne => LevelCompareKind::Ne,
            _ => return,
        };
        let Some((expr_start, expr_end)) = expr_span else {
            return;
        };
        match (lhs, rhs) {
            (Expr::Var(var), Expr::Text(val)) => {
                if let Some((lit_start, lit_end)) = rhs_span {
                    spans.push(LevelCompareSpan { var: var.clone(), lit_start, lit_end, expr_start, expr_end, kind, value: val.clone() });
                }
            }
            (Expr::Text(val), Expr::Var(var)) => {
                if let Some((lit_start, lit_end)) = lhs_span {
                    spans.push(LevelCompareSpan { var: var.clone(), lit_start, lit_end, expr_start, expr_end, kind, value: val.clone() });
                }
            }
            _ => {}
        }
    }

    fn parse_expr_inner(&mut self, min_bp: u8) -> Result<Expr, TransformError> {
        let lhs_start = self.cursor;
        let lhs = self.parse_prefix()?;
        self.parse_infix(lhs_start, lhs, min_bp)
    }

    /// Continue an expression whose left operand `lhs` was read from token `lhs_start`.
    fn parse_infix(&mut self, lhs_start: usize, mut lhs: Expr, min_bp: u8) -> Result<Expr, TransformError> {
        let mut lhs_span = self.single_text_token_span(lhs_start);
        while let Some((op, l_bp, r_bp)) = self.peek_infix_op() {
            if l_bp < min_bp {
                break;
            }
            self.advance();
            let rhs_start = self.cursor;
            let rhs = self.parse_expr(r_bp)?;
            let rhs_span = self.single_text_token_span(rhs_start);
            let expr_span = match (self.tokens.get(lhs_start), self.tokens.get(self.cursor.saturating_sub(1))) {
                (Some(first), Some(last)) if self.cursor > lhs_start => Some((first.pos, last.end)),
                _ => None,
            };
            self.record_level_compare(&lhs, lhs_span, op, &rhs, rhs_span, expr_span);
            lhs = Expr::Binary { op, left: Box::new(lhs), right: Box::new(rhs) };
            lhs_span = None;
        }
        Ok(lhs)
    }

    fn peek_infix_op(&self) -> Option<(BinaryOp, u8, u8)> {
        let tok = self.peek()?;
        match &tok.kind {
            TokenKind::Or => Some((BinaryOp::Or, 1, 2)),
            TokenKind::And => Some((BinaryOp::And, 3, 4)),
            TokenKind::Ident(s) if s.eq_ignore_ascii_case("or") => Some((BinaryOp::Or, 1, 2)),
            TokenKind::Ident(s) if s.eq_ignore_ascii_case("and") => Some((BinaryOp::And, 3, 4)),
            TokenKind::Eq => Some((BinaryOp::Eq, 5, 6)),
            TokenKind::Ne => Some((BinaryOp::Ne, 5, 6)),
            TokenKind::Lt => Some((BinaryOp::Lt, 7, 8)),
            TokenKind::Le => Some((BinaryOp::Le, 7, 8)),
            TokenKind::Gt => Some((BinaryOp::Gt, 7, 8)),
            TokenKind::Ge => Some((BinaryOp::Ge, 7, 8)),
            TokenKind::Plus => Some((BinaryOp::Add, 9, 10)),
            TokenKind::Minus => Some((BinaryOp::Sub, 9, 10)),
            TokenKind::Star => Some((BinaryOp::Mul, 11, 12)),
            TokenKind::Slash => Some((BinaryOp::Div, 11, 12)),
            TokenKind::Percent => Some((BinaryOp::Mod, 11, 12)),
            TokenKind::Ident(s) if s.eq_ignore_ascii_case("mod") => Some((BinaryOp::Mod, 11, 12)),
            TokenKind::Caret => Some((BinaryOp::Pow, 16, 15)),
            _ => None,
        }
    }

    fn parse_prefix(&mut self) -> Result<Expr, TransformError> {
        let Some(tok) = self.peek().cloned() else {
            return Err(TransformError::ParseError { position: self.current_pos(), message: String::from("unexpected end of formula") });
        };
        match tok.kind {
            TokenKind::Plus => {
                self.advance();
                let rhs = self.parse_expr(13)?;
                Ok(Expr::Unary { op: UnaryOp::Pos, expr: Box::new(rhs) })
            }
            TokenKind::Minus => {
                self.advance();
                let rhs = self.parse_expr(13)?;
                Ok(Expr::Unary { op: UnaryOp::Neg, expr: Box::new(rhs) })
            }
            TokenKind::Bang => {
                self.advance();
                let rhs = self.parse_expr(13)?;
                Ok(Expr::Unary { op: UnaryOp::Not, expr: Box::new(rhs) })
            }
            TokenKind::Ident(ref name) if name.eq_ignore_ascii_case("not") => {
                self.advance();
                // Word-form `not` binds looser than comparisons (`==`, `!=`, `<`, `<=`, `>`, `>=` at bp 5..8)
                // and tighter than logical `and` (bp 3..4) and `or` (bp 1..2), also before a bracket:
                // `NOT (A + B) > 10` parses as `NOT ((A + B) > 10)`. The exception is arithmetic on the
                // negated value, `not(X) * Y`, where the bracket is a call argument (no space before it)
                // or already a condition.
                let operand_start = self.cursor;
                let bracket_pos = self.peek().filter(|t| matches!(t.kind, TokenKind::LParen)).map(|t| t.pos);
                let rhs = if let Some(bracket_pos) = bracket_pos {
                    let operand = self.parse_primary()?;
                    let arithmetic_follows = self.peek_infix_op().is_some_and(|(_, l_bp, _)| l_bp >= 9);
                    if arithmetic_follows && (bracket_pos == tok.end || is_condition_ast(&operand)) {
                        operand
                    } else {
                        self.parse_infix(operand_start, operand, 5)?
                    }
                } else {
                    self.parse_expr(5)?
                };
                Ok(Expr::Unary { op: UnaryOp::Not, expr: Box::new(rhs) })
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Result<Expr, TransformError> {
        let Some(tok) = self.advance().cloned() else {
            return Err(TransformError::ParseError { position: self.current_pos(), message: String::from("expected expression") });
        };
        match tok.kind {
            TokenKind::Number(v) => Ok(Expr::Number(v)),
            TokenKind::Text(s) => Ok(Expr::Text(s)),
            TokenKind::BracketIdent(name) => {
                if let Some(spans) = &mut self.ref_spans {
                    spans.push(ColRefSpan { start: tok.pos, end: tok.end, name: name.clone(), kind: ColRefKind::Bracketed });
                }
                Ok(Expr::Var(VarRef::Bracketed(name)))
            }
            TokenKind::Ident(name) => self.parse_ident_or_call(tok.pos, tok.end, name),
            TokenKind::LParen => {
                let saved = self.in_clause_expr;
                self.in_clause_expr = 0;
                let inner = self.parse_expr(0);
                self.in_clause_expr = saved;
                let inner = inner?;
                match self.advance() {
                    Some(Token { kind: TokenKind::RParen, .. }) => Ok(inner),
                    Some(other) => Err(TransformError::ParseError { position: other.pos, message: String::from("expected closing `)`") }),
                    None => Err(TransformError::ParseError { position: tok.pos, message: String::from("unclosed `(` in expression") }),
                }
            }
            other => Err(TransformError::ParseError { position: tok.pos, message: format!("unexpected token `{other:?}`") }),
        }
    }

    fn parse_ident_or_call(&mut self, pos: usize, end: usize, name: String) -> Result<Expr, TransformError> {
        if !matches!(self.peek().map(|t| &t.kind), Some(TokenKind::LParen)) {
            if name.eq_ignore_ascii_case("$row") {
                return Ok(Expr::Var(VarRef::RowOneBased));
            }
            if name.eq_ignore_ascii_case("$index") {
                return Ok(Expr::Var(VarRef::IndexZeroBased));
            }
            if let Some(spans) = &mut self.ref_spans
                && !is_reserved_literal_ident(&name)
            {
                spans.push(ColRefSpan { start: pos, end, name: name.clone(), kind: ColRefKind::Ident });
            }
            return Ok(Expr::Var(VarRef::Ident(name)));
        }
        self.advance();
        let mut args = Vec::new();
        let mut first_arg_text_span: Option<(usize, usize)> = None;
        let mut first_arg_num_span: Option<(usize, usize)> = None;
        let mut second_arg_text_span: Option<(usize, usize)> = None;
        if !matches!(self.peek().map(|t| &t.kind), Some(TokenKind::RParen)) {
            let saved_clause = self.in_clause_expr;
            self.in_clause_expr = 0;
            let parse_args_res: Result<(), TransformError> = (|| {
                loop {
                    let arg_tok_span = self.peek().and_then(|t| match t.kind {
                        TokenKind::Text(_) => Some((t.pos, t.end)),
                        _ => None,
                    });
                    let arg_num_span = self.peek().and_then(|t| match t.kind {
                        TokenKind::Number(_) => Some((t.pos, t.end)),
                        _ => None,
                    });
                    let before_cursor = self.cursor;
                    args.push(self.parse_expr(0)?);
                    if args.len() == 1 && self.cursor == before_cursor + 1 {
                        first_arg_text_span = arg_tok_span;
                        first_arg_num_span = arg_num_span;
                    } else if args.len() == 2 && self.cursor == before_cursor + 1 {
                        second_arg_text_span = arg_tok_span;
                    }
                    match self.peek().map(|t| &t.kind) {
                        Some(TokenKind::Comma) => {
                            self.advance();
                        }
                        Some(TokenKind::RParen) => break,
                        Some(_) => {
                            return Err(TransformError::ParseError {
                                position: self.current_pos(),
                                message: String::from("expected `,` or `)` in function arguments"),
                            });
                        }
                        None => {
                            return Err(TransformError::ParseError { position: pos, message: String::from("unclosed `(` in function call") });
                        }
                    }
                }
                Ok(())
            })();
            self.in_clause_expr = saved_clause;
            parse_args_res?;
        }
        let rparen_end = self.advance().map_or(end, |t| t.end);
        let lower_name = name.to_ascii_lowercase();
        let expr = normalize_special_call(pos, name, args)?;
        if let Some(spans) = &mut self.ref_spans {
            match &expr {
                Expr::Var(VarRef::InfoConstant(_)) => {
                    spans.retain(|s| s.start < pos || s.end > rparen_end);
                }
                Expr::Var(VarRef::ColumnByName(col_name)) => {
                    if let Some((str_start, str_end)) = first_arg_text_span {
                        spans.push(ColRefSpan { start: str_start, end: str_end, name: col_name.clone(), kind: ColRefKind::ColumnByName });
                    }
                }
                Expr::Var(VarRef::ColumnByIndex(col_idx)) => {
                    if let Some((num_start, num_end)) = first_arg_num_span {
                        spans.push(ColRefSpan {
                            start: num_start,
                            end: num_end,
                            name: col_idx.to_string(),
                            kind: ColRefKind::ColumnByIndex(*col_idx),
                        });
                    }
                }
                _ => {}
            }
        }
        let countif_level = if lower_name == "countif"
            && let Expr::Call { args: call_args, .. } = &expr
            && let [Expr::Var(var), Expr::Text(val)] = call_args.as_slice()
            && let Some((str_start, str_end)) = second_arg_text_span
        {
            Some((var.clone(), str_start, str_end, val.clone()))
        } else {
            None
        };
        let final_expr = self.parse_call_postfix_clauses(expr)?;
        if let (Some((var, lit_start, lit_end, value)), Some(level_spans)) = (countif_level, &mut self.level_spans) {
            let expr_end = self.tokens.get(self.cursor.saturating_sub(1)).map_or(rparen_end, |t| t.end);
            level_spans.push(LevelCompareSpan { var, lit_start, lit_end, expr_start: pos, expr_end, kind: LevelCompareKind::CountIf, value });
        }
        Ok(final_expr)
    }

    fn peek_ident_eq(&self, kw: &str) -> bool {
        matches!(self.peek().map(|t| &t.kind), Some(TokenKind::Ident(s)) if s.eq_ignore_ascii_case(kw))
    }

    fn eat_ident_eq(&mut self, kw: &str) -> bool {
        if self.peek_ident_eq(kw) {
            let _ = self.advance();
            true
        } else {
            false
        }
    }

    fn expect_ident_eq(&mut self, kw: &str, msg: &str) -> Result<(), TransformError> {
        if self.eat_ident_eq(kw) { Ok(()) } else { Err(TransformError::ParseError { position: self.current_pos(), message: String::from(msg) }) }
    }

    fn expect_lparen(&mut self, msg: &str) -> Result<usize, TransformError> {
        match self.peek().cloned() {
            Some(Token { kind: TokenKind::LParen, pos, .. }) => {
                let _ = self.advance();
                Ok(pos)
            }
            _ => Err(TransformError::ParseError { position: self.current_pos(), message: String::from(msg) }),
        }
    }

    fn expect_rparen(&mut self, open_pos: usize, ctx_label: &str) -> Result<(), TransformError> {
        match self.advance() {
            Some(Token { kind: TokenKind::RParen, .. }) => Ok(()),
            Some(other) => Err(TransformError::ParseError { position: other.pos, message: format!("expected closing `)` in {ctx_label}") }),
            None => Err(TransformError::ParseError { position: open_pos, message: format!("unclosed `(` in {ctx_label}") }),
        }
    }

    fn peek_order_by(&self) -> bool {
        self.peek_ident_eq("order") && matches!(self.peek_next_kind(), Some(TokenKind::Ident(s)) if s.eq_ignore_ascii_case("by"))
    }

    fn parse_clause_expr(&mut self, min_bp: u8) -> Result<Expr, TransformError> {
        self.in_clause_expr += 1;
        let res = self.parse_expr(min_bp);
        self.in_clause_expr -= 1;
        res
    }

    fn parse_unparenthesized_window_key(&mut self, clause_label: &str) -> Result<Expr, TransformError> {
        let Some(tok) = self.peek() else {
            return Err(TransformError::ParseError {
                position: self.current_pos(),
                message: format!("expected column expression after `{clause_label}`"),
            });
        };
        if let TokenKind::Ident(kw) = &tok.kind
            && is_window_clause_keyword(kw)
        {
            return Err(TransformError::ParseError { position: tok.pos, message: format!("unexpected keyword `{kw}` after `{clause_label}`") });
        }
        self.in_clause_expr += 1;
        let res = self.parse_primary();
        self.in_clause_expr -= 1;
        res
    }

    fn parse_order_by_item(&mut self, parenthesized: bool) -> Result<OrderByExpr, TransformError> {
        let expr = if parenthesized { self.parse_clause_expr(0)? } else { self.parse_unparenthesized_window_key("ORDER BY")? };
        let direction = if self.eat_ident_eq("desc") {
            SortDirection::Desc
        } else {
            let _ = self.eat_ident_eq("asc");
            SortDirection::Asc
        };
        let nulls = if self.eat_ident_eq("nulls") {
            if self.eat_ident_eq("first") {
                NullsOrder::First
            } else {
                self.expect_ident_eq("last", "expected `FIRST` or `LAST` after `NULLS`")?;
                NullsOrder::Last
            }
        } else {
            NullsOrder::Last
        };
        Ok(OrderByExpr { expr, direction, nulls })
    }

    fn can_start_second_frame_bound(&self) -> bool {
        let Some(tok) = self.peek() else {
            return false;
        };
        match &tok.kind {
            TokenKind::Number(_) | TokenKind::BracketIdent(_) | TokenKind::LParen => true,
            TokenKind::Ident(s) => {
                s.eq_ignore_ascii_case("unbounded")
                    || s.eq_ignore_ascii_case("current")
                    || (!s.eq_ignore_ascii_case("and")
                        && !s.eq_ignore_ascii_case("or")
                        && !s.eq_ignore_ascii_case("mod")
                        && !is_window_clause_keyword(s))
            }
            _ => false,
        }
    }

    fn parse_call_postfix_clauses(&mut self, mut expr: Expr) -> Result<Expr, TransformError> {
        if self.in_clause_expr > 0 {
            return Ok(expr);
        }
        let has_modifier = self.peek_ident_eq("over")
            || self.peek_ident_eq("where")
            || self.peek_ident_eq("filter")
            || self.peek_ident_eq("rows")
            || self.peek_order_by();
        if !has_modifier {
            return Ok(expr);
        }
        let (name, args) = match &mut expr {
            Expr::Call { name, args } => (std::mem::take(name), std::mem::take(args)),
            _ => {
                return Err(TransformError::ParseError {
                    position: self.current_pos(),
                    message: String::from("window or filter clause cannot be attached to `col(...)` or `Info(...)`"),
                });
            }
        };

        let mut filter: Option<Box<Expr>> = None;
        let mut window: Option<WindowSpec> = None;
        let mut seen_over = false;

        loop {
            if self.peek_ident_eq("filter") {
                if filter.is_some() {
                    return Err(TransformError::ParseError {
                        position: self.current_pos(),
                        message: String::from("duplicate `FILTER` / `WHERE` clause on function call"),
                    });
                }
                let _ = self.advance();
                let open_pos = self.expect_lparen("expected `(` after `FILTER`")?;
                self.expect_ident_eq("where", "expected `WHERE` inside `FILTER (...)`")?;
                let cond = self.parse_expr(0)?;
                self.expect_rparen(open_pos, "`FILTER (...)` clause")?;
                filter = Some(Box::new(cond));
            } else if self.peek_ident_eq("where") {
                if filter.is_some() {
                    return Err(TransformError::ParseError {
                        position: self.current_pos(),
                        message: String::from("duplicate `WHERE` / `FILTER` clause on function call"),
                    });
                }
                let _ = self.advance();
                let cond = self.parse_clause_expr(0)?;
                filter = Some(Box::new(cond));
            } else if self.peek_ident_eq("over") {
                let over_pos = self.current_pos();
                if seen_over {
                    return Err(TransformError::ParseError { position: over_pos, message: String::from("duplicate `OVER` clause on function call") });
                }
                seen_over = true;
                let _ = self.advance();
                if matches!(self.peek().map(|t| &t.kind), Some(TokenKind::LParen)) {
                    let open_pos = self.expect_lparen("expected `(` after `OVER`")?;
                    let (spec, inline_filter) = self.parse_over_body(open_pos)?;
                    if let Some(cond) = inline_filter {
                        if filter.is_some() {
                            return Err(TransformError::ParseError {
                                position: open_pos,
                                message: String::from("duplicate `WHERE` / `FILTER` clause on windowed call"),
                            });
                        }
                        filter = Some(cond);
                    }
                    merge_window_spec(&mut window, spec, open_pos)?;
                } else {
                    if self.eat_ident_eq("partition") {
                        self.expect_ident_eq("by", "expected `BY` after `PARTITION` in `OVER` clause")?;
                    }
                    let key = self.parse_unparenthesized_window_key("OVER")?;
                    let spec = WindowSpec { partition_by: vec![key], order_by: Vec::new(), frame: None };
                    merge_window_spec(&mut window, spec, over_pos)?;
                }
            } else if self.peek_order_by() {
                let order_pos = self.current_pos();
                let _ = self.advance();
                let _ = self.advance();
                let item = self.parse_order_by_item(false)?;
                let spec = WindowSpec { partition_by: Vec::new(), order_by: vec![item], frame: None };
                merge_window_spec(&mut window, spec, order_pos)?;
            } else if self.peek_ident_eq("rows") {
                let rows_pos = self.current_pos();
                let _ = self.advance();
                let frame = self.parse_window_frame(rows_pos)?;
                let spec = WindowSpec { partition_by: Vec::new(), order_by: Vec::new(), frame: Some(frame) };
                merge_window_spec(&mut window, spec, rows_pos)?;
            } else {
                break;
            }
        }

        if filter.is_none() && window.is_none() { Ok(Expr::Call { name, args }) } else { Ok(Expr::WindowCall { name, args, filter, window }) }
    }

    fn parse_over_body(&mut self, open_pos: usize) -> Result<(WindowSpec, Option<Box<Expr>>), TransformError> {
        if self.depth >= MAX_PARSE_DEPTH {
            return Err(TransformError::ParseError { position: open_pos, message: String::from("formula nesting exceeds maximum depth") });
        }
        self.depth += 1;
        let res = self.parse_over_body_inner(open_pos);
        self.depth -= 1;
        res
    }

    fn parse_over_body_inner(&mut self, open_pos: usize) -> Result<(WindowSpec, Option<Box<Expr>>), TransformError> {
        let mut spec = WindowSpec::default();
        let mut inline_filter: Option<Box<Expr>> = None;
        let mut seen_partition = false;
        let mut seen_order = false;
        let mut seen_frame = false;

        loop {
            let Some(tok) = self.peek().cloned() else {
                return Err(TransformError::ParseError { position: open_pos, message: String::from("unclosed `(` in `OVER` clause") });
            };
            match tok.kind {
                TokenKind::RParen => {
                    let _ = self.advance();
                    return Ok((spec, inline_filter));
                }
                TokenKind::Ident(kw) => {
                    if kw.eq_ignore_ascii_case("partition") {
                        if seen_partition {
                            return Err(TransformError::ParseError {
                                position: tok.pos,
                                message: String::from("duplicate `PARTITION BY` in `OVER` clause"),
                            });
                        }
                        let _ = self.advance();
                        self.expect_ident_eq("by", "expected `BY` after `PARTITION` in `OVER` clause")?;
                        loop {
                            spec.partition_by.push(self.parse_clause_expr(0)?);
                            if matches!(self.peek().map(|t| &t.kind), Some(TokenKind::Comma)) {
                                let _ = self.advance();
                            } else {
                                break;
                            }
                        }
                        seen_partition = true;
                    } else if kw.eq_ignore_ascii_case("where") {
                        if inline_filter.is_some() {
                            return Err(TransformError::ParseError {
                                position: tok.pos,
                                message: String::from("duplicate `WHERE` in `OVER` clause"),
                            });
                        }
                        let _ = self.advance();
                        inline_filter = Some(Box::new(self.parse_clause_expr(0)?));
                    } else if kw.eq_ignore_ascii_case("filter") {
                        if inline_filter.is_some() {
                            return Err(TransformError::ParseError {
                                position: tok.pos,
                                message: String::from("duplicate `FILTER` in `OVER` clause"),
                            });
                        }
                        let _ = self.advance();
                        let filter_open = self.expect_lparen("expected `(` after `FILTER`")?;
                        self.expect_ident_eq("where", "expected `WHERE` inside `FILTER (...)`")?;
                        inline_filter = Some(Box::new(self.parse_expr(0)?));
                        self.expect_rparen(filter_open, "`FILTER (...)` clause")?;
                    } else if kw.eq_ignore_ascii_case("order") {
                        if seen_order {
                            return Err(TransformError::ParseError {
                                position: tok.pos,
                                message: String::from("duplicate `ORDER BY` in `OVER` clause"),
                            });
                        }
                        let _ = self.advance();
                        self.expect_ident_eq("by", "expected `BY` after `ORDER` in `OVER` clause")?;
                        loop {
                            spec.order_by.push(self.parse_order_by_item(true)?);
                            if matches!(self.peek().map(|t| &t.kind), Some(TokenKind::Comma)) {
                                let _ = self.advance();
                            } else {
                                break;
                            }
                        }
                        seen_order = true;
                    } else if kw.eq_ignore_ascii_case("rows") {
                        if seen_frame {
                            return Err(TransformError::ParseError {
                                position: tok.pos,
                                message: String::from("duplicate `ROWS` frame in `OVER` clause"),
                            });
                        }
                        let _ = self.advance();
                        spec.frame = Some(self.parse_window_frame(tok.pos)?);
                        seen_frame = true;
                    } else {
                        return Err(TransformError::ParseError { position: tok.pos, message: format!("unexpected keyword `{kw}` in `OVER` clause") });
                    }
                }
                other => {
                    return Err(TransformError::ParseError { position: tok.pos, message: format!("unexpected token `{other:?}` in `OVER` clause") });
                }
            }
        }
    }

    fn parse_window_frame(&mut self, rows_pos: usize) -> Result<WindowFrame, TransformError> {
        if self.eat_ident_eq("between") {
            let start = self.parse_frame_bound()?;
            self.expect_ident_eq("and", "expected `AND` in `ROWS BETWEEN ... AND ...`")?;
            let end = self.parse_frame_bound()?;
            validate_frame_bounds(&start, &end, rows_pos)?;
            Ok(WindowFrame { start, end })
        } else {
            let start = self.parse_frame_bound()?;
            if self.can_start_second_frame_bound() {
                let end = self.parse_frame_bound()?;
                validate_frame_bounds(&start, &end, rows_pos)?;
                return Ok(WindowFrame { start, end });
            }
            let end = FrameBound::CurrentRow;
            if matches!(start, FrameBound::Following(_) | FrameBound::UnboundedFollowing) {
                return Err(TransformError::ParseError {
                    position: rows_pos,
                    message: String::from("`ROWS` single frame bound cannot be `FOLLOWING`; use `ROWS BETWEEN ... AND ...`"),
                });
            }
            validate_frame_bounds(&start, &end, rows_pos)?;
            Ok(WindowFrame { start, end })
        }
    }

    fn parse_frame_bound(&mut self) -> Result<FrameBound, TransformError> {
        let pos = self.current_pos();
        if self.eat_ident_eq("unbounded") {
            if self.eat_ident_eq("preceding") {
                Ok(FrameBound::UnboundedPreceding)
            } else if self.eat_ident_eq("following") {
                Ok(FrameBound::UnboundedFollowing)
            } else {
                Err(TransformError::ParseError { position: pos, message: String::from("expected `PRECEDING` or `FOLLOWING` after `UNBOUNDED`") })
            }
        } else if self.eat_ident_eq("current") {
            self.expect_ident_eq("row", "expected `ROW` after `CURRENT` in `ROWS` frame")?;
            Ok(FrameBound::CurrentRow)
        } else {
            let offset = self.parse_clause_expr(5)?;
            validate_static_frame_offset(&offset, pos)?;
            if self.eat_ident_eq("preceding") {
                Ok(FrameBound::Preceding(Box::new(offset)))
            } else if self.eat_ident_eq("following") {
                Ok(FrameBound::Following(Box::new(offset)))
            } else {
                Err(TransformError::ParseError {
                    position: self.current_pos(),
                    message: String::from("expected `PRECEDING` or `FOLLOWING` after frame offset"),
                })
            }
        }
    }
}

fn is_window_clause_keyword(name: &str) -> bool {
    let t = name.trim();
    t.eq_ignore_ascii_case("over")
        || t.eq_ignore_ascii_case("where")
        || t.eq_ignore_ascii_case("filter")
        || t.eq_ignore_ascii_case("order")
        || t.eq_ignore_ascii_case("partition")
        || t.eq_ignore_ascii_case("rows")
        || t.eq_ignore_ascii_case("by")
}

fn merge_window_spec(target: &mut Option<WindowSpec>, incoming: WindowSpec, pos: usize) -> Result<(), TransformError> {
    let Some(existing) = target else {
        *target = Some(incoming);
        return Ok(());
    };
    if !incoming.partition_by.is_empty() {
        if !existing.partition_by.is_empty() {
            return Err(TransformError::ParseError {
                position: pos,
                message: String::from("duplicate `PARTITION BY` / `OVER` clause on function call"),
            });
        }
        existing.partition_by = incoming.partition_by;
    }
    if !incoming.order_by.is_empty() {
        if !existing.order_by.is_empty() {
            return Err(TransformError::ParseError { position: pos, message: String::from("duplicate `ORDER BY` clause on function call") });
        }
        existing.order_by = incoming.order_by;
    }
    if let Some(frame) = incoming.frame {
        if existing.frame.is_some() {
            return Err(TransformError::ParseError { position: pos, message: String::from("duplicate `ROWS` frame on function call") });
        }
        existing.frame = Some(frame);
    }
    Ok(())
}

fn is_reserved_literal_ident(name: &str) -> bool {
    let trimmed = name.trim();
    trimmed.eq_ignore_ascii_case("true") || trimmed.eq_ignore_ascii_case("false") || trimmed.eq_ignore_ascii_case("nan")
}

fn static_literal_offset(mut expr: &Expr) -> Option<f64> {
    let mut sign = 1.0_f64;
    loop {
        match expr {
            Expr::Number(v) => return Some(sign * *v),
            Expr::Unary { op: UnaryOp::Neg, expr: inner } => {
                sign = -sign;
                expr = inner;
            }
            Expr::Unary { op: UnaryOp::Pos, expr: inner } => {
                expr = inner;
            }
            _ => return None,
        }
    }
}

fn validate_static_frame_offset(expr: &Expr, pos: usize) -> Result<(), TransformError> {
    if let Some(v) = static_literal_offset(expr)
        && (v < 0.0 || v.fract() != 0.0 || !v.is_finite())
    {
        return Err(TransformError::ParseError { position: pos, message: format!("`ROWS` frame offset must be a non-negative integer, got {v}") });
    }
    Ok(())
}

fn validate_frame_bounds(start: &FrameBound, end: &FrameBound, pos: usize) -> Result<(), TransformError> {
    match (start, end) {
        (FrameBound::UnboundedFollowing, _) => {
            Err(TransformError::ParseError { position: pos, message: String::from("`UNBOUNDED FOLLOWING` cannot be used as frame start") })
        }
        (_, FrameBound::UnboundedPreceding) => {
            Err(TransformError::ParseError { position: pos, message: String::from("`UNBOUNDED PRECEDING` cannot be used as frame end") })
        }
        (FrameBound::CurrentRow, FrameBound::Preceding(_)) => {
            Err(TransformError::ParseError { position: pos, message: String::from("frame start `CURRENT ROW` cannot follow frame end `PRECEDING`") })
        }
        (FrameBound::Following(_), FrameBound::Preceding(_) | FrameBound::CurrentRow) => Err(TransformError::ParseError {
            position: pos,
            message: String::from("frame start `FOLLOWING` cannot precede `PRECEDING` or `CURRENT ROW`"),
        }),
        (FrameBound::Preceding(a), FrameBound::Preceding(b)) => {
            if let (Some(va), Some(vb)) = (static_literal_offset(a), static_literal_offset(b))
                && va < vb
            {
                return Err(TransformError::ParseError {
                    position: pos,
                    message: format!("invalid `ROWS` frame: `{va} PRECEDING` cannot follow `{vb} PRECEDING`"),
                });
            }
            Ok(())
        }
        (FrameBound::Following(a), FrameBound::Following(b)) => {
            if let (Some(va), Some(vb)) = (static_literal_offset(a), static_literal_offset(b))
                && va > vb
            {
                return Err(TransformError::ParseError {
                    position: pos,
                    message: format!("invalid `ROWS` frame: `{va} FOLLOWING` cannot precede `{vb} FOLLOWING`"),
                });
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn normalize_special_call(pos: usize, name: String, args: Vec<Expr>) -> Result<Expr, TransformError> {
    if name.eq_ignore_ascii_case("col") {
        let [arg0] = args.as_slice() else {
            return Err(TransformError::ArityMismatch { function: String::from("col"), expected: String::from("1"), actual: args.len() });
        };
        return match arg0 {
            Expr::Text(col_name) => Ok(Expr::Var(VarRef::ColumnByName(col_name.clone()))),
            Expr::Number(v) if *v >= 0.0 && v.fract() == 0.0 && *v <= (usize::MAX as f64) =>
            {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                Ok(Expr::Var(VarRef::ColumnByIndex(*v as usize)))
            }
            _ => Err(TransformError::ParseError {
                position: pos,
                message: String::from("`col(...)` requires a string column name or non-negative integer index"),
            }),
        };
    }
    if name.eq_ignore_ascii_case("info") {
        let [arg0] = args.as_slice() else {
            return Err(TransformError::ArityMismatch { function: String::from("Info"), expected: String::from("1"), actual: args.len() });
        };
        return match arg0 {
            Expr::Text(key) => Ok(Expr::Var(VarRef::InfoConstant(key.clone()))),
            Expr::Var(VarRef::Ident(key) | VarRef::Bracketed(key)) => Ok(Expr::Var(VarRef::InfoConstant(key.clone()))),
            _ => {
                Err(TransformError::ParseError { position: pos, message: String::from("`Info(...)` requires a string or identifier constant name") })
            }
        };
    }
    Ok(Expr::Call { name, args })
}

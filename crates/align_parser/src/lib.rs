//! Parsing: token stream -> AST (`docs/impl/02-frontend.md` §10).
//!
//! Hand-written recursive descent + Pratt parsing for expressions. No desugaring (the
//! AST keeps the written form). M1 scope: `fn` decls with multiple params, calls,
//! `if`/`else` (expression and statement), comparison/logical operators, `bool`,
//! `mut` + reassignment, integer arithmetic, and `( )` grouping.

use std::borrow::Cow;

use align_ast::*;
use align_diag::{Diagnostic, Diagnostics};
use align_lexer::{TokKind, Token};
use align_span::Span;

/// Whether `s` is a valid identifier (so `{ and {` or `{}` stay literal text).
/// A raw template piece, before holes are parsed: either literal text or the (untrimmed)
/// source of a `{...}` hole plus its byte offset within the decoded content (for span
/// remapping). Splitting is kept pure (no parsing) so it can be unit-tested on its own.
#[derive(Debug)]
enum RawPart {
    Text(String),
    Hole { src: String, off: usize },
}

/// Split a template literal's decoded content into static text and `{...}` holes. A hole is
/// any non-empty `{...}` (its contents are parsed as an expression later). An unmatched `{`
/// or an empty `{}` stays literal text. The hole body runs to the first `}` (nested braces,
/// e.g. struct literals, are out of scope for M5).
fn split_template(content: &str) -> Vec<RawPart> {
    let mut parts = Vec::new();
    let mut text = String::new();
    let mut chars = content.char_indices().peekable();
    while let Some((idx, c)) = chars.next() {
        if c == '{' {
            let off = idx + 1; // byte offset of the hole's first char within `content`
            let mut src = String::new();
            let mut found_close = false;
            for (_, d) in chars.by_ref() {
                if d == '}' {
                    found_close = true;
                    break;
                }
                src.push(d);
            }
            if found_close && !src.trim().is_empty() {
                if !text.is_empty() {
                    parts.push(RawPart::Text(std::mem::take(&mut text)));
                }
                parts.push(RawPart::Hole { src, off });
            } else {
                // Unmatched `{` or an empty `{}`: keep it as literal text.
                text.push('{');
                text.push_str(&src);
                if found_close {
                    text.push('}');
                }
            }
        } else {
            text.push(c);
        }
    }
    if !text.is_empty() {
        parts.push(RawPart::Text(text));
    }
    parts
}

/// Parse an EOF-terminated lexer stream. Pass the vector to move its strings into
/// the AST, or a slice when the caller still needs the tokens after parsing.
pub fn parse_file<'t>(tokens: impl Into<Cow<'t, [Token]>>, diags: &mut Diagnostics) -> File {
    let mut file = {
        let mut p = Parser {
            tokens: tokens.into(),
            pos: 0,
            diags,
            no_struct_literal: false,
            depth: 0,
            rejected_identifiers: Vec::new(),
        };
        p.parse_file()
    };
    // Guard 2 (see MAX_EXPR_DEPTH): the recursion guards above only bound *recursively* parsed
    // nesting; iteratively-built chains (`1+1+1+…`, `a.f().g()…`) can still be arbitrarily deep.
    // Re-check the finished tree and truncate any over-deep expression so downstream recursive
    // passes (sema/MIR/codegen) can't overflow the stack.
    cap_expr_depths(&mut file, diags);
    file
}

/// Walk the finished AST and truncate any expression nested deeper than [`MAX_EXPR_DEPTH`],
/// replacing the offending sub-tree with a `Unit` placeholder and emitting the same
/// "expression nests too deeply" diagnostic the parser's recursion guards use. This is the second
/// half of the depth ceiling: it catches trees the left-associative binary loop and the postfix
/// loop grow *iteratively* (which consume no parser recursion budget). The walk itself recurses at
/// most `MAX_EXPR_DEPTH` levels — it stops descending at a truncation point — so it is stack-safe
/// on any input.
fn cap_expr_depths(file: &mut File, diags: &mut Diagnostics) {
    for item in &mut file.items {
        match item {
            Item::Fn(f) => match &mut f.body {
                FnBody::Block(b) => cap_block_depth(b, 1, diags),
                FnBody::Expr(e) => cap_expr_depth(e, 1, diags),
            },
            Item::Test(test) => cap_block_depth(&mut test.body, 1, diags),
            Item::Const(c) => cap_expr_depth(&mut c.value, 1, diags),
            // Structs / enums / extern blocks carry no expression bodies.
            Item::Struct(_) | Item::Enum(_) | Item::Resource(_) | Item::Extern(_) => {}
        }
    }
}

/// Work item used by [`discard_expr_tree`]. Every AST container is boxed so the work-list enum
/// itself stays small; this path is only used when rejecting an over-deep input.
enum DiscardExprTask {
    Kind(Box<ExprKind>),
    Expr(Box<Expr>),
    Block(Box<Block>),
    Stmt(Box<Stmt>),
    Field(Box<FieldInit>),
    Arm(Box<MatchArm>),
    Template(Box<TemplatePart>),
}

/// Drop an expression subtree without recursively dropping its nested `Box<Expr>` chain.
/// Replacing an over-deep expression with `Unit` would otherwise ask Rust to drop the detached
/// tree recursively, which can overflow the native stack before the compiler reports its intended
/// diagnostic.
fn discard_expr_tree(root: DiscardExprTask) {
    let mut pending = vec![root];
    while let Some(task) = pending.pop() {
        match task {
            DiscardExprTask::Kind(kind) => match *kind {
                ExprKind::Unit
                | ExprKind::Int(_)
                | ExprKind::Float(_)
                | ExprKind::Char(_)
                | ExprKind::Str(_)
                | ExprKind::Bool(_)
                | ExprKind::Path(_)
                | ExprKind::FieldShorthand(_) => {}
                ExprKind::Unary { expr, .. }
                | ExprKind::Cast { expr, .. }
                | ExprKind::Try(expr)
                | ExprKind::FieldAccess { recv: expr, .. }
                | ExprKind::TupleIndex { recv: expr, .. } => pending.push(DiscardExprTask::Expr(expr)),
                ExprKind::Binary { lhs, rhs, .. } => {
                    pending.push(DiscardExprTask::Expr(lhs));
                    pending.push(DiscardExprTask::Expr(rhs));
                }
                ExprKind::Call { callee, args } => {
                    pending.push(DiscardExprTask::Expr(callee));
                    pending.extend(args.into_iter().map(|arg| DiscardExprTask::Expr(Box::new(arg))));
                }
                ExprKind::If { cond, then, els } => {
                    pending.push(DiscardExprTask::Expr(cond));
                    pending.push(DiscardExprTask::Block(Box::new(then)));
                    if let Some(els) = els {
                        pending.push(DiscardExprTask::Expr(els));
                    }
                }
                ExprKind::Block(block)
                | ExprKind::Arena(block)
                | ExprKind::NamedArena { block, .. }
                | ExprKind::FloatScope { block, .. }
                | ExprKind::Unsafe(block)
                | ExprKind::TaskGroup(block)
                | ExprKind::Loop(block) => pending.push(DiscardExprTask::Block(Box::new(block))),
                ExprKind::StructLit { fields, .. } => {
                    pending.extend(fields.into_iter().map(|field| DiscardExprTask::Field(Box::new(field))));
                }
                ExprKind::ElseUnwrap { opt, fallback } => {
                    pending.push(DiscardExprTask::Expr(opt));
                    pending.push(DiscardExprTask::Expr(fallback));
                }
                ExprKind::ArrayLit(exprs) | ExprKind::Tuple(exprs) => {
                    pending.extend(exprs.into_iter().map(|expr| DiscardExprTask::Expr(Box::new(expr))));
                }
                ExprKind::Index { recv, index } => {
                    pending.push(DiscardExprTask::Expr(recv));
                    pending.push(DiscardExprTask::Expr(index));
                }
                ExprKind::SliceRange { recv, start, end } => {
                    pending.push(DiscardExprTask::Expr(recv));
                    if let Some(start) = start {
                        pending.push(DiscardExprTask::Expr(start));
                    }
                    if let Some(end) = end {
                        pending.push(DiscardExprTask::Expr(end));
                    }
                }
                ExprKind::Lambda { body, .. } => pending.push(DiscardExprTask::Block(Box::new(body))),
                ExprKind::Match { scrutinee, arms } => {
                    pending.push(DiscardExprTask::Expr(scrutinee));
                    pending.extend(arms.into_iter().map(|arm| DiscardExprTask::Arm(Box::new(arm))));
                }
                ExprKind::Template(parts) => {
                    pending.extend(parts.into_iter().map(|part| DiscardExprTask::Template(Box::new(part))));
                }
            },
            DiscardExprTask::Expr(expr) => {
                let Expr { kind, .. } = *expr;
                pending.push(DiscardExprTask::Kind(Box::new(kind)));
            }
            DiscardExprTask::Block(block) => {
                let Block { stmts, tail, .. } = *block;
                if let Some(tail) = tail {
                    pending.push(DiscardExprTask::Expr(tail));
                }
                pending.extend(stmts.into_iter().map(|stmt| DiscardExprTask::Stmt(Box::new(stmt))));
            }
            DiscardExprTask::Stmt(stmt) => match *stmt {
                Stmt::Let { init, .. } | Stmt::LetTuple { init, .. } => {
                    pending.push(DiscardExprTask::Expr(Box::new(init)));
                }
                Stmt::Assign { place, value } => {
                    pending.push(DiscardExprTask::Expr(Box::new(place)));
                    pending.push(DiscardExprTask::Expr(Box::new(value)));
                }
                Stmt::Return(Some(expr)) | Stmt::Break { value: Some(expr), .. } | Stmt::Expr(expr) => {
                    pending.push(DiscardExprTask::Expr(Box::new(expr)));
                }
                Stmt::Return(None) | Stmt::Break { value: None, .. } => {}
            },
            DiscardExprTask::Field(field) => {
                let FieldInit { value, .. } = *field;
                pending.push(DiscardExprTask::Expr(Box::new(value)));
            }
            DiscardExprTask::Arm(arm) => {
                let MatchArm { body, .. } = *arm;
                pending.push(DiscardExprTask::Expr(body));
            }
            DiscardExprTask::Template(part) => {
                if let TemplatePart::Hole(expr) = *part {
                    pending.push(DiscardExprTask::Expr(Box::new(expr)));
                }
            }
        }
    }
}

/// An expression node with no sub-expression children — descending never recurses through it.
fn is_leaf_expr(k: &ExprKind) -> bool {
    matches!(
        k,
        ExprKind::Unit
            | ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Char(_)
            | ExprKind::Str(_)
            | ExprKind::Bool(_)
            | ExprKind::Path(_)
            | ExprKind::FieldShorthand(_)
    )
}

/// Truncate `e` (and its descendants) to at most `MAX_EXPR_DEPTH` levels, `depth` being `e`'s own
/// nesting level (root = 1). Returns after truncating without descending, so recursion is bounded.
fn cap_expr_depth(e: &mut Expr, depth: u32, diags: &mut Diagnostics) {
    if depth > MAX_EXPR_DEPTH {
        // A leaf that happens to land one past the ceiling is harmless — downstream visits it in a
        // single frame with no recursion below it — so it needs neither truncation nor a
        // diagnostic. Report + cut only the compound that actually carries the over-deep sub-tree,
        // which yields exactly one clean diagnostic per over-deep chain (not one per sibling leaf).
        if !is_leaf_expr(&e.kind) {
            diags.error("expression nests too deeply", e.span);
            let discarded = std::mem::replace(&mut e.kind, ExprKind::Unit);
            discard_expr_tree(DiscardExprTask::Kind(Box::new(discarded)));
        }
        return;
    }
    let d = depth + 1;
    match &mut e.kind {
        ExprKind::Unit
        | ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Char(_)
        | ExprKind::Str(_)
        | ExprKind::Bool(_)
        | ExprKind::Path(_)
        | ExprKind::FieldShorthand(_) => {}
        ExprKind::Unary { expr, .. }
        | ExprKind::Cast { expr, .. }
        | ExprKind::Try(expr)
        | ExprKind::FieldAccess { recv: expr, .. }
        | ExprKind::TupleIndex { recv: expr, .. } => cap_expr_depth(expr, d, diags),
        ExprKind::Binary { lhs, rhs, .. } => {
            cap_expr_depth(lhs, d, diags);
            cap_expr_depth(rhs, d, diags);
        }
        ExprKind::Call { callee, args } => {
            cap_expr_depth(callee, d, diags);
            for a in args {
                cap_expr_depth(a, d, diags);
            }
        }
        ExprKind::If { cond, then, els } => {
            cap_expr_depth(cond, d, diags);
            cap_block_depth(then, d, diags);
            if let Some(e) = els {
                cap_expr_depth(e, d, diags);
            }
        }
        ExprKind::Block(b)
        | ExprKind::Arena(b)
        | ExprKind::NamedArena { block: b, .. }
        | ExprKind::FloatScope { block: b, .. }
        | ExprKind::Unsafe(b)
        | ExprKind::TaskGroup(b)
        | ExprKind::Loop(b) => cap_block_depth(b, d, diags),
        ExprKind::Lambda { body, .. } => cap_block_depth(body, d, diags),
        ExprKind::StructLit { fields, .. } => {
            for f in fields {
                cap_expr_depth(&mut f.value, d, diags);
            }
        }
        ExprKind::ElseUnwrap { opt, fallback } => {
            cap_expr_depth(opt, d, diags);
            cap_expr_depth(fallback, d, diags);
        }
        ExprKind::ArrayLit(es) | ExprKind::Tuple(es) => {
            for x in es {
                cap_expr_depth(x, d, diags);
            }
        }
        ExprKind::Index { recv, index } => {
            cap_expr_depth(recv, d, diags);
            cap_expr_depth(index, d, diags);
        }
        ExprKind::SliceRange { recv, start, end } => {
            cap_expr_depth(recv, d, diags);
            if let Some(s) = start {
                cap_expr_depth(s, d, diags);
            }
            if let Some(en) = end {
                cap_expr_depth(en, d, diags);
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            cap_expr_depth(scrutinee, d, diags);
            for a in arms {
                cap_expr_depth(&mut a.body, d, diags);
            }
        }
        ExprKind::Template(parts) => {
            for p in parts {
                if let TemplatePart::Hole(h) = p {
                    cap_expr_depth(h, d, diags);
                }
            }
        }
    }
}

/// Truncate the expressions inside a block to at most `MAX_EXPR_DEPTH` levels. A block deepens the
/// nesting by one (downstream recurses block → statement → expression), so its statements/tail are
/// checked at `depth + 1`. When the block itself is already at the ceiling, drop its contents.
fn cap_block_depth(b: &mut Block, depth: u32, diags: &mut Diagnostics) {
    if depth > MAX_EXPR_DEPTH {
        diags.error("expression nests too deeply", b.span);
        let span = b.span;
        let discarded = std::mem::replace(
            b,
            Block {
                stmts: Vec::new(),
                tail: None,
                span,
            },
        );
        discard_expr_tree(DiscardExprTask::Block(Box::new(discarded)));
        return;
    }
    let d = depth + 1;
    for s in &mut b.stmts {
        match s {
            Stmt::Let { init, .. } => cap_expr_depth(init, d, diags),
            Stmt::LetTuple { init, .. } => cap_expr_depth(init, d, diags),
            Stmt::Assign { place, value } => {
                cap_expr_depth(place, d, diags);
                cap_expr_depth(value, d, diags);
            }
            Stmt::Return(Some(e)) | Stmt::Break { value: Some(e), .. } => cap_expr_depth(e, d, diags),
            Stmt::Return(None) | Stmt::Break { value: None, .. } => {}
            Stmt::Expr(e) => cap_expr_depth(e, d, diags),
        }
    }
    if let Some(t) = &mut b.tail {
        cap_expr_depth(t, d, diags);
    }
}

/// Maximum AST nesting depth of any one expression handed downstream. It bounds BOTH:
///   1. parser recursion (`parse_expr`/`parse_prefix`) — deeply *recursive* input (`((((…))))`, a
///      unary chain `----…`) would overflow the parser's own native stack mid-parse; the guards
///      below stop at this ceiling and emit one diagnostic; and
///   2. the depth of the *built* tree — the left-associative binary loop and the postfix-method loop
///      grow the AST **iteratively** (no parser recursion, so they slip past guard 1), yet every
///      downstream pass walks that tree recursively. [`cap_expr_depths`] re-checks the finished AST
///      against this same ceiling and truncates anything deeper, so no over-deep tree ever reaches
///      sema / MIR / codegen.
///
/// Chosen from measured stack limits (debug, unoptimized): the heaviest downstream pass, MIR
/// lowering, overflows at depth ~275 on the 8 MB main thread (where full builds run) and sema
/// overflows at ~235 on a 2 MB worker/test thread (where the fuzz/test `parse→sema` path runs). 128
/// leaves ~2x headroom on both while still admitting reasonably deep machine-generated code (a
/// 128-term expression).
const MAX_EXPR_DEPTH: u32 = 128;

/// The lexer's reserved words, excluding weak/contextual identifiers such as `borrow`.
fn reserved_word(kind: &TokKind) -> Option<&'static str> {
    Some(match kind {
        TokKind::Fn => "fn",
        TokKind::Return => "return",
        TokKind::Mut => "mut",
        TokKind::Pub => "pub",
        TokKind::Module => "module",
        TokKind::Import => "import",
        TokKind::If => "if",
        TokKind::Else => "else",
        TokKind::True => "true",
        TokKind::False => "false",
        TokKind::Arena => "arena",
        TokKind::FloatScope => "float",
        TokKind::TaskGroup => "task_group",
        TokKind::Match => "match",
        TokKind::Loop => "loop",
        TokKind::Break => "break",
        TokKind::Template => "template",
        TokKind::Unsafe => "unsafe",
        TokKind::Extern => "extern",
        TokKind::As => "as",
        TokKind::Int(_) | TokKind::Float(_) | TokKind::Char(_) | TokKind::Str(_)
        | TokKind::Ident(_) | TokKind::ColonEq | TokKind::Eq | TokKind::Arrow
        | TokKind::FatArrow | TokKind::LParen | TokKind::RParen | TokKind::LBrace
        | TokKind::RBrace | TokKind::LBracket | TokKind::RBracket | TokKind::Comma
        | TokKind::Colon | TokKind::Dot | TokKind::DotDot | TokKind::DotDotEq | TokKind::Plus
        | TokKind::Minus | TokKind::Star | TokKind::Slash | TokKind::Percent
        | TokKind::EqEq | TokKind::NotEq | TokKind::Lt | TokKind::Le | TokKind::Gt
        | TokKind::Ge | TokKind::AndAnd | TokKind::OrOr | TokKind::Amp | TokKind::Pipe
        | TokKind::Caret | TokKind::Tilde | TokKind::Bang | TokKind::Question | TokKind::Semicolon
        | TokKind::End | TokKind::Eof => return None,
    })
}

struct Parser<'a> {
    tokens: Cow<'a, [Token]>,
    pos: usize,
    diags: &'a mut Diagnostics,
    /// While parsing an `if`/`match` condition, a bare `Name { … }` is the header's block, not a
    /// struct literal — so struct-literal recognition is suppressed at the condition's top level
    /// (a struct literal there must be parenthesized, `if (P { x: 1 }).ok { … }`). Cleared inside
    /// any delimiter (`(...)`, `[...]`, call args) where the block ambiguity can't arise.
    no_struct_literal: bool,
    /// Current expression-recursion depth (see [`MAX_EXPR_DEPTH`]).
    depth: u32,
    /// Reserved spellings already diagnosed as identifiers. Only error recovery consults this
    /// finite set; declarations always diagnose again, while dependent references need not.
    rejected_identifiers: Vec<&'static str>,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> &TokKind {
        &self.tokens[self.pos].kind
    }

    fn peek_at(&self, n: usize) -> &TokKind {
        let i = (self.pos + n).min(self.tokens.len() - 1);
        &self.tokens[i].kind
    }

    fn identifier_at(&self, offset: usize) -> bool {
        matches!(self.peek_at(offset), TokKind::Ident(_))
            || reserved_word(self.peek_at(offset)).is_some()
    }

    fn span(&self) -> Span {
        self.tokens[self.pos].span
    }

    fn prev_span(&self) -> Span {
        self.tokens[self.pos.saturating_sub(1)].span
    }

    fn bump(&mut self) -> Token {
        let t = match &mut self.tokens {
            Cow::Borrowed(tokens) => tokens[self.pos].clone(),
            Cow::Owned(tokens) => {
                // The cursor only moves forward. Keep the span for prev_span()
                // and leave EOF stable even when recovery bumps it repeatedly.
                let token = &mut tokens[self.pos];
                Token {
                    kind: std::mem::replace(&mut token.kind, TokKind::Eof),
                    ..*token
                }
            }
        };
        if !matches!(t.kind, TokKind::Eof) {
            self.pos += 1;
        }
        t
    }

    fn at(&self, k: &TokKind) -> bool {
        self.peek() == k
    }

    fn eat(&mut self, k: &TokKind) -> bool {
        if self.at(k) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, k: &TokKind, what: &str) -> bool {
        if self.eat(k) {
            true
        } else {
            self.diags
                .error(format!("expected {what}"), self.span());
            false
        }
    }

    fn at_stmt_end(&self) -> bool {
        matches!(self.peek(), TokKind::End | TokKind::Semicolon)
    }

    fn eat_stmt_end(&mut self) -> bool {
        if self.at_stmt_end() {
            self.bump();
            true
        } else {
            false
        }
    }

    /// Skip statement separators (newline `End` or written `;`).
    fn skip_ends(&mut self) {
        while self.at_stmt_end() {
            self.bump();
        }
    }

    /// Require a statement terminator after a `let` / `return` / assignment: an `End` (a newline or
    /// `;`) or the end of the enclosing block (`}` / EOF). Enforces the Go-style "a newline
    /// terminates a statement" rule so two statements can't silently run together on one line
    /// without a `;` (`x := 1 return x`). Consumes the `End` (and any run of them) when present.
    fn expect_stmt_end(&mut self) {
        if self.at_stmt_end() {
            self.skip_ends();
        } else if !self.at(&TokKind::RBrace) && !self.at(&TokKind::Eof) {
            self.diags.error("expected a newline or `;` to separate statements".to_string(), self.span());
        }
    }

    fn parse_file(&mut self) -> File {
        self.skip_ends();
        let module = if self.at(&TokKind::Module) {
            self.bump();
            let p = self.parse_path();
            self.eat_stmt_end();
            Some(p)
        } else {
            None
        };

        let mut imports = Vec::new();
        loop {
            self.skip_ends();
            if self.at(&TokKind::Import) {
                self.bump();
                imports.push(self.parse_path());
                self.eat_stmt_end();
            } else {
                break;
            }
        }

        let mut items = Vec::new();
        loop {
            self.skip_ends();
            if self.at(&TokKind::Eof) {
                break;
            }
            match self.parse_item() {
                Some(item) => items.push(item),
                None => {
                    self.bump();
                    while !matches!(
                        self.peek(),
                        TokKind::Fn | TokKind::Eof | TokKind::End | TokKind::Semicolon
                    ) {
                        self.bump();
                    }
                }
            }
        }

        File {
            module,
            imports,
            items,
        }
    }

    fn parse_item(&mut self) -> Option<Item> {
        let vis = if self.eat(&TokKind::Pub) {
            Vis::Pub
        } else {
            Vis::Private
        };
        if self.at(&TokKind::Extern) {
            // `extern "C" fn ...` — a foreign declaration is inherently a global C symbol, so `pub`
            // is meaningless here (an extern is never a module export).
            if matches!(vis, Vis::Pub) {
                self.diags
                    .error("`pub` is not allowed on an `extern` declaration (a foreign symbol is already global)", self.span());
            }
            self.parse_extern().map(Item::Extern)
        } else if matches!(self.peek(), TokKind::Ident(word) if word == "test")
            && matches!(self.peek_at(1), TokKind::Str(_))
        {
            self.parse_test(vis).map(Item::Test)
        } else if self.at(&TokKind::Fn) {
            self.parse_fn(vis).map(Item::Fn)
        } else if matches!(self.peek(), TokKind::Ident(word) if word == "resource")
            && self.identifier_at(1)
        {
            self.parse_resource(vis).map(Item::Resource)
        } else if self.at(&TokKind::Mut) {
            // A top-level constant is immutable; `mut` is only for local bindings.
            self.diags
                .error("a top-level constant is immutable; `mut` is not allowed here", self.span());
            None
        } else if matches!(self.peek(), TokKind::Ident(s) if s == "align" || s == "layout")
            && matches!(self.peek_at(1), TokKind::LParen)
        {
            // A leading run of type attributes: `align(N)` (over-alignment) and/or `layout(C)`
            // (C-compatible flat layout), in any order, before a type declaration.
            let (align, c_repr) = self.parse_type_attrs();
            self.parse_type_decl(vis, align, c_repr)
        } else if matches!(self.peek(), TokKind::Ident(_))
            && matches!(self.peek_at(1), TokKind::LBrace | TokKind::Lt)
        {
            // `Name { … }` or a generic `Name<T> { … }` type declaration.
            self.parse_type_decl(vis, None, false)
        } else if matches!(self.peek(), TokKind::Ident(_))
            && matches!(self.peek_at(1), TokKind::ColonEq | TokKind::Colon)
        {
            // `NAME := expr` / `NAME: Type := expr` — a top-level named constant.
            self.parse_const(vis)
        } else {
            self.diags
                .error("expected `fn`, a type declaration, or a constant (`NAME := …`) at top level", self.span());
            None
        }
    }

    /// Contextual compiler-private declaration: `test "name" { ... }`.
    ///
    /// The two-token lookahead in [`Self::parse_item`] has already committed to this declaration,
    /// so every other declaration shape is diagnosed as a malformed test instead of falling back
    /// to a keyword-less type declaration.
    fn parse_test(&mut self, vis: Vis) -> Option<TestDecl> {
        let start = self.span();
        self.bump(); // contextual `test`
        let name_token = self.bump();
        let name_span = name_token.span;
        let TokKind::Str(name) = name_token.kind else {
            self.diags
                .error("a test declaration requires a string name", name_span);
            return None;
        };
        if matches!(vis, Vis::Pub) {
            self.diags
                .error("a test declaration is private and cannot be `pub`", start);
        }
        if !self.at(&TokKind::LBrace) {
            self.diags.error(
                "a test declaration must be `test \"name\" { ... }` with no parameters, type parameters, return type, expression body, attributes, or declaration name",
                self.span(),
            );
            // Recovery stays committed to the test: skip its forbidden signature/name tail and,
            // when present, parse the following block so the next top-level item remains aligned.
            while !matches!(
                self.peek(),
                TokKind::LBrace | TokKind::End | TokKind::Semicolon | TokKind::Eof
            ) {
                self.bump();
            }
            if self.at_stmt_end() || self.at(&TokKind::Eof) {
                return None;
            }
        }
        let body = self.parse_block()?;
        let span = start.merge(body.span);
        Some(TestDecl {
            name,
            name_span,
            body,
            span,
        })
    }

    /// Contextual opaque resource declaration:
    /// `pub resource conn = pkg.db.internal.resource.drop_conn`.
    fn parse_resource(&mut self, vis: Vis) -> Option<ResourceDecl> {
        let start = self.span();
        self.bump(); // contextual `resource`
        let name = self.parse_ident("resource name")?;
        let mut type_params = Vec::new();
        if self.eat(&TokKind::Lt) {
            while !self.at(&TokKind::Gt) && !self.at(&TokKind::Eof) {
                let name = self.parse_ident("a type parameter name")?;
                let bound = if self.eat(&TokKind::Colon) {
                    Some(self.parse_ident("a bound (Eq, Ord, or Num)")?)
                } else {
                    None
                };
                type_params.push(TypeParam { name, bound });
                if !self.eat(&TokKind::Comma) {
                    break;
                }
            }
            self.expect(&TokKind::Gt, "'>'");
        }
        self.expect(&TokKind::Eq, "'='");
        let drop_hook = self.parse_path();
        self.eat_stmt_end();
        let span = start.merge(self.prev_span());
        Some(ResourceDecl { vis, name, type_params, drop_hook, span })
    }

    /// A top-level constant `NAME := expr` / `NAME: Type := expr`. Mirrors a local `let` minus `mut`
    /// (rejected at the call site). The value is evaluated at compile time in sema.
    fn parse_const(&mut self, vis: Vis) -> Option<Item> {
        let start = self.span();
        let name = self.parse_ident("constant name")?;
        let ty = if self.eat(&TokKind::Colon) {
            Some(self.parse_type()?)
        } else {
            None
        };
        self.expect(&TokKind::ColonEq, "':='");
        let value_start = self.span();
        let mut value = self.parse_expr(0)?;
        // Grouping has no AST node, so a compound expression's ordinary span can start
        // inside its first parentheses. Interfaces export this exact initializer slice;
        // retain every delimiter consumed by the parser, including outer grouping.
        value.span = value_start.merge(self.prev_span());
        self.eat_stmt_end();
        let span = start.merge(self.prev_span());
        Some(Item::Const(ConstDecl { vis, name, ty, value, span }))
    }

    /// A keyword-less type declaration `Name { … }`, disambiguated by content: a body of
    /// `field: Type` is a struct; a body of bare `Variant` names is a sum type. (S1a: tag-only
    /// variants.)
    /// Parse an `align(N)` attribute prefix → the byte alignment `N` (a positive power of two).
    /// Returns `None` (with a diagnostic) on a malformed / non-power-of-two / too-large value, so the
    /// type declaration still parses — just without the over-alignment.
    /// A leading run of type-declaration attributes — `align(N)` and/or `layout(C)`, in any order.
    /// Returns the collected over-alignment and whether `layout(C)` was present.
    fn parse_type_attrs(&mut self) -> (Option<u32>, bool) {
        let mut align = None;
        let mut c_repr = false;
        loop {
            match self.peek() {
                TokKind::Ident(s) if s == "align" && matches!(self.peek_at(1), TokKind::LParen) => {
                    if let Some(a) = self.parse_align_attr() {
                        align = Some(a);
                    }
                }
                TokKind::Ident(s) if s == "layout" && matches!(self.peek_at(1), TokKind::LParen) => {
                    self.parse_layout_attr(&mut c_repr);
                }
                _ => break,
            }
        }
        (align, c_repr)
    }

    /// `layout(C)` — the only supported layout attribute. Sets `c_repr`.
    fn parse_layout_attr(&mut self, c_repr: &mut bool) {
        self.bump(); // `layout`
        self.expect(&TokKind::LParen, "'(' after `layout`");
        let span = self.span();
        match self.peek() {
            TokKind::Ident(s) if s == "C" => {
                self.bump();
                *c_repr = true;
            }
            _ => {
                self.diags.error("`layout(C)` is the only supported layout attribute", span);
                // Consume the offending kind (if any) so the `)` below still matches — one clean
                // error, no cascade.
                if !self.at(&TokKind::RParen) && !self.at(&TokKind::Eof) {
                    self.bump();
                }
            }
        }
        self.expect(&TokKind::RParen, "')'");
    }

    fn parse_align_attr(&mut self) -> Option<u32> {
        self.bump(); // `align`
        self.expect(&TokKind::LParen, "'(' after `align`");
        let span = self.span();
        let n = if let TokKind::Int(v) = self.peek() {
            let v = *v;
            self.bump();
            v
        } else {
            self.diags.error("`align(N)` needs an integer alignment", span);
            self.eat(&TokKind::RParen);
            return None;
        };
        self.expect(&TokKind::RParen, "')'");
        if n <= 0 || !(n as u128).is_power_of_two() {
            self.diags.error(format!("an alignment must be a positive power of two, got {n}"), span);
            return None;
        }
        match u32::try_from(n) {
            Ok(v) if v <= (1 << 29) => Some(v),
            _ => {
                self.diags.error(format!("alignment {n} is too large"), span);
                None
            }
        }
    }

    fn parse_type_decl(&mut self, vis: Vis, align: Option<u32>, c_repr: bool) -> Option<Item> {
        let start = self.span();
        let name = self.parse_ident("type name")?;
        // Optional generic type parameters: `Pair<T, U: Ord>` (same form as a function's).
        let mut type_params = Vec::new();
        if self.eat(&TokKind::Lt) {
            while !self.at(&TokKind::Gt) && !self.at(&TokKind::Eof) {
                let tname = self.parse_ident("a type parameter name")?;
                let bound = if self.eat(&TokKind::Colon) {
                    Some(self.parse_ident("a bound (Eq, Ord, or Num)")?)
                } else {
                    None
                };
                type_params.push(TypeParam { name: tname, bound });
                if !self.eat(&TokKind::Comma) {
                    break;
                }
            }
            self.expect(&TokKind::Gt, "'>'");
        }
        self.expect(&TokKind::LBrace, "'{'");
        self.skip_ends();
        // `ident :` → struct; an empty body or `ident ,`/`ident }` → struct (no fields) / sum type.
        let is_struct = self.at(&TokKind::RBrace) || matches!(self.peek_at(1), TokKind::Colon);
        if is_struct {
            let mut fields = Vec::new();
            loop {
                self.skip_ends();
                if self.at(&TokKind::RBrace) || self.at(&TokKind::Eof) {
                    break;
                }
                let fstart = self.span();
                let fname = self.parse_ident("field name")?;
                self.expect(&TokKind::Colon, "':'");
                let ty = self.parse_type()?;
                fields.push(FieldDef { name: fname, ty, span: fstart.merge(self.prev_span()) });
                self.eat(&TokKind::Comma);
            }
            self.expect(&TokKind::RBrace, "'}'");
            let span = start.merge(self.prev_span());
            Some(Item::Struct(StructDecl { vis, name, type_params, fields, align, c_repr, span }))
        } else {
            if align.is_some() {
                self.diags.error("`align(N)` applies to a struct, not a sum type", start);
            }
            if c_repr {
                self.diags.error("`layout(C)` applies to a struct, not a sum type", start);
            }
            let mut variants = Vec::new();
            loop {
                self.skip_ends();
                if self.at(&TokKind::RBrace) || self.at(&TokKind::Eof) {
                    break;
                }
                let vstart = self.span();
                let vname = self.parse_ident("variant name")?;
                // An optional positional payload: `Variant(T, U, …)`.
                let mut payload = Vec::new();
                if self.eat(&TokKind::LParen) {
                    loop {
                        self.skip_ends();
                        if self.at(&TokKind::RParen) || self.at(&TokKind::Eof) {
                            break;
                        }
                        payload.push(self.parse_type()?);
                        if !self.eat(&TokKind::Comma) {
                            break;
                        }
                    }
                    self.expect(&TokKind::RParen, "')'");
                }
                variants.push(VariantDef { name: vname, payload, span: vstart.merge(self.prev_span()) });
                self.eat(&TokKind::Comma);
            }
            self.expect(&TokKind::RBrace, "'}'");
            let span = start.merge(self.prev_span());
            Some(Item::Enum(EnumDecl { vis, name, type_params, variants, span }))
        }
    }

    fn parse_fn(&mut self, vis: Vis) -> Option<FnDecl> {
        let start = self.span();
        self.bump(); // fn
        let name = self.parse_ident("function name")?;

        // Optional generic type parameters: `fn f<T, U: Ord>(...)`.
        let mut type_params = Vec::new();
        if self.eat(&TokKind::Lt) {
            while !self.at(&TokKind::Gt) && !self.at(&TokKind::Eof) {
                let name = self.parse_ident("a type parameter name")?;
                // Optional builtin bound: `T: Ord`.
                let bound = if self.eat(&TokKind::Colon) {
                    Some(self.parse_ident("a bound (Eq, Ord, or Num)")?)
                } else {
                    None
                };
                type_params.push(TypeParam { name, bound });
                if !self.eat(&TokKind::Comma) {
                    break;
                }
            }
            self.expect(&TokKind::Gt, "'>'");
        }

        self.expect(&TokKind::LParen, "'('");
        let mut params = Vec::new();
        while !self.at(&TokKind::RParen) && !self.at(&TokKind::Eof) {
            // Parameter modes are weak keywords. Treat them as modes only when the complete
            // mode + name + `:` shape is present, so `out: region` and `borrow: T` remain valid
            // by-value parameter declarations. Include a reserved token in the name slot so
            // parse_ident diagnoses that word, not the preceding weak keyword or colon.
            let has_out_mode = matches!(self.peek(), TokKind::Ident(name) if name == "out")
                && self.identifier_at(1)
                && matches!(self.peek_at(2), TokKind::Colon);
            let has_borrow_mode = matches!(self.peek(), TokKind::Ident(name) if name == "borrow")
                && self.identifier_at(1)
                && matches!(self.peek_at(2), TokKind::Colon);
            let has_borrow_mut_mode = matches!(self.peek(), TokKind::Ident(name) if name == "borrow")
                && matches!(self.peek_at(1), TokKind::Mut)
                && self.identifier_at(2)
                && matches!(self.peek_at(3), TokKind::Colon);
            let mode = if has_out_mode {
                self.bump();
                ParamMode::Out
            } else if has_borrow_mut_mode {
                self.bump();
                self.bump();
                ParamMode::BorrowMut
            } else if has_borrow_mode {
                self.bump();
                ParamMode::Borrow
            } else {
                ParamMode::ByValue
            };
            let pname = self.parse_ident("parameter name")?;
            self.expect(&TokKind::Colon, "':'");
            let ty = self.parse_type()?;
            params.push(Param {
                mode,
                name: pname,
                ty,
            });
            if !self.eat(&TokKind::Comma) {
                break;
            }
        }
        self.expect(&TokKind::RParen, "')'");

        let ret = if self.eat(&TokKind::Arrow) {
            Some(self.parse_type()?)
        } else {
            None
        };

        let body = if self.eat(&TokKind::Eq) {
            let e = self.parse_expr(0)?;
            self.eat_stmt_end();
            FnBody::Expr(Box::new(e))
        } else {
            FnBody::Block(self.parse_block()?)
        };

        let span = start.merge(self.prev_span());
        Some(FnDecl {
            vis,
            name,
            type_params,
            params,
            ret,
            body,
            span,
        })
    }

    /// `extern "C" fn f(...) -> T` or a braced group `extern "C" { fn ...\n fn ... }`. Both forms
    /// produce one [`ExternBlock`] carrying one-or-more bodyless [`ExternSig`]s.
    fn parse_extern(&mut self) -> Option<ExternBlock> {
        let start = self.span();
        self.bump(); // extern
        // The ABI string (`"C"`). Kept as a string here; sema validates it is `"C"`.
        let abi = match self.peek() {
            TokKind::Str(_) => {
                let TokKind::Str(s) = self.bump().kind else { unreachable!() };
                s
            }
            _ => {
                self.diags.error("expected an ABI string after `extern` (e.g. `extern \"C\"`)", self.span());
                return None;
            }
        };
        // Optional `link("name")` clause naming the external library to link (`-lname`). `link` is a
        // contextual identifier here (like `align`/`layout`), so no keyword is reserved.
        let link = if matches!(self.peek(), TokKind::Ident(s) if s == "link")
            && matches!(self.peek_at(1), TokKind::LParen)
        {
            self.parse_link_clause()
        } else {
            None
        };
        let mut fns = Vec::new();
        if self.eat(&TokKind::LBrace) {
            // Braced group: any number of `fn` signatures, one per line.
            loop {
                self.skip_ends();
                if self.at(&TokKind::RBrace) || self.at(&TokKind::Eof) {
                    break;
                }
                fns.push(self.parse_extern_sig()?);
            }
            self.expect(&TokKind::RBrace, "'}'");
        } else {
            // Single-signature form: `extern "C" fn f(...) -> T`.
            fns.push(self.parse_extern_sig()?);
        }
        let span = start.merge(self.prev_span());
        Some(ExternBlock { abi, link, fns, span })
    }

    /// `link("name")` — the external library for an `extern` block. The name is validated in sema.
    fn parse_link_clause(&mut self) -> Option<String> {
        self.bump(); // `link`
        self.expect(&TokKind::LParen, "'(' after `link`");
        let name = match self.peek() {
            TokKind::Str(_) => {
                let TokKind::Str(s) = self.bump().kind else { unreachable!() };
                Some(s)
            }
            // Empty `link()` — error but leave the `)` for `expect` below (clean recovery).
            TokKind::RParen => {
                self.diags.error("`link(\"name\")` needs a library-name string (e.g. `link(\"z\")`)", self.span());
                None
            }
            // Any other token — error and consume it so the `)` below still matches (no cascade).
            _ => {
                self.diags.error("`link(\"name\")` needs a library-name string (e.g. `link(\"z\")`)", self.span());
                if !self.at(&TokKind::Eof) {
                    self.bump();
                }
                None
            }
        };
        self.expect(&TokKind::RParen, "')'");
        name
    }

    /// One bodyless foreign signature `fn name(params) -> ret` (no generics, no body). Shares the
    /// parameter/return shape with [`Self::parse_fn`].
    fn parse_extern_sig(&mut self) -> Option<ExternSig> {
        let start = self.span();
        self.expect(&TokKind::Fn, "'fn'");
        let name = self.parse_ident("function name")?;
        self.expect(&TokKind::LParen, "'('");
        let mut params = Vec::new();
        while !self.at(&TokKind::RParen) && !self.at(&TokKind::Eof) {
            let pname = self.parse_ident("parameter name")?;
            self.expect(&TokKind::Colon, "':'");
            let ty = self.parse_type()?;
            params.push(Param { mode: ParamMode::ByValue, name: pname, ty });
            if !self.eat(&TokKind::Comma) {
                break;
            }
        }
        self.expect(&TokKind::RParen, "')'");
        let ret = if self.eat(&TokKind::Arrow) {
            Some(self.parse_type()?)
        } else {
            None
        };
        self.eat_stmt_end();
        let span = start.merge(self.prev_span());
        Some(ExternSig { name, params, ret, span })
    }

    fn parse_block(&mut self) -> Option<Block> {
        let start = self.span();
        self.expect(&TokKind::LBrace, "'{'");
        let mut stmts = Vec::new();
        let mut tail: Option<Box<Expr>> = None;

        loop {
            self.skip_ends();
            if self.at(&TokKind::RBrace) || self.at(&TokKind::Eof) {
                break;
            }
            // `for` / `while` / `continue` do not exist in Align: there is one sequential-control
            // construct, `loop`, and one loop exit, `break` (`draft.md` §4). Reject the C/Rust
            // spellings at statement position with a clear pointer rather than a confusing cascade.
            if let TokKind::Ident(name) = self.peek()
                && matches!(name.as_str(), "for" | "while" | "continue")
            {
                let kw = name.clone();
                let hint = if kw == "continue" {
                    "there is no `continue`; guard the rest of the iteration with an `if`"
                } else {
                    "traverse data with a pipeline (`map`/`where`/`reduce`), or use `loop { ... break }` for control flow"
                };
                self.diags.error(format!("`{kw}` does not exist in Align: {hint}"), self.span());
                return None;
            }
            // A tuple destructuring `let`: `(a, b, ...) := expr`. Detected by lookahead (a
            // parenthesized name list followed by `:=`) so a parenthesized expression statement
            // stays unambiguous.
            if self.looks_like_destructure() {
                let s = self.parse_let_tuple()?;
                stmts.push(s);
                continue;
            }
            // An over-aligned binding: `align(N) data := [...]` (the aligned-vector-load enabler,
            // `draft.md` §9). Detected by lookahead so a bare `align(...)` call expression stays a
            // plain statement. Parse the `align(N)` prefix, then the `let` it decorates.
            if self.looks_like_aligned_binding() {
                let align = self.parse_align_attr();
                let s = self.parse_let(align)?;
                stmts.push(s);
                continue;
            }
            // A `let`: `mut ...`, `name := ...`, or a type-annotated `name: T := ...`.
            // `name :` unambiguously starts a typed binding (no other statement does).
            if self.at(&TokKind::Mut)
                || (self.identifier_at(0)
                    && matches!(self.peek_at(1), TokKind::ColonEq | TokKind::Colon))
            {
                let s = self.parse_let(None)?;
                stmts.push(s);
                continue;
            }
            if self.at(&TokKind::Return) {
                let s = self.parse_return()?;
                stmts.push(s);
                continue;
            }
            if self.at(&TokKind::Break) {
                let s = self.parse_break()?;
                stmts.push(s);
                continue;
            }
            let e = self.parse_expr(0)?;
            if self.eat(&TokKind::Eq) {
                let value = self.parse_expr(0)?;
                self.expect_stmt_end();
                stmts.push(Stmt::Assign { place: e, value });
            } else if self.at_stmt_end() {
                self.bump();
                // A trailing expression (last thing before `}`) is the block's value,
                // even on its own line (newline inserts `End`).
                self.skip_ends();
                if self.at(&TokKind::RBrace) {
                    tail = Some(Box::new(e));
                    break;
                }
                stmts.push(Stmt::Expr(e));
            } else {
                tail = Some(Box::new(e));
                break;
            }
        }

        self.expect(&TokKind::RBrace, "'}'");
        let span = start.merge(self.prev_span());
        Some(Block { stmts, tail, span })
    }

    /// Lookahead: does an `align(...)` prefix here decorate a `let` binding (`align(N) data := …`),
    /// rather than begin a bare `align(...)` call-expression statement? Scans past the balanced
    /// `(...)` and checks that a binding start (`mut`, or `name :=` / `name :`) follows.
    fn looks_like_aligned_binding(&self) -> bool {
        if !matches!(self.peek(), TokKind::Ident(s) if s == "align") {
            return false;
        }
        if !matches!(self.peek_at(1), TokKind::LParen) {
            return false;
        }
        // Walk past the balanced parenthesis group after `align`.
        let mut i = 1;
        let mut depth = 0usize;
        loop {
            match self.peek_at(i) {
                TokKind::LParen => depth += 1,
                TokKind::RParen => {
                    depth -= 1;
                    if depth == 0 {
                        i += 1;
                        break;
                    }
                }
                TokKind::Eof => return false,
                _ => {}
            }
            i += 1;
        }
        matches!(self.peek_at(i), TokKind::Mut)
            || (self.identifier_at(i)
                && matches!(self.peek_at(i + 1), TokKind::ColonEq | TokKind::Colon))
    }

    /// Lookahead: does the current `(` begin a tuple-destructuring pattern `(a, b, ...) :=`?
    /// A name list (each binder an identifier or `_`), arity ≥ 2, closed by `)` then `:=`.
    fn looks_like_destructure(&self) -> bool {
        if !self.at(&TokKind::LParen) {
            return false;
        }
        let mut i = 1;
        let mut count = 0;
        loop {
            if !self.identifier_at(i) {
                return false;
            }
            count += 1;
            i += 1;
            if matches!(self.peek_at(i), TokKind::RParen) {
                i += 1;
                break;
            }
            if !matches!(self.peek_at(i), TokKind::Comma) {
                return false;
            }
            i += 1;
            // A trailing comma before `)`.
            if matches!(self.peek_at(i), TokKind::RParen) {
                i += 1;
                break;
            }
        }
        count >= 2 && matches!(self.peek_at(i), TokKind::ColonEq)
    }

    fn parse_let_tuple(&mut self) -> Option<Stmt> {
        let start = self.span();
        self.bump(); // '('
        let mut names = Vec::new();
        loop {
            let id = self.parse_ident("binding name or '_'")?;
            // `_` is the ignore binder (no local bound).
            names.push(if id.name == "_" { None } else { Some(id) });
            if self.eat(&TokKind::RParen) {
                break;
            }
            self.expect(&TokKind::Comma, "','");
            if self.eat(&TokKind::RParen) {
                break;
            }
        }
        self.expect(&TokKind::ColonEq, "':='");
        let init = self.parse_expr(0)?;
        self.expect_stmt_end();
        let span = start.merge(self.prev_span());
        Some(Stmt::LetTuple { names, init, span })
    }

    /// `align` is an over-alignment prefix (`align(64) data := [...]`); `None` for a plain binding.
    fn parse_let(&mut self, align: Option<u32>) -> Option<Stmt> {
        let is_mut = self.at(&TokKind::Mut)
            && !matches!(self.peek_at(1), TokKind::ColonEq | TokKind::Colon)
            && self.eat(&TokKind::Mut);
        let name = self.parse_ident("variable name")?;
        let ty = if self.eat(&TokKind::Colon) {
            Some(self.parse_type()?)
        } else {
            None
        };
        self.expect(&TokKind::ColonEq, "':='");
        let init = self.parse_expr(0)?;
        self.expect_stmt_end();
        Some(Stmt::Let {
            is_mut,
            name,
            ty,
            init,
            align,
        })
    }

    fn parse_return(&mut self) -> Option<Stmt> {
        self.bump(); // return
        let value = if self.at_stmt_end() || self.at(&TokKind::RBrace) {
            None
        } else {
            Some(self.parse_expr(0)?)
        };
        self.expect_stmt_end();
        Some(Stmt::Return(value))
    }

    /// `break` / `break expr` — the loop exit. A bare `break` (immediately followed by an `End` or
    /// the block's `}`) yields `()`; otherwise the value is on the same line, like `return`.
    fn parse_break(&mut self) -> Option<Stmt> {
        let span = self.span();
        self.bump(); // break
        let value = if self.at_stmt_end() || self.at(&TokKind::RBrace) {
            None
        } else {
            Some(self.parse_expr(0)?)
        };
        self.expect_stmt_end();
        Some(Stmt::Break { value, span })
    }

    // --- expressions (Pratt) ---

    /// Binary operator binding power (higher binds tighter) + how many tokens it spans. `None` = not
    /// a binary operator here. Precedence follows Go: shifts and `&` bind like `*` (5); `|` / `^`
    /// like `+` (4) — so every bitwise/shift operator binds tighter than comparison (3), avoiding the
    /// C `a & b == c` footgun.
    fn binop(&self) -> Option<(BinOp, u8, usize)> {
        // Two-token shifts: in expression position `<`/`>` are comparison-only (Align has no
        // turbofish), so an adjacent pair is unambiguously a shift. `>>` is deliberately *not* a
        // single token, so nested generic type arguments (`Pair<Pair<T>>`) still close — shifts
        // never occur in type position.
        match (self.peek(), self.peek_at(1)) {
            (TokKind::Lt, TokKind::Lt) => return Some((BinOp::Shl, 5, 2)),
            (TokKind::Gt, TokKind::Gt) => return Some((BinOp::Shr, 5, 2)),
            _ => {}
        }
        let (op, bp) = match self.peek() {
            TokKind::OrOr => (BinOp::Or, 1),
            TokKind::AndAnd => (BinOp::And, 2),
            TokKind::EqEq => (BinOp::Eq, 3),
            TokKind::NotEq => (BinOp::Ne, 3),
            TokKind::Lt => (BinOp::Lt, 3),
            TokKind::Le => (BinOp::Le, 3),
            TokKind::Gt => (BinOp::Gt, 3),
            TokKind::Ge => (BinOp::Ge, 3),
            TokKind::Plus => (BinOp::Add, 4),
            TokKind::Minus => (BinOp::Sub, 4),
            TokKind::Pipe => (BinOp::BitOr, 4),
            TokKind::Caret => (BinOp::BitXor, 4),
            TokKind::Star => (BinOp::Mul, 5),
            TokKind::Slash => (BinOp::Div, 5),
            TokKind::Percent => (BinOp::Rem, 5),
            TokKind::Amp => (BinOp::BitAnd, 5),
            _ => return None,
        };
        Some((op, bp, 1))
    }

    /// Parse a `{...}` template hole's contents as a sub-expression. The hole source is
    /// re-lexed and parsed; token spans are offset to point into the template literal
    /// (`base = after the opening quote + the hole's offset in the content`). The mapping is
    /// exact when no escapes precede the hole (good enough for diagnostics). A parse failure
    /// yields a `Unit` placeholder so the surrounding template still produces an AST node.
    fn parse_hole_expr(&mut self, src: &str, str_span: Span, off: usize) -> Expr {
        let base = str_span.lo + 1 + off as u32;
        let remap = |s: Span| Span::new(s.file, s.lo + base, s.hi + base);
        // Lex into a private buffer so lexer-error spans (relative to the hole source) can be
        // offset into the template literal before merging into the real diagnostics.
        let mut hole_diags = Diagnostics::new();
        let tokens: Vec<Token> = align_lexer::tokenize(str_span.file, src, &mut hole_diags)
            .into_iter()
            .map(|t| Token {
                kind: t.kind,
                span: remap(t.span),
                integer_radix: t.integer_radix,
            })
            .collect();
        for d in hole_diags.iter() {
            self.diags.push(Diagnostic {
                severity: d.severity,
                message: d.message.clone(),
                span: d.span.map(remap),
            });
        }
        let mut sub = Parser {
            tokens: Cow::Owned(tokens), pos: 0, diags: self.diags, no_struct_literal: false, depth: 0,
            rejected_identifiers: self.rejected_identifiers.clone(),
        };
        let expr = sub.parse_expr(0);
        // The lexer appends an implicit `End` before `Eof`; skip it, then reject any
        // remaining tokens (e.g. `{x y}`): a hole must be exactly one expression.
        while matches!(sub.peek(), TokKind::End | TokKind::Semicolon) {
            sub.bump();
        }
        if expr.is_some() && !matches!(sub.peek(), TokKind::Eof) {
            sub.diags.error("a template hole must be a single expression".to_string(), sub.span());
        }
        // On parse failure, point the placeholder at just the hole's contents.
        let hole_span = Span::new(str_span.file, base, base + src.len() as u32);
        expr.unwrap_or(Expr { kind: ExprKind::Unit, span: hole_span })
    }

    fn parse_expr(&mut self, min_bp: u8) -> Option<Expr> {
        self.depth += 1;
        if self.depth > MAX_EXPR_DEPTH {
            self.depth -= 1;
            self.diags.error("expression nests too deeply".to_string(), self.span());
            return None;
        }
        let r = self.parse_expr_inner(min_bp);
        self.depth -= 1;
        r
    }

    fn parse_expr_inner(&mut self, min_bp: u8) -> Option<Expr> {
        let mut lhs = self.parse_cast()?;
        while let Some((op, bp, n)) = self.binop() {
            if bp < min_bp {
                break;
            }
            for _ in 0..n {
                self.bump();
            }
            let rhs = self.parse_expr(bp + 1)?;
            let span = lhs.span.merge(rhs.span);
            lhs = Expr {
                kind: ExprKind::Binary {
                    op,
                    lhs: Box::new(lhs),
                    rhs: Box::new(rhs),
                },
                span,
            };
        }
        // `opt else fallback` — Option unwrap, lowest precedence (top-level only, so it
        // never competes with `if … else`, whose else is consumed by `parse_if`).
        if min_bp == 0 && self.at(&TokKind::Else) {
            self.bump();
            let fallback = if self.at(&TokKind::LBrace) {
                let b = self.parse_block()?;
                let span = b.span;
                Expr { kind: ExprKind::Block(b), span }
            } else {
                self.parse_expr(0)?
            };
            let span = lhs.span.merge(fallback.span);
            lhs = Expr {
                kind: ExprKind::ElseUnwrap { opt: Box::new(lhs), fallback: Box::new(fallback) },
                span,
            };
        }
        Some(lhs)
    }

    /// Parse a sub-expression that sits inside a delimiter (`(...)`, `[...]`, call args, an array
    /// or struct-literal body). A `{` there can't begin a header block, so the `no_struct_literal`
    /// condition restriction is lifted for it (and restored afterwards).
    fn parse_delimited_expr(&mut self, min_bp: u8) -> Option<Expr> {
        let saved = std::mem::replace(&mut self.no_struct_literal, false);
        let e = self.parse_expr(min_bp);
        self.no_struct_literal = saved;
        e
    }

    /// `expr as T (as U)*` — explicit conversions, between unary prefix and the binary operators.
    /// `as` applies to the whole prefix expression (so `-x as i64` is `(-x) as i64`), and chains
    /// left-to-right (`x as i64 as f64`).
    fn parse_cast(&mut self) -> Option<Expr> {
        let mut e = self.parse_prefix()?;
        while self.at(&TokKind::As) {
            self.bump();
            let ty = self.parse_cast_type()?;
            let span = e.span.merge(ty.span());
            e = Expr { kind: ExprKind::Cast { expr: Box::new(e), ty }, span };
        }
        Some(e)
    }

    /// Parse a cast target type (`expr as T`). A cast target is always a concrete primitive scalar
    /// (int / float / char / `raw`), never generic — so this reads a bare (possibly dotted) type
    /// name and does **not** consume a following `<` as generic arguments. That keeps ordinary code
    /// like `x as u32 < 5` parseable (the `<` is the comparison, not the start of `u32<…>`).
    fn parse_cast_type(&mut self) -> Option<Type> {
        let path = self.parse_path();
        if path.segments.is_empty() {
            // `parse_path` → `parse_ident` already emitted "expected identifier" at this span;
            // just bail (don't double-report), matching `parse_type`.
            return None;
        }
        let span = path.span;
        Some(Type::Named { path, args: Vec::new(), span })
    }

    fn parse_prefix(&mut self) -> Option<Expr> {
        // A long unary chain (`----…x`) recurses here without going through `parse_expr`, so guard
        // depth here too (shared counter) — else it overflows the native stack and aborts.
        self.depth += 1;
        if self.depth > MAX_EXPR_DEPTH {
            self.depth -= 1;
            self.diags.error("expression nests too deeply".to_string(), self.span());
            return None;
        }
        let r = self.parse_prefix_inner();
        self.depth -= 1;
        r
    }

    fn parse_prefix_inner(&mut self) -> Option<Expr> {
        let start = self.span();
        let op = match self.peek() {
            TokKind::Minus => Some(UnOp::Neg),
            TokKind::Bang => Some(UnOp::Not),
            TokKind::Tilde => Some(UnOp::BitNot),
            _ => None,
        };
        if let Some(op) = op {
            self.bump();
            let expr = self.parse_prefix()?;
            let span = start.merge(expr.span);
            return Some(Expr {
                kind: ExprKind::Unary {
                    op,
                    expr: Box::new(expr),
                },
                span,
            });
        }
        self.parse_postfix()
    }

    fn parse_postfix(&mut self) -> Option<Expr> {
        let mut e = self.parse_primary()?;
        loop {
            if self.at(&TokKind::LParen) {
                self.bump();
                let mut args = Vec::new();
                while !self.at(&TokKind::RParen) && !self.at(&TokKind::Eof) {
                    args.push(self.parse_delimited_expr(0)?);
                    if !self.eat(&TokKind::Comma) {
                        break;
                    }
                }
                self.expect(&TokKind::RParen, "')'");
                let span = e.span.merge(self.prev_span());
                e = Expr {
                    kind: ExprKind::Call {
                        callee: Box::new(e),
                        args,
                    },
                    span,
                };
            } else if self.at(&TokKind::Question) {
                self.bump();
                let span = e.span.merge(self.prev_span());
                e = Expr {
                    kind: ExprKind::Try(Box::new(e)),
                    span,
                };
            } else if self.at(&TokKind::Dot) && self.noninitial_path_segment_at(1) {
                self.bump(); // '.'
                let field = self.parse_noninitial_path_segment("field or method name")?;
                let span = e.span.merge(field.span);
                e = Expr { kind: ExprKind::FieldAccess { recv: Box::new(e), field }, span };
            } else if self.at(&TokKind::Dot) && matches!(self.peek_at(1), TokKind::Int(_)) {
                // `recv.0` — positional tuple access.
                self.bump(); // '.'
                let ispan = self.span();
                let TokKind::Int(v) = self.bump().kind else { unreachable!() };
                let index = u32::try_from(v).unwrap_or(u32::MAX);
                let span = e.span.merge(ispan);
                e = Expr { kind: ExprKind::TupleIndex { recv: Box::new(e), index }, span };
            } else if self.at(&TokKind::LBracket) {
                self.bump(); // '['
                // `recv[a..b]` (range slice) vs `recv[i]` (element index). A leading `..` means the
                // start is omitted (`[..b]` / `[..]`); otherwise parse the first expr, and a `..`
                // after it makes this a slice (`[a..b]` / `[a..]`), else a plain index (`[i]`).
                if self.at(&TokKind::DotDot) {
                    self.bump(); // '..'
                    let end = if self.at(&TokKind::RBracket) { None } else { Some(Box::new(self.parse_delimited_expr(0)?)) };
                    self.expect(&TokKind::RBracket, "']'");
                    let span = e.span.merge(self.prev_span());
                    e = Expr { kind: ExprKind::SliceRange { recv: Box::new(e), start: None, end }, span };
                } else {
                    let first = self.parse_delimited_expr(0)?;
                    if self.at(&TokKind::DotDot) {
                        self.bump(); // '..'
                        let end = if self.at(&TokKind::RBracket) { None } else { Some(Box::new(self.parse_delimited_expr(0)?)) };
                        self.expect(&TokKind::RBracket, "']'");
                        let span = e.span.merge(self.prev_span());
                        e = Expr { kind: ExprKind::SliceRange { recv: Box::new(e), start: Some(Box::new(first)), end }, span };
                    } else {
                        self.expect(&TokKind::RBracket, "']'");
                        let span = e.span.merge(self.prev_span());
                        e = Expr { kind: ExprKind::Index { recv: Box::new(e), index: Box::new(first) }, span };
                    }
                }
            } else {
                break;
            }
        }
        Some(e)
    }

    fn parse_primary(&mut self) -> Option<Expr> {
        let span = self.span();
        if let Some(word) = reserved_word(self.peek())
            && self.rejected_identifiers.contains(&word)
            // Keep real keyword constructs ahead of dependent-name recovery. `if`/`match`
            // may start their operand with grouping, an array, or unary minus; booleans are
            // always literals. Recovery chooses a name only where that grammar cannot start.
            && !matches!(self.peek(), TokKind::True | TokKind::False)
            && !(matches!(self.peek(), TokKind::If | TokKind::Match)
                && matches!(self.peek_at(1), TokKind::LParen | TokKind::LBracket | TokKind::Minus | TokKind::Dot))
            && matches!(self.peek_at(1),
                TokKind::LParen | TokKind::LBracket | TokKind::Lt | TokKind::Gt
                | TokKind::Dot | TokKind::RParen | TokKind::RBracket | TokKind::RBrace
                | TokKind::Semicolon | TokKind::End | TokKind::Eof | TokKind::Comma | TokKind::Question
                | TokKind::Eq | TokKind::Plus | TokKind::Minus | TokKind::Star
                | TokKind::Slash | TokKind::Percent | TokKind::EqEq | TokKind::NotEq
                | TokKind::Le | TokKind::Ge | TokKind::AndAnd | TokKind::OrOr
                | TokKind::Amp | TokKind::Pipe | TokKind::Caret | TokKind::As)
        {
            self.bump();
            let name = Ident { name: word.to_owned(), span };
            return Some(Expr { kind: ExprKind::Path(Path { segments: vec![name], span }), span });
        }
        match self.peek() {
            TokKind::Int(v) => {
                let v = *v;
                self.bump();
                Some(Expr {
                    kind: ExprKind::Int(v),
                    span,
                })
            }
            TokKind::Float(v) => {
                let v = *v;
                self.bump();
                Some(Expr {
                    kind: ExprKind::Float(v),
                    span,
                })
            }
            TokKind::Char(v) => {
                let v = *v;
                self.bump();
                Some(Expr {
                    kind: ExprKind::Char(v),
                    span,
                })
            }
            TokKind::Str(_) => {
                let token = self.bump();
                let TokKind::Str(s) = token.kind else { unreachable!() };
                Some(Expr {
                    kind: ExprKind::Str(s),
                    span,
                })
            }
            TokKind::True => {
                self.bump();
                Some(Expr {
                    kind: ExprKind::Bool(true),
                    span,
                })
            }
            TokKind::False => {
                self.bump();
                Some(Expr {
                    kind: ExprKind::Bool(false),
                    span,
                })
            }
            TokKind::Ident(_) => {
                // `Name { field: ... }` / `mod.Name { field: ... }` is a struct literal.
                // Distinguish from a block following a bare name (e.g. an `if` condition) by the
                // `{ ident :` shape — no valid statement-block starts that way. The type name may
                // be a dotted path (`geom.Point`), so skip over `(. ident)*` before the brace.
                if !self.no_struct_literal
                    && let Some(segs) = self.struct_lit_path_len()
                {
                    return self.parse_struct_lit(segs);
                }
                // A single name; dotted access (`a.b`, method chains) is handled as a
                // postfix in `parse_postfix`.
                let id = self.parse_ident("identifier")?;
                let span = id.span;
                Some(Expr {
                    kind: ExprKind::Path(Path { segments: vec![id], span }),
                    span,
                })
            }
            TokKind::Dot if self.identifier_at(1) => {
                // `.field` element-field shorthand (pipeline stage argument).
                self.bump();
                let field = self.parse_referenced_ident("field name")?;
                let span = span.merge(self.prev_span());
                Some(Expr { kind: ExprKind::FieldShorthand(field), span })
            }
            TokKind::Template => {
                self.bump();
                let str_span = self.span();
                let content = if let TokKind::Str(_) = self.peek() {
                    let TokKind::Str(c) = self.bump().kind else { unreachable!() };
                    c
                } else {
                    self.diags.error("expected a string literal after `template`", str_span);
                    return None;
                };
                let parts = split_template(&content)
                    .into_iter()
                    .map(|rp| match rp {
                        RawPart::Text(s) => TemplatePart::Text(s),
                        RawPart::Hole { src, off } => {
                            TemplatePart::Hole(self.parse_hole_expr(&src, str_span, off))
                        }
                    })
                    .collect();
                let span = span.merge(self.prev_span());
                Some(Expr { kind: ExprKind::Template(parts), span })
            }
            TokKind::Fn => {
                // A lambda: `fn p0, p1 { ... }` — bare comma-separated parameter idents (types
                // inferred at the use site), then a block body. (Top-level `fn` is parsed at item
                // level, so a `fn` in expression position is always a lambda.)
                let start = self.span();
                self.bump();
                let mut params = Vec::new();
                if !matches!(self.peek(), TokKind::LBrace) {
                    loop {
                        let name = self.parse_ident("lambda parameter")?;
                        // Optional type annotation (`x: T`); required when the lambda is a value.
                        let ty = if self.eat(&TokKind::Colon) { Some(self.parse_type()?) } else { None };
                        params.push(LambdaParam { name, ty });
                        if !self.eat(&TokKind::Comma) {
                            break;
                        }
                    }
                }
                let body = self.parse_block()?;
                let span = start.merge(self.prev_span());
                Some(Expr { kind: ExprKind::Lambda { params, body }, span })
            }
            TokKind::If => self.parse_if(),
            TokKind::Loop => {
                let start = self.span();
                self.bump();
                let block = self.parse_block()?;
                let span = start.merge(self.prev_span());
                Some(Expr { kind: ExprKind::Loop(block), span })
            }
            TokKind::Arena => {
                let start = self.span();
                self.bump();
                let name = if self.identifier_at(0) {
                    self.parse_ident("arena binding")
                } else {
                    None
                };
                let block = self.parse_block()?;
                let span = start.merge(self.prev_span());
                let kind = match name {
                    Some(name) => ExprKind::NamedArena { name, block },
                    None => ExprKind::Arena(block),
                };
                Some(Expr { kind, span })
            }
            TokKind::FloatScope => {
                let start = self.span();
                self.bump();
                if !self.eat(&TokKind::LParen) {
                    self.diags.error("expected `(` after `float`", self.span());
                    return None;
                }
                let mut options = Vec::new();
                if !matches!(self.peek(), TokKind::RParen) {
                    loop {
                        options.push(self.parse_ident("floating-point relaxation option")?);
                        if !self.eat(&TokKind::Comma) {
                            break;
                        }
                    }
                }
                if !self.eat(&TokKind::RParen) {
                    self.diags.error(
                        "expected `)` after floating-point relaxation options",
                        self.span(),
                    );
                    return None;
                }
                let block = self.parse_block()?;
                let span = start.merge(self.prev_span());
                Some(Expr {
                    kind: ExprKind::FloatScope { options, block },
                    span,
                })
            }
            TokKind::Unsafe => {
                let start = self.span();
                self.bump();
                let block = self.parse_block()?;
                let span = start.merge(self.prev_span());
                Some(Expr { kind: ExprKind::Unsafe(block), span })
            }
            TokKind::TaskGroup => {
                let start = self.span();
                self.bump();
                let block = self.parse_block()?;
                let span = start.merge(self.prev_span());
                Some(Expr { kind: ExprKind::TaskGroup(block), span })
            }
            TokKind::Match => self.parse_match(),
            TokKind::LParen => {
                self.bump();
                // `()` is the unit value; `(e)` is grouping; `(e0, e1, ...)` is a tuple.
                if self.at(&TokKind::RParen) {
                    self.bump();
                    let span = span.merge(self.prev_span());
                    return Some(Expr { kind: ExprKind::Unit, span });
                }
                let mut elems = vec![self.parse_delimited_expr(0)?];
                while self.eat(&TokKind::Comma) {
                    if self.at(&TokKind::RParen) {
                        break;
                    }
                    elems.push(self.parse_delimited_expr(0)?);
                }
                self.expect(&TokKind::RParen, "')'");
                let span = span.merge(self.prev_span());
                Some(if elems.len() == 1 {
                    elems.pop().expect("guarded: len == 1")
                } else {
                    Expr { kind: ExprKind::Tuple(elems), span }
                })
            }
            TokKind::LBrace => {
                let block = self.parse_block()?;
                let span = block.span;
                Some(Expr {
                    kind: ExprKind::Block(block),
                    span,
                })
            }
            TokKind::LBracket => {
                let start = self.span();
                self.bump();
                let mut elems = Vec::new();
                loop {
                    self.skip_ends();
                    if self.at(&TokKind::RBracket) || self.at(&TokKind::Eof) {
                        break;
                    }
                    elems.push(self.parse_delimited_expr(0)?);
                    self.skip_ends();
                    if !self.eat(&TokKind::Comma) {
                        break;
                    }
                }
                self.skip_ends();
                self.expect(&TokKind::RBracket, "']'");
                let span = start.merge(self.prev_span());
                Some(Expr { kind: ExprKind::ArrayLit(elems), span })
            }
            _ => {
                self.diags.error("expected expression", span);
                None
            }
        }
    }

    /// Whether the tokens ahead form a struct literal `Path { ident : ...`, where `Path` is a
    /// dotted name (`Name` or `geom.Point`). Returns the path's segment count so `parse_struct_lit`
    /// knows how many `ident`-`.` pairs to consume; `None` if the shape does not match.
    fn struct_lit_path_len(&self) -> Option<usize> {
        // Path: ident (`.` ident)* — count segments, find the index just past the last one.
        let mut segs = 1usize;
        let mut i = 1; // index of the token after the leading ident
        while matches!(self.peek_at(i), TokKind::Dot) && self.noninitial_path_segment_at(i + 1) {
            segs += 1;
            i += 2;
        }
        // Followed by `{ ident :` — the unambiguous struct-literal shape.
        if matches!(self.peek_at(i), TokKind::LBrace)
            && self.identifier_at(i + 1)
            && matches!(self.peek_at(i + 2), TokKind::Colon)
        {
            Some(segs)
        } else {
            None
        }
    }

    /// `Path { field: value, ... }`. Assumes [`struct_lit_path_len`] already matched; `segs` is the
    /// number of dotted segments in the type name.
    fn parse_struct_lit(&mut self, segs: usize) -> Option<Expr> {
        let start = self.span();
        let mut segments = Vec::with_capacity(segs);
        segments.push(self.parse_ident("type name")?);
        for _ in 1..segs {
            self.expect(&TokKind::Dot, "'.'");
            segments.push(self.parse_noninitial_path_segment("type name")?);
        }
        let name = Path { span: start.merge(self.prev_span()), segments };
        self.expect(&TokKind::LBrace, "'{'");
        let mut fields = Vec::new();
        loop {
            self.skip_ends();
            if self.at(&TokKind::RBrace) || self.at(&TokKind::Eof) {
                break;
            }
            let fstart = self.span();
            let fname = self.parse_referenced_ident("field name")?;
            self.expect(&TokKind::Colon, "':'");
            let value = self.parse_delimited_expr(0)?;
            fields.push(FieldInit {
                name: fname,
                value,
                span: fstart.merge(self.prev_span()),
            });
            self.eat(&TokKind::Comma);
        }
        self.expect(&TokKind::RBrace, "'}'");
        let span = start.merge(self.prev_span());
        Some(Expr {
            kind: ExprKind::StructLit { name, fields },
            span,
        })
    }

    fn at_value_pattern(&self) -> bool {
        matches!(self.peek(), TokKind::Int(_) | TokKind::Char(_) | TokKind::Str(_))
            || (self.peek() == &TokKind::Minus && matches!(self.peek_at(1), TokKind::Int(_)))
    }

    fn parse_pattern_literal(&mut self) -> Option<(LiteralPat, Span)> {
        if self.eat(&TokKind::Minus) {
            let minus_span = self.prev_span();
            if let TokKind::Int(v) = *self.peek() {
                let span = minus_span.merge(self.span());
                self.bump();
                let Some(val) = v.checked_neg() else {
                    self.diags.error(format!("integer literal out of range: -{v}"), span);
                    return None;
                };
                Some((LiteralPat::Int(val), span))
            } else {
                self.diags.error("expected integer literal after '-' in pattern".to_string(), self.span());
                None
            }
        } else if let TokKind::Int(v) = *self.peek() {
            let span = self.span();
            self.bump();
            Some((LiteralPat::Int(v), span))
        } else if let TokKind::Char(c) = *self.peek() {
            let span = self.span();
            self.bump();
            Some((LiteralPat::Char(c), span))
        } else if matches!(self.peek(), TokKind::Str(_)) {
            let token = self.bump();
            let TokKind::Str(value) = token.kind else { return None };
            Some((LiteralPat::Str(value), token.span))
        } else {
            self.diags.error("expected integer, character, or string literal in pattern".to_string(), self.span());
            None
        }
    }

    fn parse_single_value_pattern(&mut self) -> Option<ValuePattern> {
        let (start_lit, start_span) = self.parse_pattern_literal()?;
        if self.eat(&TokKind::DotDotEq) {
            let (end_lit, end_span) = self.parse_pattern_literal()?;
            Some(ValuePattern::Range {
                start: start_lit,
                end: end_lit,
                inclusive: true,
                span: start_span.merge(end_span),
            })
        } else if self.eat(&TokKind::DotDot) {
            self.diags.error(
                "half-open range patterns (`..`) are not supported in match; use inclusive range `..=`".to_string(),
                self.prev_span(),
            );
            let (end_lit, end_span) = self.parse_pattern_literal()?;
            Some(ValuePattern::Range {
                start: start_lit,
                end: end_lit,
                inclusive: false,
                span: start_span.merge(end_span),
            })
        } else {
            Some(ValuePattern::Single(start_lit, start_span))
        }
    }

    /// `match scrutinee { Variant => body, _ => body }` — arms are `pattern => expr`, separated by
    /// commas and/or newlines. The scrutinee parses like an `if` condition (a trailing `{` starts
    /// the arms, not a struct literal).
    fn parse_match(&mut self) -> Option<Expr> {
        let start = self.span();
        self.bump(); // match
        // The scrutinee parses like an `if` condition — a trailing `{` starts the arms, not a
        // struct literal (`match p { … }`, never `match (P { … })`-as-scrutinee without parens).
        // Restore the flag *before* the `?` so a scrutinee parse error can't leave it stuck on
        // (which would disable struct literals for the rest of the file → cascading errors).
        let saved = std::mem::replace(&mut self.no_struct_literal, true);
        let scrutinee = self.parse_expr(0);
        self.no_struct_literal = saved;
        let scrutinee = Box::new(scrutinee?);
        self.expect(&TokKind::LBrace, "'{'");
        let mut arms = Vec::new();
        loop {
            self.skip_ends();
            if self.at(&TokKind::RBrace) || self.at(&TokKind::Eof) {
                break;
            }
            let astart = self.span();
            let pattern = if self.at_value_pattern() {
                let first = self.parse_single_value_pattern()?;
                let pstart = first.span();
                let mut patterns = vec![first];
                while self.eat(&TokKind::Pipe) {
                    self.skip_ends();
                    patterns.push(self.parse_single_value_pattern()?);
                }
                let span = pstart.merge(self.prev_span());
                MatchPattern::Value { patterns, span }
            } else {
                let id = self.parse_ident("match pattern (a variant name, literal, or `_`)")?;
                if id.name == "_" {
                    MatchPattern::Wildcard(id.span)
                } else if self.at(&TokKind::Pipe) {
                    // Or-pattern: `A | B | ...` — bare variant names, no bindings.
                    let mut variants = vec![id];
                    while self.eat(&TokKind::Pipe) {
                        self.skip_ends();
                        variants.push(self.parse_ident("a variant name in an or-pattern")?);
                    }
                    MatchPattern::Or { span: variants[0].span.merge(self.prev_span()), variants }
                } else {
                    // Optional positional payload bindings: `Circle(r)`, `Rect(w, h)`.
                    let mut bindings = Vec::new();
                    if self.eat(&TokKind::LParen) {
                        loop {
                            self.skip_ends();
                            if self.at(&TokKind::RParen) || self.at(&TokKind::Eof) {
                                break;
                            }
                            bindings.push(self.parse_ident("a payload binding")?);
                            if !self.eat(&TokKind::Comma) {
                                break;
                            }
                        }
                        self.expect(&TokKind::RParen, "')'");
                        if self.at(&TokKind::Pipe) {
                            self.diags.error(
                                "an or-pattern cannot bind a payload; list bare variant names (`A | B`) or use separate arms".to_string(),
                                self.span(),
                            );
                            // Recover: consume the rest of the (invalid) or-pattern tail so parsing
                            // resumes at `=>` rather than cascading into an "expected '=>'" error.
                            while self.eat(&TokKind::Pipe) {
                                self.skip_ends();
                                let _ = self.parse_ident("a variant name in an or-pattern");
                            }
                        }
                    }
                    MatchPattern::Variant { name: id, bindings }
                }
            };
            self.expect(&TokKind::FatArrow, "'=>'");
            let body = Box::new(self.parse_expr(0)?);
            arms.push(MatchArm { pattern, body, span: astart.merge(self.prev_span()) });
            self.eat(&TokKind::Comma);
        }
        self.expect(&TokKind::RBrace, "'}'");
        let span = start.merge(self.prev_span());
        Some(Expr { kind: ExprKind::Match { scrutinee, arms }, span })
    }

    fn parse_if(&mut self) -> Option<Expr> {
        let start = self.span();
        self.bump(); // if
        // The `{` after the condition opens the `if` body, so a bare `Name { … }` in the condition
        // is not a struct literal (it must be parenthesized). Suppress struct-literal recognition
        // at the condition's top level; delimiters inside it lift the restriction.
        // Restore the flag *before* the `?` so a condition parse error can't leave it stuck on
        // (which would disable struct literals for the rest of the file → cascading errors).
        let saved = std::mem::replace(&mut self.no_struct_literal, true);
        let cond = self.parse_expr(0);
        self.no_struct_literal = saved;
        let cond = cond?;
        let then = self.parse_block()?;
        let els = if self.eat(&TokKind::Else) {
            if self.at(&TokKind::If) {
                Some(Box::new(self.parse_if()?))
            } else {
                let block = self.parse_block()?;
                let span = block.span;
                Some(Box::new(Expr {
                    kind: ExprKind::Block(block),
                    span,
                }))
            }
        } else {
            None
        };
        let span = start.merge(self.prev_span());
        Some(Expr {
            kind: ExprKind::If {
                cond: Box::new(cond),
                then,
                els,
            },
            span,
        })
    }

    // --- helpers ---

    fn parse_path(&mut self) -> Path {
        let start = self.span();
        let mut segments = Vec::new();
        if let Some(id) = self.parse_ident("identifier") {
            segments.push(id);
        }
        while self.at(&TokKind::Dot) && self.noninitial_path_segment_at(1) {
            self.bump();
            if let Some(id) = self.parse_noninitial_path_segment("identifier") {
                segments.push(id);
            }
        }
        Path {
            segments,
            span: start.merge(self.prev_span()),
        }
    }

    fn parse_type(&mut self) -> Option<Type> {
        // A fixed inline array type `[T; N]`. The written semicolon is distinct from the
        // newline-derived `End`, so a line break can never silently become the type separator.
        if self.at(&TokKind::LBracket) {
            let start = self.span();
            self.bump();
            let element = Box::new(self.parse_type()?);
            let separator = if self.at(&TokKind::Semicolon) {
                self.bump().span
            } else {
                self.diags.error(
                    "expected ';' in fixed-array type `[T; N]`".to_string(),
                    self.span(),
                );
                return None;
            };
            let length_token = self.bump();
            let length = match length_token.kind {
                TokKind::Int(value)
                    if length_token.integer_radix == Some(10)
                        && (0..=u32::MAX as i128).contains(&value) =>
                {
                    value as u32
                }
                TokKind::Int(_) if length_token.integer_radix != Some(10) => {
                    self.diags.error(
                        "a fixed-array length must be an unsuffixed decimal integer literal"
                            .to_string(),
                        length_token.span,
                    );
                    0
                }
                TokKind::Int(_) => {
                    self.diags.error(
                        "fixed-array length is outside 0..=u32::MAX".to_string(),
                        length_token.span,
                    );
                    0
                }
                _ => {
                    self.diags.error(
                        "expected a decimal integer length in fixed-array type `[T; N]`"
                            .to_string(),
                        length_token.span,
                    );
                    0
                }
            };
            self.expect(&TokKind::RBracket, "']'");
            let span = start.merge(self.prev_span());
            return Some(Type::FixedArray {
                element,
                length,
                separator,
                span,
            });
        }
        // A function type `fn(T, U) -> R` (a higher-order-function parameter).
        if self.at(&TokKind::Fn) {
            let start = self.span();
            self.bump();
            self.expect(&TokKind::LParen, "'('");
            let mut params = Vec::new();
            while !self.at(&TokKind::RParen) && !self.at(&TokKind::Eof) {
                // `out` is a weak keyword. Consume it as a mode only when another type starts
                // after it; otherwise `fn(out) -> T` continues to name the by-value type `out`.
                let has_out_mode = matches!(self.peek(), TokKind::Ident(name) if name == "out")
                    && matches!(
                        self.peek_at(1),
                        TokKind::Fn | TokKind::LParen | TokKind::LBracket | TokKind::Ident(_)
                    );
                let borrow_type_follows = matches!(
                    self.peek_at(1),
                    TokKind::Fn | TokKind::LParen | TokKind::LBracket | TokKind::Ident(_)
                );
                let has_borrow_mode = matches!(self.peek(), TokKind::Ident(name) if name == "borrow")
                    && borrow_type_follows;
                let has_borrow_mut_mode = matches!(self.peek(), TokKind::Ident(name) if name == "borrow")
                    && matches!(self.peek_at(1), TokKind::Mut)
                    && matches!(
                        self.peek_at(2),
                        TokKind::Fn | TokKind::LParen | TokKind::LBracket | TokKind::Ident(_)
                    );
                let mode = if has_out_mode {
                    self.bump();
                    ParamMode::Out
                } else if has_borrow_mut_mode {
                    self.bump();
                    self.bump();
                    ParamMode::BorrowMut
                } else if has_borrow_mode {
                    self.bump();
                    ParamMode::Borrow
                } else {
                    ParamMode::ByValue
                };
                params.push(FnTypeParam { mode, ty: self.parse_type()? });
                if !self.eat(&TokKind::Comma) {
                    break;
                }
            }
            self.expect(&TokKind::RParen, "')'");
            self.expect(&TokKind::Arrow, "'->'");
            let ret = Box::new(self.parse_type()?);
            let span = start.merge(self.prev_span());
            return Some(Type::Fn { params, ret, span });
        }
        // A parenthesized type: `()` = unit, `(T)` = grouping, `(T, U, ...)` = tuple.
        if self.at(&TokKind::LParen) {
            let start = self.span();
            self.bump();
            // The unit type `()` (a `Named` with the sentinel path "()").
            if self.eat(&TokKind::RParen) {
                let span = start.merge(self.prev_span());
                let seg = Ident { name: "()".to_string(), span };
                return Some(Type::Named { path: Path { segments: vec![seg], span }, args: Vec::new(), span });
            }
            let mut elems = vec![self.parse_type()?];
            while self.eat(&TokKind::Comma) {
                if self.at(&TokKind::RParen) {
                    break;
                }
                elems.push(self.parse_type()?);
            }
            self.expect(&TokKind::RParen, "')'");
            let span = start.merge(self.prev_span());
            // `(T)` is just grouping; `(T, U, ...)` is a tuple.
            return Some(if elems.len() == 1 {
                elems.pop().expect("guarded: len == 1")
            } else {
                Type::Tuple { elems, span }
            });
        }
        let path = self.parse_path();
        if path.segments.is_empty() {
            return None;
        }
        // Optional generic arguments: `Name<T, U>`. (`>>` lexes as two `>` tokens.)
        let mut args = Vec::new();
        if self.eat(&TokKind::Lt) {
            while !self.at(&TokKind::Gt) && !self.at(&TokKind::Eof) {
                args.push(self.parse_type()?);
                if !self.eat(&TokKind::Comma) {
                    break;
                }
            }
            self.expect(&TokKind::Gt, "'>'");
        }
        let span = path.span.merge(self.prev_span());
        Some(Type::Named { path, args, span })
    }

    fn parse_ident(&mut self, what: &str) -> Option<Ident> {
        let span = self.span();
        if let TokKind::Ident(_) = self.peek() {
            let TokKind::Ident(name) = self.bump().kind else { unreachable!() };
            Some(Ident { name, span })
        } else if let Some(word) = reserved_word(self.peek()) {
            self.diags.error(
                format!("`{word}` is a reserved word and cannot be used as an identifier ({what})"), span,
            );
            if !self.rejected_identifiers.contains(&word) {
                self.rejected_identifiers.push(word);
            }
            self.bump();
            Some(Ident { name: word.to_owned(), span })
        } else {
            self.diags.error(format!("expected {what}"), span);
            None
        }
    }

    fn parse_referenced_ident(&mut self, what: &str) -> Option<Ident> {
        if let Some(word) = reserved_word(self.peek())
            && self.rejected_identifiers.contains(&word)
        {
            let span = self.bump().span;
            Some(Ident { name: word.to_owned(), span })
        } else {
            self.parse_ident(what)
        }
    }

    /// `template` remains a keyword at expression head but is the one contextual keyword admitted
    /// after `.` so the canonical `pkg.template` package can be named. Other reserved tokens
    /// are consumed for error recovery, but always require a prior or current diagnostic.
    fn noninitial_path_segment_at(&self, offset: usize) -> bool {
        self.identifier_at(offset)
    }

    fn parse_noninitial_path_segment(&mut self, what: &str) -> Option<Ident> {
        let span = self.span();
        match self.peek() {
            TokKind::Ident(_) => self.parse_ident(what),
            TokKind::Template => {
                self.bump();
                Some(Ident {
                    name: "template".to_owned(),
                    span,
                })
            }
            _ => self.parse_referenced_ident(what),
        }
    }

}

#[cfg(test)]
mod tests {
    use super::*;
    use align_lexer::tokenize;

    fn parse(src: &str) -> (File, bool) {
        let mut d = Diagnostics::new();
        let toks = tokenize(0, src, &mut d);
        let f = parse_file(toks, &mut d);
        (f, d.has_errors())
    }

    #[test]
    fn owned_tokens_transfer_text_to_the_ast() {
        let mut diags = Diagnostics::new();
        let tokens = tokenize(7, "message := \"hello\\nworld\"\n", &mut diags);
        let (TokKind::Ident(name), TokKind::Str(value)) = (&tokens[0].kind, &tokens[2].kind) else {
            panic!("expected a name and a string literal")
        };
        let storage = (name.as_ptr(), value.as_ptr());
        let file = parse_file(tokens, &mut diags);
        assert!(diags.is_empty(), "{:?}", diags.iter().collect::<Vec<_>>());
        let [Item::Const(decl)] = file.items.as_slice() else { panic!("expected a constant") };
        let ExprKind::Str(text) = &decl.value.kind else { panic!("expected a string") };
        assert_eq!(decl.name.name, "message");
        assert_eq!(text, "hello\nworld");
        assert_eq!((decl.name.name.as_ptr(), text.as_ptr()), storage);
    }

    #[test]
    fn owned_and_borrowed_tokens_preserve_ast_and_diagnostics() {
        fn diagnostics(d: &Diagnostics) -> Vec<(align_diag::Severity, Option<Span>, &str)> {
            d.iter().map(|x| (x.severity, x.span, x.message.as_str())).collect()
        }
        for (src, errors) in [
            ("", false),
            ("fn f(x: i64) -> i64 = x\n  + 0x10\n", false),
            ("fn f(x: i64) = template \"π {x + 1}\"\n", false),
            ("fn f(x: i64) = template \"π {x y}\"\nfn good() {}\n", true),
            ("fn f(return: i64) {}\nfn g(if: i64) {}\n", true),
            ("fn f(x:", true),
        ] {
            let mut owned_diags = Diagnostics::new();
            let mut borrowed_diags = Diagnostics::new();
            let tokens = tokenize(7, src, &mut owned_diags);
            assert!(owned_diags.is_empty(), "{src}: {:?}", diagnostics(&owned_diags));
            let borrowed = parse_file(tokens.as_slice(), &mut borrowed_diags);
            let owned = parse_file(tokens, &mut owned_diags);
            assert_eq!(owned_diags.has_errors(), errors, "{src}: {:?}", diagnostics(&owned_diags));
            assert_eq!(diagnostics(&owned_diags), diagnostics(&borrowed_diags), "{src}");
            assert_eq!(format!("{owned:?}"), format!("{borrowed:?}"), "{src}");
        }
    }

    #[test]
    fn reserved_identifier_recovery_covers_keywords_and_parameter_modes() {
        let words = [
            "fn",
            "return",
            "mut",
            "pub",
            "module",
            "import",
            "if",
            "else",
            "true",
            "false",
            "arena",
            "task_group",
            "match",
            "loop",
            "break",
            "template",
            "float",
            "unsafe",
            "extern",
            "as",
        ];
        for word in words {
            for mode in ["", "borrow ", "borrow mut ", "out "] {
                let src = format!("fn f({mode}{word}: slice<i64>) {{}}\nfn good() {{}}\n");
                let mut diags = Diagnostics::new();
                let tokens = tokenize(0, &src, &mut diags);
                assert!(tokens.iter().any(|token| reserved_word(&token.kind) == Some(word)));
                let file = parse_file(tokens, &mut diags);
                assert_eq!(diags.error_count(), 1, "{src}: {:?}", diags.iter().collect::<Vec<_>>());
                let diagnostic = diags.iter().next().expect("one error");
                assert!(diagnostic.message.contains(&format!("`{word}` is a reserved word")), "{:?}", diags.iter().collect::<Vec<_>>());
                let span = diagnostic.span.expect("word span");
                assert_eq!(&src[span.lo as usize..span.hi as usize], word);
                assert_eq!(span.lo as usize, "fn f(".len() + mode.len());
                assert_eq!(file.items.len(), 2, "{src}: {file:?}");
            }
        }
    }

    #[test]
    fn float_scope_retains_arbitrary_and_empty_option_lists_for_sema() {
        for (source, expected) in [
            ("fn f() -> f64 = float() { 0.0 }\n", Vec::<&str>::new()),
            (
                "fn f() -> f64 = float(contract, mystery, reassoc) { 0.0 }\n",
                vec!["contract", "mystery", "reassoc"],
            ),
        ] {
            let (file, has_errors) = parse(source);
            assert!(!has_errors, "option diagnostics belong to sema: {source}");
            let Item::Fn(function) = &file.items[0] else {
                panic!("fixture must parse as a function");
            };
            let FnBody::Expr(expression) = &function.body else {
                panic!("fixture must retain its expression body");
            };
            let ExprKind::FloatScope { options, .. } = &expression.kind else {
                panic!("fixture must retain a float scope");
            };
            assert_eq!(
                options
                    .iter()
                    .map(|option| option.name.as_str())
                    .collect::<Vec<_>>(),
                expected,
            );
        }
    }

    #[test]
    fn reserved_identifier_recovery_keeps_normal_keyword_constructs() {
        for src in [
            "fn f(borrow arena: i64) { print(arena)\n arena pool {}\n arena {} }",
            "fn f(borrow unsafe: i64) { print(unsafe)\n unsafe {} }",
            "fn f(loop: i64) { print(loop)\n loop { break } }",
            "fn f(task_group: i64) { print(task_group)\n task_group {} }",
            "fn f(true: i64) { if true {} }",
            "fn f(false: i64) { if false {} }",
            "fn f(if: i64) { print(if)\n if -1 < 0 {}\n if (true) {} }",
            "fn f(match: i64) { print(match)\n match -1 { _ => 0 } }",
            "fn f(fn: i64) { print(fn)\n callback := fn x: i64 { x } }",
            "fn f(template: i64) { print(template)\n text := template \"literal\" }",
        ] {
            let mut diags = Diagnostics::new();
            let tokens = tokenize(0, src, &mut diags);
            let file = parse_file(tokens, &mut diags);
            assert_eq!(diags.error_count(), 1, "{src}: {:?}", diags.iter().collect::<Vec<_>>());
            assert_eq!(file.items.len(), 1, "{src}: {file:?}");
        }
    }

    #[test]
    fn reserved_identifier_recovery_covers_other_committed_name_slots() {
        for src in [
            "resource unsafe = drop_hook\nfn good() {}",
            "fn f() { arena unsafe {} }\nfn good() {}",
            "fn f() { xs.map(.unsafe) }\nfn good() {}",
            "fn f() { align(16) unsafe := [1, 2] }\nfn good() {}",
            r#"fn f() { arena := 3; text := template "{arena}" }
fn good() {}"#,
        ] {
            let mut diags = Diagnostics::new();
            let tokens = tokenize(0, src, &mut diags);
            let file = parse_file(tokens, &mut diags);
            assert_eq!(diags.error_count(), 1, "{src}: {:?}", diags.iter().collect::<Vec<_>>());
            assert!(diags.iter().any(|diagnostic| diagnostic.message.contains("is a reserved word")));
            assert_eq!(file.items.len(), 2, "{src}: {file:?}");
        }
    }

    #[test]
    fn independent_reserved_declarations_each_report_an_error() {
        let src = "fn f(arena: i64) {}\nfn g(arena: i64) {}\nfn good() {}";
        let mut diags = Diagnostics::new();
        let tokens = tokenize(0, src, &mut diags);
        let file = parse_file(tokens, &mut diags);
        assert_eq!(diags.error_count(), 2, "{:?}", diags.iter().collect::<Vec<_>>());
        assert_eq!(file.items.len(), 3);
    }

    #[test]
    fn contextual_test_declaration_and_type_twins() {
        let (file, errors) =
            parse("test \"decodes\\nname\" { value := 1 }\ntest {}\npub test {}\n");
        assert!(!errors);
        let Item::Test(test) = &file.items[0] else {
            panic!("expected contextual test")
        };
        assert_eq!(test.name, "decodes\nname");
        assert_eq!(test.body.stmts.len(), 1);
        assert!(matches!(file.items[1], Item::Struct(_)));
        assert!(matches!(file.items[2], Item::Struct(_)));
    }

    #[test]
    fn committed_test_near_shapes_reject_without_losing_the_next_item() {
        for source in [
            "pub test \"visible\" {}\nfn good() -> i32 = 0\n",
            "test \"params\"() {}\nfn good() -> i32 = 0\n",
            "test \"generic\"<T> {}\nfn good() -> i32 = 0\n",
            "test \"return\" -> i32 {}\nfn good() -> i32 = 0\n",
            "test \"expr\" = ()\nfn good() -> i32 = 0\n",
            "test \"named\" extra {}\nfn good() -> i32 = 0\n",
        ] {
            let (file, errors) = parse(source);
            assert!(errors, "malformed test unexpectedly accepted: {source}");
            assert!(
                file.items
                    .iter()
                    .any(|item| matches!(item, Item::Fn(function) if function.name.name == "good")),
                "recovery lost the following declaration: {source}"
            );
        }
    }

    #[test]
    fn m0_program_parses() {
        let (f, err) = parse("fn main() -> i32 {\n  x := 1\n  return x\n}\n");
        assert!(!err);
        assert_eq!(f.items.len(), 1);
        let Item::Fn(fd) = &f.items[0] else { panic!() };
        assert_eq!(fd.name.name, "main");
    }

    #[test]
    fn arena_binding_is_distinct_from_anonymous_arena() {
        let (file, errors) = parse(
            "fn main() -> i64 {\n  a := arena { 1 }\n  b := arena out { values: array_builder<i64> := array_builder(out)\n    values.build().len() }\n  return a + b\n}\n",
        );
        assert!(!errors);
        let Item::Fn(function) = &file.items[0] else { panic!("expected function") };
        let FnBody::Block(body) = &function.body else { panic!("expected block body") };
        let Stmt::Let { init: anonymous, .. } = &body.stmts[0] else {
            panic!("expected anonymous arena binding")
        };
        assert!(matches!(anonymous.kind, ExprKind::Arena(_)));
        let Stmt::Let { init: named, .. } = &body.stmts[1] else {
            panic!("expected named arena binding")
        };
        assert!(matches!(
            &named.kind,
            ExprKind::NamedArena { name, .. } if name.name == "out"
        ));
    }

    #[test]
    fn slice_range_forms_parse() {
        // `a[i]` stays an Index; the four range shapes parse into SliceRange with the right
        // present/omitted bounds. Inspect the returned expression of each.
        let ret_expr = |src: &str| -> ExprKind {
            let (f, err) = parse(src);
            assert!(!err, "parse error in: {src}");
            let Item::Fn(fd) = &f.items[0] else { panic!() };
            let FnBody::Block(b) = &fd.body else { panic!() };
            let Stmt::Return(Some(e)) = &b.stmts[b.stmts.len() - 1] else { panic!() };
            e.kind.clone()
        };
        assert!(matches!(ret_expr("fn f() -> i64 { return a[2] }\n"), ExprKind::Index { .. }));
        match ret_expr("fn f() -> i64 { return a[1..5] }\n") {
            ExprKind::SliceRange { start: Some(_), end: Some(_), .. } => {}
            other => panic!("a[1..5] → {other:?}"),
        }
        match ret_expr("fn f() -> i64 { return a[1..] }\n") {
            ExprKind::SliceRange { start: Some(_), end: None, .. } => {}
            other => panic!("a[1..] → {other:?}"),
        }
        match ret_expr("fn f() -> i64 { return a[..5] }\n") {
            ExprKind::SliceRange { start: None, end: Some(_), .. } => {}
            other => panic!("a[..5] → {other:?}"),
        }
        match ret_expr("fn f() -> i64 { return a[..] }\n") {
            ExprKind::SliceRange { start: None, end: None, .. } => {}
            other => panic!("a[..] → {other:?}"),
        }
    }

    #[test]
    fn arithmetic_precedence() {
        let (f, err) = parse("fn f() -> i64 { return 1 + 2 * 3 }\n");
        assert!(!err);
        let Item::Fn(fd) = &f.items[0] else { panic!() };
        let FnBody::Block(b) = &fd.body else {
            panic!()
        };
        let Stmt::Return(Some(e)) = &b.stmts[0] else {
            panic!()
        };
        let ExprKind::Binary { op, .. } = &e.kind else {
            panic!()
        };
        assert_eq!(*op, BinOp::Add);
    }

    #[test]
    fn fib_parses() {
        let src = "fn fib(n: i64) -> i64 {\n  if n < 2 { return n }\n  return fib(n - 1) + fib(n - 2)\n}\n";
        let (f, err) = parse(src);
        assert!(!err);
        let Item::Fn(fd) = &f.items[0] else { panic!() };
        assert_eq!(fd.params.len(), 1);
        let FnBody::Block(b) = &fd.body else {
            panic!()
        };
        // if-statement, then return-with-call.
        assert!(matches!(&b.stmts[0], Stmt::Expr(Expr { kind: ExprKind::If { .. }, .. })));
        assert!(matches!(&b.stmts[1], Stmt::Return(Some(_))));
    }

    #[test]
    fn struct_decl_and_literal_parse() {
        let src = "Point { x: i32, y: i32 }\nfn main() -> i32 {\n  p := Point { x: 1, y: 2 }\n  return p.x\n}\n";
        let (f, err) = parse(src);
        assert!(!err);
        let Item::Struct(sd) = &f.items[0] else { panic!("expected struct decl") };
        assert_eq!(sd.name.name, "Point");
        assert_eq!(sd.fields.len(), 2);
        let Item::Fn(fd) = &f.items[1] else { panic!() };
        let FnBody::Block(b) = &fd.body else { panic!() };
        let Stmt::Let { init, .. } = &b.stmts[0] else { panic!() };
        assert!(matches!(init.kind, ExprKind::StructLit { .. }), "init should be a struct literal");
    }

    #[test]
    fn function_type_out_mode_preserves_the_weak_keyword_as_a_type_name() {
        let (f, err) = parse(
            "out { value: i64 }\nfn apply(value: fn(out) -> i64, sink: fn(out out) -> i64) -> i64 = 0\n",
        );
        assert!(!err);
        let Item::Fn(fd) = &f.items[1] else { panic!("expected function") };
        let Type::Fn { params: value_params, .. } = &fd.params[0].ty else {
            panic!("expected function type")
        };
        assert_eq!(value_params[0].mode, ParamMode::ByValue);
        assert!(matches!(
            &value_params[0].ty,
            Type::Named { path, .. } if path.segments[0].name == "out"
        ));
        let Type::Fn { params: sink_params, .. } = &fd.params[1].ty else {
            panic!("expected function type")
        };
        assert_eq!(sink_params[0].mode, ParamMode::Out);
        assert!(matches!(
            &sink_params[0].ty,
            Type::Named { path, .. } if path.segments[0].name == "out"
        ));
    }

    #[test]
    fn borrowed_parameter_modes_are_contextual() {
        let (file, errors) = parse(
            "borrow { value: i64 }\nfn modes(borrow owner: borrow, borrow mut copy: borrow, borrow: borrow, out: borrow) -> i64 = 0\nfn indirect(f: fn(borrow borrow, borrow mut borrow) -> i64) -> i64 = 0\n",
        );
        assert!(!errors);
        let Item::Fn(modes) = &file.items[1] else { panic!("expected modes") };
        assert_eq!(
            modes.params.iter().map(|parameter| parameter.mode).collect::<Vec<_>>(),
            [
                ParamMode::Borrow,
                ParamMode::BorrowMut,
                ParamMode::ByValue,
                ParamMode::ByValue,
            ]
        );
        assert_eq!(modes.params[2].name.name, "borrow");
        assert_eq!(modes.params[3].name.name, "out");
        let Item::Fn(indirect) = &file.items[2] else { panic!("expected indirect") };
        let Type::Fn { params, .. } = &indirect.params[0].ty else {
            panic!("expected function type")
        };
        assert_eq!(params[0].mode, ParamMode::Borrow);
        assert_eq!(params[1].mode, ParamMode::BorrowMut);
    }

    #[test]
    fn resource_declarations_are_contextual_and_preserve_hook_identity() {
        let (file, errors) = parse(
            "pub resource conn = pkg.db.internal.resource.drop_conn\n\
             pub resource stmt<P, R> = pkg.db.internal.resource.drop_stmt\n\
             fn resource(resource: i64) -> i64 = resource\n\
             fn borrow_resource(value: i64) -> i64 = resource.borrow(value)\n",
        );
        assert!(!errors);
        let Item::Resource(conn) = &file.items[0] else { panic!("expected conn resource") };
        assert_eq!(conn.name.name, "conn");
        assert!(conn.type_params.is_empty());
        assert_eq!(
            conn.drop_hook
                .segments
                .iter()
                .map(|segment| segment.name.as_str())
                .collect::<Vec<_>>(),
            ["pkg", "db", "internal", "resource", "drop_conn"]
        );
        let Item::Resource(stmt) = &file.items[1] else { panic!("expected stmt resource") };
        assert_eq!(
            stmt.type_params.iter().map(|parameter| parameter.name.name.as_str()).collect::<Vec<_>>(),
            ["P", "R"]
        );
        assert!(matches!(&file.items[2], Item::Fn(function) if function.name.name == "resource"));
        assert!(matches!(&file.items[3], Item::Fn(function) if function.name.name == "borrow_resource"));
    }

    #[test]
    fn template_splits_holes_and_keeps_bad_braces_literal() {
        use crate::RawPart;
        // A non-empty `{...}` is a hole (its contents are parsed as an expression later).
        let p = split_template("a {x + 1} b");
        assert!(matches!(p.as_slice(), [RawPart::Text(_), RawPart::Hole { .. }, RawPart::Text(_)]));
        // An unmatched `{` and an empty `{}` stay literal text.
        for s in ["unmatched {", "empty {}"] {
            let parts = split_template(s);
            assert!(
                parts.iter().all(|p| matches!(p, RawPart::Text(_))),
                "expected all-literal for {s:?}, got {parts:?}"
            );
        }
    }

    #[test]
    fn template_hole_parses_expression() {
        // `{a + b}` parses as a Binary expression hole, not just a bare name.
        let (f, err) = parse("fn main() -> i32 {\n  m := template \"{a + b}\"\n  return 0\n}\n");
        assert!(!err, "expression hole should parse");
        let Item::Fn(fd) = &f.items[0] else { panic!() };
        let FnBody::Block(b) = &fd.body else { panic!() };
        let Stmt::Let { init, .. } = &b.stmts[0] else { panic!() };
        let ExprKind::Template(parts) = &init.kind else { panic!("expected template") };
        assert!(
            matches!(parts.as_slice(), [TemplatePart::Hole(e)] if matches!(e.kind, ExprKind::Binary { .. })),
            "hole should be a binary expression, got {parts:?}"
        );
    }

    #[test]
    fn template_is_contextual_only_after_a_dot() {
        let (file, errors) = parse(
            "module pkg.template\n\
             import pkg.template.internal.resource\n\
             fn build(value: pkg.template.Value) -> i32 {\n\
               pkg.template.write(value)\n\
               return 0\n\
             }\n",
        );
        assert!(!errors, "qualified template segments should parse");
        assert_eq!(
            file.module
                .as_ref()
                .expect("module")
                .segments
                .iter()
                .map(|segment| segment.name.as_str())
                .collect::<Vec<_>>(),
            ["pkg", "template"]
        );
        assert_eq!(
            file.imports[0]
                .segments
                .iter()
                .map(|segment| segment.name.as_str())
                .collect::<Vec<_>>(),
            ["pkg", "template", "internal", "resource"]
        );

        for source in [
            "fn template() -> i32 = 0\n",
            "fn f() -> i32 = template.value\n",
            "module pkg.if\n",
        ] {
            let (_file, errors) = parse(source);
            assert!(
                errors,
                "non-contextual keyword spelling must reject: {source:?}"
            );
        }
    }

    #[test]
    fn method_chain_parses_as_nested_field_access_calls() {
        // `a.f(x).g()` → Call(FieldAccess(Call(FieldAccess(a, f), [x]), g), [])
        let (f, err) = parse("fn main() -> i32 {\n  return a.f(1).g()\n}\n");
        assert!(!err);
        let Item::Fn(fd) = &f.items[0] else { panic!() };
        let FnBody::Block(b) = &fd.body else { panic!() };
        let Stmt::Return(Some(e)) = &b.stmts[0] else { panic!() };
        let ExprKind::Call { callee, .. } = &e.kind else { panic!("outer call") };
        let ExprKind::FieldAccess { recv, field } = &callee.kind else { panic!("outer .g") };
        assert_eq!(field.name, "g");
        assert!(matches!(recv.kind, ExprKind::Call { .. }), "receiver is the inner call");
    }

    #[test]
    fn statements_on_one_line_require_a_separator() {
        // 2-3: two statements crammed onto one line without a `;` (or newline) must be rejected —
        // the Go-style "a newline terminates a statement" rule.
        let (_f, err) = parse("fn main() -> i32 { x := 1 return x }\n");
        assert!(err, "`x := 1 return x` (no separator) must error");
        // A `;` separator is fine.
        let (_f, err) = parse("fn main() -> i32 { x := 1; return x }\n");
        assert!(!err, "`;`-separated statements parse");
        // A newline separator is fine.
        let (_f, err) = parse("fn main() -> i32 {\n  x := 1\n  return x\n}\n");
        assert!(!err, "newline-separated statements parse");
        // The last statement needs no trailing separator before the closing brace.
        let (_f, err) = parse("fn main() -> i32 { return 0 }\n");
        assert!(!err, "a single statement before the closing brace needs no separator");
    }

    #[test]
    fn name_block_in_if_condition_is_not_a_struct_literal() {
        // `if p { ... }` must parse `p` as the condition, not `p { ... }` as a literal.
        let (_f, err) = parse("fn f(p: bool) -> i32 {\n  if p { return 1 }\n  return 0\n}\n");
        assert!(!err);
    }

    #[test]
    fn type_annotated_let_at_if_head_is_not_a_struct_literal() {
        // `if flag { x: i32 := 5 … }` — the body's leading `ident :` used to be misread as a
        // struct-literal field, breaking the condition. It must parse without error.
        let (_f, err) = parse("fn f(flag: bool) -> i32 {\n  if flag { x: i32 := 5\n    return x }\n  return 0\n}\n");
        assert!(!err);
    }

    #[test]
    fn struct_literal_in_condition_call_args_still_parses() {
        // The `no_struct_literal` restriction is lifted inside delimiters: a struct literal passed
        // as a call argument in a condition is still a struct literal.
        let (_f, err) = parse("P { a: i32 }\nfn g(p: P) -> bool = true\nfn f() -> i32 {\n  if g(P { a: 1 }) { return 1 }\n  return 0\n}\n");
        assert!(!err);
    }

    #[test]
    fn deeply_nested_input_errors_instead_of_overflowing_stack() {
        // 2-4: pathological nesting used to overflow the native stack and abort the process. It must
        // now report a bounded diagnostic and return. Run on an 8 MB stack (the compiler parses on
        // the main thread, whose default stack is that large) — the default *test* thread stack is
        // smaller, and the point is that the guard bounds recursion, not that it fits 2 MB.
        std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(|| {
                let parens = format!("fn main() -> i32 {{ return {}1{} }}\n", "(".repeat(50_000), ")".repeat(50_000));
                let (_f, err) = parse(&parens);
                assert!(err, "deep parens should report an error, not crash");
                let unary = format!("fn main() -> i32 {{ return {}1 }}\n", "-".repeat(100_000));
                let (_f, err) = parse(&unary);
                assert!(err, "deep unary chain should report an error, not crash");
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn condition_parse_error_does_not_leak_no_struct_literal_flag() {
        // Regression (gemini #272): if the condition itself fails to parse, the `no_struct_literal`
        // flag must still be restored — otherwise every later struct literal in the file is
        // misparsed. After a broken `if` condition, a subsequent struct literal must still be a
        // `StructLit` in the AST.
        let src = "fn bad() -> i32 {\n  if ) { return 1 }\n  return 0\n}\nP { a: i32 }\nfn good() -> i32 {\n  p := P { a: 5 }\n  return p.a\n}\n";
        let (f, _err) = parse(src); // `bad` reports an error; that's expected.
        let good = f.items.iter().find_map(|it| match it {
            Item::Fn(fd) if fd.name.name == "good" => Some(fd),
            _ => None,
        }).expect("`good` function should still parse");
        let FnBody::Block(b) = &good.body else { panic!() };
        let Stmt::Let { init, .. } = &b.stmts[0] else { panic!("first stmt of `good` should be a let") };
        assert!(
            matches!(init.kind, ExprKind::StructLit { .. }),
            "after a broken condition, `P {{ a: 5 }}` must still parse as a struct literal, got {:?}",
            init.kind
        );
    }

    #[test]
    fn fixed_array_type_requires_a_written_decimal_semicolon_length() {
        let (file, error) = parse("Table { values: [i64; 32] }\n");
        assert!(!error);
        let Item::Struct(declaration) = &file.items[0] else {
            panic!("record declaration")
        };
        assert!(matches!(
            declaration.fields[0].ty,
            Type::FixedArray { length: 32, .. }
        ));

        for invalid in [
            "Bad { values: [i64\n32] }\n",
            "Bad { values: [i64; -1] }\n",
            "Bad { values: [i64; 0x20] }\n",
            "Bad { values: [i64; 4294967296] }\n",
        ] {
            let (_, error) = parse(invalid);
            assert!(error, "must reject {invalid:?}");
        }

        let (_, mode_error) = parse(
            "Callbacks {\n  output: fn(out [i64; 4]) -> (),\n  shared: fn(borrow [i64; 4]) -> (),\n  exclusive: fn(borrow mut [i64; 4]) -> ()\n}\n",
        );
        assert!(
            !mode_error,
            "fixed-array syntax must remain visible after every function-type parameter mode"
        );
    }

    #[test]
    fn match_value_patterns_parse() {
        let src = r#"
fn classify(x: i64) -> i64 {
  return match x {
    33..=126 | 161..=172 | 174..=255 => x,
    0..=32 => 256 + x,
    127..=160 => 162 + x,
    173 => 323,
    -10..=-1 => 0,
    _ => 256,
  }
}
"#;
        let (file, err) = parse(src);
        assert!(!err);
        let Item::Fn(fd) = &file.items[0] else { panic!() };
        let FnBody::Block(b) = &fd.body else { panic!() };
        let Stmt::Return(Some(ret_expr)) = &b.stmts[0] else { panic!() };
        let ExprKind::Match { arms, .. } = &ret_expr.kind else { panic!() };
        assert_eq!(arms.len(), 6);
        match &arms[0].pattern {
            MatchPattern::Value { patterns, .. } => {
                assert_eq!(patterns.len(), 3);
                assert!(matches!(patterns[0], ValuePattern::Range { start: LiteralPat::Int(33), end: LiteralPat::Int(126), .. }));
                assert!(matches!(patterns[1], ValuePattern::Range { start: LiteralPat::Int(161), end: LiteralPat::Int(172), .. }));
                assert!(matches!(patterns[2], ValuePattern::Range { start: LiteralPat::Int(174), end: LiteralPat::Int(255), .. }));
            }
            other => panic!("expected Value pattern, got {other:?}"),
        }
        match &arms[3].pattern {
            MatchPattern::Value { patterns, .. } => {
                assert_eq!(patterns.len(), 1);
                assert!(matches!(patterns[0], ValuePattern::Single(LiteralPat::Int(173), _)));
            }
            other => panic!("expected Value pattern, got {other:?}"),
        }
        match &arms[4].pattern {
            MatchPattern::Value { patterns, .. } => {
                assert_eq!(patterns.len(), 1);
                assert!(matches!(patterns[0], ValuePattern::Range { start: LiteralPat::Int(-10), end: LiteralPat::Int(-1), .. }));
            }
            other => panic!("expected Value pattern, got {other:?}"),
        }
        assert!(matches!(arms[5].pattern, MatchPattern::Wildcard(_)));
    }
}

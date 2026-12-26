//! Lexing: input bytes -> token stream (`docs/impl/02-frontend.md` §1).
//!
//! Statement termination is **Go style** (`draft.md` §4): a newline is an implicit
//! terminator ([`TokKind::End`]). Blocks use `{}`; indentation is insignificant (not
//! Python). A line starting with `.`/a binary operator continues the previous line
//! (multi-line method chains), so no `End` is inserted there.
//!
//! M1 scope: keywords `fn`/`return`/`mut`/`if`/`else`/`true`/`false`, identifiers,
//! integers, `:=` `=` `->`, separators, arithmetic, comparison and logical operators.

use align_diag::Diagnostics;
use align_span::{FileId, Span};

/// One exact mapping run from decoded string-literal bytes back to the source bytes that produced
/// them. Ordinary UTF-8 bytes coalesce; each escape is its own run because source and decoded
/// widths may differ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecodedStringRun {
    pub decoded_start: u32,
    pub decoded_end: u32,
    pub source_start: u32,
    pub source_end: u32,
}

/// Reconstruct the lexer-defined decoded bytes and their exact source runs for one already-valid
/// string token. `span` includes the opening and closing quote.
pub fn decoded_string_runs(source: &str, span: Span) -> Option<(String, Vec<DecodedStringRun>)> {
    let start = usize::try_from(span.lo).ok()?;
    let end = usize::try_from(span.hi).ok()?;
    let literal = source.as_bytes().get(start..end)?;
    if literal.len() < 2 || literal.first() != Some(&b'"') || literal.last() != Some(&b'"') {
        return None;
    }
    let mut index = 1usize;
    let content_end = literal.len() - 1;
    let mut decoded = String::new();
    let mut runs = Vec::new();
    while index < content_end {
        let source_run_start = index;
        let decoded_start = decoded.len();
        if literal[index] != b'\\' {
            while index < content_end && literal[index] != b'\\' {
                index += 1;
            }
            decoded.push_str(source.get(start + source_run_start..start + index)?);
        } else {
            index += 1;
            let escaped = *literal.get(index)?;
            index += 1;
            let value = match escaped {
                b'n' => '\n',
                b't' => '\t',
                b'r' => '\r',
                b'0' => '\0',
                b'\\' => '\\',
                b'"' => '"',
                b'\'' => '\'',
                b'u' => {
                    if literal.get(index) != Some(&b'{') {
                        return None;
                    }
                    index += 1;
                    let digits_start = index;
                    while index < content_end && literal[index].is_ascii_hexdigit() {
                        index += 1;
                    }
                    let digits = literal.get(digits_start..index)?;
                    if digits.is_empty() || digits.len() > 6 || literal.get(index) != Some(&b'}') {
                        return None;
                    }
                    index += 1;
                    let digits = std::str::from_utf8(digits).ok()?;
                    char::from_u32(u32::from_str_radix(digits, 16).ok()?)?
                }
                _ => return None,
            };
            decoded.push(value);
        }
        runs.push(DecodedStringRun {
            decoded_start: u32::try_from(decoded_start).ok()?,
            decoded_end: u32::try_from(decoded.len()).ok()?,
            source_start: span.lo.checked_add(u32::try_from(source_run_start).ok()?)?,
            source_end: span.lo.checked_add(u32::try_from(index).ok()?)?,
        });
    }
    Some((decoded, runs))
}

#[derive(Clone, Debug, PartialEq)]
pub enum TokKind {
    // Literals / identifiers
    Int(i128),
    /// Floating-point literal (e.g. `3.14`, `1e9`); the width is fixed by context.
    Float(f64),
    /// Character literal (a Unicode scalar value), e.g. `'a'`, `'\n'`.
    Char(u32),
    /// String literal (its decoded contents), e.g. `"hi\n"`.
    Str(String),
    Ident(String),
    // Keywords
    Fn,
    Return,
    Mut,
    Pub,
    Module,
    Import,
    If,
    Else,
    True,
    False,
    Arena,
    /// `float(...) { ... }` — explicit lexical floating-point relaxation scope.
    FloatScope,
    TaskGroup,
    Match,
    /// `loop` — the one sequential-control construct (`loop { ... break value }`). An expression.
    Loop,
    /// `break` — the only loop exit; `break expr` yields the enclosing loop's value.
    Break,
    Template,
    /// `unsafe` — introduces an `unsafe { ... }` block, the only place `raw.*` ops are allowed.
    Unsafe,
    /// `extern` — introduces a foreign (C-ABI) function declaration (`extern "C" fn f(...) -> T`).
    Extern,
    /// `as` — the explicit numeric/char conversion operator (`x as T`).
    As,
    // Symbols / operators
    ColonEq, // :=
    Eq,      // =
    Arrow,   // ->
    FatArrow, // =>
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Comma,
    Colon,
    Dot,
    DotDot,  // .. (half-open range, only inside `[]` for slicing)
    DotDotEq, // ..= (inclusive range, in match patterns)
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    EqEq,    // ==
    NotEq,   // !=
    Lt,      // <
    Le,      // <=
    Gt,      // >
    Ge,      // >=
    AndAnd,  // &&
    OrOr,    // ||
    Amp,     // & (bitwise and)
    Pipe,    // | (or-pattern separator in `match`, and bitwise or)
    Caret,   // ^ (bitwise xor)
    Tilde,   // ~ (bitwise complement)
    Bang,    // !
    Question, // ?
    /// A written `;`. It terminates statements and is also the fixed-array type separator.
    Semicolon,
    /// Statement terminator inserted from a newline.
    End,
    Eof,
}

impl TokKind {
    /// Whether this token, at end of line, can terminate a statement (implicit `End`).
    fn can_end_stmt(&self) -> bool {
        matches!(
            self,
            TokKind::Int(_)
                | TokKind::Float(_)
                | TokKind::Char(_)
                | TokKind::Str(_)
                | TokKind::Ident(_)
                | TokKind::Return
                | TokKind::True
                | TokKind::False
                | TokKind::RParen
                | TokKind::RBrace
                | TokKind::RBracket
                | TokKind::Question
                // A bare `break` (no value) at end of line terminates its statement, so a
                // following statement is not mis-parsed as the break's value.
                | TokKind::Break
        )
    }
}

#[derive(Clone, Debug)]
pub struct Token {
    pub kind: TokKind,
    pub span: Span,
    /// Radix of an integer token. Other tokens carry `None`.
    pub integer_radix: Option<u32>,
}

struct Lexer<'a> {
    file: FileId,
    src: &'a str,
    pos: usize,
    tokens: Vec<Token>,
}

/// Tokenize `source`. The stream always ends with [`TokKind::Eof`].
pub fn tokenize(file: FileId, source: &str, diags: &mut Diagnostics) -> Vec<Token> {
    let mut lx = Lexer {
        file,
        src: source,
        pos: 0,
        tokens: Vec::new(),
    };
    lx.run(diags);
    lx.tokens
}

impl<'a> Lexer<'a> {
    fn span(&self, lo: usize, hi: usize) -> Span {
        Span::new(self.file, lo as u32, hi as u32)
    }

    fn peek(&self) -> Option<u8> {
        self.src.as_bytes().get(self.pos).copied()
    }

    /// Called at a nonempty token or literal boundary, including unknown escapes.
    fn advance_char(&mut self) -> Option<char> {
        let ch = self.src.get(self.pos..)?.chars().next()?;
        self.pos += ch.len_utf8();
        Some(ch)
    }

    fn run(&mut self, diags: &mut Diagnostics) {
        loop {
            let newline = self.skip_trivia();
            if let Some(at) = newline {
                self.maybe_insert_end(at);
            }
            if self.peek().is_none() {
                if newline.is_none() {
                    self.maybe_insert_end(self.pos);
                }
                break;
            }
            self.lex_token(diags);
        }
        let at = self.pos;
        self.tokens.push(Token {
            kind: TokKind::Eof,
            span: self.span(at, at),
            integer_radix: None,
        });
    }

    /// On a newline, insert an implicit `End` if the previous token can terminate a
    /// statement, unless the next significant byte continues the line (`.`/binary op).
    fn maybe_insert_end(&mut self, at: usize) {
        let prev_ends = self
            .tokens
            .last()
            .map(|t| t.kind.can_end_stmt())
            .unwrap_or(false);
        if !prev_ends {
            return;
        }
        if self.next_significant_continues_line() {
            return;
        }
        self.tokens.push(Token {
            kind: TokKind::End,
            span: self.span(at, at),
            integer_radix: None,
        });
    }

    /// Whether the next significant byte (after whitespace/comments/newlines) starts a
    /// line continuation: `.` or a binary operator.
    fn next_significant_continues_line(&self) -> bool {
        match self.peek() {
            Some(b'.' | b'+' | b'*' | b'/' | b'%' | b'<' | b'>' | b'=' | b'&' | b'|' | b'^') => true,
            // Only != continues a line. A bare ! begins a new statement.
            Some(b'!') => self.src.as_bytes().get(self.pos + 1) == Some(&b'='),
            Some(b'-') => self.src.as_bytes().get(self.pos + 1) != Some(&b'>'),
            _ => false,
        }
    }

    /// Consume each comment and blank line once. An implicit terminator belongs
    /// immediately after the first LF even when the next token is far away.
    fn skip_trivia(&mut self) -> Option<usize> {
        let mut newline = None;
        loop {
            match self.peek() {
                Some(b' ' | b'\t' | b'\r') => self.pos += 1,
                Some(b'\n') => {
                    self.pos += 1;
                    newline.get_or_insert(self.pos);
                }
                Some(b'/') if self.src.as_bytes().get(self.pos + 1) == Some(&b'/') => {
                    while let Some(c) = self.peek() {
                        if c == b'\n' {
                            break;
                        }
                        self.pos += 1;
                    }
                }
                _ => return newline,
            }
        }
    }

    fn lex_token(&mut self, diags: &mut Diagnostics) {
        let start = self.pos;
        let c = self.peek().unwrap();
        match c {
            b'0'..=b'9' => self.lex_number(start, diags),
            b'\'' => self.lex_char(start, diags),
            b'"' => self.lex_string(start, diags),
            c if is_ident_start(c) => self.lex_ident(start),
            _ => self.lex_symbol(start, diags),
        }
    }

    /// Lex an integer or a floating-point literal. A `.` is only consumed as a decimal
    /// point when a digit follows (so `p.x` and `1.method` keep the `.` as a separate
    /// token); an `e`/`E` exponent also makes the literal a float.
    fn lex_number(&mut self, start: usize, diags: &mut Diagnostics) {
        // Radix-prefixed integer literals: `0x..` (hex), `0o..` (octal), `0b..` (binary). The value
        // is stored as `i128` (positive), then narrowed to the binding's width like any int literal,
        // so `0xFFFFFFFF as u32` / `i32` truncate by the defined wrap rule. `_` separators allowed.
        if self.peek() == Some(b'0') {
            let radix = match self.src.as_bytes().get(self.pos + 1) {
                Some(b'x' | b'X') => Some((16u32, "hex")),
                Some(b'o' | b'O') => Some((8, "octal")),
                Some(b'b' | b'B') => Some((2, "binary")),
                _ => None,
            };
            if let Some((radix, name)) = radix {
                self.pos += 2; // consume the `0x` / `0o` / `0b` prefix
                let digits_start = self.pos;
                // Eat greedily (alphanumeric + `_`) so an invalid digit is reported, not split off.
                while self.peek().is_some_and(|c| c.is_ascii_alphanumeric() || c == b'_') {
                    self.pos += 1;
                }
                let text = numeric_text(&self.src[digits_start..self.pos]);
                if text.is_empty() {
                    diags.error(format!("{name} literal has no digits"), self.span(start, self.pos));
                } else {
                    match i128::from_str_radix(&text, radix) {
                        Ok(v) => self.push(TokKind::Int(v), start),
                        // A type-suffix tail (`0x10i32`) is the likely cause when the digits don't
                        // parse but stripping an `i`/`u`/`f`+digits tail leaves a valid radix number;
                        // give the same "use `as`" hint as a decimal suffix. (`0xFFf64` parses as
                        // pure hex, so it never reaches here — the hint can't shadow a real number.)
                        Err(_) => {
                            let prefix = &self.src[start..start + 2];
                            match split_num_suffix(&text) {
                                Some((digits, suffix)) if i128::from_str_radix(digits, radix).is_ok() => diags.error(
                                    format!("numeric literal suffixes are not supported (`{suffix}`); convert explicitly, e.g. `{prefix}{digits} as {suffix}`"),
                                    self.span(start, self.pos),
                                ),
                                _ => diags.error(
                                    format!("invalid {name} integer literal: '{}'", &self.src[start..self.pos]),
                                    self.span(start, self.pos),
                                ),
                            }
                        }
                    }
                }
                return;
            }
        }
        self.eat_digits();
        let mut is_float = false;
        if self.peek() == Some(b'.') && self.src.as_bytes().get(self.pos + 1).is_some_and(|c| c.is_ascii_digit()) {
            is_float = true;
            self.pos += 1; // '.'
            self.eat_digits();
        }
        if matches!(self.peek(), Some(b'e') | Some(b'E')) {
            is_float = true;
            self.pos += 1;
            if matches!(self.peek(), Some(b'+') | Some(b'-')) {
                self.pos += 1;
            }
            self.eat_digits();
        }

        let text = numeric_text(&self.src[start..self.pos]);
        if is_float {
            match text.parse::<f64>() {
                // A finite magnitude too large for `f64` parses as `inf`; that is an overflow, not
                // a valid literal (there is no infinity literal syntax) — diagnose it, like an
                // out-of-range integer, instead of silently producing `inf`.
                Ok(v) if v.is_infinite() => {
                    diags.error(format!("float literal out of range (overflows to infinity): '{text}'"), self.span(start, self.pos));
                }
                Ok(v) => self.push(TokKind::Float(v), start),
                Err(_) => {
                    diags.error(format!("invalid float literal: '{text}'"), self.span(start, self.pos));
                }
            }
        } else {
            match text.parse::<i128>() {
                Ok(v) => self.push(TokKind::Int(v), start),
                Err(_) => {
                    diags.error(format!("integer literal out of range: '{text}'"), self.span(start, self.pos));
                }
            }
        }
        // A literal directly followed by a letter is a type-suffix attempt (`10i32`). Align has no
        // literal suffix — `as` is the one expression-position form — so guide the user there (and
        // consume the run so it does not cascade into an "undefined name" error). The numeric token
        // was already pushed, so the surrounding expression still has a value.
        if self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
            let suf = self.pos;
            while self.peek().is_some_and(|c| c.is_ascii_alphanumeric() || c == b'_') {
                self.pos += 1;
            }
            let suffix = &self.src[suf..self.pos];
            diags.error(
                format!("numeric literal suffixes are not supported (`{suffix}`); convert explicitly, e.g. `{} as {suffix}`", &text),
                self.span(start, self.pos),
            );
        }
    }

    fn eat_digits(&mut self) {
        while let Some(c) = self.peek() {
            if c.is_ascii_digit() || c == b'_' {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    /// Lex a `"..."` string literal (same escapes as char literals).
    fn lex_string(&mut self, start: usize, diags: &mut Diagnostics) {
        self.pos += 1; // opening quote
        let mut s = String::new();
        loop {
            match self.peek() {
                None | Some(b'\n' | b'\r') => {
                    diags.error("unterminated string literal".to_string(), self.span(start, self.pos));
                    break;
                }
                Some(b'"') => {
                    self.pos += 1;
                    break;
                }
                Some(b'\\') => {
                    self.pos += 1;
                    // A `\` immediately before EOF or a newline: the string is unterminated. Report
                    // that (once), rather than misreporting the absent escaped char as `'\?'`.
                    if matches!(self.peek(), None | Some(b'\n' | b'\r')) {
                        diags.error("unterminated string literal".to_string(), self.span(start, self.pos));
                        break;
                    }
                    if let Some(ch) = self.lex_escape("string", diags) {
                        s.push(ch);
                    }
                }
                Some(_) => {
                    // The source is UTF-8. Every delimiter is ASCII, so the whole
                    // uninterrupted run can be copied at scalar boundaries.
                    let from = self.pos;
                    while !matches!(self.peek(), None | Some(b'"' | b'\\' | b'\n' | b'\r')) {
                        self.pos += 1;
                    }
                    s.push_str(&self.src[from..self.pos]);
                }
            }
        }
        self.push(TokKind::Str(s), start);
    }

    /// Lex a `'c'` character literal (one Unicode scalar; supports the common escapes).
    fn lex_char(&mut self, start: usize, diags: &mut Diagnostics) {
        self.pos += 1; // opening quote
        let ch = match self.peek() {
            Some(b'\\') => {
                self.pos += 1;
                if matches!(self.peek(), None | Some(b'\n' | b'\r')) {
                    diags.error("unterminated character literal".to_string(), self.span(start, self.pos));
                    return;
                }
                self.lex_escape("character", diags).unwrap_or('\u{FFFD}')
            }
            None | Some(b'\n' | b'\r') => {
                diags.error("unterminated character literal".to_string(), self.span(start, self.pos));
                return;
            }
            Some(_) => self.advance_char().unwrap_or(char::REPLACEMENT_CHARACTER),
        };
        match self.peek() {
            Some(b'\'') => self.pos += 1,
            None | Some(b'\n' | b'\r') => {
                diags.error("unterminated character literal".to_string(), self.span(start, self.pos));
            }
            _ => {
                diags.error(
                    "character literal must contain exactly one character".to_string(),
                    self.span(start, self.pos),
                );
            }
        }
        self.push(TokKind::Char(ch as u32), start);
    }

    /// Decode one escape after the leading backslash has already been consumed.
    ///
    /// The accepted set is the spec's closed set: `\n \t \r \0 \\ \" \' \u{...}`. Unknown escapes
    /// are errors, and the lexer recovers by consuming the escaped scalar and returning no character.
    fn lex_escape(&mut self, literal: &str, diags: &mut Diagnostics) -> Option<char> {
        let esc_start = self.pos;
        let e = self.advance_char()?;
        match e {
            'n' => Some('\n'),
            't' => Some('\t'),
            'r' => Some('\r'),
            '0' => Some('\0'),
            '\\' => Some('\\'),
            '"' => Some('"'),
            '\'' => Some('\''),
            'u' => self.lex_unicode_escape(literal, esc_start, diags),
            other => {
                diags.error(
                    format!("unknown {literal} escape: '\\{}'", display_escape_char(other)),
                    self.span(esc_start - 1, self.pos),
                );
                None
            }
        }
    }

    /// Decode the `{...}` tail of a `\u{...}` escape. `esc_start` points at the `u` byte.
    fn lex_unicode_escape(&mut self, literal: &str, esc_start: usize, diags: &mut Diagnostics) -> Option<char> {
        if self.peek() != Some(b'{') {
            diags.error(
                format!("invalid {literal} unicode escape: expected '{{' after '\\u'"),
                self.span(esc_start - 1, self.pos),
            );
            return None;
        }
        self.pos += 1; // '{'
        let digits_start = self.pos;
        while self.peek().is_some_and(|c| c.is_ascii_hexdigit()) {
            self.pos += 1;
        }
        let digit_count = self.pos - digits_start;
        if digit_count == 0 {
            diags.error(
                format!("invalid {literal} unicode escape: expected 1-6 hex digits"),
                self.span(esc_start - 1, self.pos),
            );
            if self.peek() == Some(b'}') {
                self.pos += 1;
            }
            return None;
        }
        if digit_count > 6 {
            diags.error(
                format!("invalid {literal} unicode escape: expected at most 6 hex digits"),
                self.span(esc_start - 1, self.pos),
            );
            if self.peek() == Some(b'}') {
                self.pos += 1;
            }
            return None;
        }
        if self.peek() != Some(b'}') {
            diags.error(
                format!("invalid {literal} unicode escape: expected '}}'"),
                self.span(esc_start - 1, self.pos),
            );
            return None;
        }
        self.pos += 1; // '}'
        let digits = &self.src[digits_start..digits_start + digit_count];
        let value = u32::from_str_radix(digits, 16).unwrap_or(0x11_0000);
        match char::from_u32(value) {
            Some(ch) => Some(ch),
            None => {
                diags.error(
                    format!("invalid {literal} unicode escape: not a Unicode scalar value"),
                    self.span(esc_start - 1, self.pos),
                );
                None
            }
        }
    }

    fn lex_ident(&mut self, start: usize) {
        while let Some(c) = self.peek() {
            if is_ident_continue(c) {
                self.pos += 1;
            } else {
                break;
            }
        }
        let text = &self.src[start..self.pos];
        let kind = match text {
            "fn" => TokKind::Fn,
            "return" => TokKind::Return,
            "mut" => TokKind::Mut,
            "pub" => TokKind::Pub,
            "module" => TokKind::Module,
            "import" => TokKind::Import,
            "if" => TokKind::If,
            "else" => TokKind::Else,
            "true" => TokKind::True,
            "false" => TokKind::False,
            "arena" => TokKind::Arena,
            "float" => TokKind::FloatScope,
            "task_group" => TokKind::TaskGroup,
            "match" => TokKind::Match,
            "loop" => TokKind::Loop,
            "break" => TokKind::Break,
            "template" => TokKind::Template,
            "unsafe" => TokKind::Unsafe,
            "extern" => TokKind::Extern,
            "as" => TokKind::As,
            _ => TokKind::Ident(text.to_string()),
        };
        self.push(kind, start);
    }

    fn lex_symbol(&mut self, start: usize, diags: &mut Diagnostics) {
        let c = self.peek().unwrap();
        let two = self.src.as_bytes().get(self.pos + 1).copied();
        let (kind, len) = match (c, two) {
            (b':', Some(b'=')) => (TokKind::ColonEq, 2),
            (b'-', Some(b'>')) => (TokKind::Arrow, 2),
            (b'=', Some(b'=')) => (TokKind::EqEq, 2),
            (b'=', Some(b'>')) => (TokKind::FatArrow, 2),
            (b'!', Some(b'=')) => (TokKind::NotEq, 2),
            (b'<', Some(b'=')) => (TokKind::Le, 2),
            (b'>', Some(b'=')) => (TokKind::Ge, 2),
            (b'&', Some(b'&')) => (TokKind::AndAnd, 2),
            (b'|', Some(b'|')) => (TokKind::OrOr, 2),
            (b'&', _) => (TokKind::Amp, 1),
            (b'|', _) => (TokKind::Pipe, 1),
            (b'^', _) => (TokKind::Caret, 1),
            (b'~', _) => (TokKind::Tilde, 1),
            (b'=', _) => (TokKind::Eq, 1),
            (b'<', _) => (TokKind::Lt, 1),
            (b'>', _) => (TokKind::Gt, 1),
            (b'!', _) => (TokKind::Bang, 1),
            (b'(', _) => (TokKind::LParen, 1),
            (b')', _) => (TokKind::RParen, 1),
            (b'{', _) => (TokKind::LBrace, 1),
            (b'}', _) => (TokKind::RBrace, 1),
            (b'[', _) => (TokKind::LBracket, 1),
            (b']', _) => (TokKind::RBracket, 1),
            (b',', _) => (TokKind::Comma, 1),
            (b':', _) => (TokKind::Colon, 1),
            (b'.', Some(b'.')) => {
                if self.src.as_bytes().get(self.pos + 2).copied() == Some(b'=') {
                    (TokKind::DotDotEq, 3)
                } else {
                    (TokKind::DotDot, 2)
                }
            }
            (b'.', _) => (TokKind::Dot, 1),
            (b'+', _) => (TokKind::Plus, 1),
            (b'-', _) => (TokKind::Minus, 1),
            (b'*', _) => (TokKind::Star, 1),
            (b'/', _) => (TokKind::Slash, 1),
            (b'%', _) => (TokKind::Percent, 1),
            (b'?', _) => (TokKind::Question, 1),
            (b';', _) => (TokKind::Semicolon, 1),
            _ => {
                let display = self.advance_char().unwrap_or(char::REPLACEMENT_CHARACTER);
                diags.error(
                    format!("unexpected character: '{display}'"),
                    self.span(start, self.pos),
                );
                return;
            }
        };
        self.pos += len;
        self.push(kind, start);
    }

    fn push(&mut self, kind: TokKind, start: usize) {
        let span = self.span(start, self.pos);
        let integer_radix = if matches!(kind, TokKind::Int(_)) {
            Some(match self.src.as_bytes().get(start..start.saturating_add(2)) {
                Some([b'0', b'x' | b'X']) => 16,
                Some([b'0', b'o' | b'O']) => 8,
                Some([b'0', b'b' | b'B']) => 2,
                _ => 10,
            })
        } else {
            None
        };
        self.tokens.push(Token {
            kind,
            span,
            integer_radix,
        });
    }
}

fn is_ident_start(c: u8) -> bool {
    c == b'_' || c.is_ascii_alphabetic()
}

fn is_ident_continue(c: u8) -> bool {
    c == b'_' || c.is_ascii_alphanumeric()
}

/// Only separated literals need a normalized copy for the numeric parser.
fn numeric_text(text: &str) -> std::borrow::Cow<'_, str> {
    if text.as_bytes().contains(&b'_') {
        std::borrow::Cow::Owned(text.replace('_', ""))
    } else {
        std::borrow::Cow::Borrowed(text)
    }
}

fn display_escape_char(ch: char) -> String {
    if ch.is_ascii_control() {
        format!("byte 0x{:02x}", u32::from(ch))
    } else {
        ch.escape_debug().to_string()
    }
}

/// If `text` ends in a numeric type-suffix tail — `i`/`u`/`f` then ASCII digits, preceded by at
/// least one digit (`10i32`, `FFu8`) — split it into `(leading_digits, suffix)`. Used to give the
/// "suffixes are not supported; use `as`" hint for a radix literal whose digits failed to parse.
fn split_num_suffix(text: &str) -> Option<(&str, &str)> {
    let b = text.as_bytes();
    let mut i = b.len();
    while i > 0 && b[i - 1].is_ascii_digit() {
        i -= 1;
    }
    // Need digits after the marker (i < len), the i/u/f marker, and a leading digit before it.
    if i < text.len() && i >= 2 && matches!(b[i - 1], b'i' | b'u' | b'f') && b[i - 2].is_ascii_alphanumeric() {
        Some((&text[..i - 1], &text[i - 1..]))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(src: &str) -> Vec<TokKind> {
        let mut d = Diagnostics::new();
        tokenize(0, src, &mut d)
            .into_iter()
            .map(|t| t.kind)
            .collect()
    }

    fn errs(src: &str) -> Vec<String> {
        let mut d = Diagnostics::new();
        tokenize(0, src, &mut d);
        d.iter().map(|e| e.message.clone()).collect()
    }

    #[test]
    fn written_semicolon_is_distinct_from_newline_termination() {
        let tokens = kinds("x;\ny");
        assert!(tokens.iter().any(|token| *token == TokKind::Semicolon));
        assert!(tokens.iter().any(|token| *token == TokKind::End));
    }

    // 2-5: a float literal that overflows to infinity is diagnosed, not silently `inf`.
    #[test]
    fn float_overflow_to_inf_is_diagnosed() {
        let es = errs("fn main() -> i32 {\n  x := 1e999\n  return 0\n}\n");
        assert!(es.iter().any(|m| m.contains("overflows to infinity")), "got {es:?}");
    }

    // 2-6: a non-ASCII character is reported once with the correct glyph, not byte-by-byte.
    #[test]
    fn non_ascii_char_reported_once_with_correct_glyph() {
        let es = errs("π");
        let unexpected: Vec<_> = es.iter().filter(|m| m.starts_with("unexpected character")).collect();
        assert_eq!(unexpected.len(), 1, "one error per char, got {es:?}");
        assert!(unexpected[0].contains('π'), "should show the real glyph, got {unexpected:?}");
    }

    // 2-8: a backslash immediately before EOF reports only "unterminated", not a bogus `'\?'` escape.
    #[test]
    fn backslash_before_eof_is_only_unterminated() {
        let es = errs("\"abc\\");
        assert!(es.iter().any(|m| m.contains("unterminated string literal")), "got {es:?}");
        assert!(!es.iter().any(|m| m.contains("unknown string escape")), "no bogus escape error, got {es:?}");
    }

    #[test]
    fn literal_escape_set_matches_the_spec() {
        assert_eq!(
            kinds("\"\\n\\t\\r\\0\\\\\\\"\\'\\u{41}\\u{1F600}\"\n"),
            vec![
                TokKind::Str("\n\t\r\0\\\"'A😀".into()),
                TokKind::End,
                TokKind::Eof,
            ]
        );
        assert_eq!(
            kinds("'\\u{3042}'\n"),
            vec![TokKind::Char('あ' as u32), TokKind::End, TokKind::Eof]
        );
        assert_eq!(
            kinds("'\\\"'\n"),
            vec![TokKind::Char('"' as u32), TokKind::End, TokKind::Eof]
        );
    }

    #[test]
    fn decoded_string_runs_separate_escape_expansions_from_affine_text() {
        let source = "before \"ab\\n\\u{1f600}z\" after";
        let lo = u32::try_from(source.find('"').unwrap()).unwrap();
        let hi = u32::try_from(source.rfind('"').unwrap() + 1).unwrap();
        let (decoded, runs) = decoded_string_runs(source, Span::new(0, lo, hi)).unwrap();
        assert_eq!(decoded, "ab\n😀z");
        assert_eq!(
            runs.iter()
                .map(|run| (
                    &decoded.as_bytes()[run.decoded_start as usize..run.decoded_end as usize],
                    &source.as_bytes()[run.source_start as usize..run.source_end as usize],
                ))
                .collect::<Vec<_>>(),
            [
                (b"ab".as_slice(), b"ab".as_slice()),
                (b"\n".as_slice(), b"\\n".as_slice()),
                ("😀".as_bytes(), b"\\u{1f600}".as_slice()),
                (b"z".as_slice(), b"z".as_slice()),
            ]
        );
        assert!(decoded_string_runs("\"", Span::new(0, 0, 1)).is_none());
    }

    #[test]
    fn invalid_literal_escapes_are_diagnosed() {
        let es = errs("\"\\x\" '\\u{}' '\\u{110000}' '\\u{1234567}'");
        assert!(es.iter().any(|m| m.contains("unknown string escape: '\\x'")), "got {es:?}");
        assert!(es.iter().any(|m| m.contains("expected 1-6 hex digits")), "got {es:?}");
        assert!(es.iter().any(|m| m.contains("not a Unicode scalar value")), "got {es:?}");
        assert!(es.iter().any(|m| m.contains("expected at most 6 hex digits")), "got {es:?}");
    }

    #[test]
    fn raw_newlines_make_string_and_char_literals_unterminated() {
        let es = errs("\"a\n'c\n");
        assert!(es.iter().any(|m| m.contains("unterminated string literal")), "got {es:?}");
        assert!(es.iter().any(|m| m.contains("unterminated character literal")), "got {es:?}");
    }

    #[test]
    fn m0_program() {
        let src = "fn main() -> i32 {\n  x := 1\n  return x\n}\n";
        let ks = kinds(src);
        assert_eq!(
            ks,
            vec![
                TokKind::Fn,
                TokKind::Ident("main".into()),
                TokKind::LParen,
                TokKind::RParen,
                TokKind::Arrow,
                TokKind::Ident("i32".into()),
                TokKind::LBrace,
                TokKind::Ident("x".into()),
                TokKind::ColonEq,
                TokKind::Int(1),
                TokKind::End,
                TokKind::Return,
                TokKind::Ident("x".into()),
                TokKind::End,
                TokKind::RBrace,
                TokKind::End,
                TokKind::Eof,
            ]
        );
    }

    #[test]
    fn comparison_and_bool() {
        let ks = kinds("if n <= 2 { true }\n");
        assert_eq!(
            ks,
            vec![
                TokKind::If,
                TokKind::Ident("n".into()),
                TokKind::Le,
                TokKind::Int(2),
                TokKind::LBrace,
                TokKind::True,
                TokKind::RBrace,
                TokKind::End,
                TokKind::Eof,
            ]
        );
    }

    #[test]
    fn float_and_char_literals() {
        // `1.5`, exponent, and a char with an escape; `p.x` keeps `.` as a separate token.
        assert_eq!(
            kinds("3.15\n"),
            vec![TokKind::Float(3.15), TokKind::End, TokKind::Eof]
        );
        assert_eq!(
            kinds("1e3\n"),
            vec![TokKind::Float(1000.0), TokKind::End, TokKind::Eof]
        );
        assert_eq!(
            kinds("p.x"),
            vec![
                TokKind::Ident("p".into()),
                TokKind::Dot,
                TokKind::Ident("x".into()),
                TokKind::End,
                TokKind::Eof,
            ]
        );
        // `..` is a single DotDot token (slicing range); `1..5` keeps the int boundaries intact —
        // the `.` is not greedily eaten as a decimal point (it is only one when followed by a digit).
        assert_eq!(
            kinds("a[1..5]"),
            vec![
                TokKind::Ident("a".into()),
                TokKind::LBracket,
                TokKind::Int(1),
                TokKind::DotDot,
                TokKind::Int(5),
                TokKind::RBracket,
                TokKind::End,
                TokKind::Eof,
            ]
        );
        assert_eq!(
            kinds("1..=5"),
            vec![
                TokKind::Int(1),
                TokKind::DotDotEq,
                TokKind::Int(5),
                TokKind::End,
                TokKind::Eof,
            ]
        );
        assert_eq!(
            kinds("'a'..='z'"),
            vec![
                TokKind::Char('a' as u32),
                TokKind::DotDotEq,
                TokKind::Char('z' as u32),
                TokKind::End,
                TokKind::Eof,
            ]
        );
        assert_eq!(
            kinds("'a'\n"),
            vec![TokKind::Char('a' as u32), TokKind::End, TokKind::Eof]
        );
        assert_eq!(
            kinds("'\\n'\n"),
            vec![TokKind::Char('\n' as u32), TokKind::End, TokKind::Eof]
        );
    }

    #[test]
    fn unknown_escape_consumes_one_scalar_and_preserves_the_following_token() {
        for ch in ['π', 'あ', '😄'] {
            for (quote, name) in [('"', "string"), ('\'', "character")] {
                let source = format!("{quote}\\{ch}{quote} + 1");
                let mut diags = Diagnostics::new();
                let tokens = tokenize(0, &source, &mut diags);
                let mut errors = diags.iter();
                let error = errors.next().expect("unknown escape");
                assert_eq!(error.message, format!("unknown {name} escape: '\\{ch}'"));
                let span = error.span.unwrap();
                assert_eq!(&source[span.lo as usize..span.hi as usize], format!("\\{ch}"));
                assert!(errors.next().is_none());
                assert_eq!(tokens[1].kind, TokKind::Plus);
                assert_eq!(tokens[2].kind, TokKind::Int(1));
            }
        }
    }

    #[test]
    fn comment_runs_preserve_first_newline_and_look_ahead_once() {
        let prefix = format!("x // 字\r\n{}", " \n// comment\n".repeat(1024));
        for (suffix, continues) in [(".y", true), ("+ 1", true), ("/ 2", true), ("!= y", true),
                                    ("!y", false), ("->", false), ("y", false), ("// eof", false)] {
            let source = format!("{prefix}{suffix}");
            let mut diags = Diagnostics::new();
            let tokens = tokenize(0, &source, &mut diags);
            assert!(!diags.has_errors());
            assert_eq!(tokens[1].kind == TokKind::End, !continues, "{suffix}");
            if !continues {
                assert_eq!(tokens[1].span, Span::new(0, 10, 10));
            }
            assert_eq!(tokens.last().unwrap().kind, TokKind::Eof);
        }
    }

    #[test]
    fn separated_numbers_preserve_value_and_radix() {
        assert!(matches!(numeric_text("123"), std::borrow::Cow::Borrowed("123")));
        let mut d = Diagnostics::new();
        let ts = tokenize(0, "1_234 1_2.5_0 0xF_F 0b1_0 0o7_0", &mut d);
        assert!(!d.has_errors());
        assert_eq!(ts[1].kind, TokKind::Float(12.5));
        for (i, value, radix) in [(0, 1234, 10), (2, 255, 16), (3, 2, 2), (4, 56, 8)] {
            assert_eq!(ts[i].kind, TokKind::Int(value));
            assert_eq!(ts[i].integer_radix, Some(radix));
        }
    }

    #[test]
    fn line_continuation_suppresses_end() {
        let ks = kinds("a\n  .b\n");
        assert_eq!(
            ks,
            vec![
                TokKind::Ident("a".into()),
                TokKind::Dot,
                TokKind::Ident("b".into()),
                TokKind::End,
                TokKind::Eof,
            ]
        );

        // `!=` is a binary operator, so it continues the previous line just like `==`.
        assert_eq!(
            kinds("a\n  != b\n"),
            vec![
                TokKind::Ident("a".into()),
                TokKind::NotEq,
                TokKind::Ident("b".into()),
                TokKind::End,
                TokKind::Eof,
            ]
        );

        // A bare `!` remains unary and must not glue the next statement to the previous one.
        assert_eq!(
            kinds("a\n  !b\n"),
            vec![
                TokKind::Ident("a".into()),
                TokKind::End,
                TokKind::Bang,
                TokKind::Ident("b".into()),
                TokKind::End,
                TokKind::Eof,
            ]
        );
    }
}

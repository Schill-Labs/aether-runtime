//! Bidirectional `LogicGraph` <-> clean readable script AST transpiler, lexer/parser,
//! formatter, and fuel-guarded stack-bytecode VM with sub-millisecond hot-reload.

use crate::scene::{
    CompareOp, LogicAction, LogicContext, LogicGraph, LogicNodeKind, LogicTrigger, MathOpKind,
};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::time::Instant;

pub use crate::script_api::vm::ScriptWorldHost;

/// Error returned during script lexing, parsing, AST lowering, or compilation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptError {
    pub line: usize,
    pub col: usize,
    pub message: String,
}

impl fmt::Display for ScriptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "script error at {}:{}: {}", self.line, self.col, self.message)
    }
}

impl std::error::Error for ScriptError {}

/// Top-level script module consisting of initial variable declarations and event handlers.
#[derive(Clone, Debug, PartialEq)]
pub struct ScriptModule {
    pub vars: Vec<(String, f32)>,
    pub handlers: Vec<ScriptHandler>,
}

/// Event/trigger handler block inside a [`ScriptModule`].
#[derive(Clone, Debug, PartialEq)]
pub struct ScriptHandler {
    pub trigger: ScriptTrigger,
    pub body: Vec<ScriptStmt>,
}

/// Trigger condition for a [`ScriptHandler`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScriptTrigger {
    Tick,
    BeginPlay,
    InputAction(String),
    Overlap(u32),
    Named(String),
}

impl ScriptTrigger {
    pub fn to_logic_trigger(&self) -> Option<LogicTrigger> {
        match self {
            Self::Tick => Some(LogicTrigger::Tick),
            Self::BeginPlay => Some(LogicTrigger::BeginPlay),
            Self::InputAction(s) => Some(LogicTrigger::InputAction(s.clone())),
            Self::Overlap(id) => Some(LogicTrigger::Overlap(*id)),
            Self::Named(_) => None,
        }
    }
}

/// Binary operators supported in [`ScriptExpr`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptBinOp {
    Add,
    Sub,
    Mul,
    Div,
    Min,
    Max,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

/// Expression AST node.
#[derive(Clone, Debug, PartialEq)]
pub enum ScriptExpr {
    Number(f32),
    Bool(bool),
    Str(String),
    Var(String),
    Acc,
    Cond,
    UnaryNeg(Box<ScriptExpr>),
    UnaryNot(Box<ScriptExpr>),
    Binary {
        op: ScriptBinOp,
        lhs: Box<ScriptExpr>,
        rhs: Box<ScriptExpr>,
    },
    Call {
        name: String,
        args: Vec<ScriptExpr>,
    },
}

/// Engine action call corresponding to [`LogicAction`] / [`LogicNodeKind`].
#[derive(Clone, Debug, PartialEq)]
pub enum ScriptActionCall {
    SetTransform { entity: u32, delta_pos: [f32; 3] },
    ApplyImpulse { entity: u32, impulse: [f32; 3] },
    SpawnPrefab { prefab: String, pos: [f32; 3] },
    PlaySound { preset: String },
    SetWeather { preset: String },
    EmitEvent(String),
}

/// Statement AST node.
#[derive(Clone, Debug, PartialEq)]
pub enum ScriptStmt {
    Let(String, ScriptExpr),
    Assign(String, ScriptExpr),
    SetAcc(ScriptExpr),
    SetCond(ScriptExpr),
    If {
        cond: ScriptExpr,
        then_body: Vec<ScriptStmt>,
        else_body: Vec<ScriptStmt>,
    },
    While {
        cond: ScriptExpr,
        body: Vec<ScriptStmt>,
    },
    Action(ScriptActionCall),
    ExprStmt(ScriptExpr),
}

// ============================================================================
// Lexer & Recursive-Descent Parser
// ============================================================================

#[derive(Clone, Debug, PartialEq)]
enum TokenKind {
    Ident(String),
    Number(f32),
    Str(String),
    KwVar,
    KwLet,
    KwOn,
    KwFn,
    KwIf,
    KwElse,
    KwWhile,
    KwTrue,
    KwFalse,
    LBrace,
    RBrace,
    LParen,
    RParen,
    Comma,
    Semicolon,
    Eq,
    EqEq,
    Bang,
    BangEq,
    Lt,
    Le,
    Gt,
    Ge,
    Plus,
    Minus,
    Star,
    Slash,
    AndAnd,
    OrOr,
    Eof,
}

#[derive(Clone, Debug)]
struct Token {
    kind: TokenKind,
    line: usize,
    col: usize,
}

fn lex_script(src: &str) -> Result<Vec<Token>, ScriptError> {
    let bytes = src.as_bytes();
    let mut i = 0usize;
    let mut line = 1usize;
    let mut col = 1usize;
    let mut tokens = Vec::new();

    while i < bytes.len() {
        let ch = bytes[i] as char;
        if ch == ' ' || ch == '\t' || ch == '\r' {
            i += 1;
            col += 1;
            continue;
        }
        if ch == '\n' {
            i += 1;
            line += 1;
            col = 1;
            continue;
        }
        if ch == '/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if ch == '/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            let start_line = line;
            let start_col = col;
            i += 2;
            col += 2;
            let mut closed = false;
            while i + 1 < bytes.len() {
                if bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    i += 2;
                    col += 2;
                    closed = true;
                    break;
                }
                if bytes[i] == b'\n' {
                    line += 1;
                    col = 1;
                } else {
                    col += 1;
                }
                i += 1;
            }
            if !closed {
                return Err(ScriptError {
                    line: start_line,
                    col: start_col,
                    message: "unterminated block comment".to_string(),
                });
            }
            continue;
        }

        let tok_line = line;
        let tok_col = col;

        // String literal
        if ch == '"' {
            i += 1;
            col += 1;
            let mut out = String::new();
            let mut terminated = false;
            while i < bytes.len() {
                let c = bytes[i] as char;
                if c == '"' {
                    i += 1;
                    col += 1;
                    terminated = true;
                    break;
                }
                if c == '\n' {
                    return Err(ScriptError {
                        line: tok_line,
                        col: tok_col,
                        message: "unterminated string literal".to_string(),
                    });
                }
                if c == '\\' {
                    i += 1;
                    col += 1;
                    if i >= bytes.len() {
                        break;
                    }
                    let esc = bytes[i] as char;
                    match esc {
                        '\\' => out.push('\\'),
                        '"' => out.push('"'),
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        other => {
                            return Err(ScriptError {
                                line: tok_line,
                                col,
                                message: format!("unknown string escape '\\{other}'"),
                            });
                        }
                    }
                    i += 1;
                    col += 1;
                } else {
                    let slice = &src[i..];
                    let next_ch = slice.chars().next().unwrap();
                    out.push(next_ch);
                    i += next_ch.len_utf8();
                    col += 1;
                }
            }
            if !terminated {
                return Err(ScriptError {
                    line: tok_line,
                    col: tok_col,
                    message: "unterminated string literal".to_string(),
                });
            }
            tokens.push(Token {
                kind: TokenKind::Str(out),
                line: tok_line,
                col: tok_col,
            });
            continue;
        }

        // Number literal
        if ch.is_ascii_digit() {
            let start = i;
            let mut seen_dot = false;
            while i < bytes.len() {
                let c = bytes[i] as char;
                if c.is_ascii_digit() {
                    i += 1;
                    col += 1;
                } else if c == '.' && !seen_dot && i + 1 < bytes.len() && (bytes[i + 1] as char).is_ascii_digit() {
                    seen_dot = true;
                    i += 1;
                    col += 1;
                } else {
                    break;
                }
            }
            let num_str = &src[start..i];
            let val = num_str.parse::<f32>().map_err(|_| ScriptError {
                line: tok_line,
                col: tok_col,
                message: format!("invalid number literal '{num_str}'"),
            })?;
            tokens.push(Token {
                kind: TokenKind::Number(val),
                line: tok_line,
                col: tok_col,
            });
            continue;
        }

        // Identifier / keyword
        if ch.is_ascii_alphabetic() || ch == '_' {
            let start = i;
            while i < bytes.len() {
                let c = bytes[i] as char;
                if c.is_ascii_alphanumeric() || c == '_' {
                    i += 1;
                    col += 1;
                } else {
                    break;
                }
            }
            let ident = &src[start..i];
            let kind = match ident {
                "var" => TokenKind::KwVar,
                "let" => TokenKind::KwLet,
                "on" => TokenKind::KwOn,
                "fn" => TokenKind::KwFn,
                "if" => TokenKind::KwIf,
                "else" => TokenKind::KwElse,
                "while" => TokenKind::KwWhile,
                "true" => TokenKind::KwTrue,
                "false" => TokenKind::KwFalse,
                _ => TokenKind::Ident(ident.to_string()),
            };
            tokens.push(Token {
                kind,
                line: tok_line,
                col: tok_col,
            });
            continue;
        }

        // Two-char punctuation
        let two = if i + 1 < bytes.len() {
            Some(&src[i..i + 2])
        } else {
            None
        };
        let two_tok = match two {
            Some("==") => Some(TokenKind::EqEq),
            Some("!=") => Some(TokenKind::BangEq),
            Some("<=") => Some(TokenKind::Le),
            Some(">=") => Some(TokenKind::Ge),
            Some("&&") => Some(TokenKind::AndAnd),
            Some("||") => Some(TokenKind::OrOr),
            _ => None,
        };
        if let Some(kind) = two_tok {
            i += 2;
            col += 2;
            tokens.push(Token {
                kind,
                line: tok_line,
                col: tok_col,
            });
            continue;
        }

        // Single-char punctuation
        let single = match ch {
            '{' => TokenKind::LBrace,
            '}' => TokenKind::RBrace,
            '(' => TokenKind::LParen,
            ')' => TokenKind::RParen,
            ',' => TokenKind::Comma,
            ';' => TokenKind::Semicolon,
            '=' => TokenKind::Eq,
            '!' => TokenKind::Bang,
            '<' => TokenKind::Lt,
            '>' => TokenKind::Gt,
            '+' => TokenKind::Plus,
            '-' => TokenKind::Minus,
            '*' => TokenKind::Star,
            '/' => TokenKind::Slash,
            other => {
                return Err(ScriptError {
                    line: tok_line,
                    col: tok_col,
                    message: format!("unexpected character '{other}'"),
                });
            }
        };
        i += 1;
        col += 1;
        tokens.push(Token {
            kind: single,
            line: tok_line,
            col: tok_col,
        });
    }

    tokens.push(Token {
        kind: TokenKind::Eof,
        line,
        col,
    });
    Ok(tokens)
}

const MAX_PARSE_DEPTH: usize = 128;

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    depth: usize,
}

impl Parser {
    fn new(tokens: Vec<Token>) -> Self {
        Self {
            tokens,
            pos: 0,
            depth: 0,
        }
    }

    fn with_depth<T>(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<T, ScriptError>,
    ) -> Result<T, ScriptError> {
        if self.depth >= MAX_PARSE_DEPTH {
            return Err(self.err_here(format!(
                "script nesting exceeds maximum depth of {MAX_PARSE_DEPTH}"
            )));
        }
        self.depth += 1;
        let res = f(self);
        self.depth -= 1;
        res
    }

    fn peek(&self) -> &Token {
        &self.tokens[self.pos.min(self.tokens.len() - 1)]
    }

    fn peek_next(&self) -> Option<&Token> {
        self.tokens.get(self.pos + 1)
    }

    fn advance(&mut self) -> Token {
        let tok = self.peek().clone();
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        tok
    }

    fn err_here(&self, message: impl Into<String>) -> ScriptError {
        let t = self.peek();
        ScriptError {
            line: t.line,
            col: t.col,
            message: message.into(),
        }
    }

    fn expect(&mut self, expected: TokenKind, label: &str) -> Result<Token, ScriptError> {
        let t = self.peek().clone();
        if t.kind == expected {
            self.advance();
            Ok(t)
        } else {
            Err(ScriptError {
                line: t.line,
                col: t.col,
                message: format!("expected {label}, got {:?}", t.kind),
            })
        }
    }

    fn parse_module(&mut self) -> Result<ScriptModule, ScriptError> {
        let mut vars = Vec::new();
        let mut handlers = Vec::new();
        while self.peek().kind != TokenKind::Eof {
            match &self.peek().kind {
                TokenKind::KwVar => {
                    self.advance();
                    let name = self.expect_ident("variable name")?;
                    self.expect(TokenKind::Eq, "'='")?;
                    let sign = if self.peek().kind == TokenKind::Minus {
                        self.advance();
                        -1.0
                    } else {
                        1.0
                    };
                    let val = match self.advance().kind {
                        TokenKind::Number(n) => n * sign,
                        TokenKind::KwTrue => 1.0 * sign,
                        TokenKind::KwFalse => 0.0,
                        other => {
                            return Err(ScriptError {
                                line: self.peek().line,
                                col: self.peek().col,
                                message: format!("expected numeric or bool literal in var decl, got {other:?}"),
                            });
                        }
                    };
                    self.expect(TokenKind::Semicolon, "';'")?;
                    vars.push((name, val));
                }
                TokenKind::KwOn => {
                    handlers.push(self.parse_on_handler()?);
                }
                TokenKind::KwFn => {
                    handlers.push(self.parse_fn_handler()?);
                }
                _ => {
                    return Err(self.err_here("expected 'var', 'on', or 'fn' at top level"));
                }
            }
        }
        Ok(ScriptModule { vars, handlers })
    }

    fn expect_ident(&mut self, label: &str) -> Result<String, ScriptError> {
        let t = self.peek().clone();
        match t.kind {
            TokenKind::Ident(s) => {
                self.advance();
                Ok(s)
            }
            _ => Err(ScriptError {
                line: t.line,
                col: t.col,
                message: format!("expected {label}"),
            }),
        }
    }

    fn parse_on_handler(&mut self) -> Result<ScriptHandler, ScriptError> {
        self.expect(TokenKind::KwOn, "'on'")?;
        let kind_name = self.expect_ident("trigger name")?;
        let trigger = match kind_name.as_str() {
            "tick" => ScriptTrigger::Tick,
            "begin_play" => ScriptTrigger::BeginPlay,
            "input" => {
                self.expect(TokenKind::LParen, "'('")?;
                let s = match self.advance().kind {
                    TokenKind::Str(s) => s,
                    _ => return Err(self.err_here("expected quoted input action name")),
                };
                self.expect(TokenKind::RParen, "')'")?;
                ScriptTrigger::InputAction(s)
            }
            "overlap" => {
                self.expect(TokenKind::LParen, "'('")?;
                let id = match self.advance().kind {
                    TokenKind::Number(n) if n >= 0.0 => n.round() as u32,
                    _ => return Err(self.err_here("expected non-negative entity id in overlap(...)")),
                };
                self.expect(TokenKind::RParen, "')'")?;
                ScriptTrigger::Overlap(id)
            }
            "named" => {
                self.expect(TokenKind::LParen, "'('")?;
                let s = match self.advance().kind {
                    TokenKind::Str(s) => s,
                    _ => return Err(self.err_here("expected quoted handler name")),
                };
                self.expect(TokenKind::RParen, "')'")?;
                ScriptTrigger::Named(s)
            }
            other => {
                return Err(self.err_here(format!("unknown trigger '{other}'")));
            }
        };
        let body = self.parse_block()?;
        Ok(ScriptHandler { trigger, body })
    }

    fn parse_fn_handler(&mut self) -> Result<ScriptHandler, ScriptError> {
        self.expect(TokenKind::KwFn, "'fn'")?;
        let name = self.expect_ident("function name")?;
        self.expect(TokenKind::LParen, "'('")?;
        self.expect(TokenKind::RParen, "')'")?;
        let body = self.parse_block()?;
        Ok(ScriptHandler {
            trigger: ScriptTrigger::Named(name),
            body,
        })
    }

    fn parse_block(&mut self) -> Result<Vec<ScriptStmt>, ScriptError> {
        self.with_depth(|this| {
            this.expect(TokenKind::LBrace, "'{'")?;
            let mut stmts = Vec::new();
            while this.peek().kind != TokenKind::RBrace {
                if this.peek().kind == TokenKind::Eof {
                    return Err(this.err_here("unclosed '{' block"));
                }
                stmts.push(this.parse_stmt()?);
            }
            this.expect(TokenKind::RBrace, "'}'")?;
            Ok(stmts)
        })
    }

    fn parse_stmt(&mut self) -> Result<ScriptStmt, ScriptError> {
        match &self.peek().kind {
            TokenKind::KwLet => {
                self.advance();
                let name = self.expect_ident("variable name")?;
                self.expect(TokenKind::Eq, "'='")?;
                let expr = self.parse_expr()?;
                self.expect(TokenKind::Semicolon, "';'")?;
                Ok(ScriptStmt::Let(name, expr))
            }
            TokenKind::KwIf => {
                self.advance();
                let cond = self.parse_expr()?;
                let then_body = self.parse_block()?;
                let else_body = if self.peek().kind == TokenKind::KwElse {
                    self.advance();
                    if self.peek().kind == TokenKind::KwIf {
                        vec![self.with_depth(|this| this.parse_stmt())?]
                    } else {
                        self.parse_block()?
                    }
                } else {
                    Vec::new()
                };
                Ok(ScriptStmt::If {
                    cond,
                    then_body,
                    else_body,
                })
            }
            TokenKind::KwWhile => {
                self.advance();
                let cond = self.parse_expr()?;
                let body = self.parse_block()?;
                Ok(ScriptStmt::While { cond, body })
            }
            TokenKind::Ident(_) => {
                if self.peek_next().is_some_and(|t| t.kind == TokenKind::Eq) {
                    let name = self.expect_ident("identifier")?;
                    self.expect(TokenKind::Eq, "'='")?;
                    let expr = self.parse_expr()?;
                    self.expect(TokenKind::Semicolon, "';'")?;
                    if name == "acc" {
                        Ok(ScriptStmt::SetAcc(expr))
                    } else if name == "cond" {
                        Ok(ScriptStmt::SetCond(expr))
                    } else {
                        Ok(ScriptStmt::Assign(name, expr))
                    }
                } else {
                    let expr = self.parse_expr()?;
                    self.expect(TokenKind::Semicolon, "';'")?;
                    if let ScriptExpr::Call { name, args } = &expr {
                        if let Some(action) = try_parse_action_call(name, args) {
                            return Ok(ScriptStmt::Action(action));
                        }
                    }
                    Ok(ScriptStmt::ExprStmt(expr))
                }
            }
            _ => {
                let expr = self.parse_expr()?;
                self.expect(TokenKind::Semicolon, "';'")?;
                Ok(ScriptStmt::ExprStmt(expr))
            }
        }
    }

    fn parse_expr(&mut self) -> Result<ScriptExpr, ScriptError> {
        self.with_depth(|this| this.parse_or())
    }

    fn parse_or(&mut self) -> Result<ScriptExpr, ScriptError> {
        let mut lhs = self.parse_and()?;
        while self.peek().kind == TokenKind::OrOr {
            self.advance();
            let rhs = self.parse_and()?;
            lhs = ScriptExpr::Binary {
                op: ScriptBinOp::Or,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_and(&mut self) -> Result<ScriptExpr, ScriptError> {
        let mut lhs = self.parse_eq()?;
        while self.peek().kind == TokenKind::AndAnd {
            self.advance();
            let rhs = self.parse_eq()?;
            lhs = ScriptExpr::Binary {
                op: ScriptBinOp::And,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_eq(&mut self) -> Result<ScriptExpr, ScriptError> {
        let mut lhs = self.parse_cmp()?;
        loop {
            let op = match self.peek().kind {
                TokenKind::EqEq => ScriptBinOp::Eq,
                TokenKind::BangEq => ScriptBinOp::Ne,
                _ => break,
            };
            self.advance();
            let rhs = self.parse_cmp()?;
            lhs = ScriptExpr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_cmp(&mut self) -> Result<ScriptExpr, ScriptError> {
        let mut lhs = self.parse_add()?;
        loop {
            let op = match self.peek().kind {
                TokenKind::Lt => ScriptBinOp::Lt,
                TokenKind::Le => ScriptBinOp::Le,
                TokenKind::Gt => ScriptBinOp::Gt,
                TokenKind::Ge => ScriptBinOp::Ge,
                _ => break,
            };
            self.advance();
            let rhs = self.parse_add()?;
            lhs = ScriptExpr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_add(&mut self) -> Result<ScriptExpr, ScriptError> {
        let mut lhs = self.parse_mul()?;
        loop {
            let op = match self.peek().kind {
                TokenKind::Plus => ScriptBinOp::Add,
                TokenKind::Minus => ScriptBinOp::Sub,
                _ => break,
            };
            self.advance();
            let rhs = self.parse_mul()?;
            lhs = ScriptExpr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_mul(&mut self) -> Result<ScriptExpr, ScriptError> {
        let mut lhs = self.parse_unary()?;
        loop {
            let op = match self.peek().kind {
                TokenKind::Star => ScriptBinOp::Mul,
                TokenKind::Slash => ScriptBinOp::Div,
                _ => break,
            };
            self.advance();
            let rhs = self.parse_unary()?;
            lhs = ScriptExpr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<ScriptExpr, ScriptError> {
        match self.peek().kind {
            TokenKind::Minus => self.with_depth(|this| {
                this.advance();
                let inner = this.parse_unary()?;
                if let ScriptExpr::Number(n) = inner {
                    Ok(ScriptExpr::Number(-n))
                } else {
                    Ok(ScriptExpr::UnaryNeg(Box::new(inner)))
                }
            }),
            TokenKind::Bang => self.with_depth(|this| {
                this.advance();
                Ok(ScriptExpr::UnaryNot(Box::new(this.parse_unary()?)))
            }),
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Result<ScriptExpr, ScriptError> {
        let tok = self.advance();
        match tok.kind {
            TokenKind::Number(n) => Ok(ScriptExpr::Number(n)),
            TokenKind::KwTrue => Ok(ScriptExpr::Bool(true)),
            TokenKind::KwFalse => Ok(ScriptExpr::Bool(false)),
            TokenKind::Str(s) => Ok(ScriptExpr::Str(s)),
            TokenKind::LParen => {
                let inner = self.parse_expr()?;
                self.expect(TokenKind::RParen, "')'")?;
                Ok(inner)
            }
            TokenKind::Ident(name) => {
                if self.peek().kind == TokenKind::LParen {
                    self.advance();
                    let mut args = Vec::new();
                    if self.peek().kind != TokenKind::RParen {
                        loop {
                            if args.len() >= usize::from(u8::MAX) {
                                return Err(self.err_here(
                                    "function call exceeds maximum of 255 arguments",
                                ));
                            }
                            args.push(self.parse_expr()?);
                            if self.peek().kind == TokenKind::Comma {
                                self.advance();
                            } else {
                                break;
                            }
                        }
                    }
                    self.expect(TokenKind::RParen, "')'")?;
                    if name == "min" && args.len() == 2 {
                        let rhs = args.pop().unwrap();
                        let lhs = args.pop().unwrap();
                        return Ok(ScriptExpr::Binary {
                            op: ScriptBinOp::Min,
                            lhs: Box::new(lhs),
                            rhs: Box::new(rhs),
                        });
                    }
                    if name == "max" && args.len() == 2 {
                        let rhs = args.pop().unwrap();
                        let lhs = args.pop().unwrap();
                        return Ok(ScriptExpr::Binary {
                            op: ScriptBinOp::Max,
                            lhs: Box::new(lhs),
                            rhs: Box::new(rhs),
                        });
                    }
                    Ok(ScriptExpr::Call { name, args })
                } else if name == "acc" {
                    Ok(ScriptExpr::Acc)
                } else if name == "cond" {
                    Ok(ScriptExpr::Cond)
                } else {
                    Ok(ScriptExpr::Var(name))
                }
            }
            other => Err(ScriptError {
                line: tok.line,
                col: tok.col,
                message: format!("unexpected token {other:?} in expression"),
            }),
        }
    }
}

fn try_parse_action_call(name: &str, args: &[ScriptExpr]) -> Option<ScriptActionCall> {
    let as_u32 = |e: &ScriptExpr| match e {
        ScriptExpr::Number(n) => Some(n.max(0.0).round() as u32),
        _ => None,
    };
    let as_f32 = |e: &ScriptExpr| match e {
        ScriptExpr::Number(n) => Some(*n),
        ScriptExpr::UnaryNeg(inner) => match inner.as_ref() {
            ScriptExpr::Number(n) => Some(-*n),
            _ => None,
        },
        _ => None,
    };
    let as_str = |e: &ScriptExpr| match e {
        ScriptExpr::Str(s) => Some(s.clone()),
        _ => None,
    };

    match name {
        "set_transform" if args.len() == 4 => Some(ScriptActionCall::SetTransform {
            entity: as_u32(&args[0])?,
            delta_pos: [as_f32(&args[1])?, as_f32(&args[2])?, as_f32(&args[3])?],
        }),
        "apply_impulse" if args.len() == 4 => Some(ScriptActionCall::ApplyImpulse {
            entity: as_u32(&args[0])?,
            impulse: [as_f32(&args[1])?, as_f32(&args[2])?, as_f32(&args[3])?],
        }),
        "spawn_prefab" if args.len() == 4 => Some(ScriptActionCall::SpawnPrefab {
            prefab: as_str(&args[0])?,
            pos: [as_f32(&args[1])?, as_f32(&args[2])?, as_f32(&args[3])?],
        }),
        "play_sound" if args.len() == 1 => Some(ScriptActionCall::PlaySound {
            preset: as_str(&args[0])?,
        }),
        "set_weather" if args.len() == 1 => Some(ScriptActionCall::SetWeather {
            preset: as_str(&args[0])?,
        }),
        "emit_event" if args.len() == 1 => Some(ScriptActionCall::EmitEvent(as_str(&args[0])?)),
        _ => None,
    }
}

/// Parse readable AetherScript source text into a [`ScriptModule`] AST.
pub fn parse_script_source(src: &str) -> Result<ScriptModule, ScriptError> {
    let tokens = lex_script(src)?;
    let mut parser = Parser::new(tokens);
    parser.parse_module()
}

// ============================================================================
// Pretty Formatter (`ScriptModule -> String`)
// ============================================================================

/// Format a [`ScriptModule`] AST into clean, canonical readable script source.
pub fn ast_to_source(module: &ScriptModule) -> String {
    let mut out = String::new();
    for (name, val) in &module.vars {
        out.push_str(&format!("var {} = {};\n", name, fmt_num(*val)));
    }
    if !module.vars.is_empty() && !module.handlers.is_empty() {
        out.push('\n');
    }
    for (idx, h) in module.handlers.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        match &h.trigger {
            ScriptTrigger::Tick => out.push_str("on tick {\n"),
            ScriptTrigger::BeginPlay => out.push_str("on begin_play {\n"),
            ScriptTrigger::InputAction(a) => {
                out.push_str(&format!("on input({}) {{\n", quote_str(a)));
            }
            ScriptTrigger::Overlap(id) => out.push_str(&format!("on overlap({id}) {{\n")),
            ScriptTrigger::Named(name) => out.push_str(&format!("fn {name}() {{\n")),
        }
        for stmt in &h.body {
            fmt_stmt(&mut out, stmt, 1);
        }
        out.push_str("}\n");
    }
    out
}

fn fmt_num(v: f32) -> String {
    let v = if v == 0.0 { 0.0 } else { v };
    format!("{v}")
}

fn quote_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn fmt_stmt(out: &mut String, stmt: &ScriptStmt, indent: usize) {
    let pad = "  ".repeat(indent);
    match stmt {
        ScriptStmt::Let(n, e) => out.push_str(&format!("{pad}let {n} = {};\n", fmt_expr(e))),
        ScriptStmt::Assign(n, e) => out.push_str(&format!("{pad}{n} = {};\n", fmt_expr(e))),
        ScriptStmt::SetAcc(e) => out.push_str(&format!("{pad}acc = {};\n", fmt_expr(e))),
        ScriptStmt::SetCond(e) => out.push_str(&format!("{pad}cond = {};\n", fmt_expr(e))),
        ScriptStmt::If {
            cond,
            then_body,
            else_body,
        } => {
            out.push_str(&format!("{pad}if {} {{\n", fmt_expr(cond)));
            for s in then_body {
                fmt_stmt(out, s, indent + 1);
            }
            if else_body.is_empty() {
                out.push_str(&format!("{pad}}}\n"));
            } else {
                out.push_str(&format!("{pad}}} else {{\n"));
                for s in else_body {
                    fmt_stmt(out, s, indent + 1);
                }
                out.push_str(&format!("{pad}}}\n"));
            }
        }
        ScriptStmt::While { cond, body } => {
            out.push_str(&format!("{pad}while {} {{\n", fmt_expr(cond)));
            for s in body {
                fmt_stmt(out, s, indent + 1);
            }
            out.push_str(&format!("{pad}}}\n"));
        }
        ScriptStmt::Action(a) => match a {
            ScriptActionCall::SetTransform { entity, delta_pos } => out.push_str(&format!(
                "{pad}set_transform({entity}, {}, {}, {});\n",
                fmt_num(delta_pos[0]),
                fmt_num(delta_pos[1]),
                fmt_num(delta_pos[2])
            )),
            ScriptActionCall::ApplyImpulse { entity, impulse } => out.push_str(&format!(
                "{pad}apply_impulse({entity}, {}, {}, {});\n",
                fmt_num(impulse[0]),
                fmt_num(impulse[1]),
                fmt_num(impulse[2])
            )),
            ScriptActionCall::SpawnPrefab { prefab, pos } => out.push_str(&format!(
                "{pad}spawn_prefab({}, {}, {}, {});\n",
                quote_str(prefab),
                fmt_num(pos[0]),
                fmt_num(pos[1]),
                fmt_num(pos[2])
            )),
            ScriptActionCall::PlaySound { preset } => {
                out.push_str(&format!("{pad}play_sound({});\n", quote_str(preset)));
            }
            ScriptActionCall::SetWeather { preset } => {
                out.push_str(&format!("{pad}set_weather({});\n", quote_str(preset)));
            }
            ScriptActionCall::EmitEvent(ev) => {
                out.push_str(&format!("{pad}emit_event({});\n", quote_str(ev)));
            }
        },
        ScriptStmt::ExprStmt(e) => out.push_str(&format!("{pad}{};\n", fmt_expr(e))),
    }
}

fn binop_prec(op: ScriptBinOp) -> u8 {
    match op {
        ScriptBinOp::Or => 1,
        ScriptBinOp::And => 2,
        ScriptBinOp::Eq | ScriptBinOp::Ne => 3,
        ScriptBinOp::Lt | ScriptBinOp::Le | ScriptBinOp::Gt | ScriptBinOp::Ge => 4,
        ScriptBinOp::Add | ScriptBinOp::Sub => 5,
        ScriptBinOp::Mul | ScriptBinOp::Div => 6,
        ScriptBinOp::Min | ScriptBinOp::Max => 8,
    }
}

fn expr_prec(expr: &ScriptExpr) -> u8 {
    match expr {
        ScriptExpr::Binary { op, .. } => binop_prec(*op),
        ScriptExpr::UnaryNeg(_) | ScriptExpr::UnaryNot(_) => 7,
        ScriptExpr::Number(_)
        | ScriptExpr::Bool(_)
        | ScriptExpr::Str(_)
        | ScriptExpr::Var(_)
        | ScriptExpr::Acc
        | ScriptExpr::Cond
        | ScriptExpr::Call { .. } => 8,
    }
}

fn is_non_associative_rhs(op: ScriptBinOp) -> bool {
    matches!(
        op,
        ScriptBinOp::Sub
            | ScriptBinOp::Div
            | ScriptBinOp::Eq
            | ScriptBinOp::Ne
            | ScriptBinOp::Lt
            | ScriptBinOp::Le
            | ScriptBinOp::Gt
            | ScriptBinOp::Ge
    )
}

fn fmt_expr(expr: &ScriptExpr) -> String {
    match expr {
        ScriptExpr::Number(n) => fmt_num(*n),
        ScriptExpr::Bool(b) => b.to_string(),
        ScriptExpr::Str(s) => quote_str(s),
        ScriptExpr::Var(v) => v.clone(),
        ScriptExpr::Acc => "acc".to_string(),
        ScriptExpr::Cond => "cond".to_string(),
        ScriptExpr::UnaryNeg(e) => {
            let needs_parens = expr_prec(e) < 7
                || matches!(e.as_ref(), ScriptExpr::UnaryNeg(_) | ScriptExpr::UnaryNot(_))
                || matches!(e.as_ref(), ScriptExpr::Number(n) if *n < 0.0);
            if needs_parens {
                format!("-({})", fmt_expr(e))
            } else {
                format!("-{}", fmt_expr(e))
            }
        }
        ScriptExpr::UnaryNot(e) => {
            let needs_parens = expr_prec(e) < 7
                || matches!(e.as_ref(), ScriptExpr::UnaryNeg(_) | ScriptExpr::UnaryNot(_));
            if needs_parens {
                format!("!({})", fmt_expr(e))
            } else {
                format!("!{}", fmt_expr(e))
            }
        }
        ScriptExpr::Binary { op, lhs, rhs } => match op {
            ScriptBinOp::Min => format!("min({}, {})", fmt_expr(lhs), fmt_expr(rhs)),
            ScriptBinOp::Max => format!("max({}, {})", fmt_expr(lhs), fmt_expr(rhs)),
            _ => {
                let p = binop_prec(*op);
                let sym = match op {
                    ScriptBinOp::Add => "+",
                    ScriptBinOp::Sub => "-",
                    ScriptBinOp::Mul => "*",
                    ScriptBinOp::Div => "/",
                    ScriptBinOp::Eq => "==",
                    ScriptBinOp::Ne => "!=",
                    ScriptBinOp::Lt => "<",
                    ScriptBinOp::Le => "<=",
                    ScriptBinOp::Gt => ">",
                    ScriptBinOp::Ge => ">=",
                    ScriptBinOp::And => "&&",
                    ScriptBinOp::Or => "||",
                    ScriptBinOp::Min | ScriptBinOp::Max => unreachable!(),
                };
                let lhs_str = if expr_prec(lhs) < p {
                    format!("({})", fmt_expr(lhs))
                } else {
                    fmt_expr(lhs)
                };
                let rhs_prec = expr_prec(rhs);
                let rhs_needs_parens =
                    rhs_prec < p || (rhs_prec == p && is_non_associative_rhs(*op));
                let rhs_str = if rhs_needs_parens {
                    format!("({})", fmt_expr(rhs))
                } else {
                    fmt_expr(rhs)
                };
                format!("{lhs_str} {sym} {rhs_str}")
            }
        },
        ScriptExpr::Call { name, args } => {
            let formatted: Vec<String> = args.iter().map(fmt_expr).collect();
            format!("{name}({})", formatted.join(", "))
        }
    }
}

// ============================================================================
// Bidirectional Transpiler (`LogicGraph <-> ScriptModule`)
// ============================================================================

fn compare_op_to_binop(op: CompareOp) -> ScriptBinOp {
    match op {
        CompareOp::Eq => ScriptBinOp::Eq,
        CompareOp::Ne => ScriptBinOp::Ne,
        CompareOp::Lt => ScriptBinOp::Lt,
        CompareOp::Le => ScriptBinOp::Le,
        CompareOp::Gt => ScriptBinOp::Gt,
        CompareOp::Ge => ScriptBinOp::Ge,
    }
}

fn binop_to_compare_op(op: ScriptBinOp) -> Option<CompareOp> {
    match op {
        ScriptBinOp::Eq => Some(CompareOp::Eq),
        ScriptBinOp::Ne => Some(CompareOp::Ne),
        ScriptBinOp::Lt => Some(CompareOp::Lt),
        ScriptBinOp::Le => Some(CompareOp::Le),
        ScriptBinOp::Gt => Some(CompareOp::Gt),
        ScriptBinOp::Ge => Some(CompareOp::Ge),
        _ => None,
    }
}

fn math_op_to_binop(op: MathOpKind) -> ScriptBinOp {
    match op {
        MathOpKind::Add => ScriptBinOp::Add,
        MathOpKind::Sub => ScriptBinOp::Sub,
        MathOpKind::Mul => ScriptBinOp::Mul,
        MathOpKind::Div => ScriptBinOp::Div,
        MathOpKind::Min => ScriptBinOp::Min,
        MathOpKind::Max => ScriptBinOp::Max,
    }
}

fn binop_to_math_op(op: ScriptBinOp) -> Option<MathOpKind> {
    match op {
        ScriptBinOp::Add => Some(MathOpKind::Add),
        ScriptBinOp::Sub => Some(MathOpKind::Sub),
        ScriptBinOp::Mul => Some(MathOpKind::Mul),
        ScriptBinOp::Div => Some(MathOpKind::Div),
        ScriptBinOp::Min => Some(MathOpKind::Min),
        ScriptBinOp::Max => Some(MathOpKind::Max),
        _ => None,
    }
}

/// Transpile a visual [`LogicGraph`] into a structured [`ScriptModule`] AST.
pub fn logic_graph_to_ast(graph: &LogicGraph) -> Result<ScriptModule, ScriptError> {
    let node_map: HashMap<u32, &LogicNodeKind> =
        graph.nodes.iter().map(|n| (n.id, &n.kind)).collect();
    let mut handlers = Vec::new();

    for node in &graph.nodes {
        let trigger = match &node.kind {
            LogicNodeKind::OnTick => ScriptTrigger::Tick,
            LogicNodeKind::OnBeginPlay => ScriptTrigger::BeginPlay,
            LogicNodeKind::OnInputAction(s) => ScriptTrigger::InputAction(s.clone()),
            LogicNodeKind::OnOverlap(id) => ScriptTrigger::Overlap(*id),
            _ => continue,
        };
        let mut body = Vec::new();
        let mut visited = HashSet::new();
        visited.insert(node.id);
        let next_ids: Vec<u32> = graph
            .edges
            .iter()
            .filter(|e| e.from == node.id && e.branch_match.is_none())
            .map(|e| e.to)
            .collect();
        for nid in next_ids {
            emit_graph_chain(graph, &node_map, nid, &mut visited, &mut body);
        }
        handlers.push(ScriptHandler { trigger, body });
    }

    let vars = graph
        .default_vars
        .iter()
        .map(|(k, v)| (k.clone(), *v))
        .collect();

    Ok(ScriptModule { vars, handlers })
}

fn emit_graph_chain(
    graph: &LogicGraph,
    node_map: &HashMap<u32, &LogicNodeKind>,
    node_id: u32,
    visited: &mut HashSet<u32>,
    out: &mut Vec<ScriptStmt>,
) {
    if !visited.insert(node_id) {
        return;
    }
    let Some(&kind) = node_map.get(&node_id) else {
        return;
    };

    // Fold `Compare -> Branch` when Compare has a single unconditional edge to a Branch node.
    if let LogicNodeKind::Compare { op, rhs } = kind {
        let next_uncond: Vec<u32> = graph
            .edges
            .iter()
            .filter(|e| e.from == node_id && e.branch_match.is_none())
            .map(|e| e.to)
            .collect();
        if next_uncond.len() == 1 {
            let branch_id = next_uncond[0];
            if matches!(node_map.get(&branch_id), Some(LogicNodeKind::Branch))
                && visited.insert(branch_id)
            {
                let mut then_body = Vec::new();
                let mut else_body = Vec::new();
                for edge in &graph.edges {
                    if edge.from != branch_id {
                        continue;
                    }
                    match edge.branch_match {
                        Some(true) => {
                            let mut v = visited.clone();
                            emit_graph_chain(graph, node_map, edge.to, &mut v, &mut then_body);
                        }
                        Some(false) => {
                            let mut v = visited.clone();
                            emit_graph_chain(graph, node_map, edge.to, &mut v, &mut else_body);
                        }
                        None => {
                            let mut v_t = visited.clone();
                            emit_graph_chain(graph, node_map, edge.to, &mut v_t, &mut then_body);
                            let mut v_f = visited.clone();
                            emit_graph_chain(graph, node_map, edge.to, &mut v_f, &mut else_body);
                        }
                    }
                }
                let cmp_expr = ScriptExpr::Binary {
                    op: compare_op_to_binop(*op),
                    lhs: Box::new(ScriptExpr::Acc),
                    rhs: Box::new(ScriptExpr::Number(*rhs)),
                };
                out.push(ScriptStmt::SetCond(cmp_expr.clone()));
                out.push(ScriptStmt::If {
                    cond: ScriptExpr::Cond,
                    then_body,
                    else_body,
                });
                return;
            }
        }
    }

    match kind {
        LogicNodeKind::OnTick
        | LogicNodeKind::OnBeginPlay
        | LogicNodeKind::OnInputAction(_)
        | LogicNodeKind::OnOverlap(_) => {}
        LogicNodeKind::GetVar(name) => {
            out.push(ScriptStmt::SetAcc(ScriptExpr::Var(name.clone())));
        }
        LogicNodeKind::SetVar(name, val) => {
            out.push(ScriptStmt::Assign(name.clone(), ScriptExpr::Number(*val)));
            out.push(ScriptStmt::SetAcc(ScriptExpr::Number(*val)));
        }
        LogicNodeKind::SetAcc(val) => {
            out.push(ScriptStmt::SetAcc(ScriptExpr::Number(*val)));
        }
        LogicNodeKind::MathOp { op, rhs } => {
            out.push(ScriptStmt::SetAcc(ScriptExpr::Binary {
                op: math_op_to_binop(*op),
                lhs: Box::new(ScriptExpr::Acc),
                rhs: Box::new(ScriptExpr::Number(*rhs)),
            }));
        }
        LogicNodeKind::Compare { op, rhs } => {
            out.push(ScriptStmt::SetCond(ScriptExpr::Binary {
                op: compare_op_to_binop(*op),
                lhs: Box::new(ScriptExpr::Acc),
                rhs: Box::new(ScriptExpr::Number(*rhs)),
            }));
        }
        LogicNodeKind::Branch => {
            let mut then_body = Vec::new();
            let mut else_body = Vec::new();
            for edge in &graph.edges {
                if edge.from != node_id {
                    continue;
                }
                match edge.branch_match {
                    Some(true) => {
                        let mut v = visited.clone();
                        emit_graph_chain(graph, node_map, edge.to, &mut v, &mut then_body);
                    }
                    Some(false) => {
                        let mut v = visited.clone();
                        emit_graph_chain(graph, node_map, edge.to, &mut v, &mut else_body);
                    }
                    None => {
                        let mut v_t = visited.clone();
                        emit_graph_chain(graph, node_map, edge.to, &mut v_t, &mut then_body);
                        let mut v_f = visited.clone();
                        emit_graph_chain(graph, node_map, edge.to, &mut v_f, &mut else_body);
                    }
                }
            }
            out.push(ScriptStmt::If {
                cond: ScriptExpr::Cond,
                then_body,
                else_body,
            });
            return;
        }
        LogicNodeKind::SetTransform { entity, delta_pos } => {
            out.push(ScriptStmt::Action(ScriptActionCall::SetTransform {
                entity: *entity,
                delta_pos: *delta_pos,
            }));
        }
        LogicNodeKind::ApplyImpulse { entity, impulse } => {
            out.push(ScriptStmt::Action(ScriptActionCall::ApplyImpulse {
                entity: *entity,
                impulse: *impulse,
            }));
        }
        LogicNodeKind::SpawnPrefab { prefab, pos } => {
            out.push(ScriptStmt::Action(ScriptActionCall::SpawnPrefab {
                prefab: prefab.clone(),
                pos: *pos,
            }));
        }
        LogicNodeKind::PlaySound { preset } => {
            out.push(ScriptStmt::Action(ScriptActionCall::PlaySound {
                preset: preset.clone(),
            }));
        }
        LogicNodeKind::SetWeather { preset } => {
            out.push(ScriptStmt::Action(ScriptActionCall::SetWeather {
                preset: preset.clone(),
            }));
        }
        LogicNodeKind::EmitEvent(ev) => {
            out.push(ScriptStmt::Action(ScriptActionCall::EmitEvent(ev.clone())));
        }
    }

    let next_ids: Vec<u32> = graph
        .edges
        .iter()
        .filter(|e| e.from == node_id && e.branch_match.is_none())
        .map(|e| e.to)
        .collect();
    for nid in next_ids {
        emit_graph_chain(graph, node_map, nid, visited, out);
    }
}

/// Lower a [`ScriptModule`] AST into an executable [`LogicGraph`].
pub fn ast_to_logic_graph(module: &ScriptModule) -> Result<LogicGraph, ScriptError> {
    let mut graph = LogicGraph::new();
    for (vname, vval) in &module.vars {
        graph.default_vars.insert(vname.clone(), *vval);
    }
    let mut next_id = 1u32;

    for handler in &module.handlers {
        let root_kind = match &handler.trigger {
            ScriptTrigger::Tick => LogicNodeKind::OnTick,
            ScriptTrigger::BeginPlay => LogicNodeKind::OnBeginPlay,
            ScriptTrigger::InputAction(s) => LogicNodeKind::OnInputAction(s.clone()),
            ScriptTrigger::Overlap(id) => LogicNodeKind::OnOverlap(*id),
            ScriptTrigger::Named(name) => LogicNodeKind::OnInputAction(format!("fn:{name}")),
        };
        let root_id = next_id;
        next_id += 1;
        graph.add_node(root_id, root_kind);

        let tails = vec![(root_id, None)];
        lower_stmt_list(&mut graph, &mut next_id, &handler.body, tails)?;
    }

    Ok(graph)
}

fn lower_stmt_list(
    graph: &mut LogicGraph,
    next_id: &mut u32,
    stmts: &[ScriptStmt],
    mut tails: Vec<(u32, Option<bool>)>,
) -> Result<Vec<(u32, Option<bool>)>, ScriptError> {
    for stmt in stmts {
        match stmt {
            ScriptStmt::Let(name, expr) | ScriptStmt::Assign(name, expr) => {
                let val = eval_const_f32(expr).ok_or_else(|| ScriptError {
                    line: 1,
                    col: 1,
                    message: format!(
                        "LogicGraph SetVar('{name}') requires constant numeric expression"
                    ),
                })?;
                let id = *next_id;
                *next_id += 1;
                graph.add_node(id, LogicNodeKind::SetVar(name.clone(), val));
                for (prev, bm) in tails.drain(..) {
                    graph.add_edge(prev, id, bm);
                }
                tails.push((id, None));
            }
            ScriptStmt::SetAcc(expr) => {
                tails = lower_acc_expr(graph, next_id, expr, tails)?;
            }
            ScriptStmt::SetCond(expr) => {
                tails = lower_cond_expr(graph, next_id, expr, tails)?;
            }
            ScriptStmt::If {
                cond,
                then_body,
                else_body,
            } => {
                if !matches!(cond, ScriptExpr::Cond) {
                    tails = lower_cond_expr(graph, next_id, cond, tails)?;
                }
                let branch_id = *next_id;
                *next_id += 1;
                graph.add_node(branch_id, LogicNodeKind::Branch);
                for (prev, bm) in tails.drain(..) {
                    graph.add_edge(prev, branch_id, bm);
                }
                let mut next_tails = Vec::new();
                if !then_body.is_empty() {
                    let t = lower_stmt_list(
                        graph,
                        next_id,
                        then_body,
                        vec![(branch_id, Some(true))],
                    )?;
                    next_tails.extend(t);
                } else {
                    next_tails.push((branch_id, Some(true)));
                }
                if !else_body.is_empty() {
                    let f = lower_stmt_list(
                        graph,
                        next_id,
                        else_body,
                        vec![(branch_id, Some(false))],
                    )?;
                    next_tails.extend(f);
                } else {
                    next_tails.push((branch_id, Some(false)));
                }
                tails = next_tails;
            }
            ScriptStmt::While { .. } => {
                return Err(ScriptError {
                    line: 1,
                    col: 1,
                    message: "while loops are executed in ScriptVm and cannot be lowered to acyclic LogicGraph".to_string(),
                });
            }
            ScriptStmt::Action(action) => {
                let kind = match action {
                    ScriptActionCall::SetTransform { entity, delta_pos } => {
                        LogicNodeKind::SetTransform {
                            entity: *entity,
                            delta_pos: *delta_pos,
                        }
                    }
                    ScriptActionCall::ApplyImpulse { entity, impulse } => {
                        LogicNodeKind::ApplyImpulse {
                            entity: *entity,
                            impulse: *impulse,
                        }
                    }
                    ScriptActionCall::SpawnPrefab { prefab, pos } => LogicNodeKind::SpawnPrefab {
                        prefab: prefab.clone(),
                        pos: *pos,
                    },
                    ScriptActionCall::PlaySound { preset } => LogicNodeKind::PlaySound {
                        preset: preset.clone(),
                    },
                    ScriptActionCall::SetWeather { preset } => LogicNodeKind::SetWeather {
                        preset: preset.clone(),
                    },
                    ScriptActionCall::EmitEvent(ev) => LogicNodeKind::EmitEvent(ev.clone()),
                };
                let id = *next_id;
                *next_id += 1;
                graph.add_node(id, kind);
                for (prev, bm) in tails.drain(..) {
                    graph.add_edge(prev, id, bm);
                }
                tails.push((id, None));
            }
            ScriptStmt::ExprStmt(_) => {}
        }
    }
    Ok(tails)
}

fn eval_const_f32(expr: &ScriptExpr) -> Option<f32> {
    match expr {
        ScriptExpr::Number(n) => Some(*n),
        ScriptExpr::UnaryNeg(inner) => eval_const_f32(inner).map(|v| -v),
        ScriptExpr::Binary { op, lhs, rhs } => {
            let a = eval_const_f32(lhs)?;
            let b = eval_const_f32(rhs)?;
            match op {
                ScriptBinOp::Add => Some(a + b),
                ScriptBinOp::Sub => Some(a - b),
                ScriptBinOp::Mul => Some(a * b),
                ScriptBinOp::Div => {
                    if b.abs() > 1e-6 {
                        Some(a / b)
                    } else {
                        Some(a)
                    }
                }
                ScriptBinOp::Min => Some(a.min(b)),
                ScriptBinOp::Max => Some(a.max(b)),
                _ => None,
            }
        }
        _ => None,
    }
}

fn lower_acc_expr(
    graph: &mut LogicGraph,
    next_id: &mut u32,
    expr: &ScriptExpr,
    mut tails: Vec<(u32, Option<bool>)>,
) -> Result<Vec<(u32, Option<bool>)>, ScriptError> {
    match expr {
        ScriptExpr::Var(name) => {
            let id = *next_id;
            *next_id += 1;
            graph.add_node(id, LogicNodeKind::GetVar(name.clone()));
            for (prev, bm) in tails.drain(..) {
                graph.add_edge(prev, id, bm);
            }
            Ok(vec![(id, None)])
        }
        ScriptExpr::Number(k) => {
            let id = *next_id;
            *next_id += 1;
            graph.add_node(id, LogicNodeKind::SetAcc(*k));
            for (prev, bm) in tails.drain(..) {
                graph.add_edge(prev, id, bm);
            }
            Ok(vec![(id, None)])
        }
        ScriptExpr::Acc => Ok(tails),
        _ if eval_const_f32(expr).is_some() => {
            let k = eval_const_f32(expr).unwrap();
            let id = *next_id;
            *next_id += 1;
            graph.add_node(id, LogicNodeKind::SetAcc(k));
            for (prev, bm) in tails.drain(..) {
                graph.add_edge(prev, id, bm);
            }
            Ok(vec![(id, None)])
        }
        ScriptExpr::Binary { op, lhs, rhs } => {
            let Some(mop) = binop_to_math_op(*op) else {
                return Err(ScriptError {
                    line: 1,
                    col: 1,
                    message: "expected arithmetic op for accumulator assignment".to_string(),
                });
            };
            tails = lower_acc_expr(graph, next_id, lhs, tails)?;
            let k = eval_const_f32(rhs).ok_or_else(|| ScriptError {
                line: 1,
                col: 1,
                message: "LogicGraph MathOp requires constant rhs".to_string(),
            })?;
            let id = *next_id;
            *next_id += 1;
            graph.add_node(id, LogicNodeKind::MathOp { op: mop, rhs: k });
            for (prev, bm) in tails.drain(..) {
                graph.add_edge(prev, id, bm);
            }
            Ok(vec![(id, None)])
        }
        _ => Err(ScriptError {
            line: 1,
            col: 1,
            message: "unsupported accumulator expression for LogicGraph".to_string(),
        }),
    }
}

fn lower_cond_expr(
    graph: &mut LogicGraph,
    next_id: &mut u32,
    expr: &ScriptExpr,
    mut tails: Vec<(u32, Option<bool>)>,
) -> Result<Vec<(u32, Option<bool>)>, ScriptError> {
    match expr {
        ScriptExpr::Cond => Ok(tails),
        ScriptExpr::Binary { op, lhs, rhs } => {
            let Some(cop) = binop_to_compare_op(*op) else {
                return Err(ScriptError {
                    line: 1,
                    col: 1,
                    message: "expected comparison operator in condition".to_string(),
                });
            };
            tails = lower_acc_expr(graph, next_id, lhs, tails)?;
            let k = eval_const_f32(rhs).ok_or_else(|| ScriptError {
                line: 1,
                col: 1,
                message: "LogicGraph Compare requires constant numeric rhs".to_string(),
            })?;
            let id = *next_id;
            *next_id += 1;
            graph.add_node(id, LogicNodeKind::Compare { op: cop, rhs: k });
            for (prev, bm) in tails.drain(..) {
                graph.add_edge(prev, id, bm);
            }
            Ok(vec![(id, None)])
        }
        _ => Err(ScriptError {
            line: 1,
            col: 1,
            message: "unsupported condition expression for LogicGraph".to_string(),
        }),
    }
}

// ============================================================================
// Stack-Bytecode Compiler & Fuel-Guarded VM
// ============================================================================

/// Stack-bytecode opcode set executed by [`ScriptVm`].
#[derive(Clone, Debug, PartialEq)]
pub enum OpCode {
    PushF32(f32),
    PushBool(bool),
    PushStr(u32),
    LoadVar(u32),
    StoreVar(u32),
    LoadAcc,
    StoreAcc,
    LoadCond,
    StoreCond,
    Add,
    Sub,
    Mul,
    Div,
    Min,
    Max,
    Neg,
    Not,
    Cmp(CompareOp),
    And,
    Or,
    Jump(usize),
    JumpIfFalse(usize),
    Pop,
    CallNative(u32, u8),
    Return,
}

/// Compiled stack-bytecode artifact with trigger table and deterministic source hash.
#[derive(Clone, Debug)]
pub struct ScriptBytecode {
    pub strings: Vec<String>,
    pub var_names: Vec<String>,
    pub default_vars: Vec<(String, f32)>,
    pub code: Vec<OpCode>,
    pub triggers: Vec<(LogicTrigger, usize)>,
    pub named_fns: BTreeMap<String, usize>,
    pub source_hash: u64,
}

/// Compiler translating [`ScriptModule`] or source strings into [`ScriptBytecode`].
pub struct ScriptCompiler {
    strings: Vec<String>,
    string_map: HashMap<String, u32>,
    var_names: Vec<String>,
    var_map: HashMap<String, u32>,
    code: Vec<OpCode>,
    depth: usize,
}

impl ScriptCompiler {
    fn new() -> Self {
        Self {
            strings: Vec::new(),
            string_map: HashMap::new(),
            var_names: Vec::new(),
            var_map: HashMap::new(),
            code: Vec::new(),
            depth: 0,
        }
    }

    fn with_depth<T>(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<T, ScriptError>,
    ) -> Result<T, ScriptError> {
        if self.depth >= MAX_PARSE_DEPTH {
            return Err(ScriptError {
                line: 1,
                col: 1,
                message: format!(
                    "script AST nesting exceeds maximum depth of {MAX_PARSE_DEPTH}"
                ),
            });
        }
        self.depth += 1;
        let res = f(self);
        self.depth -= 1;
        res
    }

    fn intern_str(&mut self, s: &str) -> u32 {
        if let Some(&id) = self.string_map.get(s) {
            return id;
        }
        let id = self.strings.len() as u32;
        self.strings.push(s.to_string());
        self.string_map.insert(s.to_string(), id);
        id
    }

    fn intern_var(&mut self, name: &str) -> u32 {
        if let Some(&id) = self.var_map.get(name) {
            return id;
        }
        let id = self.var_names.len() as u32;
        self.var_names.push(name.to_string());
        self.var_map.insert(name.to_string(), id);
        id
    }

    pub fn compile_source(src: &str) -> Result<ScriptBytecode, ScriptError> {
        let module = parse_script_source(src)?;
        let mut bc = Self::compile(&module)?;
        bc.source_hash = fnv1a_64(src.as_bytes());
        Ok(bc)
    }

    pub fn compile(module: &ScriptModule) -> Result<ScriptBytecode, ScriptError> {
        let mut c = Self::new();
        for (name, _) in &module.vars {
            c.intern_var(name);
        }
        let mut triggers = Vec::new();
        let mut named_fns = BTreeMap::new();

        for h in &module.handlers {
            let entry = c.code.len();
            match &h.trigger {
                ScriptTrigger::Named(name) => {
                    named_fns.insert(name.clone(), entry);
                }
                other => {
                    if let Some(lt) = other.to_logic_trigger() {
                        triggers.push((lt, entry));
                    }
                }
            }
            for stmt in &h.body {
                c.emit_stmt(stmt)?;
            }
            c.code.push(OpCode::Return);
        }

        let canonical_src = ast_to_source(module);
        Ok(ScriptBytecode {
            strings: c.strings,
            var_names: c.var_names,
            default_vars: module.vars.clone(),
            code: c.code,
            triggers,
            named_fns,
            source_hash: fnv1a_64(canonical_src.as_bytes()),
        })
    }

    fn emit_stmt(&mut self, stmt: &ScriptStmt) -> Result<(), ScriptError> {
        self.with_depth(|this| this.emit_stmt_inner(stmt))
    }

    fn emit_stmt_inner(&mut self, stmt: &ScriptStmt) -> Result<(), ScriptError> {
        match stmt {
            ScriptStmt::Let(name, expr) | ScriptStmt::Assign(name, expr) => {
                self.emit_expr(expr)?;
                let vid = self.intern_var(name);
                self.code.push(OpCode::StoreVar(vid));
            }
            ScriptStmt::SetAcc(expr) => {
                self.emit_expr(expr)?;
                self.code.push(OpCode::StoreAcc);
            }
            ScriptStmt::SetCond(expr) => {
                self.emit_expr(expr)?;
                self.code.push(OpCode::StoreCond);
            }
            ScriptStmt::If {
                cond,
                then_body,
                else_body,
            } => {
                self.emit_expr(cond)?;
                let jfalse_idx = self.code.len();
                self.code.push(OpCode::JumpIfFalse(0));
                for s in then_body {
                    self.emit_stmt(s)?;
                }
                if else_body.is_empty() {
                    let end = self.code.len();
                    self.code[jfalse_idx] = OpCode::JumpIfFalse(end);
                } else {
                    let jend_idx = self.code.len();
                    self.code.push(OpCode::Jump(0));
                    let else_start = self.code.len();
                    self.code[jfalse_idx] = OpCode::JumpIfFalse(else_start);
                    for s in else_body {
                        self.emit_stmt(s)?;
                    }
                    let end = self.code.len();
                    self.code[jend_idx] = OpCode::Jump(end);
                }
            }
            ScriptStmt::While { cond, body } => {
                let loop_start = self.code.len();
                self.emit_expr(cond)?;
                let jfalse_idx = self.code.len();
                self.code.push(OpCode::JumpIfFalse(0));
                for s in body {
                    self.emit_stmt(s)?;
                }
                self.code.push(OpCode::Jump(loop_start));
                let loop_end = self.code.len();
                self.code[jfalse_idx] = OpCode::JumpIfFalse(loop_end);
            }
            ScriptStmt::Action(action) => match action {
                ScriptActionCall::SetTransform { entity, delta_pos } => {
                    self.code.push(OpCode::PushF32(*entity as f32));
                    self.code.push(OpCode::PushF32(delta_pos[0]));
                    self.code.push(OpCode::PushF32(delta_pos[1]));
                    self.code.push(OpCode::PushF32(delta_pos[2]));
                    let sid = self.intern_str("set_transform");
                    self.code.push(OpCode::CallNative(sid, 4));
                    self.code.push(OpCode::Pop);
                }
                ScriptActionCall::ApplyImpulse { entity, impulse } => {
                    self.code.push(OpCode::PushF32(*entity as f32));
                    self.code.push(OpCode::PushF32(impulse[0]));
                    self.code.push(OpCode::PushF32(impulse[1]));
                    self.code.push(OpCode::PushF32(impulse[2]));
                    let sid = self.intern_str("apply_impulse");
                    self.code.push(OpCode::CallNative(sid, 4));
                    self.code.push(OpCode::Pop);
                }
                ScriptActionCall::SpawnPrefab { prefab, pos } => {
                    let ps = self.intern_str(prefab);
                    self.code.push(OpCode::PushStr(ps));
                    self.code.push(OpCode::PushF32(pos[0]));
                    self.code.push(OpCode::PushF32(pos[1]));
                    self.code.push(OpCode::PushF32(pos[2]));
                    let sid = self.intern_str("spawn_prefab");
                    self.code.push(OpCode::CallNative(sid, 4));
                    self.code.push(OpCode::Pop);
                }
                ScriptActionCall::PlaySound { preset } => {
                    let ps = self.intern_str(preset);
                    self.code.push(OpCode::PushStr(ps));
                    let sid = self.intern_str("play_sound");
                    self.code.push(OpCode::CallNative(sid, 1));
                    self.code.push(OpCode::Pop);
                }
                ScriptActionCall::SetWeather { preset } => {
                    let ps = self.intern_str(preset);
                    self.code.push(OpCode::PushStr(ps));
                    let sid = self.intern_str("set_weather");
                    self.code.push(OpCode::CallNative(sid, 1));
                    self.code.push(OpCode::Pop);
                }
                ScriptActionCall::EmitEvent(ev) => {
                    let es = self.intern_str(ev);
                    self.code.push(OpCode::PushStr(es));
                    let sid = self.intern_str("emit_event");
                    self.code.push(OpCode::CallNative(sid, 1));
                    self.code.push(OpCode::Pop);
                }
            },
            ScriptStmt::ExprStmt(expr) => {
                self.emit_expr(expr)?;
                self.code.push(OpCode::Pop);
            }
        }
        Ok(())
    }

    fn emit_expr(&mut self, expr: &ScriptExpr) -> Result<(), ScriptError> {
        self.with_depth(|this| this.emit_expr_inner(expr))
    }

    fn emit_expr_inner(&mut self, expr: &ScriptExpr) -> Result<(), ScriptError> {
        match expr {
            ScriptExpr::Number(n) => self.code.push(OpCode::PushF32(*n)),
            ScriptExpr::Bool(b) => self.code.push(OpCode::PushBool(*b)),
            ScriptExpr::Str(s) => {
                let id = self.intern_str(s);
                self.code.push(OpCode::PushStr(id));
            }
            ScriptExpr::Var(name) => {
                let vid = self.intern_var(name);
                self.code.push(OpCode::LoadVar(vid));
            }
            ScriptExpr::Acc => self.code.push(OpCode::LoadAcc),
            ScriptExpr::Cond => self.code.push(OpCode::LoadCond),
            ScriptExpr::UnaryNeg(inner) => {
                self.emit_expr(inner)?;
                self.code.push(OpCode::Neg);
            }
            ScriptExpr::UnaryNot(inner) => {
                self.emit_expr(inner)?;
                self.code.push(OpCode::Not);
            }
            ScriptExpr::Binary { op, lhs, rhs } => {
                self.emit_expr(lhs)?;
                self.emit_expr(rhs)?;
                let opcode = match op {
                    ScriptBinOp::Add => OpCode::Add,
                    ScriptBinOp::Sub => OpCode::Sub,
                    ScriptBinOp::Mul => OpCode::Mul,
                    ScriptBinOp::Div => OpCode::Div,
                    ScriptBinOp::Min => OpCode::Min,
                    ScriptBinOp::Max => OpCode::Max,
                    ScriptBinOp::Eq => OpCode::Cmp(CompareOp::Eq),
                    ScriptBinOp::Ne => OpCode::Cmp(CompareOp::Ne),
                    ScriptBinOp::Lt => OpCode::Cmp(CompareOp::Lt),
                    ScriptBinOp::Le => OpCode::Cmp(CompareOp::Le),
                    ScriptBinOp::Gt => OpCode::Cmp(CompareOp::Gt),
                    ScriptBinOp::Ge => OpCode::Cmp(CompareOp::Ge),
                    ScriptBinOp::And => OpCode::And,
                    ScriptBinOp::Or => OpCode::Or,
                };
                self.code.push(opcode);
            }
            ScriptExpr::Call { name, args } => {
                let argc = u8::try_from(args.len()).map_err(|_| ScriptError {
                    line: 1,
                    col: 1,
                    message: format!(
                        "native call '{name}' has {} arguments, exceeding maximum of 255",
                        args.len()
                    ),
                })?;
                for a in args {
                    self.emit_expr(a)?;
                }
                let sid = self.intern_str(name);
                self.code.push(OpCode::CallNative(sid, argc));
            }
        }
        Ok(())
    }
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// Dynamic runtime value on the [`ScriptVm`] operand stack.
#[derive(Clone, Debug, PartialEq)]
pub enum ScriptValue {
    Number(f32),
    Bool(bool),
    Str(String),
    World(crate::script_api::Value),
}

impl ScriptValue {
    pub fn as_f32(&self) -> f32 {
        match self {
            Self::Number(n) => *n,
            Self::Bool(b) => {
                if *b {
                    1.0
                } else {
                    0.0
                }
            }
            Self::Str(_) => 0.0,
            Self::World(crate::script_api::Value::Number(n)) => *n as f32,
            Self::World(crate::script_api::Value::Integer(n)) => *n as f32,
            Self::World(_) => 0.0,
        }
    }

    pub fn as_bool(&self) -> bool {
        match self {
            Self::Number(n) => *n != 0.0,
            Self::Bool(b) => *b,
            Self::Str(s) => !s.is_empty(),
            Self::World(crate::script_api::Value::Number(n)) => *n != 0.0,
            Self::World(crate::script_api::Value::Integer(n)) => *n != 0,
            Self::World(value) => *value != crate::script_api::Value::Nil,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }
}

/// Native host binding interface invoked by [`ScriptVm`] on `CallNative`.
pub trait ScriptHost {
    fn call_native(
        &mut self,
        name: &str,
        args: &[ScriptValue],
        vm_vars: &mut HashMap<String, f32>,
    ) -> Result<ScriptValue, String>;
}

/// [`ScriptHost`] adapter forwarding native engine actions directly into [`LogicContext`].
pub struct LogicContextHost<'a> {
    pub ctx: &'a mut LogicContext,
}

impl<'a> LogicContextHost<'a> {
    pub fn new(ctx: &'a mut LogicContext) -> Self {
        Self { ctx }
    }
}

impl ScriptHost for LogicContextHost<'_> {
    fn call_native(
        &mut self,
        name: &str,
        args: &[ScriptValue],
        _vm_vars: &mut HashMap<String, f32>,
    ) -> Result<ScriptValue, String> {
        match name {
            "set_transform" if args.len() == 4 => {
                let entity = args[0].as_f32().max(0.0).round() as u32;
                let delta_pos = [args[1].as_f32(), args[2].as_f32(), args[3].as_f32()];
                self.ctx
                    .actions
                    .push(LogicAction::SetTransform { entity, delta_pos });
                Ok(ScriptValue::Bool(true))
            }
            "apply_impulse" if args.len() == 4 => {
                let entity = args[0].as_f32().max(0.0).round() as u32;
                let impulse = [args[1].as_f32(), args[2].as_f32(), args[3].as_f32()];
                self.ctx
                    .actions
                    .push(LogicAction::ApplyImpulse { entity, impulse });
                Ok(ScriptValue::Bool(true))
            }
            "spawn_prefab" if args.len() == 4 => {
                let prefab = args[0].as_str().unwrap_or("default").to_string();
                let pos = [args[1].as_f32(), args[2].as_f32(), args[3].as_f32()];
                self.ctx
                    .actions
                    .push(LogicAction::SpawnPrefab { prefab, pos });
                Ok(ScriptValue::Bool(true))
            }
            "play_sound" if args.len() == 1 => {
                let preset = args[0].as_str().unwrap_or("default").to_string();
                self.ctx.actions.push(LogicAction::PlaySound { preset });
                Ok(ScriptValue::Bool(true))
            }
            "set_weather" if args.len() == 1 => {
                let preset = args[0].as_str().unwrap_or("Clear").to_string();
                self.ctx.actions.push(LogicAction::SetWeather { preset });
                Ok(ScriptValue::Bool(true))
            }
            "emit_event" if args.len() == 1 => {
                let ev = args[0].as_str().unwrap_or("event").to_string();
                self.ctx.events.push(ev.clone());
                self.ctx.actions.push(LogicAction::EmitEvent(ev));
                Ok(ScriptValue::Bool(true))
            }
            other => Err(format!("unknown native binding '{other}'")),
        }
    }
}

/// Errors raised by [`ScriptVm`] execution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VmError {
    FuelExhausted { executed: u64, limit: u64 },
    StackUnderflow,
    InvalidJump,
    HostError(String),
}

impl fmt::Display for VmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FuelExhausted { executed, limit } => {
                write!(f, "script VM fuel exhausted ({executed} >= {limit})")
            }
            Self::StackUnderflow => write!(f, "script VM stack underflow"),
            Self::InvalidJump => write!(f, "script VM invalid jump target"),
            Self::HostError(msg) => write!(f, "script host error: {msg}"),
        }
    }
}

impl std::error::Error for VmError {}

/// Execution telemetry returned by [`ScriptVm`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VmExecStats {
    pub instructions_executed: u64,
    pub actions_dispatched: usize,
}

/// Telemetry returned by [`ScriptVm::hot_reload`] and [`CompiledScript::hot_reload`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HotReloadReport {
    pub compile_us: u64,
    pub prev_hash: u64,
    pub new_hash: u64,
    pub preserved_vars: usize,
}

/// Fast fuel-guarded stack-bytecode virtual machine.
#[derive(Clone, Debug)]
pub struct ScriptVm {
    pub fuel_limit: u64,
    pub vars: HashMap<String, f32>,
    pub accumulator: f32,
    pub condition: bool,
}

impl Default for ScriptVm {
    fn default() -> Self {
        Self::new()
    }
}

impl ScriptVm {
    pub fn new() -> Self {
        Self {
            fuel_limit: 100_000,
            vars: HashMap::new(),
            accumulator: 0.0,
            condition: false,
        }
    }

    pub fn seed_default_vars(&mut self, bc: &ScriptBytecode) {
        for (name, val) in &bc.default_vars {
            self.vars.entry(name.clone()).or_insert(*val);
        }
    }

    pub fn run_trigger(
        &mut self,
        bc: &ScriptBytecode,
        trigger: &LogicTrigger,
        host: &mut dyn ScriptHost,
    ) -> Result<VmExecStats, VmError> {
        self.seed_default_vars(bc);
        let mut total = VmExecStats {
            instructions_executed: 0,
            actions_dispatched: 0,
        };
        for (t, pc) in &bc.triggers {
            if t == trigger {
                let s = self.exec_from(bc, *pc, host)?;
                total.instructions_executed += s.instructions_executed;
                total.actions_dispatched += s.actions_dispatched;
            }
        }
        Ok(total)
    }

    pub fn run_named(
        &mut self,
        bc: &ScriptBytecode,
        fn_name: &str,
        host: &mut dyn ScriptHost,
    ) -> Result<VmExecStats, VmError> {
        self.seed_default_vars(bc);
        let Some(&pc) = bc.named_fns.get(fn_name) else {
            return Ok(VmExecStats {
                instructions_executed: 0,
                actions_dispatched: 0,
            });
        };
        self.exec_from(bc, pc, host)
    }

    /// Recompile `new_source` and swap `current` bytecode in-place while preserving live `self.vars`.
    pub fn hot_reload(
        &mut self,
        current: &mut ScriptBytecode,
        new_source: &str,
    ) -> Result<HotReloadReport, ScriptError> {
        let t0 = Instant::now();
        let next_bc = ScriptCompiler::compile_source(new_source)?;
        let compile_us = t0.elapsed().as_micros() as u64;
        let prev_hash = current.source_hash;
        let new_hash = next_bc.source_hash;
        *current = next_bc;
        self.seed_default_vars(current);
        Ok(HotReloadReport {
            compile_us,
            prev_hash,
            new_hash,
            preserved_vars: self.vars.len(),
        })
    }

    fn exec_from(
        &mut self,
        bc: &ScriptBytecode,
        entry_pc: usize,
        host: &mut dyn ScriptHost,
    ) -> Result<VmExecStats, VmError> {
        let mut stack: Vec<ScriptValue> = Vec::with_capacity(32);
        let mut pc = entry_pc;
        let mut executed = 0u64;
        let mut actions_dispatched = 0usize;

        while pc < bc.code.len() {
            if executed >= self.fuel_limit {
                return Err(VmError::FuelExhausted {
                    executed,
                    limit: self.fuel_limit,
                });
            }
            executed += 1;
            let op = &bc.code[pc];
            pc += 1;

            match op {
                OpCode::PushF32(v) => stack.push(ScriptValue::Number(*v)),
                OpCode::PushBool(b) => stack.push(ScriptValue::Bool(*b)),
                OpCode::PushStr(sid) => {
                    let s = bc
                        .strings
                        .get(*sid as usize)
                        .cloned()
                        .unwrap_or_default();
                    stack.push(ScriptValue::Str(s));
                }
                OpCode::LoadVar(vid) => {
                    let v = bc
                        .var_names
                        .get(*vid as usize)
                        .and_then(|name| self.vars.get(name).copied())
                        .unwrap_or(0.0);
                    stack.push(ScriptValue::Number(v));
                }
                OpCode::StoreVar(vid) => {
                    let val = stack.pop().ok_or(VmError::StackUnderflow)?.as_f32();
                    if let Some(name) = bc.var_names.get(*vid as usize) {
                        self.vars.insert(name.clone(), val);
                    }
                    self.accumulator = val;
                }
                OpCode::LoadAcc => stack.push(ScriptValue::Number(self.accumulator)),
                OpCode::StoreAcc => {
                    self.accumulator = stack.pop().ok_or(VmError::StackUnderflow)?.as_f32();
                }
                OpCode::LoadCond => stack.push(ScriptValue::Bool(self.condition)),
                OpCode::StoreCond => {
                    self.condition = stack.pop().ok_or(VmError::StackUnderflow)?.as_bool();
                }
                OpCode::Add => {
                    let b = stack.pop().ok_or(VmError::StackUnderflow)?.as_f32();
                    let a = stack.pop().ok_or(VmError::StackUnderflow)?.as_f32();
                    stack.push(ScriptValue::Number(a + b));
                }
                OpCode::Sub => {
                    let b = stack.pop().ok_or(VmError::StackUnderflow)?.as_f32();
                    let a = stack.pop().ok_or(VmError::StackUnderflow)?.as_f32();
                    stack.push(ScriptValue::Number(a - b));
                }
                OpCode::Mul => {
                    let b = stack.pop().ok_or(VmError::StackUnderflow)?.as_f32();
                    let a = stack.pop().ok_or(VmError::StackUnderflow)?.as_f32();
                    stack.push(ScriptValue::Number(a * b));
                }
                OpCode::Div => {
                    let b = stack.pop().ok_or(VmError::StackUnderflow)?.as_f32();
                    let a = stack.pop().ok_or(VmError::StackUnderflow)?.as_f32();
                    let res = if b.abs() > 1e-6 { a / b } else { a };
                    stack.push(ScriptValue::Number(res));
                }
                OpCode::Min => {
                    let b = stack.pop().ok_or(VmError::StackUnderflow)?.as_f32();
                    let a = stack.pop().ok_or(VmError::StackUnderflow)?.as_f32();
                    stack.push(ScriptValue::Number(a.min(b)));
                }
                OpCode::Max => {
                    let b = stack.pop().ok_or(VmError::StackUnderflow)?.as_f32();
                    let a = stack.pop().ok_or(VmError::StackUnderflow)?.as_f32();
                    stack.push(ScriptValue::Number(a.max(b)));
                }
                OpCode::Neg => {
                    let a = stack.pop().ok_or(VmError::StackUnderflow)?.as_f32();
                    stack.push(ScriptValue::Number(-a));
                }
                OpCode::Not => {
                    let a = stack.pop().ok_or(VmError::StackUnderflow)?.as_bool();
                    stack.push(ScriptValue::Bool(!a));
                }
                OpCode::Cmp(cmp) => {
                    let b = stack.pop().ok_or(VmError::StackUnderflow)?.as_f32();
                    let a = stack.pop().ok_or(VmError::StackUnderflow)?.as_f32();
                    let res = match cmp {
                        CompareOp::Eq => (a - b).abs() < 1e-5,
                        CompareOp::Ne => (a - b).abs() >= 1e-5,
                        CompareOp::Lt => a < b,
                        CompareOp::Le => a <= b,
                        CompareOp::Gt => a > b,
                        CompareOp::Ge => a >= b,
                    };
                    stack.push(ScriptValue::Bool(res));
                }
                OpCode::And => {
                    let b = stack.pop().ok_or(VmError::StackUnderflow)?.as_bool();
                    let a = stack.pop().ok_or(VmError::StackUnderflow)?.as_bool();
                    stack.push(ScriptValue::Bool(a && b));
                }
                OpCode::Or => {
                    let b = stack.pop().ok_or(VmError::StackUnderflow)?.as_bool();
                    let a = stack.pop().ok_or(VmError::StackUnderflow)?.as_bool();
                    stack.push(ScriptValue::Bool(a || b));
                }
                OpCode::Jump(target) => {
                    if *target >= bc.code.len() {
                        return Err(VmError::InvalidJump);
                    }
                    pc = *target;
                }
                OpCode::JumpIfFalse(target) => {
                    let c = stack.pop().ok_or(VmError::StackUnderflow)?.as_bool();
                    if !c {
                        if *target >= bc.code.len() {
                            return Err(VmError::InvalidJump);
                        }
                        pc = *target;
                    }
                }
                OpCode::Pop => {
                    let _ = stack.pop();
                }
                OpCode::CallNative(sid, argc) => {
                    let n = usize::from(*argc);
                    if stack.len() < n {
                        return Err(VmError::StackUnderflow);
                    }
                    let split = stack.len() - n;
                    let args: Vec<ScriptValue> = stack.drain(split..).collect();
                    let fn_name = bc
                        .strings
                        .get(*sid as usize)
                        .map(String::as_str)
                        .unwrap_or("");
                    let ret = host
                        .call_native(fn_name, &args, &mut self.vars)
                        .map_err(VmError::HostError)?;
                    actions_dispatched += 1;
                    stack.push(ret);
                }
                OpCode::Return => break,
            }
        }

        Ok(VmExecStats {
            instructions_executed: executed,
            actions_dispatched,
        })
    }
}

/// Self-contained compiled script + VM state supporting instant `<100 ms` hot-reload.
#[derive(Clone, Debug)]
pub struct CompiledScript {
    pub bytecode: ScriptBytecode,
    pub vm: ScriptVm,
}

impl CompiledScript {
    pub fn from_source(src: &str) -> Result<Self, ScriptError> {
        let bytecode = ScriptCompiler::compile_source(src)?;
        let mut vm = ScriptVm::new();
        vm.seed_default_vars(&bytecode);
        Ok(Self { bytecode, vm })
    }

    pub fn from_logic_graph(graph: &LogicGraph) -> Result<Self, ScriptError> {
        let module = logic_graph_to_ast(graph)?;
        let bytecode = ScriptCompiler::compile(&module)?;
        let mut vm = ScriptVm::new();
        vm.seed_default_vars(&bytecode);
        Ok(Self { bytecode, vm })
    }

    pub fn run_trigger(
        &mut self,
        trigger: &LogicTrigger,
        host: &mut dyn ScriptHost,
    ) -> Result<VmExecStats, VmError> {
        self.vm.run_trigger(&self.bytecode, trigger, host)
    }

    pub fn hot_reload(&mut self, new_source: &str) -> Result<HotReloadReport, ScriptError> {
        self.vm.hot_reload(&mut self.bytecode, new_source)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bidirectional_logic_graph_script_roundtrip_equivalence() {
        let mut g = LogicGraph::new();
        g.add_node(1, LogicNodeKind::OnInputAction("Fire".into()));
        g.add_node(2, LogicNodeKind::GetVar("ammo".into()));
        g.add_node(3, LogicNodeKind::MathOp { op: MathOpKind::Sub, rhs: 1.0 });
        g.add_node(4, LogicNodeKind::Compare { op: CompareOp::Ge, rhs: 0.0 });
        g.add_node(5, LogicNodeKind::Branch);
        g.add_node(6, LogicNodeKind::PlaySound { preset: "shot".into() });
        g.add_node(7, LogicNodeKind::EmitEvent("fired".into()));
        g.add_node(8, LogicNodeKind::PlaySound { preset: "dry_click".into() });
        g.add_edge(1, 2, None);
        g.add_edge(2, 3, None);
        g.add_edge(3, 4, None);
        g.add_edge(4, 5, None);
        g.add_edge(5, 6, Some(true));
        g.add_edge(6, 7, None);
        g.add_edge(5, 8, Some(false));

        let src = g.to_script_source().expect("to_script_source");
        let g2 = LogicGraph::from_script_source(&src).expect("from_script_source");

        for ammo_val in [2.0_f32, 0.0_f32] {
            let mut ctx1 = LogicContext::default();
            ctx1.vars.insert("ammo".into(), ammo_val);
            g.execute_event(&LogicTrigger::InputAction("Fire".into()), &mut ctx1);

            let mut ctx2 = LogicContext::default();
            ctx2.vars.insert("ammo".into(), ammo_val);
            g2.execute_event(&LogicTrigger::InputAction("Fire".into()), &mut ctx2);

            assert_eq!(ctx1.actions, ctx2.actions);
            assert_eq!(ctx1.events, ctx2.events);
            assert_eq!(ctx1.condition, ctx2.condition);
            assert!((ctx1.accumulator - ctx2.accumulator).abs() < 1e-5);
        }
    }

    #[test]
    fn vm_execution_fuel_guard_and_sub_100ms_hot_reload() {
        let src_v1 = r#"
            var ammo = 3;
            on input("Fire") {
                acc = ammo;
                if acc > 0 {
                    ammo = ammo - 1;
                    play_sound("shot");
                    emit_event("pew");
                } else {
                    play_sound("empty");
                }
            }
        "#;

        let mut compiled = CompiledScript::from_source(src_v1).expect("compile v1");
        let mut ctx = LogicContext::default();
        {
            let mut host = LogicContextHost::new(&mut ctx);
            let stats = compiled
                .run_trigger(&LogicTrigger::InputAction("Fire".into()), &mut host)
                .expect("run v1");
            assert!(stats.instructions_executed > 0);
            assert_eq!(stats.actions_dispatched, 2);
        }
        assert_eq!(compiled.vm.vars.get("ammo"), Some(&2.0));
        assert_eq!(
            ctx.actions,
            vec![
                LogicAction::PlaySound {
                    preset: "shot".into()
                },
                LogicAction::EmitEvent("pew".into()),
            ]
        );

        // Hot reload with new behavior while preserving live ammo = 2.0!
        let src_v2 = r#"
            var ammo = 99;
            on input("Fire") {
                if ammo > 0 {
                    ammo = ammo - 1;
                    play_sound("plasma_shot");
                    emit_event("plasma_fired");
                }
            }
        "#;
        let report = compiled.hot_reload(src_v2).expect("hot reload");
        assert!(
            report.compile_us < 100_000,
            "hot reload exceeded 100 ms: {} us",
            report.compile_us
        );
        assert_ne!(report.prev_hash, report.new_hash);
        // Live var `ammo` must still be 2.0, NOT overwritten by `var ammo = 99;`
        assert_eq!(compiled.vm.vars.get("ammo"), Some(&2.0));

        ctx.actions.clear();
        ctx.events.clear();
        {
            let mut host = LogicContextHost::new(&mut ctx);
            compiled
                .run_trigger(&LogicTrigger::InputAction("Fire".into()), &mut host)
                .expect("run v2");
        }
        assert_eq!(compiled.vm.vars.get("ammo"), Some(&1.0));
        assert_eq!(
            ctx.actions,
            vec![
                LogicAction::PlaySound {
                    preset: "plasma_shot".into()
                },
                LogicAction::EmitEvent("plasma_fired".into()),
            ]
        );

        // Infinite loop must trip fuel guard
        let inf_src = r#"
            on tick {
                let i = 0;
                while i >= 0 {
                    i = i + 1;
                }
            }
        "#;
        let mut inf = CompiledScript::from_source(inf_src).expect("compile inf");
        inf.vm.fuel_limit = 500;
        let mut inf_ctx = LogicContext::default();
        let mut inf_host = LogicContextHost::new(&mut inf_ctx);
        let err = inf.run_trigger(&LogicTrigger::Tick, &mut inf_host).unwrap_err();
        assert_eq!(
            err,
            VmError::FuelExhausted {
                executed: 500,
                limit: 500
            }
        );
    }

    #[test]
    fn custom_native_host_binding_and_logic_graph_compile_bytecode() {
        struct MathHost;
        impl ScriptHost for MathHost {
            fn call_native(
                &mut self,
                name: &str,
                args: &[ScriptValue],
                _vm_vars: &mut HashMap<String, f32>,
            ) -> Result<ScriptValue, String> {
                if name == "add_bonus" && args.len() == 2 {
                    Ok(ScriptValue::Number(args[0].as_f32() + args[1].as_f32()))
                } else {
                    Err(format!("unknown fn {name}"))
                }
            }
        }

        let src = r#"
            fn compute() {
                let res = add_bonus(10, 5.5);
                acc = res;
            }
        "#;
        let bc = ScriptCompiler::compile_source(src).unwrap();
        let mut vm = ScriptVm::new();
        let mut host = MathHost;
        vm.run_named(&bc, "compute", &mut host).unwrap();
        assert!((vm.accumulator - 15.5).abs() < 1e-5);

        let mut g = LogicGraph::new();
        g.add_node(1, LogicNodeKind::OnTick);
        g.add_node(2, LogicNodeKind::EmitEvent("heartbeat".into()));
        g.add_edge(1, 2, None);
        let bc2 = g.compile_bytecode().unwrap();
        let mut ctx = LogicContext::default();
        let mut lhost = LogicContextHost::new(&mut ctx);
        vm.run_trigger(&bc2, &LogicTrigger::Tick, &mut lhost).unwrap();
        assert_eq!(ctx.events, vec!["heartbeat".to_string()]);
    }

    #[test]
    fn one_armed_if_fallthrough_executes_trailing_statements_on_both_arms() {
        let src = r#"
            on tick {
                if acc > 0 {
                    play_sound("a");
                }
                emit_event("always");
            }
        "#;
        let g = LogicGraph::from_script_source(src).expect("from_script_source");

        let mut ctx_true = LogicContext {
            accumulator: 2.0,
            ..Default::default()
        };
        g.execute_event(&LogicTrigger::Tick, &mut ctx_true);
        assert_eq!(
            ctx_true.actions,
            vec![
                LogicAction::PlaySound { preset: "a".into() },
                LogicAction::EmitEvent("always".into()),
            ]
        );
        assert_eq!(ctx_true.events, vec!["always".to_string()]);

        let mut ctx_false = LogicContext {
            accumulator: 0.0,
            ..Default::default()
        };
        g.execute_event(&LogicTrigger::Tick, &mut ctx_false);
        assert_eq!(ctx_false.actions, vec![LogicAction::EmitEvent("always".into())]);
        assert_eq!(ctx_false.events, vec!["always".to_string()]);
    }

    #[test]
    fn ast_to_source_preserves_operator_precedence_roundtrip() {
        let mul_expr = ScriptExpr::Binary {
            op: ScriptBinOp::Mul,
            lhs: Box::new(ScriptExpr::Binary {
                op: ScriptBinOp::Add,
                lhs: Box::new(ScriptExpr::Number(1.0)),
                rhs: Box::new(ScriptExpr::Number(2.0)),
            }),
            rhs: Box::new(ScriptExpr::Number(3.0)),
        };
        let sub_expr = ScriptExpr::Binary {
            op: ScriptBinOp::Sub,
            lhs: Box::new(ScriptExpr::Number(10.0)),
            rhs: Box::new(ScriptExpr::Binary {
                op: ScriptBinOp::Sub,
                lhs: Box::new(ScriptExpr::Number(3.0)),
                rhs: Box::new(ScriptExpr::Number(1.0)),
            }),
        };
        let neg_expr = ScriptExpr::UnaryNeg(Box::new(ScriptExpr::Binary {
            op: ScriptBinOp::Add,
            lhs: Box::new(ScriptExpr::Number(1.0)),
            rhs: Box::new(ScriptExpr::Number(2.0)),
        }));
        let not_expr = ScriptExpr::UnaryNot(Box::new(ScriptExpr::Binary {
            op: ScriptBinOp::Eq,
            lhs: Box::new(ScriptExpr::Number(1.0)),
            rhs: Box::new(ScriptExpr::Number(2.0)),
        }));

        let module = ScriptModule {
            vars: vec![],
            handlers: vec![ScriptHandler {
                trigger: ScriptTrigger::Tick,
                body: vec![
                    ScriptStmt::Let("a".into(), mul_expr),
                    ScriptStmt::Let("b".into(), sub_expr),
                    ScriptStmt::Let("c".into(), neg_expr),
                    ScriptStmt::SetCond(not_expr),
                ],
            }],
        };

        let src = ast_to_source(&module);
        let bc_orig = ScriptCompiler::compile(&module).expect("compile original ast");
        let bc_roundtrip = ScriptCompiler::compile_source(&src).expect("compile formatted source");

        let mut vm1 = ScriptVm::new();
        let mut vm2 = ScriptVm::new();
        let mut ctx1 = LogicContext::default();
        let mut ctx2 = LogicContext::default();
        {
            let mut h1 = LogicContextHost::new(&mut ctx1);
            vm1.run_trigger(&bc_orig, &LogicTrigger::Tick, &mut h1).unwrap();
        }
        {
            let mut h2 = LogicContextHost::new(&mut ctx2);
            vm2.run_trigger(&bc_roundtrip, &LogicTrigger::Tick, &mut h2).unwrap();
        }

        assert_eq!(vm1.vars.get("a"), Some(&9.0));
        assert_eq!(vm2.vars.get("a"), Some(&9.0));
        assert_eq!(vm1.vars.get("b"), Some(&8.0));
        assert_eq!(vm2.vars.get("b"), Some(&8.0));
        assert_eq!(vm1.vars.get("c"), Some(&-3.0));
        assert_eq!(vm2.vars.get("c"), Some(&-3.0));
        assert!(vm1.condition);
        assert!(vm2.condition);
    }

    #[test]
    fn ast_to_logic_graph_handles_acc_const_and_module_vars_without_begin_play() {
        let g_const = LogicGraph::from_script_source(
            r#"
            on tick {
                acc = 42;
                if acc > 10 {
                    emit_event("ok");
                }
            }
            "#,
        )
        .expect("from_script_source acc = 42");
        let mut ctx_const = LogicContext::default();
        g_const.execute_event(&LogicTrigger::Tick, &mut ctx_const);
        assert_eq!(ctx_const.events, vec!["ok".to_string()]);
        assert!((ctx_const.accumulator - 42.0).abs() < 1e-5);

        let g_vars = LogicGraph::from_script_source(
            r#"
            var ammo = 7;
            on tick {
                acc = ammo;
                if acc == 7 {
                    emit_event("has_ammo");
                }
            }
            "#,
        )
        .expect("from_script_source var ammo = 7");
        let mut ctx_vars = LogicContext::default();
        g_vars.execute_event(&LogicTrigger::Tick, &mut ctx_vars);
        assert_eq!(ctx_vars.events, vec!["has_ammo".to_string()]);
        assert_eq!(ctx_vars.vars.get("ammo"), Some(&7.0));

        // Mutating ammo between ticks must NOT be overwritten by default_vars on subsequent ticks
        ctx_vars.events.clear();
        ctx_vars.vars.insert("ammo".into(), 3.0);
        g_vars.execute_event(&LogicTrigger::Tick, &mut ctx_vars);
        assert!(ctx_vars.events.is_empty());
        assert_eq!(ctx_vars.vars.get("ammo"), Some(&3.0));
        assert!((ctx_vars.accumulator - 3.0).abs() < 1e-5);
    }

    #[test]
    fn parser_rejects_excessive_nesting_and_too_many_call_args() {
        // 1. Deeply nested parentheses
        let parens = format!(
            "on tick {{ let x = {}1{}; }}",
            "(".repeat(300),
            ")".repeat(300)
        );
        assert!(parse_script_source(&parens).is_err());

        // 2. Deeply nested unary operators
        let unaries = format!("on tick {{ let x = {}1; }}", "-".repeat(300));
        assert!(parse_script_source(&unaries).is_err());

        // 3. Deeply nested blocks
        let blocks = format!(
            "on tick {{ {} let x = 1; {} }}",
            "{ ".repeat(300),
            " }".repeat(300)
        );
        assert!(parse_script_source(&blocks).is_err());

        // 4. Deeply chained else-if
        let mut else_if = String::from("on tick { if false { let x = 0; }");
        for _ in 0..300 {
            else_if.push_str(" else if false { let x = 1; }");
        }
        else_if.push_str(" }");
        assert!(parse_script_source(&else_if).is_err());

        // 5. 256-arg call rejected by parser and direct AST compiler
        let args_256 = vec!["1"; 256].join(", ");
        let call_256 = format!("on tick {{ foo({args_256}); }}");
        assert!(parse_script_source(&call_256).is_err());

        let ast_256 = ScriptModule {
            vars: vec![],
            handlers: vec![ScriptHandler {
                trigger: ScriptTrigger::Tick,
                body: vec![ScriptStmt::ExprStmt(ScriptExpr::Call {
                    name: "foo".into(),
                    args: vec![ScriptExpr::Number(1.0); 256],
                })],
            }],
        };
        assert!(ScriptCompiler::compile(&ast_256).is_err());

        // 6. 255-arg call compiles cleanly with OpCode::CallNative(_, 255)
        let args_255 = vec!["1"; 255].join(", ");
        let call_255 = format!("on tick {{ foo({args_255}); }}");
        let bc = ScriptCompiler::compile_source(&call_255).expect("255 args should compile");
        assert!(bc
            .code
            .iter()
            .any(|op| matches!(op, OpCode::CallNative(_, 255))));
    }

    #[test]
    fn parser_and_compiler_allow_100_level_nesting_and_reject_excessive_ast_depth() {
        // 1. 100-level parenthesized expression parses, compiles, and evaluates to 1.0
        let parens_100 = format!(
            "on tick {{ acc = {}1{}; }}",
            "(".repeat(100),
            ")".repeat(100)
        );
        let mut compiled_parens = CompiledScript::from_source(&parens_100)
            .expect("100-level parenthesized expression should parse and compile");
        let mut ctx = LogicContext::default();
        {
            let mut host = LogicContextHost::new(&mut ctx);
            compiled_parens
                .run_trigger(&LogicTrigger::Tick, &mut host)
                .expect("100-level parens bytecode should execute");
        }
        assert!((compiled_parens.vm.accumulator - 1.0).abs() < 1e-6);

        // 2. 100-level nested calls parse and compile cleanly
        let calls_100 = format!(
            "on tick {{ let x = {}1{}; }}",
            "f(".repeat(100),
            ")".repeat(100)
        );
        ScriptCompiler::compile_source(&calls_100)
            .expect("100-level nested calls should parse and compile");

        // 3. 100-level unary --/!!, if, else-if, and while parse and compile cleanly
        let neg_100 = format!("on tick {{ let x = {}y; }}", "-".repeat(100));
        ScriptCompiler::compile_source(&neg_100).expect("100-level unary '-' should compile");

        let not_100 = format!("on tick {{ let x = {}true; }}", "!".repeat(100));
        ScriptCompiler::compile_source(&not_100).expect("100-level unary '!' should compile");

        let if_100 = format!(
            "on tick {{ {} let x = 1; {} }}",
            "if true { ".repeat(100),
            " }".repeat(100)
        );
        ScriptCompiler::compile_source(&if_100).expect("100-level nested if should compile");

        let mut else_if_100 = String::from("on tick { if false { let x = 0; }");
        for _ in 0..99 {
            else_if_100.push_str(" else if false { let x = 1; }");
        }
        else_if_100.push_str(" }");
        ScriptCompiler::compile_source(&else_if_100).expect("100-level else-if should compile");

        let while_100 = format!(
            "on tick {{ {} let x = 1; {} }}",
            "while false { ".repeat(100),
            " }".repeat(100)
        );
        ScriptCompiler::compile_source(&while_100).expect("100-level nested while should compile");

        // 4. 150-level and 200-level nesting across all constructs cleanly return Err
        for depth in [150usize, 200] {
            let deep_parens = format!(
                "on tick {{ let x = {}1{}; }}",
                "(".repeat(depth),
                ")".repeat(depth)
            );
            assert!(parse_script_source(&deep_parens).is_err());

            let deep_calls = format!(
                "on tick {{ let x = {}1{}; }}",
                "f(".repeat(depth),
                ")".repeat(depth)
            );
            assert!(parse_script_source(&deep_calls).is_err());

            let deep_neg = format!("on tick {{ let x = {}y; }}", "-".repeat(depth));
            assert!(parse_script_source(&deep_neg).is_err());

            let deep_not = format!("on tick {{ let x = {}true; }}", "!".repeat(depth));
            assert!(parse_script_source(&deep_not).is_err());

            let deep_if = format!(
                "on tick {{ {} let x = 1; {} }}",
                "if true { ".repeat(depth),
                " }".repeat(depth)
            );
            assert!(parse_script_source(&deep_if).is_err());

            let mut deep_else_if = String::from("on tick { if false { let x = 0; }");
            for _ in 0..depth {
                deep_else_if.push_str(" else if false { let x = 1; }");
            }
            deep_else_if.push_str(" }");
            assert!(parse_script_source(&deep_else_if).is_err());

            let deep_while = format!(
                "on tick {{ {} let x = 1; {} }}",
                "while false { ".repeat(depth),
                " }".repeat(depth)
            );
            assert!(parse_script_source(&deep_while).is_err());
        }

        // 5. Directly constructed deeply nested ScriptModule ASTs return Err without stack overflow
        let mut deep_expr = ScriptExpr::Number(1.0);
        for _ in 0..200 {
            deep_expr = ScriptExpr::UnaryNeg(Box::new(deep_expr));
        }
        let deep_expr_ast = ScriptModule {
            vars: vec![],
            handlers: vec![ScriptHandler {
                trigger: ScriptTrigger::Tick,
                body: vec![ScriptStmt::ExprStmt(deep_expr)],
            }],
        };
        assert!(ScriptCompiler::compile(&deep_expr_ast).is_err());

        let mut deep_call = ScriptExpr::Number(1.0);
        for _ in 0..200 {
            deep_call = ScriptExpr::Call {
                name: "f".into(),
                args: vec![deep_call],
            };
        }
        let deep_call_ast = ScriptModule {
            vars: vec![],
            handlers: vec![ScriptHandler {
                trigger: ScriptTrigger::Tick,
                body: vec![ScriptStmt::ExprStmt(deep_call)],
            }],
        };
        assert!(ScriptCompiler::compile(&deep_call_ast).is_err());

        let mut deep_stmt = ScriptStmt::ExprStmt(ScriptExpr::Number(1.0));
        for _ in 0..200 {
            deep_stmt = ScriptStmt::If {
                cond: ScriptExpr::Bool(true),
                then_body: vec![deep_stmt],
                else_body: vec![],
            };
        }
        let deep_stmt_ast = ScriptModule {
            vars: vec![],
            handlers: vec![ScriptHandler {
                trigger: ScriptTrigger::Tick,
                body: vec![deep_stmt],
            }],
        };
        assert!(ScriptCompiler::compile(&deep_stmt_ast).is_err());
    }
}

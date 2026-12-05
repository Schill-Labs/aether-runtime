//! Pure-Rust USDA (OpenUSD ASCII text) lexer and recursive-descent parser.

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::layer::{
    AssetRef, AttrSpec, Interpolation, Layer, ListOp, PrimSpec, PropertySpec, RelSpec, Specifier,
    SubLayer, UpAxis, Value,
};
use crate::UsdError;

/// Parse a USDA text buffer into a [`Layer`].
pub fn parse_usda(text: &str, source_path: Option<PathBuf>) -> Result<Layer, UsdError> {
    let trimmed = text.trim_start_matches('\u{feff}');
    // Verify `#usda` header (allowing leading blank lines or comments).
    let mut saw_header = false;
    for line in trimmed.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if t.starts_with("#usda") {
            saw_header = true;
        }
        break;
    }
    if !saw_header {
        return Err(UsdError::NotUsd(
            "missing '#usda' header in text USD layer".to_string(),
        ));
    }

    let tokens = tokenize(trimmed)?;
    let source_dir = source_path
        .as_ref()
        .and_then(|p| p.parent())
        .map(PathBuf::from);
    let mut parser = Parser {
        tokens,
        pos: 0,
        source_dir,
    };
    parser.parse_layer(source_path)
}

#[derive(Clone, Debug, PartialEq)]
enum TokKind {
    Ident(String),
    Str(String),
    Asset(String),
    Path(String),
    Int(i64),
    Float(f64),
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Eq,
    Comma,
    Semi,
    Colon,
    Dot,
}

#[derive(Clone, Debug)]
struct Token {
    kind: TokKind,
    line: usize,
}

fn tokenize(src: &str) -> Result<Vec<Token>, UsdError> {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut line = 1usize;
    let mut out = Vec::new();

    while i < len {
        let b = bytes[i];
        // Whitespace
        if b.is_ascii_whitespace() {
            if b == b'\n' {
                line += 1;
            }
            i += 1;
            continue;
        }
        // Line comment `# ...`
        if b == b'#' {
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // Block comment `/* ... */`
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i += 2;
            let mut closed = false;
            while i + 1 < len {
                if bytes[i] == b'\n' {
                    line += 1;
                }
                if bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    i += 2;
                    closed = true;
                    break;
                }
                i += 1;
            }
            if !closed {
                return Err(UsdError::Parse {
                    line,
                    message: "unterminated block comment".into(),
                });
            }
            continue;
        }

        // Single-char punctuation
        let punct = match b {
            b'(' => Some(TokKind::LParen),
            b')' => Some(TokKind::RParen),
            b'{' => Some(TokKind::LBrace),
            b'}' => Some(TokKind::RBrace),
            b'[' => Some(TokKind::LBracket),
            b']' => Some(TokKind::RBracket),
            b'=' => Some(TokKind::Eq),
            b',' => Some(TokKind::Comma),
            b';' => Some(TokKind::Semi),
            b':' => Some(TokKind::Colon),
            _ => None,
        };
        if let Some(kind) = punct {
            out.push(Token { kind, line });
            i += 1;
            continue;
        }

        // Dot (unless leading decimal number like `.5`)
        if b == b'.' && !(i + 1 < len && bytes[i + 1].is_ascii_digit()) {
            out.push(Token {
                kind: TokKind::Dot,
                line,
            });
            i += 1;
            continue;
        }

        // Quoted strings: `"""..."""`, `'''...'''`, `"..."`, `'...'`
        if b == b'"' || b == b'\'' {
            let quote = b;
            let start_line = line;
            let triple = i + 2 < len && bytes[i + 1] == quote && bytes[i + 2] == quote;
            i += if triple { 3 } else { 1 };
            let mut s = String::new();
            let mut closed = false;
            while i < len {
                let c = bytes[i];
                if triple {
                    if c == quote && i + 2 < len && bytes[i + 1] == quote && bytes[i + 2] == quote {
                        i += 3;
                        closed = true;
                        break;
                    }
                } else if c == quote {
                    i += 1;
                    closed = true;
                    break;
                }
                if c == b'\\' && i + 1 < len {
                    i += 1;
                    match bytes[i] {
                        b'n' => s.push('\n'),
                        b'r' => s.push('\r'),
                        b't' => s.push('\t'),
                        b'\\' => s.push('\\'),
                        b'"' => s.push('"'),
                        b'\'' => s.push('\''),
                        b'x' if i + 2 < len => {
                            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                                if let Ok(v) = u8::from_str_radix(hex, 16) {
                                    s.push(v as char);
                                    i += 2;
                                }
                            }
                        }
                        other => s.push(other as char),
                    }
                    i += 1;
                } else {
                    if c == b'\n' {
                        line += 1;
                    }
                    // Preserve UTF-8 characters intact.
                    let ch = src[i..].chars().next().unwrap();
                    s.push(ch);
                    i += ch.len_utf8();
                }
            }
            if !closed {
                return Err(UsdError::Parse {
                    line: start_line,
                    message: "unterminated string literal".into(),
                });
            }
            out.push(Token {
                kind: TokKind::Str(s),
                line: start_line,
            });
            continue;
        }

        // Asset paths: `@@@...@@@` or `@...@`
        if b == b'@' {
            let start_line = line;
            let triple = i + 2 < len && bytes[i + 1] == b'@' && bytes[i + 2] == b'@';
            i += if triple { 3 } else { 1 };
            let start = i;
            let mut closed = false;
            while i < len {
                if bytes[i] == b'\n' {
                    line += 1;
                }
                if triple {
                    if bytes[i] == b'@'
                        && i + 2 < len
                        && bytes[i + 1] == b'@'
                        && bytes[i + 2] == b'@'
                    {
                        let s = src[start..i].to_string();
                        i += 3;
                        out.push(Token {
                            kind: TokKind::Asset(s),
                            line: start_line,
                        });
                        closed = true;
                        break;
                    }
                } else if bytes[i] == b'@' {
                    let s = src[start..i].to_string();
                    i += 1;
                    out.push(Token {
                        kind: TokKind::Asset(s),
                        line: start_line,
                    });
                    closed = true;
                    break;
                }
                i += 1;
            }
            if !closed {
                return Err(UsdError::Parse {
                    line: start_line,
                    message: "unterminated asset path '@...@'".into(),
                });
            }
            continue;
        }

        // SdfPath: `<...>`
        if b == b'<' {
            let start_line = line;
            i += 1;
            let start = i;
            let mut closed = false;
            while i < len {
                if bytes[i] == b'>' {
                    let s = src[start..i].to_string();
                    i += 1;
                    out.push(Token {
                        kind: TokKind::Path(s),
                        line: start_line,
                    });
                    closed = true;
                    break;
                }
                if bytes[i] == b'\n' {
                    line += 1;
                }
                i += 1;
            }
            if !closed {
                return Err(UsdError::Parse {
                    line: start_line,
                    message: "unterminated Sdf path '<...>'".into(),
                });
            }
            continue;
        }

        // Numbers (including `-1`, `+1`, `.5`, `-inf`, `inf`, `nan`, `1e-5`)
        if b.is_ascii_digit()
            || ((b == b'-' || b == b'+')
                && i + 1 < len
                && (bytes[i + 1].is_ascii_digit()
                    || bytes[i + 1] == b'.'
                    || src[i + 1..].starts_with("inf")
                    || src[i + 1..].starts_with("nan")))
            || (b == b'.' && i + 1 < len && bytes[i + 1].is_ascii_digit())
        {
            let start = i;
            if b == b'-' || b == b'+' {
                i += 1;
            }
            if src[i..].starts_with("inf")
                && !src[i + 3..]
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                i += 3;
                let sign = if bytes[start] == b'-' { -1.0 } else { 1.0 };
                out.push(Token {
                    kind: TokKind::Float(sign * f64::INFINITY),
                    line,
                });
                continue;
            }
            if src[i..].starts_with("nan")
                && !src[i + 3..]
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                i += 3;
                out.push(Token {
                    kind: TokKind::Float(f64::NAN),
                    line,
                });
                continue;
            }
            let mut is_float = false;
            while i < len && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if i < len && bytes[i] == b'.' {
                is_float = true;
                i += 1;
                while i < len && bytes[i].is_ascii_digit() {
                    i += 1;
                }
            }
            if i < len && (bytes[i] == b'e' || bytes[i] == b'E') {
                is_float = true;
                i += 1;
                if i < len && (bytes[i] == b'+' || bytes[i] == b'-') {
                    i += 1;
                }
                while i < len && bytes[i].is_ascii_digit() {
                    i += 1;
                }
            }
            let raw = &src[start..i];
            let kind = if is_float {
                let v = raw.parse::<f64>().map_err(|_| UsdError::Parse {
                    line,
                    message: format!("invalid float literal '{raw}'"),
                })?;
                TokKind::Float(v)
            } else if let Ok(v) = raw.parse::<i64>() {
                TokKind::Int(v)
            } else {
                let v = raw.parse::<f64>().map_err(|_| UsdError::Parse {
                    line,
                    message: format!("invalid numeric literal '{raw}'"),
                })?;
                TokKind::Float(v)
            };
            out.push(Token { kind, line });
            continue;
        }

        // Identifiers (and `inf` / `nan` literals)
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            i += 1;
            while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let word = &src[start..i];
            let kind = match word {
                "inf" => TokKind::Float(f64::INFINITY),
                "nan" => TokKind::Float(f64::NAN),
                _ => TokKind::Ident(word.to_string()),
            };
            out.push(Token { kind, line });
            continue;
        }

        return Err(UsdError::Parse {
            line,
            message: format!("unexpected character '{}' in USDA", b as char),
        });
    }

    Ok(out)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ListOpKind {
    Explicit,
    Prepend,
    Append,
    Add,
    Delete,
    Reorder,
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    source_dir: Option<PathBuf>,
}

impl Parser {
    fn peek(&self) -> Option<&TokKind> {
        self.tokens.get(self.pos).map(|t| &t.kind)
    }

    fn peek_at(&self, offset: usize) -> Option<&TokKind> {
        self.tokens.get(self.pos + offset).map(|t| &t.kind)
    }

    fn line(&self) -> usize {
        self.tokens
            .get(self.pos)
            .or_else(|| self.tokens.last())
            .map_or(1, |t| t.line)
    }

    fn next(&mut self) -> Option<Token> {
        if self.pos < self.tokens.len() {
            let tok = self.tokens[self.pos].clone();
            self.pos += 1;
            Some(tok)
        } else {
            None
        }
    }

    fn eat(&mut self, expected: &TokKind) -> bool {
        if self.peek() == Some(expected) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, expected: &TokKind, label: &str) -> Result<(), UsdError> {
        if self.eat(expected) {
            Ok(())
        } else {
            Err(UsdError::Parse {
                line: self.line(),
                message: format!("expected {label}, got {:?}", self.peek()),
            })
        }
    }

    fn expect_ident(&mut self) -> Result<String, UsdError> {
        match self.next() {
            Some(Token {
                kind: TokKind::Ident(s),
                ..
            }) => Ok(s),
            other => Err(UsdError::Parse {
                line: other.as_ref().map_or(self.line(), |t| t.line),
                message: format!("expected identifier, got {:?}", other.map(|t| t.kind)),
            }),
        }
    }

    fn expect_string(&mut self) -> Result<String, UsdError> {
        match self.next() {
            Some(Token {
                kind: TokKind::Str(s),
                ..
            }) => Ok(s),
            other => Err(UsdError::Parse {
                line: other.as_ref().map_or(self.line(), |t| t.line),
                message: format!("expected string literal, got {:?}", other.map(|t| t.kind)),
            }),
        }
    }

    fn eat_ident(&mut self, name: &str) -> bool {
        if matches!(self.peek(), Some(TokKind::Ident(s)) if s == name) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn eat_list_op(&mut self) -> Option<ListOpKind> {
        let kind = match self.peek() {
            Some(TokKind::Ident(s)) => match s.as_str() {
                "prepend" => ListOpKind::Prepend,
                "append" => ListOpKind::Append,
                "add" => ListOpKind::Add,
                "delete" => ListOpKind::Delete,
                "reorder" => ListOpKind::Reorder,
                _ => return None,
            },
            _ => return None,
        };
        self.pos += 1;
        Some(kind)
    }

    /// Parse a namespaced identifier like `primvars:st:indices` or `xformOp:translate:pivot`.
    fn parse_namespaced_ident(&mut self) -> Result<String, UsdError> {
        let mut name = self.expect_ident()?;
        while self.eat(&TokKind::Colon) {
            name.push(':');
            match self.next() {
                Some(Token {
                    kind: TokKind::Ident(seg),
                    ..
                }) => name.push_str(&seg),
                Some(Token {
                    kind: TokKind::Int(n),
                    ..
                }) => name.push_str(&n.to_string()),
                other => {
                    return Err(UsdError::Parse {
                        line: other.as_ref().map_or(self.line(), |t| t.line),
                        message: format!(
                            "expected identifier segment after ':', got {:?}",
                            other.map(|t| t.kind)
                        ),
                    });
                }
            }
        }
        Ok(name)
    }

    fn parse_layer(&mut self, source_path: Option<PathBuf>) -> Result<Layer, UsdError> {
        let mut layer = Layer {
            source_path,
            ..Layer::default()
        };

        // Optional layer metadata block `(...)`.
        if self.eat(&TokKind::LParen) {
            self.parse_layer_metadata(&mut layer)?;
        }

        // Top-level prim specs.
        while self.peek().is_some() {
            // Skip stray semicolons.
            if self.eat(&TokKind::Semi) {
                continue;
            }
            let prim = self.parse_prim()?;
            layer.root_prims.push(prim);
        }

        Ok(layer)
    }

    fn parse_layer_metadata(&mut self, layer: &mut Layer) -> Result<(), UsdError> {
        while let Some(tok) = self.peek() {
            if tok == &TokKind::RParen {
                self.pos += 1;
                return Ok(());
            }
            if tok == &TokKind::Semi || tok == &TokKind::Comma {
                self.pos += 1;
                continue;
            }
            // Bare doc string at start of metadata block: `( "doc string" ... )`
            if matches!(tok, TokKind::Str(_)) {
                self.pos += 1;
                continue;
            }
            let _list_op = self.eat_list_op();
            let key = self.parse_namespaced_ident()?;
            self.expect(&TokKind::Eq, "'=' in layer metadata")?;
            match key.as_str() {
                "upAxis" => {
                    let v = self.parse_generic_value()?;
                    if let Some(s) = v.as_str() {
                        layer.up_axis = UpAxis::parse(s);
                    }
                }
                "metersPerUnit" => {
                    let v = self.parse_generic_value()?;
                    if let Some(m) = v.as_f64() {
                        if m.is_finite() && m > 0.0 {
                            layer.meters_per_unit = Some(m);
                        }
                    }
                }
                "defaultPrim" => {
                    let v = self.parse_generic_value()?;
                    if let Some(s) = v.as_str() {
                        layer.default_prim = Some(s.to_string());
                    }
                }
                "startTimeCode" => {
                    let v = self.parse_generic_value()?;
                    layer.start_time_code = v.as_f64();
                }
                "endTimeCode" => {
                    let v = self.parse_generic_value()?;
                    layer.end_time_code = v.as_f64();
                }
                "timeCodesPerSecond" => {
                    let v = self.parse_generic_value()?;
                    layer.time_codes_per_second = v.as_f64();
                }
                "framesPerSecond" => {
                    let v = self.parse_generic_value()?;
                    layer.frames_per_second = v.as_f64();
                }
                "subLayers" => {
                    layer.sub_layers = self.parse_sublayers()?;
                }
                _ => {
                    let _ = self.parse_generic_value()?;
                }
            }
        }
        Err(UsdError::Parse {
            line: self.line(),
            message: "unterminated layer metadata '('".into(),
        })
    }

    fn parse_sublayers(&mut self) -> Result<Vec<SubLayer>, UsdError> {
        let mut out = Vec::new();
        self.expect(&TokKind::LBracket, "'[' for subLayers")?;
        while let Some(tok) = self.peek() {
            if tok == &TokKind::RBracket {
                self.pos += 1;
                return Ok(out);
            }
            if tok == &TokKind::Comma {
                self.pos += 1;
                continue;
            }
            match self.next() {
                Some(Token {
                    kind: TokKind::Asset(path),
                    ..
                }) => {
                    let (offset, scale) = self.eat_layer_offset()?;
                    out.push(SubLayer {
                        asset_path: path,
                        offset,
                        scale,
                    });
                }
                other => {
                    return Err(UsdError::Parse {
                        line: other.as_ref().map_or(self.line(), |t| t.line),
                        message: format!(
                            "expected @asset@ in subLayers, got {:?}",
                            other.map(|t| t.kind)
                        ),
                    });
                }
            }
        }
        Err(UsdError::Parse {
            line: self.line(),
            message: "unterminated subLayers '['".into(),
        })
    }

    /// Optional layer offset `(offset = ..., scale = ...)` after an `@asset@` in subLayers/references/payloads.
    fn eat_layer_offset(&mut self) -> Result<(f64, f64), UsdError> {
        let mut offset = 0.0;
        let mut scale = 1.0;
        if !self.eat(&TokKind::LParen) {
            return Ok((offset, scale));
        }
        while let Some(tok) = self.peek() {
            if tok == &TokKind::RParen {
                self.pos += 1;
                return Ok((offset, scale));
            }
            if tok == &TokKind::Semi || tok == &TokKind::Comma {
                self.pos += 1;
                continue;
            }
            let key = self.parse_namespaced_ident()?;
            self.expect(&TokKind::Eq, "'=' in layer offset")?;
            let val = self.parse_generic_value()?;
            match key.as_str() {
                "offset" => {
                    if let Some(v) = val.as_f64() {
                        offset = v;
                    }
                }
                "scale" => {
                    if let Some(v) = val.as_f64() {
                        scale = v;
                    }
                }
                _ => {}
            }
        }
        Err(UsdError::Parse {
            line: self.line(),
            message: "unterminated layer offset '('".into(),
        })
    }

    fn parse_prim(&mut self) -> Result<PrimSpec, UsdError> {
        let spec_kw = self.expect_ident()?;
        let specifier = match spec_kw.as_str() {
            "def" => Specifier::Def,
            "over" => Specifier::Over,
            "class" => Specifier::Class,
            other => {
                return Err(UsdError::Parse {
                    line: self.line(),
                    message: format!("expected 'def', 'over', or 'class', got '{other}'"),
                });
            }
        };

        // Optional prim type name (`def Mesh "Cube"` vs `def "Cube"`).
        let type_name = if matches!(self.peek(), Some(TokKind::Ident(_))) {
            Some(self.expect_ident()?)
        } else {
            None
        };

        let name = self.expect_string()?;
        let mut prim = PrimSpec::new(specifier, type_name, name);
        prim.source_dir = self.source_dir.clone();

        if self.eat(&TokKind::LParen) {
            self.parse_prim_metadata(&mut prim)?;
        }

        self.expect(&TokKind::LBrace, "'{' starting prim body")?;
        self.parse_prim_body(&mut prim)?;
        Ok(prim)
    }

    fn parse_prim_metadata(&mut self, prim: &mut PrimSpec) -> Result<(), UsdError> {
        while let Some(tok) = self.peek() {
            if tok == &TokKind::RParen {
                self.pos += 1;
                return Ok(());
            }
            if tok == &TokKind::Semi || tok == &TokKind::Comma {
                self.pos += 1;
                continue;
            }
            // Bare doc string inside prim metadata.
            if matches!(tok, TokKind::Str(_)) {
                self.pos += 1;
                continue;
            }
            let op_kind = self.eat_list_op().unwrap_or(ListOpKind::Explicit);
            let key = self.parse_namespaced_ident()?;
            self.expect(&TokKind::Eq, "'=' in prim metadata")?;
            match key.as_str() {
                "active" => {
                    let v = self.parse_generic_value()?;
                    prim.active = v.as_bool();
                }
                "kind" => {
                    let v = self.parse_generic_value()?;
                    prim.kind = v.as_str().map(str::to_string);
                }
                "references" => {
                    let items = self.parse_asset_ref_list()?;
                    apply_list_op(&mut prim.references, op_kind, items);
                }
                "payload" | "payloads" => {
                    let items = self.parse_asset_ref_list()?;
                    apply_list_op(&mut prim.payloads, op_kind, items);
                }
                "inherits" => {
                    let items = self.parse_path_list()?;
                    apply_list_op(&mut prim.inherits, op_kind, items);
                }
                "specializes" => {
                    let items = self.parse_path_list()?;
                    apply_list_op(&mut prim.specializes, op_kind, items);
                }
                "variants" => {
                    let dict = self.parse_dictionary()?;
                    for (k, v) in dict {
                        if let Some(sel) = v.as_str() {
                            prim.variant_selections.insert(k, sel.to_string());
                        }
                    }
                }
                _ => {
                    let _ = self.parse_generic_value()?;
                }
            }
        }
        Err(UsdError::Parse {
            line: self.line(),
            message: "unterminated prim metadata '('".into(),
        })
    }

    fn parse_asset_ref_list(&mut self) -> Result<Option<Vec<AssetRef>>, UsdError> {
        if self.eat_ident("None") {
            return Ok(Some(Vec::new()));
        }
        if self.eat(&TokKind::LBracket) {
            let mut items = Vec::new();
            while let Some(tok) = self.peek() {
                if tok == &TokKind::RBracket {
                    self.pos += 1;
                    return Ok(Some(items));
                }
                if tok == &TokKind::Comma {
                    self.pos += 1;
                    continue;
                }
                items.push(self.parse_single_asset_ref()?);
            }
            return Err(UsdError::Parse {
                line: self.line(),
                message: "unterminated reference/payload '['".into(),
            });
        }
        Ok(Some(vec![self.parse_single_asset_ref()?]))
    }

    fn parse_single_asset_ref(&mut self) -> Result<AssetRef, UsdError> {
        let mut asset_path = String::new();
        let mut prim_path = None;
        match self.peek() {
            Some(TokKind::Asset(_)) => {
                if let Some(Token {
                    kind: TokKind::Asset(a),
                    ..
                }) = self.next()
                {
                    asset_path = a;
                }
                if let Some(TokKind::Path(_)) = self.peek() {
                    if let Some(Token {
                        kind: TokKind::Path(p),
                        ..
                    }) = self.next()
                    {
                        prim_path = Some(p);
                    }
                }
            }
            Some(TokKind::Path(_)) => {
                if let Some(Token {
                    kind: TokKind::Path(p),
                    ..
                }) = self.next()
                {
                    prim_path = Some(p);
                }
            }
            other => {
                return Err(UsdError::Parse {
                    line: self.line(),
                    message: format!("expected @asset@ or </prim> reference, got {other:?}"),
                });
            }
        }
        let _ = self.eat_layer_offset()?;
        Ok(AssetRef {
            asset_path,
            prim_path,
            source_dir: self.source_dir.clone(),
        })
    }

    fn parse_path_list(&mut self) -> Result<Option<Vec<String>>, UsdError> {
        if self.eat_ident("None") {
            return Ok(Some(Vec::new()));
        }
        if self.eat(&TokKind::LBracket) {
            let mut items = Vec::new();
            while let Some(tok) = self.peek() {
                if tok == &TokKind::RBracket {
                    self.pos += 1;
                    return Ok(Some(items));
                }
                if tok == &TokKind::Comma {
                    self.pos += 1;
                    continue;
                }
                match self.next() {
                    Some(Token {
                        kind: TokKind::Path(p),
                        ..
                    }) => items.push(p),
                    other => {
                        return Err(UsdError::Parse {
                            line: other.as_ref().map_or(self.line(), |t| t.line),
                            message: format!(
                                "expected <path> in path list, got {:?}",
                                other.map(|t| t.kind)
                            ),
                        });
                    }
                }
            }
            return Err(UsdError::Parse {
                line: self.line(),
                message: "unterminated path list '['".into(),
            });
        }
        match self.next() {
            Some(Token {
                kind: TokKind::Path(p),
                ..
            }) => Ok(Some(vec![p])),
            other => Err(UsdError::Parse {
                line: other.as_ref().map_or(self.line(), |t| t.line),
                message: format!("expected <path>, got {:?}", other.map(|t| t.kind)),
            }),
        }
    }

    fn parse_prim_body(&mut self, prim: &mut PrimSpec) -> Result<(), UsdError> {
        while let Some(tok) = self.peek() {
            if tok == &TokKind::RBrace {
                self.pos += 1;
                return Ok(());
            }
            if tok == &TokKind::Semi {
                self.pos += 1;
                continue;
            }
            // Nested child prim: `def`, `over`, `class`.
            if matches!(
                tok,
                TokKind::Ident(s) if matches!(s.as_str(), "def" | "over" | "class")
            ) {
                let child = self.parse_prim()?;
                // Merge duplicate child prim declarations inside the same prim body if any.
                if let Some(existing) = prim.child_mut(&child.name) {
                    merge_same_layer_prim(existing, child);
                } else {
                    prim.children.push(child);
                }
                continue;
            }

            // `variantSet "name" = { "sel" { ... } }`
            if matches!(tok, TokKind::Ident(s) if s == "variantSet") {
                self.parse_variant_set(prim)?;
                continue;
            }

            // Property declaration (attribute or relationship).
            self.parse_property(prim)?;
        }
        Err(UsdError::Parse {
            line: self.line(),
            message: format!("unterminated prim body '{{' for '{}'", prim.name),
        })
    }

    fn parse_variant_set(&mut self, prim: &mut PrimSpec) -> Result<(), UsdError> {
        self.expect_ident()?; // "variantSet"
        let set_name = self.expect_string()?;
        self.expect(&TokKind::Eq, "'=' in variantSet")?;
        self.expect(&TokKind::LBrace, "'{' in variantSet")?;
        let variants = prim.variant_sets.entry(set_name).or_default();
        while let Some(tok) = self.peek() {
            if tok == &TokKind::RBrace {
                self.pos += 1;
                return Ok(());
            }
            if tok == &TokKind::Semi {
                self.pos += 1;
                continue;
            }
            let variant_name = self.expect_string()?;
            let mut vprim = PrimSpec::new(Specifier::Over, None, variant_name.clone());
            vprim.source_dir = self.source_dir.clone();
            if self.eat(&TokKind::LParen) {
                self.parse_prim_metadata(&mut vprim)?;
            }
            self.expect(&TokKind::LBrace, "'{' starting variant body")?;
            self.parse_prim_body(&mut vprim)?;
            variants.insert(variant_name, vprim);
        }
        Err(UsdError::Parse {
            line: self.line(),
            message: "unterminated variantSet '{'".into(),
        })
    }

    fn parse_property(&mut self, prim: &mut PrimSpec) -> Result<(), UsdError> {
        let mut custom = false;
        let mut uniform = false;
        let mut list_op: Option<ListOpKind> = None;

        // Modifiers can appear in order like `custom prepend rel ...`, `prepend rel ...`,
        // `custom uniform token ...`, `uniform float ...`, `prepend color3f inputs:x.connect = ...`.
        loop {
            if self.eat_ident("custom") {
                custom = true;
            } else if self.eat_ident("uniform") {
                uniform = true;
            } else if let Some(op) = self.eat_list_op() {
                list_op = Some(op);
            } else {
                break;
            }
        }

        // Relationship: `rel name [= targets] [(metadata)]`
        if self.eat_ident("rel") {
            let name = self.parse_namespaced_ident()?;
            let mut targets_items = None;
            if self.eat(&TokKind::Eq) {
                targets_items = self.parse_path_list()?;
            }
            if self.eat(&TokKind::LParen) {
                self.skip_paren_block()?;
            }
            let entry = prim.properties.entry(name.clone()).or_insert_with(|| {
                PropertySpec::Relationship(RelSpec {
                    name,
                    custom,
                    targets: ListOp::default(),
                })
            });
            if let PropertySpec::Relationship(rel) = entry {
                rel.custom |= custom;
                if targets_items.is_some() {
                    apply_list_op(
                        &mut rel.targets,
                        list_op.unwrap_or(ListOpKind::Explicit),
                        targets_items,
                    );
                }
            }
            return Ok(());
        }

        // Attribute: `<type>[[]] <name>[.<suffix>] [= <rhs>] [(metadata)]`
        let mut type_name = self.expect_ident()?;
        if self.peek() == Some(&TokKind::LBracket) && self.peek_at(1) == Some(&TokKind::RBracket) {
            self.pos += 2;
            type_name.push_str("[]");
        }
        let name = self.parse_namespaced_ident()?;

        let mut suffix: Option<String> = None;
        if self.eat(&TokKind::Dot) {
            suffix = Some(self.expect_ident()?);
        }

        let mut parsed_default: Option<Value> = None;
        let mut value_blocked = false;
        let mut parsed_samples: Option<Vec<(f64, Value)>> = None;
        let mut parsed_conns: Option<Vec<String>> = None;

        if self.eat(&TokKind::Eq) {
            match suffix.as_deref() {
                Some("connect") => {
                    parsed_conns = self.parse_path_list()?;
                }
                Some("timeSamples") => {
                    parsed_samples = Some(self.parse_time_samples(&type_name)?);
                }
                Some(_) => {
                    // `.spline` or other future attribute suffixes: parse and skip cleanly.
                    let _ = self.parse_generic_value()?;
                }
                None => {
                    let val = self.parse_typed_value(&type_name)?;
                    if matches!(val, Value::Block) {
                        value_blocked = true;
                    } else {
                        parsed_default = Some(val);
                    }
                }
            }
        }

        let mut interpolation = None;
        let mut element_size = None;
        if self.eat(&TokKind::LParen) {
            self.parse_attr_metadata(&mut interpolation, &mut element_size)?;
        }

        let entry = prim.properties.entry(name.clone()).or_insert_with(|| {
            PropertySpec::Attribute(Box::new(AttrSpec {
                type_name: type_name.clone(),
                name,
                uniform,
                custom,
                source_dir: self.source_dir.clone(),
                ..AttrSpec::default()
            }))
        });
        if let PropertySpec::Attribute(attr) = entry {
            if attr.type_name.is_empty() {
                attr.type_name = type_name;
            }
            attr.uniform |= uniform;
            attr.custom |= custom;
            if value_blocked {
                attr.value_blocked = true;
                attr.default_value = None;
            } else if let Some(val) = parsed_default {
                attr.value_blocked = false;
                attr.default_value = Some(val);
                attr.source_dir = self.source_dir.clone();
            }
            if let Some(samples) = parsed_samples {
                attr.time_samples = samples;
                attr.source_dir = self.source_dir.clone();
            }
            if parsed_conns.is_some() {
                apply_list_op(
                    &mut attr.connections,
                    list_op.unwrap_or(ListOpKind::Explicit),
                    parsed_conns,
                );
            }
            if let Some(interp) = interpolation {
                attr.interpolation = Some(interp);
            }
            if let Some(es) = element_size {
                attr.element_size = Some(es);
            }
        }
        Ok(())
    }

    fn parse_attr_metadata(
        &mut self,
        interpolation: &mut Option<Interpolation>,
        element_size: &mut Option<usize>,
    ) -> Result<(), UsdError> {
        while let Some(tok) = self.peek() {
            if tok == &TokKind::RParen {
                self.pos += 1;
                return Ok(());
            }
            if tok == &TokKind::Semi || tok == &TokKind::Comma {
                self.pos += 1;
                continue;
            }
            if matches!(tok, TokKind::Str(_)) {
                self.pos += 1;
                continue;
            }
            let _op = self.eat_list_op();
            let key = self.parse_namespaced_ident()?;
            self.expect(&TokKind::Eq, "'=' in attribute metadata")?;
            let val = self.parse_generic_value()?;
            match key.as_str() {
                "interpolation" => {
                    if let Some(s) = val.as_str() {
                        *interpolation = Interpolation::parse(s);
                    }
                }
                "elementSize" => {
                    if let Some(n) = val.as_i64() {
                        if n > 0 {
                            *element_size = Some(n as usize);
                        }
                    }
                }
                _ => {}
            }
        }
        Err(UsdError::Parse {
            line: self.line(),
            message: "unterminated attribute metadata '('".into(),
        })
    }

    fn skip_paren_block(&mut self) -> Result<(), UsdError> {
        let mut depth = 1usize;
        while let Some(tok) = self.next() {
            match tok.kind {
                TokKind::LParen => depth += 1,
                TokKind::RParen => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(());
                    }
                }
                _ => {}
            }
        }
        Err(UsdError::Parse {
            line: self.line(),
            message: "unterminated '(' metadata block".into(),
        })
    }

    fn parse_time_samples(&mut self, type_name: &str) -> Result<Vec<(f64, Value)>, UsdError> {
        self.expect(&TokKind::LBrace, "'{' for timeSamples")?;
        let mut samples: Vec<(f64, Value)> = Vec::new();
        while let Some(tok) = self.peek() {
            if tok == &TokKind::RBrace {
                self.pos += 1;
                samples.sort_by(|a, b| a.0.total_cmp(&b.0));
                return Ok(samples);
            }
            if tok == &TokKind::Comma || tok == &TokKind::Semi {
                self.pos += 1;
                continue;
            }
            let time = self.parse_number()?;
            self.expect(&TokKind::Colon, "':' after timeSample time code")?;
            let val = self.parse_typed_value(type_name)?;
            if !matches!(val, Value::Block) {
                samples.push((time, val));
            }
        }
        Err(UsdError::Parse {
            line: self.line(),
            message: "unterminated timeSamples '{'".into(),
        })
    }

    fn parse_typed_value(&mut self, type_name: &str) -> Result<Value, UsdError> {
        if self.eat_ident("None") {
            return Ok(Value::Block);
        }
        if let Some(elem_type) = type_name.strip_suffix("[]") {
            return self.parse_typed_array(elem_type);
        }
        match type_name {
            "bool" => self.parse_bool(),
            "uchar" | "int" | "uint" | "int64" | "uint64" => Ok(Value::Int(self.parse_i64()?)),
            "half" | "float" | "double" | "timecode" => Ok(Value::Float(self.parse_number()?)),
            "string" | "token" => Ok(Value::String(self.expect_string()?)),
            "asset" => match self.next() {
                Some(Token {
                    kind: TokKind::Asset(a),
                    ..
                }) => Ok(Value::AssetPath(a)),
                Some(Token {
                    kind: TokKind::Str(s),
                    ..
                }) => Ok(Value::AssetPath(s)),
                other => Err(UsdError::Parse {
                    line: other.as_ref().map_or(self.line(), |t| t.line),
                    message: format!("expected @asset@, got {:?}", other.map(|t| t.kind)),
                }),
            },
            "float2" | "double2" | "half2" | "int2" | "texCoord2f" | "texCoord2d"
            | "texCoord2h" => Ok(Value::Vec2(self.parse_vec2()?)),
            "float3" | "double3" | "half3" | "int3" | "point3f" | "point3d" | "point3h"
            | "normal3f" | "normal3d" | "normal3h" | "vector3f" | "vector3d" | "vector3h"
            | "color3f" | "color3d" | "color3h" | "texCoord3f" | "texCoord3d" | "texCoord3h" => {
                Ok(Value::Vec3(self.parse_vec3()?))
            }
            "quatf" | "quatd" | "quath" => Ok(Value::Quat(self.parse_vec4()?)),
            "float4" | "double4" | "half4" | "int4" | "color4f" | "color4d" | "color4h" => {
                Ok(Value::Vec4(self.parse_vec4()?))
            }
            "matrix4d" => Ok(Value::Matrix4(self.parse_matrix4()?)),
            _ => self.parse_generic_value(),
        }
    }

    fn parse_typed_array(&mut self, elem_type: &str) -> Result<Value, UsdError> {
        self.expect(&TokKind::LBracket, "'[' starting array")?;
        match elem_type {
            "bool" => {
                let mut out = Vec::new();
                self.read_array_items(|p| {
                    if let Value::Bool(b) = p.parse_bool()? {
                        out.push(b);
                    }
                    Ok(())
                })?;
                Ok(Value::BoolArray(out))
            }
            "uchar" | "int" | "uint" => {
                let mut out = Vec::new();
                self.read_array_items(|p| {
                    out.push(p.parse_i64()? as i32);
                    Ok(())
                })?;
                Ok(Value::IntArray(out))
            }
            "int64" | "uint64" => {
                let mut out = Vec::new();
                self.read_array_items(|p| {
                    out.push(p.parse_i64()?);
                    Ok(())
                })?;
                Ok(Value::Int64Array(out))
            }
            "half" | "float" => {
                let mut out = Vec::new();
                self.read_array_items(|p| {
                    out.push(p.parse_number()? as f32);
                    Ok(())
                })?;
                Ok(Value::FloatArray(out))
            }
            "double" | "timecode" => {
                let mut out = Vec::new();
                self.read_array_items(|p| {
                    out.push(p.parse_number()?);
                    Ok(())
                })?;
                Ok(Value::DoubleArray(out))
            }
            "string" | "token" => {
                let mut out = Vec::new();
                self.read_array_items(|p| {
                    out.push(p.expect_string()?);
                    Ok(())
                })?;
                Ok(Value::StringArray(out))
            }
            "asset" => {
                let mut out = Vec::new();
                self.read_array_items(|p| {
                    match p.next() {
                        Some(Token {
                            kind: TokKind::Asset(a),
                            ..
                        }) => out.push(a),
                        Some(Token {
                            kind: TokKind::Str(s),
                            ..
                        }) => out.push(s),
                        other => {
                            return Err(UsdError::Parse {
                                line: other.as_ref().map_or(p.line(), |t| t.line),
                                message: format!(
                                    "expected @asset@ in asset[], got {:?}",
                                    other.map(|t| t.kind)
                                ),
                            });
                        }
                    }
                    Ok(())
                })?;
                Ok(Value::AssetPathArray(out))
            }
            "float2" | "double2" | "half2" | "int2" | "texCoord2f" | "texCoord2d"
            | "texCoord2h" => {
                let mut out = Vec::new();
                self.read_array_items(|p| {
                    let v = p.parse_vec2()?;
                    out.push([v[0] as f32, v[1] as f32]);
                    Ok(())
                })?;
                Ok(Value::Vec2Array(out))
            }
            "float3" | "double3" | "half3" | "int3" | "point3f" | "point3d" | "point3h"
            | "normal3f" | "normal3d" | "normal3h" | "vector3f" | "vector3d" | "vector3h"
            | "color3f" | "color3d" | "color3h" | "texCoord3f" | "texCoord3d" | "texCoord3h" => {
                let mut out = Vec::new();
                self.read_array_items(|p| {
                    let v = p.parse_vec3()?;
                    out.push([v[0] as f32, v[1] as f32, v[2] as f32]);
                    Ok(())
                })?;
                Ok(Value::Vec3Array(out))
            }
            "quatf" | "quatd" | "quath" => {
                let mut out = Vec::new();
                self.read_array_items(|p| {
                    let v = p.parse_vec4()?;
                    out.push([v[0] as f32, v[1] as f32, v[2] as f32, v[3] as f32]);
                    Ok(())
                })?;
                Ok(Value::QuatArray(out))
            }
            "float4" | "double4" | "half4" | "int4" | "color4f" | "color4d" | "color4h" => {
                let mut out = Vec::new();
                self.read_array_items(|p| {
                    let v = p.parse_vec4()?;
                    out.push([v[0] as f32, v[1] as f32, v[2] as f32, v[3] as f32]);
                    Ok(())
                })?;
                Ok(Value::Vec4Array(out))
            }
            "matrix4d" => {
                let mut out = Vec::new();
                self.read_array_items(|p| {
                    out.push(p.parse_matrix4()?);
                    Ok(())
                })?;
                Ok(Value::Matrix4Array(out))
            }
            _ => {
                // Unknown array element type: consume elements cleanly.
                self.read_array_items(|p| {
                    let _ = p.parse_generic_value()?;
                    Ok(())
                })?;
                Ok(Value::Block)
            }
        }
    }

    fn read_array_items<F>(&mut self, mut read_one: F) -> Result<(), UsdError>
    where
        F: FnMut(&mut Self) -> Result<(), UsdError>,
    {
        while let Some(tok) = self.peek() {
            if tok == &TokKind::RBracket {
                self.pos += 1;
                return Ok(());
            }
            if tok == &TokKind::Comma {
                self.pos += 1;
                continue;
            }
            read_one(self)?;
            let _ = self.eat(&TokKind::Comma);
        }
        Err(UsdError::Parse {
            line: self.line(),
            message: "unterminated array '['".into(),
        })
    }

    fn parse_bool(&mut self) -> Result<Value, UsdError> {
        match self.next() {
            Some(Token {
                kind: TokKind::Ident(s),
                line,
            }) => match s.as_str() {
                "true" => Ok(Value::Bool(true)),
                "false" => Ok(Value::Bool(false)),
                other => Err(UsdError::Parse {
                    line,
                    message: format!("expected bool, got '{other}'"),
                }),
            },
            Some(Token {
                kind: TokKind::Int(i),
                ..
            }) => Ok(Value::Bool(i != 0)),
            other => Err(UsdError::Parse {
                line: other.as_ref().map_or(self.line(), |t| t.line),
                message: format!("expected bool, got {:?}", other.map(|t| t.kind)),
            }),
        }
    }

    fn parse_i64(&mut self) -> Result<i64, UsdError> {
        match self.next() {
            Some(Token {
                kind: TokKind::Int(i),
                ..
            }) => Ok(i),
            Some(Token {
                kind: TokKind::Float(f),
                ..
            }) => Ok(f as i64),
            other => Err(UsdError::Parse {
                line: other.as_ref().map_or(self.line(), |t| t.line),
                message: format!("expected integer, got {:?}", other.map(|t| t.kind)),
            }),
        }
    }

    fn parse_number(&mut self) -> Result<f64, UsdError> {
        match self.next() {
            Some(Token {
                kind: TokKind::Float(f),
                ..
            }) => Ok(f),
            Some(Token {
                kind: TokKind::Int(i),
                ..
            }) => Ok(i as f64),
            other => Err(UsdError::Parse {
                line: other.as_ref().map_or(self.line(), |t| t.line),
                message: format!("expected number, got {:?}", other.map(|t| t.kind)),
            }),
        }
    }

    fn parse_vec2(&mut self) -> Result<[f64; 2], UsdError> {
        self.expect(&TokKind::LParen, "'(' starting vec2")?;
        let a = self.parse_number()?;
        self.expect(&TokKind::Comma, "',' in vec2")?;
        let b = self.parse_number()?;
        let _ = self.eat(&TokKind::Comma);
        self.expect(&TokKind::RParen, "')' closing vec2")?;
        Ok([a, b])
    }

    fn parse_vec3(&mut self) -> Result<[f64; 3], UsdError> {
        self.expect(&TokKind::LParen, "'(' starting vec3")?;
        let a = self.parse_number()?;
        self.expect(&TokKind::Comma, "',' in vec3")?;
        let b = self.parse_number()?;
        self.expect(&TokKind::Comma, "',' in vec3")?;
        let c = self.parse_number()?;
        let _ = self.eat(&TokKind::Comma);
        self.expect(&TokKind::RParen, "')' closing vec3")?;
        Ok([a, b, c])
    }

    fn parse_vec4(&mut self) -> Result<[f64; 4], UsdError> {
        self.expect(&TokKind::LParen, "'(' starting vec4/quat")?;
        let a = self.parse_number()?;
        self.expect(&TokKind::Comma, "',' in vec4")?;
        let b = self.parse_number()?;
        self.expect(&TokKind::Comma, "',' in vec4")?;
        let c = self.parse_number()?;
        self.expect(&TokKind::Comma, "',' in vec4")?;
        let d = self.parse_number()?;
        let _ = self.eat(&TokKind::Comma);
        self.expect(&TokKind::RParen, "')' closing vec4/quat")?;
        Ok([a, b, c, d])
    }

    fn parse_matrix4(&mut self) -> Result<[[f64; 4]; 4], UsdError> {
        self.expect(&TokKind::LParen, "'(' starting matrix4d")?;
        let r0 = self.parse_vec4()?;
        self.expect(&TokKind::Comma, "',' in matrix4d")?;
        let r1 = self.parse_vec4()?;
        self.expect(&TokKind::Comma, "',' in matrix4d")?;
        let r2 = self.parse_vec4()?;
        self.expect(&TokKind::Comma, "',' in matrix4d")?;
        let r3 = self.parse_vec4()?;
        let _ = self.eat(&TokKind::Comma);
        self.expect(&TokKind::RParen, "')' closing matrix4d")?;
        Ok([r0, r1, r2, r3])
    }

    fn parse_dictionary(&mut self) -> Result<BTreeMap<String, Value>, UsdError> {
        self.expect(&TokKind::LBrace, "'{' starting dictionary")?;
        let mut map = BTreeMap::new();
        while let Some(tok) = self.peek() {
            if tok == &TokKind::RBrace {
                self.pos += 1;
                return Ok(map);
            }
            if tok == &TokKind::Semi || tok == &TokKind::Comma {
                self.pos += 1;
                continue;
            }
            // Dictionary entry: `<type>[[]] <key> = <val>` or `dictionary <key> = { ... }`
            let mut ty = self.expect_ident()?;
            if self.peek() == Some(&TokKind::LBracket)
                && self.peek_at(1) == Some(&TokKind::RBracket)
            {
                self.pos += 2;
                ty.push_str("[]");
            }
            let key = match self.peek() {
                Some(TokKind::Str(_)) => self.expect_string()?,
                _ => self.parse_namespaced_ident()?,
            };
            self.expect(&TokKind::Eq, "'=' in dictionary entry")?;
            let val = if ty == "dictionary" {
                Value::Dict(self.parse_dictionary()?)
            } else {
                self.parse_typed_value(&ty)?
            };
            map.insert(key, val);
        }
        Err(UsdError::Parse {
            line: self.line(),
            message: "unterminated dictionary '{'".into(),
        })
    }

    /// Parse an untyped metadata or fallback value cleanly (scalars, tuples, arrays, dicts, paths, assets).
    fn parse_generic_value(&mut self) -> Result<Value, UsdError> {
        match self.peek() {
            Some(TokKind::Ident(s)) if s == "None" => {
                self.pos += 1;
                Ok(Value::Block)
            }
            Some(TokKind::Ident(s)) if s == "true" => {
                self.pos += 1;
                Ok(Value::Bool(true))
            }
            Some(TokKind::Ident(s)) if s == "false" => {
                self.pos += 1;
                Ok(Value::Bool(false))
            }
            Some(TokKind::Ident(_)) => {
                let s = self.parse_namespaced_ident()?;
                Ok(Value::String(s))
            }
            Some(TokKind::Int(_)) => Ok(Value::Int(self.parse_i64()?)),
            Some(TokKind::Float(_)) => Ok(Value::Float(self.parse_number()?)),
            Some(TokKind::Str(_)) => Ok(Value::String(self.expect_string()?)),
            Some(TokKind::Asset(_)) => {
                let Some(Token {
                    kind: TokKind::Asset(a),
                    ..
                }) = self.next()
                else {
                    unreachable!()
                };
                // Consume optional trailing `<primPath>` or `(offset = ...)` if present.
                if matches!(self.peek(), Some(TokKind::Path(_))) {
                    self.pos += 1;
                }
                let _ = self.eat_layer_offset()?;
                Ok(Value::AssetPath(a))
            }
            Some(TokKind::Path(_)) => {
                let Some(Token {
                    kind: TokKind::Path(p),
                    ..
                }) = self.next()
                else {
                    unreachable!()
                };
                Ok(Value::String(p))
            }
            Some(TokKind::LBrace) => Ok(Value::Dict(self.parse_dictionary()?)),
            Some(TokKind::LParen) => {
                self.pos += 1;
                let mut items = Vec::new();
                while let Some(tok) = self.peek() {
                    if tok == &TokKind::RParen {
                        self.pos += 1;
                        break;
                    }
                    if tok == &TokKind::Comma {
                        self.pos += 1;
                        continue;
                    }
                    items.push(self.parse_generic_value()?);
                }
                match items.len() {
                    2 => {
                        if let (Some(a), Some(b)) = (items[0].as_f64(), items[1].as_f64()) {
                            return Ok(Value::Vec2([a, b]));
                        }
                    }
                    3 => {
                        if let (Some(a), Some(b), Some(c)) =
                            (items[0].as_f64(), items[1].as_f64(), items[2].as_f64())
                        {
                            return Ok(Value::Vec3([a, b, c]));
                        }
                    }
                    4 => {
                        if let (Some(a), Some(b), Some(c), Some(d)) = (
                            items[0].as_f64(),
                            items[1].as_f64(),
                            items[2].as_f64(),
                            items[3].as_f64(),
                        ) {
                            return Ok(Value::Vec4([a, b, c, d]));
                        }
                        if let (
                            Value::Vec4(r0),
                            Value::Vec4(r1),
                            Value::Vec4(r2),
                            Value::Vec4(r3),
                        ) = (&items[0], &items[1], &items[2], &items[3])
                        {
                            return Ok(Value::Matrix4([*r0, *r1, *r2, *r3]));
                        }
                    }
                    _ => {}
                }
                Ok(Value::Block)
            }
            Some(TokKind::LBracket) => {
                self.pos += 1;
                let mut strings = Vec::new();
                let mut all_strings = true;
                while let Some(tok) = self.peek() {
                    if tok == &TokKind::RBracket {
                        self.pos += 1;
                        break;
                    }
                    if tok == &TokKind::Comma {
                        self.pos += 1;
                        continue;
                    }
                    let v = self.parse_generic_value()?;
                    if let Some(s) = v.as_str() {
                        strings.push(s.to_string());
                    } else {
                        all_strings = false;
                    }
                }
                if all_strings {
                    Ok(Value::StringArray(strings))
                } else {
                    Ok(Value::Block)
                }
            }
            other => Err(UsdError::Parse {
                line: self.line(),
                message: format!("unexpected token in value: {other:?}"),
            }),
        }
    }
}

fn apply_list_op<T: Clone + PartialEq>(
    target: &mut ListOp<T>,
    kind: ListOpKind,
    items: Option<Vec<T>>,
) {
    let Some(items) = items else { return };
    match kind {
        ListOpKind::Explicit => target.explicit = Some(items),
        ListOpKind::Prepend => target.prepended.extend(items),
        ListOpKind::Append => target.appended.extend(items),
        ListOpKind::Add => target.added.extend(items),
        ListOpKind::Delete => target.deleted.extend(items),
        ListOpKind::Reorder => target.ordered = items,
    }
}

fn merge_same_layer_prim(dst: &mut PrimSpec, src: PrimSpec) {
    if dst.specifier == Specifier::Over && src.specifier == Specifier::Def {
        dst.specifier = Specifier::Def;
    }
    if dst.type_name.is_none() {
        dst.type_name = src.type_name;
    }
    if src.active.is_some() {
        dst.active = src.active;
    }
    for (k, v) in src.properties {
        dst.properties.insert(k, v);
    }
    for child in src.children {
        if let Some(existing) = dst.child_mut(&child.name) {
            merge_same_layer_prim(existing, child);
        } else {
            dst.children.push(child);
        }
    }
}

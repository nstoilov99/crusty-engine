//! RON text as a tree that borrows from it. It keeps what `ron::Value` loses: the
//! names of choices, how a number is written, and where everything stands.

use std::borrow::Cow;
use std::collections::HashSet;
use std::fmt;

/// A part of a text.
#[derive(Debug, Clone, PartialEq)]
pub struct Node<'a> {
    /// As it is written.
    pub text: &'a str,
    /// Where it starts in the whole text, in bytes.
    pub at: usize,
    pub is: Is<'a>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Is<'a> {
    /// A number, not read yet: how wide it is, only the reader knows.
    Number,
    Text(Cow<'a, str>),
    /// `Linear`, also `true` and `None`.
    Name(&'a str),
    /// `(a: 1)`, `Ball(radius: 1.0)`, and a map whose keys are all texts.
    Fields {
        name: Option<&'a str>,
        fields: Vec<(Cow<'a, str>, Node<'a>)>,
    },
    /// `(1, 2)`, `[1, 2]`, `Some(1)` and `()`.
    Items {
        name: Option<&'a str>,
        items: Vec<Node<'a>>,
    },
    /// A character, or a map with other keys. Nothing here is written so.
    Other,
}

/// What is wrong with a text, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextError {
    /// Both from 1.
    pub line: usize,
    pub column: usize,
    pub message: String,
}

impl TextError {
    pub fn new(text: &str, at: usize, message: impl Into<String>) -> Self {
        let before = &text.as_bytes()[..at.min(text.len())];
        let line_start = before
            .iter()
            .rposition(|&b| b == b'\n')
            .map_or(0, |i| i + 1);
        let is_start = |b: &&u8| **b & 0xC0 != 0x80;
        Self {
            line: before.iter().filter(|&&b| b == b'\n').count() + 1,
            column: before[line_start..].iter().filter(is_start).count() + 1,
            message: message.into(),
        }
    }
}

impl fmt::Display for TextError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            line,
            column,
            message,
        } = self;
        write!(f, "line {line}, column {column}: {message}")
    }
}

impl std::error::Error for TextError {}

/// Deeper than any file is, and well before the stack ends.
const DEEPEST: usize = 128;

impl<'a> Node<'a> {
    /// The one value that `text` holds.
    pub fn parse(text: &'a str) -> Result<Self, TextError> {
        let mut parser = Parser {
            text,
            at: 0,
            depth: 0,
        };
        let node = parser.file();
        node.map_err(|message| TextError::new(text, parser.at, message))
    }

    /// The value of a field. `None` too if this has no fields.
    pub fn field(&self, name: &str) -> Option<&Node<'a>> {
        let Is::Fields { fields, .. } = &self.is else {
            return None;
        };
        fields
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, node)| node)
    }

    /// Gives this a field with a text, in place of the one that it has.
    pub fn set_text(&mut self, name: &'static str, text: impl Into<Cow<'a, str>>) {
        let (at, whole, text) = (self.at, self.text, text.into());
        let Is::Fields { fields, .. } = &mut self.is else {
            return;
        };
        let is = Is::Text(text);
        match fields.iter_mut().find(|(key, _)| key == name) {
            Some((_, node)) => node.is = is,
            None => fields.push((
                name.into(),
                Node {
                    text: whole,
                    at,
                    is,
                },
            )),
        }
    }

    /// Without the `Some(…)` around it.
    pub fn unwrapped(&self) -> &Node<'a> {
        match &self.is {
            Is::Items {
                name: Some("Some"),
                items,
            } if items.len() == 1 => &items[0],
            _ => self,
        }
    }

    pub fn as_text(&self) -> Option<&str> {
        match &self.is {
            Is::Text(text) => Some(text),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self.is {
            Is::Name("true") => Some(true),
            Is::Name("false") => Some(false),
            _ => None,
        }
    }

    /// `None` for one that is written out and too big for it.
    pub fn as_f32(&self) -> Option<f32> {
        match self.is {
            Is::Name("inf") => Some(f32::INFINITY),
            Is::Name("NaN") => Some(f32::NAN),
            Is::Number => match self.text.trim_start_matches(['+', '-']) {
                "NaN" => Some(f32::NAN),
                "inf" => self.text.parse().ok(),
                // `1_000` and `0xff` are no numbers for `f32`.
                _ => match self.as_int() {
                    Some(whole) => Some(whole as f32),
                    None => self.text.parse().ok().filter(|size: &f32| size.is_finite()),
                },
            },
            _ => None,
        }
    }

    pub fn as_int(&self) -> Option<i128> {
        let Is::Number = self.is else {
            return None;
        };
        let (minus, digits) = match self.text.as_bytes()[0] {
            b'-' => (true, &self.text[1..]),
            b'+' => (false, &self.text[1..]),
            _ => (false, self.text),
        };
        let (base, digits) = match digits.get(..2) {
            Some("0x") => (16, &digits[2..]),
            Some("0o") => (8, &digits[2..]),
            Some("0b") => (2, &digits[2..]),
            _ => (10, digits),
        };
        if digits.starts_with(['_', '+', '-']) {
            return None;
        }
        let digits: Cow<str> = match digits.contains('_') {
            true => digits.replace('_', "").into(),
            false => digits.into(),
        };
        let size = i128::from_str_radix(&digits, base).ok()?;
        Some(if minus { -size } else { size })
    }
}

fn is_based(number: &str) -> bool {
    matches!(number.get(..2), Some("0x" | "0o" | "0b"))
}

/// The one with this number. `from_str_radix` alone also reads a plus.
fn character(hex: &str) -> Option<char> {
    let is_hex = hex.bytes().all(|c| c.is_ascii_hexdigit());
    char::from_u32(u32::from_str_radix(hex, 16).ok().filter(|_| is_hex)?)
}

/// Whether `key` is in `fields`, to which it is added next. `seen` is for many.
fn is_twice(fields: &[(Cow<str>, Node)], seen: &mut HashSet<String>, key: &str) -> bool {
    if fields.len() < 32 {
        return fields.iter().any(|(other, _)| other == key);
    }
    if seen.is_empty() {
        seen.extend(fields.iter().map(|(key, _)| key.to_string()));
    }
    !seen.insert(key.into())
}

struct Parser<'a> {
    text: &'a str,
    at: usize,
    depth: usize,
}

type Parsed<T> = Result<T, String>;

fn starts_name(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_'
}

fn in_name(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// `r#a-b` may have these too.
fn in_raw_name(c: u8) -> bool {
    in_name(c) || matches!(c, b'.' | b'+' | b'-')
}

/// Whether it can be written without quotes, as `r#a-b` at least.
pub(crate) fn is_name(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(in_raw_name)
}

pub(crate) fn is_plain_name(name: &str) -> bool {
    name.bytes().next().is_some_and(starts_name) && name.bytes().all(in_name)
}

impl<'a> Parser<'a> {
    fn file(&mut self) -> Parsed<Node<'a>> {
        self.skip_space()?;
        while self.peek() == Some(b'#') {
            self.extensions()?;
        }
        let node = self.value()?;
        self.skip_space()?;
        match self.peek() {
            None => Ok(node),
            Some(_) => Err("something follows the value".into()),
        }
    }

    /// `#![enable(implicit_some)]`. A value is taken with and without its `Some`
    /// anyway, so nothing depends on it.
    fn extensions(&mut self) -> Parsed<()> {
        for part in ["#", "!", "[", "enable", "("] {
            self.expect(part)?;
        }
        while self.peek() != Some(b')') {
            match self.name()? {
                "implicit_some" | "unwrap_newtypes" | "unwrap_variant_newtypes" => {}
                other => return Err(format!("the extension '{other}' is unknown")),
            }
            self.skip_space()?;
            if self.peek() != Some(b')') {
                self.expect(",")?;
            }
        }
        self.expect(")")?;
        self.expect("]")
    }

    fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }

    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    /// `token`, and the space after it.
    fn expect(&mut self, token: &str) -> Parsed<()> {
        if !self.rest().starts_with(token) {
            return Err(match self.rest().chars().next() {
                Some(found) => format!("expected '{token}', found '{found}'"),
                None => format!("expected '{token}', and the text ends"),
            });
        }
        self.at += token.len();
        self.skip_space()
    }

    fn skip_space(&mut self) -> Parsed<()> {
        loop {
            let space = self
                .rest()
                .bytes()
                .take_while(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'));
            self.at += space.count();
            if self.rest().starts_with("//") {
                self.at += self.rest().find('\n').unwrap_or(self.rest().len());
            } else if self.rest().starts_with("/*") {
                self.block_comment()?;
            } else {
                return Ok(());
            }
        }
    }

    fn block_comment(&mut self) -> Parsed<()> {
        let mut depth = 0;
        let bytes = self.text.as_bytes();
        let mut at = self.at;
        while at + 1 < bytes.len() {
            match &bytes[at..at + 2] {
                b"/*" => depth += 1,
                b"*/" => depth -= 1,
                _ => {
                    at += 1;
                    continue;
                }
            }
            at += 2;
            if depth == 0 {
                self.at = at;
                return Ok(());
            }
        }
        Err("the comment does not end".into())
    }

    fn take_while(&mut self, wanted: fn(u8) -> bool) -> &'a str {
        let length = self.rest().bytes().take_while(|&b| wanted(b)).count();
        let taken = &self.rest()[..length];
        self.at += length;
        taken
    }

    fn name(&mut self) -> Parsed<&'a str> {
        let raw = self.rest().starts_with("r#");
        if raw {
            self.at += 2;
        }
        let name = self.take_while(if raw { in_raw_name } else { in_name });
        match name.as_bytes().first() {
            Some(&first) if raw || starts_name(first) => Ok(name),
            _ => Err("expected a name".into()),
        }
    }

    fn value(&mut self) -> Parsed<Node<'a>> {
        self.depth += 1;
        if self.depth > DEEPEST {
            return Err("too many values inside each other".into());
        }
        let at = self.at;
        let is = self.value_at()?;
        self.depth -= 1;
        Ok(Node {
            text: &self.text[at..self.at],
            at,
            is,
        })
    }

    fn value_at(&mut self) -> Parsed<Is<'a>> {
        let rest = self.rest().as_bytes();
        match *rest.first().ok_or("expected a value, and the text ends")? {
            b'"' => self.text(),
            b'r' if self.raw_text_starts() => self.raw_text(),
            b'(' => self.body(None),
            b'[' => {
                self.expect("[")?;
                let items = self.items(b']')?;
                Ok(Is::Items { name: None, items })
            }
            b'{' => self.map(),
            b'\'' => self.character(),
            b'0'..=b'9' | b'.' | b'+' | b'-' => self.number(),
            first if starts_name(first) => {
                let name = self.name()?;
                let after = self.at;
                self.skip_space()?;
                if self.peek() == Some(b'(') {
                    return self.body(Some(name));
                }
                self.at = after;
                Ok(Is::Name(name))
            }
            _ => Err("expected a value".into()),
        }
    }

    fn raw_text_starts(&self) -> bool {
        self.rest()[1..].trim_start_matches('#').starts_with('"')
    }

    fn number(&mut self) -> Parsed<Is<'a>> {
        if self.peek().is_some_and(|b| b == b'+' || b == b'-') {
            self.at += 1;
        }
        // `inf` and `NaN` too; a sign inside is that of an exponent.
        let start = self.at;
        while let Some(b) = self.peek() {
            let digits = &self.text[start..self.at];
            let exponent = digits.ends_with(['e', 'E']) && !is_based(digits);
            match b {
                b'+' | b'-' if exponent => {}
                b'.' => {}
                b if in_name(b) => {}
                _ => break,
            }
            self.at += 1;
        }
        let digits = &self.text[start..self.at];
        let whole = digits.bytes().all(in_name) && digits.starts_with(|c: char| c.is_ascii_digit());
        let is_number = matches!(digits, "inf" | "NaN")
            || (!digits.contains(['_', 'n', 'N']) && digits.parse::<f64>().is_ok())
            || (whole
                && Node {
                    text: digits,
                    at: 0,
                    is: Is::Number,
                }
                .as_int()
                .is_some());
        match is_number {
            true => Ok(Is::Number),
            false => {
                self.at = start;
                Err(format!("'{digits}' is no number"))
            }
        }
    }

    fn character(&mut self) -> Parsed<Is<'a>> {
        self.at += 1;
        match self.rest().chars().next() {
            Some('\\') => {
                self.at += 1;
                self.escape()?;
            }
            Some(c) => self.at += c.len_utf8(),
            None => {}
        }
        match self.peek() {
            Some(b'\'') => {
                self.at += 1;
                Ok(Is::Other)
            }
            _ => Err("the character does not end".into()),
        }
    }

    fn text(&mut self) -> Parsed<Is<'a>> {
        self.at += 1;
        let mut whole = Cow::Borrowed("");
        loop {
            let part = self
                .rest()
                .find(['"', '\\'])
                .ok_or("the text does not end")?;
            let (plain, ends) = (&self.rest()[..part], self.rest().as_bytes()[part] == b'"');
            self.at += part + 1;
            if whole.is_empty() {
                whole = Cow::Borrowed(plain);
            } else {
                whole.to_mut().push_str(plain);
            }
            if ends {
                return Ok(Is::Text(whole));
            }
            let escaped = self.escape()?;
            whole.to_mut().push(escaped);
        }
    }

    /// What follows a `\`.
    fn escape(&mut self) -> Parsed<char> {
        let escape = self.peek().ok_or("the text does not end")?;
        let known = match escape {
            b'\'' => '\'',
            b'"' => '"',
            b'\\' => '\\',
            b'n' => '\n',
            b'r' => '\r',
            b't' => '\t',
            b'0' => '\0',
            b'x' => {
                self.at += 1;
                let code = self.rest().get(..2).and_then(character);
                self.at += 2;
                return code.ok_or("an unknown character after \\x".into());
            }
            b'u' => {
                self.at += 1;
                let hex = self
                    .rest()
                    .strip_prefix('{')
                    .and_then(|rest| rest.split_once('}'));
                let hex = hex.ok_or("expected {…} after \\u")?.0;
                self.at += hex.len() + 2;
                let code = Some(hex).filter(|hex| hex.len() <= 6).and_then(character);
                return code.ok_or("an unknown character after \\u".into());
            }
            _ => return Err("an unknown character after \\".into()),
        };
        self.at += 1;
        Ok(known)
    }

    /// `r"…"` or `r#"…"#`.
    fn raw_text(&mut self) -> Parsed<Is<'a>> {
        let hashes = self.rest()[1..].bytes().take_while(|&b| b == b'#').count();
        let inside = &self.rest()[hashes + 2..];
        let end = format!("\"{}", "#".repeat(hashes));
        let length = inside.find(&end).ok_or("the text does not end")?;
        self.at += hashes + 2 + length + end.len();
        Ok(Is::Text(inside[..length].into()))
    }

    /// What is between round brackets, with the name before them.
    fn body(&mut self, name: Option<&'a str>) -> Parsed<Is<'a>> {
        self.expect("(")?;
        if !self.at_field()? {
            let items = self.items(b')')?;
            return Ok(Is::Items { name, items });
        }
        let mut fields = Vec::new();
        let mut seen = HashSet::new();
        while self.peek() != Some(b')') {
            let at = self.at;
            let field = self.name()?;
            if is_twice(&fields, &mut seen, field) {
                self.at = at;
                return Err(format!("'{field}' is there twice"));
            }
            self.skip_space()?;
            self.expect(":")?;
            fields.push((field.into(), self.value()?));
            self.skip_space()?;
            if self.peek() != Some(b')') {
                self.expect(",")?;
            }
        }
        self.at += 1;
        Ok(Is::Fields { name, fields })
    }

    /// Whether a name and a colon come next.
    fn at_field(&mut self) -> Parsed<bool> {
        let at = self.at;
        let is_field = self.name().is_ok() && {
            self.skip_space()?;
            self.peek() == Some(b':')
        };
        self.at = at;
        Ok(is_field)
    }

    fn items(&mut self, end: u8) -> Parsed<Vec<Node<'a>>> {
        let mut items = Vec::new();
        while self.peek() != Some(end) {
            items.push(self.value()?);
            self.skip_space()?;
            if self.peek() != Some(end) {
                self.expect(",")?;
            }
        }
        self.at += 1;
        Ok(items)
    }

    fn map(&mut self) -> Parsed<Is<'a>> {
        self.expect("{")?;
        let mut fields = Vec::new();
        let mut seen = HashSet::new();
        let mut all_texts = true;
        while self.peek() != Some(b'}') {
            let key = self.value()?;
            self.skip_space()?;
            self.expect(":")?;
            let value = self.value()?;
            match key.is {
                Is::Text(name) => {
                    if is_twice(&fields, &mut seen, &name) {
                        self.at = key.at;
                        return Err(format!("'{name}' is there twice"));
                    }
                    fields.push((name, value));
                }
                _ => all_texts = false,
            }
            self.skip_space()?;
            if self.peek() != Some(b'}') {
                self.expect(",")?;
            }
        }
        self.at += 1;
        Ok(match all_texts {
            true => Is::Fields { name: None, fields },
            false => Is::Other,
        })
    }
}

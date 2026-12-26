//! Text to tree. C#'s surface, minus what the prototype does not need.

use crate::Error;

#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    Ident(String),
    /// Up to 2147483648, which only fits with a `-` before it.
    Int(u32),
    Float(f32),
    /// Literal pieces and, between them, the source of each `{expression}`.
    Str(Vec<StrPart>),
    Sym(&'static str),
    End,
}

fn too_large(number: &str, line: u32) -> Error {
    Error::new(line, format!("{number} is too large for an int"))
}

#[derive(Debug, Clone, PartialEq)]
pub enum StrPart {
    Text(String),
    Expr(String),
}

const SYMBOLS: [&str; 34] = [
    "&&", "||", "==", "!=", "<=", ">=", "+=", "-=", "*=", "/=", "++", "--", "{", "}", "(", ")",
    "[", "]", ";", ",", ".", "=", "<", ">", "+", "-", "*", "/", "%", "!", "?", ":", "&", "|",
];

fn lex(src: &str, first_line: u32) -> Result<Vec<(Tok, u32)>, Error> {
    // Some Windows editors start a file with a byte order mark.
    let s: Vec<char> = src.trim_start_matches('\u{feff}').chars().collect();
    let (mut i, mut line, mut out) = (0, first_line, Vec::new());
    while i < s.len() {
        let c = s[i];
        let rest = |n: usize| s.get(i + n).copied().unwrap_or('\0');
        if c == '\n' {
            line += 1;
            i += 1;
        } else if c.is_whitespace() {
            i += 1;
        } else if c == '/' && rest(1) == '/' {
            while i < s.len() && s[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && rest(1) == '*' {
            let open = line;
            i += 2;
            while i < s.len() && !(s[i] == '*' && s.get(i + 1) == Some(&'/')) {
                line += u32::from(s[i] == '\n');
                i += 1;
            }
            if i >= s.len() {
                return Err(Error::new(open, "this comment is never closed with `*/`"));
            }
            i += 2;
        } else if c.is_ascii_alphabetic() || c == '_' {
            let start = i;
            while i < s.len() && (s[i].is_ascii_alphanumeric() || s[i] == '_') {
                i += 1;
            }
            out.push((Tok::Ident(s[start..i].iter().collect()), line));
        } else if c.is_ascii_digit() {
            let start = i;
            while i < s.len() && s[i].is_ascii_digit() {
                i += 1;
            }
            let mut float = false;
            if s.get(i) == Some(&'.') && s.get(i + 1).is_some_and(char::is_ascii_digit) {
                float = true;
                i += 1;
                while i < s.len() && s[i].is_ascii_digit() {
                    i += 1;
                }
            }
            let text: String = s[start..i].iter().collect();
            if s.get(i) == Some(&'f') {
                float = true;
                i += 1;
            }
            out.push((
                if float {
                    Tok::Float(text.parse().map_err(|_| Error::new(line, "bad number"))?)
                } else {
                    match text.parse() {
                        Ok(v) if v <= i32::MIN.unsigned_abs() => Tok::Int(v),
                        _ => return Err(too_large(&text, line)),
                    }
                },
                line,
            ));
        } else if c == '"' || (c == '$' && rest(1) == '"') {
            let interpolated = c == '$';
            i += if interpolated { 2 } else { 1 };
            let (mut parts, mut text) = (Vec::new(), String::new());
            loop {
                match s.get(i) {
                    None | Some('\n') => {
                        return Err(Error::new(line, "this text is never closed with `\"`"))
                    }
                    Some('"') => break,
                    Some('\\') => {
                        text.push(match s.get(i + 1) {
                            Some('n') => '\n',
                            Some('t') => '\t',
                            Some(c @ ('"' | '\\')) => *c,
                            _ => return Err(Error::new(line, "unknown `\\` escape in text")),
                        });
                        i += 2;
                    }
                    Some(c @ ('{' | '}')) if interpolated && s.get(i + 1) == Some(c) => {
                        text.push(*c);
                        i += 2;
                    }
                    Some('{') if interpolated => {
                        let start = i + 1;
                        while i < s.len() && s[i] != '}' && s[i] != '\n' && s[i] != '"' {
                            i += 1;
                        }
                        if s.get(i) != Some(&'}') {
                            return Err(Error::new(line, "this `{` is never closed with `}`"));
                        }
                        parts.push(StrPart::Text(std::mem::take(&mut text)));
                        parts.push(StrPart::Expr(s[start..i].iter().collect()));
                        i += 1;
                    }
                    Some(c) => {
                        text.push(*c);
                        i += 1;
                    }
                }
            }
            i += 1;
            parts.push(StrPart::Text(text));
            out.push((Tok::Str(parts), line));
        } else {
            let sym = SYMBOLS
                .iter()
                .find(|sym| sym.chars().enumerate().all(|(n, c)| rest(n) == c))
                .ok_or_else(|| Error::new(line, format!("`{c}` means nothing here")))?;
            i += sym.len();
            out.push((Tok::Sym(sym), line));
        }
    }
    out.push((Tok::End, line));
    Ok(out)
}

#[derive(Debug, Clone)]
pub struct Expr {
    pub line: u32,
    pub kind: ExprKind,
}

#[derive(Debug, Clone)]
pub enum ExprKind {
    Int(i32),
    Float(f32),
    Bool(bool),
    None,
    Str(Vec<StrPart>),
    Name(String),
    Member(Box<Expr>, String),
    Call(Box<Expr>, Vec<Expr>),
    Unary(&'static str, Box<Expr>),
    Binary(&'static str, Box<Expr>, Box<Expr>),
    Cast(String, Box<Expr>),
    /// `value is Type name`
    Is(Box<Expr>, String, String),
}

#[derive(Debug, Clone)]
pub struct Stmt {
    pub line: u32,
    pub kind: StmtKind,
}

#[derive(Debug, Clone)]
pub enum StmtKind {
    Block(Vec<Stmt>),
    /// No type means `var`.
    Let(Option<TypeRef>, String, Expr),
    Assign(Expr, &'static str, Expr),
    Expr(Expr),
    If(Expr, Box<Stmt>, Option<Box<Stmt>>),
    /// The last part runs after each turn: the step of a `for`.
    While(Expr, Box<Stmt>, Option<Box<Stmt>>),
    Return(Option<Expr>),
    Break,
    Continue,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TypeRef {
    pub name: String,
    pub optional: bool,
    pub line: u32,
}

#[derive(Debug, Clone)]
pub struct Function {
    pub line: u32,
    /// With their lines.
    pub marks: Vec<(String, u32)>,
    pub ret: TypeRef,
    pub name: String,
    pub params: Vec<(TypeRef, String)>,
    pub body: Vec<Stmt>,
    pub end_line: u32,
}

#[derive(Debug, Clone)]
pub struct FieldDecl {
    pub line: u32,
    /// With their lines.
    pub marks: Vec<(String, u32)>,
    pub ty: TypeRef,
    pub name: String,
    pub default: Option<Expr>,
}

#[derive(Debug, Clone)]
pub struct Component {
    pub line: u32,
    pub name: String,
    pub fields: Vec<FieldDecl>,
    pub methods: Vec<Function>,
}

#[derive(Debug, Default)]
pub struct File {
    pub component: Option<Component>,
    pub functions: Vec<Function>,
}

pub fn parse(src: &str) -> Result<File, Error> {
    let mut p = Parser {
        toks: lex(src, 1)?,
        at: 0,
        depth: 0,
        links: 0,
        in_expr: false,
    };
    let mut file = File::default();
    while p.peek() != &Tok::End {
        let marks = p.marks()?;
        p.no_habit()?;
        if p.is_ident("component") {
            let c = p.component()?;
            if let Some((m, line)) = marks.first() {
                return Err(Error::new(*line, format!("[{m}] cannot mark a component")));
            }
            if file.component.is_some() {
                return Err(Error::new(
                    c.line,
                    "a file holds one component; move this one",
                ));
            }
            file.component = Some(c);
        } else {
            let line = p.line();
            p.eat_ident("public");
            p.no_habit()?;
            let ty = p.type_ref()?;
            let name = p.ident("a name")?;
            if p.peek() != &Tok::Sym("(") {
                return Err(Error::new(
                    line,
                    format!("`{name}` must be inside a component"),
                ));
            }
            file.functions.push(p.function(line, marks, ty, name)?);
        }
    }
    Ok(file)
}

/// The expression inside `{}` of a text.
pub fn parse_expr(src: &str, line: u32) -> Result<Expr, Error> {
    let mut p = Parser {
        toks: lex(src, line)?,
        at: 0,
        depth: 0,
        links: 0,
        in_expr: false,
    };
    let e = p.expr()?;
    match p.peek() {
        Tok::End => Ok(e),
        t => Err(p.unexpected("the end of the expression", &t.clone())),
    }
}

/// Deep enough for people, shallow enough for the stack.
const MAX_DEPTH: u32 = 100;
/// The same for `a + b + c + …`, which grows a tree without recursing here.
/// Counted over a whole expression, or long chains nest in one another.
const MAX_CHAIN: u32 = 200;

/// What to write instead of a word that C# has and Claw does not. These words
/// are not names either, so the hint can come wherever one is found.
pub fn habit(word: &str) -> Option<&'static str> {
    Some(match word {
        "private" | "protected" | "internal" | "static" | "readonly" | "override" | "virtual"
        | "abstract" | "sealed" | "partial" | "const" => "leave it out",
        "switch" | "case" => "use `if` and `else if`",
        "foreach" => "there are no lists yet; count with `for (int i = 0; i < n; i++)`",
        "do" => "use `while (true)` and `break`",
        "try" | "catch" | "throw" => {
            "an error stops only this script, and `Fail(\"why\")` stops it on purpose"
        }
        "class" => "write `component Name { … }`",
        "struct" | "enum" | "interface" => "it comes later",
        "namespace" | "using" => "nothing has to be imported yet",
        "new" => "leave it out, as in `Vec3(1, 2, 3)`",
        "async" | "await" | "yield" => "waiting comes later; add up `dt` in `Update` until then",
        _ => return None,
    })
}

struct Parser {
    toks: Vec<(Tok, u32)>,
    at: usize,
    depth: u32,
    /// Operators, members and calls so far in the outermost expression.
    links: u32,
    in_expr: bool,
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.toks[self.at].0
    }
    fn peek_at(&self, n: usize) -> &Tok {
        &self.toks[(self.at + n).min(self.toks.len() - 1)].0
    }
    fn line(&self) -> u32 {
        self.toks[self.at].1
    }
    fn next(&mut self) -> Tok {
        let t = self.toks[self.at].0.clone();
        self.at = (self.at + 1).min(self.toks.len() - 1);
        t
    }
    fn eat(&mut self, sym: &str) -> bool {
        let hit = matches!(self.peek(), Tok::Sym(s) if *s == sym);
        if hit {
            self.next();
        }
        hit
    }
    fn is_ident(&self, word: &str) -> bool {
        matches!(self.peek(), Tok::Ident(s) if s == word)
    }
    fn eat_ident(&mut self, word: &str) -> bool {
        let hit = self.is_ident(word);
        if hit {
            self.next();
        }
        hit
    }
    fn no_habit(&self) -> Result<(), Error> {
        if let Tok::Ident(word) = self.peek() {
            if let Some(hint) = habit(word) {
                let what = format!("Claw has no `{word}`; {hint}");
                return Err(Error::new(self.line(), what));
            }
        }
        Ok(())
    }
    /// For the end of the file inside a `{` from `line`.
    fn still_open(&self, line: u32) -> Result<(), Error> {
        if self.peek() == &Tok::End {
            return Err(Error::new(line, "this `{` is never closed with `}`"));
        }
        Ok(())
    }
    fn unexpected(&self, wanted: &str, got: &Tok) -> Error {
        if let Tok::Sym(s @ ("++" | "--")) = got {
            let what = format!("`{s}` works only in a line of its own, after the name: `n{s};`");
            return Error::new(self.line(), what);
        }
        let got = match got {
            Tok::Ident(s) => format!("`{s}`"),
            Tok::Sym(s) => format!("`{s}`"),
            Tok::Int(_) | Tok::Float(_) => "a number".into(),
            Tok::Str(_) => "text".into(),
            Tok::End => "the end of the file".into(),
        };
        Error::new(self.line(), format!("expected {wanted}, found {got}"))
    }
    fn expect(&mut self, sym: &str) -> Result<(), Error> {
        if self.eat(sym) {
            return Ok(());
        }
        // A missing `;` belongs to the line it is missing from.
        let mut e = self.unexpected(&format!("`{sym}`"), &self.peek().clone());
        if sym == ";" && self.at > 0 {
            e.line = self.toks[self.at - 1].1;
        }
        Err(e)
    }
    fn ident(&mut self, what: &str) -> Result<String, Error> {
        match self.peek().clone() {
            Tok::Ident(s) => {
                self.next();
                Ok(s)
            }
            t => Err(self.unexpected(what, &t)),
        }
    }
    fn deeper<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T, Error>) -> Result<T, Error> {
        if self.depth >= MAX_DEPTH {
            return Err(Error::new(self.line(), "this is nested too deeply"));
        }
        self.depth += 1;
        let r = f(self);
        self.depth -= 1;
        r
    }

    fn marks(&mut self) -> Result<Vec<(String, u32)>, Error> {
        let mut out = Vec::new();
        while self.eat("[") {
            loop {
                let line = self.line();
                out.push((self.ident("a mark such as Edit or Node")?, line));
                if !self.eat(",") {
                    break;
                }
            }
            self.expect("]")?;
        }
        Ok(out)
    }
    fn type_ref(&mut self) -> Result<TypeRef, Error> {
        let line = self.line();
        let name = self.ident("a type")?;
        let optional = self.eat("?");
        Ok(TypeRef {
            name,
            optional,
            line,
        })
    }

    fn component(&mut self) -> Result<Component, Error> {
        let line = self.line();
        self.next();
        let name = self.ident("the component's name")?;
        let mut c = Component {
            line,
            name,
            fields: Vec::new(),
            methods: Vec::new(),
        };
        let open = self.line();
        self.expect("{")?;
        while !self.eat("}") {
            self.still_open(open)?;
            let marks = self.marks()?;
            let line = self.line();
            self.eat_ident("public");
            self.no_habit()?;
            let ty = self.type_ref()?;
            let name = self.ident("a name")?;
            if self.peek() == &Tok::Sym("(") {
                c.methods.push(self.function(line, marks, ty, name)?);
            } else {
                let default = if self.eat("=") {
                    Some(self.expr()?)
                } else {
                    None
                };
                self.expect(";")?;
                c.fields.push(FieldDecl {
                    line,
                    marks,
                    ty,
                    name,
                    default,
                });
            }
        }
        Ok(c)
    }

    fn function(
        &mut self,
        line: u32,
        marks: Vec<(String, u32)>,
        ret: TypeRef,
        name: String,
    ) -> Result<Function, Error> {
        self.expect("(")?;
        let mut params = Vec::new();
        while !self.eat(")") {
            if !params.is_empty() {
                self.expect(",")?;
            }
            let ty = self.type_ref()?;
            params.push((ty, self.ident("a parameter name")?));
        }
        self.expect("{")?;
        let body = self.block()?;
        let end_line = self.toks[self.at - 1].1;
        Ok(Function {
            line,
            marks,
            ret,
            name,
            params,
            body,
            end_line,
        })
    }

    /// After the `{`, up to and with the `}`.
    fn block(&mut self) -> Result<Vec<Stmt>, Error> {
        let open = self.toks[self.at - 1].1;
        let mut out = Vec::new();
        while !self.eat("}") {
            self.still_open(open)?;
            out.push(self.stmt()?);
        }
        Ok(out)
    }

    fn stmt(&mut self) -> Result<Stmt, Error> {
        self.deeper(Self::stmt_inner)
    }
    fn stmt_inner(&mut self) -> Result<Stmt, Error> {
        let line = self.line();
        let done = |kind| Ok(Stmt { line, kind });
        self.no_habit()?;
        if self.eat("{") {
            return done(StmtKind::Block(self.block()?));
        }
        if self.eat_ident("if") {
            self.expect("(")?;
            let cond = self.expr()?;
            self.expect(")")?;
            let then = Box::new(self.stmt()?);
            let other = if self.eat_ident("else") {
                Some(Box::new(self.stmt()?))
            } else {
                None
            };
            return done(StmtKind::If(cond, then, other));
        }
        if self.eat_ident("while") {
            self.expect("(")?;
            let cond = self.expr()?;
            self.expect(")")?;
            return done(StmtKind::While(cond, Box::new(self.stmt()?), None));
        }
        if self.eat_ident("for") {
            self.expect("(")?;
            let init = self.simple()?;
            self.expect(";")?;
            let cond = self.expr()?;
            self.expect(";")?;
            let step = self.simple()?;
            self.expect(")")?;
            let body = Box::new(self.stmt()?);
            let turn = Stmt {
                line,
                kind: StmtKind::While(cond, body, Some(Box::new(step))),
            };
            return done(StmtKind::Block(vec![init, turn]));
        }
        let kind = if self.eat_ident("return") {
            let value = if self.peek() == &Tok::Sym(";") {
                None
            } else {
                Some(self.expr()?)
            };
            StmtKind::Return(value)
        } else if self.eat_ident("break") {
            StmtKind::Break
        } else if self.eat_ident("continue") {
            StmtKind::Continue
        } else {
            self.simple()?.kind
        };
        self.expect(";")?;
        done(kind)
    }

    /// A declaration, an assignment or a call, without its `;`.
    fn simple(&mut self) -> Result<Stmt, Error> {
        let line = self.line();
        let decl = matches!(self.peek(), Tok::Ident(_))
            && (matches!(self.peek_at(1), Tok::Ident(s) if s != "is")
                || (self.peek_at(1) == &Tok::Sym("?") && matches!(self.peek_at(2), Tok::Ident(_))));
        if decl {
            let ty = self.type_ref()?;
            let name = self.ident("a name")?;
            self.expect("=")?;
            let value = self.expr()?;
            if ty.name == "var" && ty.optional {
                let what = format!("name the type of what may be missing: `Entity? {name} = …`");
                return Err(Error::new(line, what));
            }
            let ty = (ty.name != "var").then_some(ty);
            return Ok(Stmt {
                line,
                kind: StmtKind::Let(ty, name, value),
            });
        }
        let target = self.expr()?;
        for op in ["=", "+=", "-=", "*=", "/="] {
            if self.eat(op) {
                let value = self.expr()?;
                let op = if op == "=" { "" } else { &op[..1] };
                return Ok(Stmt {
                    line,
                    kind: StmtKind::Assign(target, op, value),
                });
            }
        }
        for (sym, op) in [("++", "+"), ("--", "-")] {
            if self.eat(sym) {
                let one = Expr {
                    line,
                    kind: ExprKind::Int(1),
                };
                return Ok(Stmt {
                    line,
                    kind: StmtKind::Assign(target, op, one),
                });
            }
        }
        Ok(Stmt {
            line,
            kind: StmtKind::Expr(target),
        })
    }

    fn expr(&mut self) -> Result<Expr, Error> {
        let outer = std::mem::replace(&mut self.in_expr, true);
        if !outer {
            self.links = 0;
        }
        let r = self.deeper(|p| p.binary(0));
        self.in_expr = outer;
        r
    }
    fn link(&mut self) -> Result<(), Error> {
        self.links += 1;
        if self.links > MAX_CHAIN {
            return Err(Error::new(
                self.line(),
                "this expression is too long; split it up",
            ));
        }
        Ok(())
    }
    fn binary(&mut self, level: usize) -> Result<Expr, Error> {
        const LEVELS: [&[&str]; 6] = [
            &["||"],
            &["&&"],
            &["==", "!="],
            &["<=", ">=", "<", ">"],
            &["+", "-"],
            &["*", "/", "%"],
        ];
        let Some(ops) = LEVELS.get(level) else {
            return self.unary();
        };
        let mut left = self.binary(level + 1)?;
        'more: loop {
            let line = self.line();
            if level == 3 && self.eat_ident("is") {
                self.link()?;
                let ty = self.ident("a type")?;
                let name = self.ident("a name for the value")?;
                left = Expr {
                    line,
                    kind: ExprKind::Is(Box::new(left), ty, name),
                };
                continue;
            }
            for &op in *ops {
                if self.eat(op) {
                    self.link()?;
                    let right = self.binary(level + 1)?;
                    left = Expr {
                        line,
                        kind: ExprKind::Binary(op, Box::new(left), Box::new(right)),
                    };
                    continue 'more;
                }
            }
            return Ok(left);
        }
    }
    fn unary(&mut self) -> Result<Expr, Error> {
        self.deeper(Self::unary_inner)
    }
    fn unary_inner(&mut self) -> Result<Expr, Error> {
        let line = self.line();
        if let (Tok::Sym("-"), &Tok::Int(v)) = (self.peek(), self.peek_at(1)) {
            self.at += 2;
            return Ok(Expr {
                line,
                kind: ExprKind::Int(0i32.wrapping_sub_unsigned(v)),
            });
        }
        for op in ["-", "!"] {
            if self.eat(op) {
                return Ok(Expr {
                    line,
                    kind: ExprKind::Unary(op, Box::new(self.unary()?)),
                });
            }
        }
        if let (Tok::Sym("("), Tok::Ident(ty), Tok::Sym(")")) =
            (self.peek(), self.peek_at(1).clone(), self.peek_at(2))
        {
            if ty == "int" || ty == "float" {
                self.at += 3;
                return Ok(Expr {
                    line,
                    kind: ExprKind::Cast(ty, Box::new(self.unary()?)),
                });
            }
        }
        let mut e = self.atom()?;
        loop {
            let line = self.line();
            if self.eat(".") {
                self.link()?;
                let name = self.ident("a member name")?;
                e = Expr {
                    line,
                    kind: ExprKind::Member(Box::new(e), name),
                };
            } else if self.eat("(") {
                self.link()?;
                let mut args = Vec::new();
                while !self.eat(")") {
                    if !args.is_empty() {
                        self.expect(",")?;
                    }
                    args.push(self.expr()?);
                }
                e = Expr {
                    line,
                    kind: ExprKind::Call(Box::new(e), args),
                };
            } else {
                return Ok(e);
            }
        }
    }
    fn atom(&mut self) -> Result<Expr, Error> {
        self.no_habit()?;
        let line = self.line();
        let kind = match self.peek().clone() {
            Tok::Int(v) => {
                ExprKind::Int(i32::try_from(v).map_err(|_| too_large(&v.to_string(), line))?)
            }
            Tok::Float(v) => ExprKind::Float(v),
            Tok::Str(parts) => ExprKind::Str(parts),
            Tok::Ident(s) => match s.as_str() {
                "true" => ExprKind::Bool(true),
                "false" => ExprKind::Bool(false),
                "none" => ExprKind::None,
                "null" => {
                    return Err(Error::new(
                        line,
                        "Claw has no `null`; an empty `Entity?` is `none`",
                    ))
                }
                _ => ExprKind::Name(s),
            },
            Tok::Sym("(") => {
                self.next();
                let e = self.expr()?;
                self.expect(")")?;
                return Ok(e);
            }
            t => return Err(self.unexpected("a value", &t)),
        };
        self.next();
        Ok(Expr { line, kind })
    }
}

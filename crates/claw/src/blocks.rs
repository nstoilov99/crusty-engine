//! `Update` once more, for a block of entities at a time.
//!
//! Nothing here reports a mistake: the checker does, and then this is thrown
//! away. Whatever cannot run in a block is `None`: a whole script then only has
//! its loop over single entities, a branch gives up on the block when an entity
//! takes it.
//! Giving up is always right. A block works on copies, and the loop starts
//! again from the values in the world.
//!
//! In the output `m` is the mask: which of the entities get here. An `if` runs
//! both its sides, each with its part of the mask. A loop has one mask for all
//! its turns, so it gives up when its entities do not leave it together.
//!
//! Every operator and built-in function here has a twin in `check.rs`, and the
//! two have to mean the same: change both, and `rt_blocks.rs`, and use it in
//! `tests/blocks/mix.claw`. One that is missing here only costs the block.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;

use crate::check::{axis_of, Ty};
use crate::syntax::*;

/// What a float has to be worth, in additions, to be collected from eight
/// entities or handed back to them. Measured on 40 scripts: those that do less
/// were slower in blocks, those that do more faster, but for one or two.
const MOVING: i32 = 2;

/// The second version of `Update` in bytes, at most. `rustc` needs far longer
/// for it than for the first: 0.15 s more at 18,000 bytes, which are about 25
/// full lines of a script, and 3 s at 270,000. Saving a script has to stay quick.
const LONGEST: usize = 24_000;

/// `%` of floats is a call for each entity, and in a block everything else has
/// to make room for every one of them.
const CALLS: i32 = -8;

/// Whole numbers are divided one after another, so a block only takes them
/// apart and puts them together again.
const APART: i32 = -8;

/// From where on it matters how many go to one side of an `if`.
const COSTLY: i32 = 24;

/// Masks within masks, at most. `if (…) return;` opens one for all that comes
/// after it, so a long list of those would nest without end.
const MASKS: u32 = 30;

/// Statements, expressions and functions within one another, at most. Following
/// a call goes on from where the call is, so this has no end of its own either.
const DEEPEST: u32 = 200;

/// How `update` of a script with blocks runs its rows: the one caller of what
/// [`generate`] writes. The loop itself is `run` in `rt_blocks.rs`.
pub const RUN: &str = "\
use rt_blocks::{Bools, Floats, Lanes};
        rt_blocks::run(
            b,
            |i, until, slot, movers| rows(b, &at, i, until, slot, movers),
            |i| {
                let s = (b.states as *mut State).add((*b.rows.add(i)).slot as usize);
                let mut block = blocks::Block::load(b, i, s);
                block.m_Update(Bools::of(true), Floats::of(b.dt))?;
                block.store(b, i, s);
                Some((block.moved, block.work >= blocks::ENOUGH))
            },
        )";

type Typed = (String, Ty);

/// Where a statement stands, which decides how `return` and `continue` leave.
#[derive(Clone, Copy, PartialEq)]
enum Tail {
    /// Something comes after it.
    No,
    /// Nothing comes after it in the function.
    Function,
    /// Nothing comes after it in this turn of the loop.
    Turn,
}

/// What belongs to the function being written.
#[derive(Default)]
struct Frame {
    out: String,
    /// Type, and the `depth` it was made at.
    scopes: Vec<HashMap<String, (Ty, u32)>>,
    /// How many masks deep. One made at this depth is only there for entities
    /// that are here, so it can be changed without asking who they are.
    depth: u32,
    loops: Vec<u32>,
    ret: Option<Ty>,
    work: Work,
}

/// What a block does at once, in additions. Less for what it does not, see
/// [`CALLS`]. Half of what is behind an `if`: a block does both sides, an entity
/// on its own only one.
#[derive(Clone, Copy, Default)]
struct Work {
    /// Whoever gets here does this much, and the block has yet to count it.
    here: i32,
    /// A guess at the whole, for a loop see [`turns`].
    all: i32,
}

impl Work {
    fn and(self, o: Self) -> Self {
        Self {
            here: self.here.saturating_add(o.here),
            all: self.all.saturating_add(o.all),
        }
    }
}

struct Gen<'a> {
    /// What `Update` calls its parameter.
    dt: &'a str,
    fields: HashMap<&'a str, Ty>,
    functions: HashMap<&'a str, &'a Function>,
    /// What one call costs, or `None`: not in a block, or not finished yet,
    /// which is how a function that calls itself is found.
    costs: HashMap<&'a str, Option<Work>>,
    /// Fields that appear, and whether they change.
    used: BTreeMap<&'a str, bool>,
    methods: String,
    labels: u32,
    deep: u32,
    frame: Frame,
}

/// The module `blocks` of a script whose `Update` is worth it.
pub fn generate(file: &File) -> Option<String> {
    // `rt_blocks.rs` is written for it. The library is for this machine.
    if !cfg!(target_arch = "x86_64") {
        return None;
    }
    let c = file.component.as_ref()?;
    // A function outside the component can have that name, too.
    let update = c.methods.iter().find(|f| f.name == "Update")?;
    let fields = c.fields.iter();
    let functions = c.methods.iter().chain(&file.functions);
    let mut g = Gen {
        dt: &update.params.first()?.1,
        fields: fields
            .filter_map(|f| Some((f.name.as_str(), ty(&f.ty)?)))
            .collect(),
        functions: functions.map(|f| (f.name.as_str(), f)).collect(),
        costs: HashMap::new(),
        used: BTreeMap::new(),
        methods: String::new(),
        labels: 0,
        deep: 0,
        frame: Frame::default(),
    };
    let work = g.function("Update")?;

    let (mut decl, mut load, mut store) = (String::new(), String::new(), String::new());
    // The position goes there and back.
    let mut floats = 6;
    for (name, changes) in &g.used {
        let size = if g.fields[name] == Ty::Vec3 { 3 } else { 1 };
        floats += if *changes { 2 * size } else { size };
        let ty = lanes(g.fields[name]);
        let _ = writeln!(decl, "f_{name}: {ty},");
        let _ = writeln!(
            load,
            "f_{name}: {ty}::gather(|j| &raw const (*s.add(j)).f_{name}),"
        );
        if *changes {
            let _ = writeln!(
                store,
                "self.f_{name}.scatter(|j| &raw mut (*s.add(j)).f_{name});"
            );
        }
    }
    let enough = MOVING * floats;
    let methods = g.methods;
    if work.all < enough || methods.len() > LONGEST {
        return None;
    }
    Some(format!(
        r#"
mod blocks {{
use super::*;
use super::rt_blocks::*;
/// The work that is worth a block.
pub const ENOUGH: i32 = {enough};
pub struct Block {{
position: Vec3s,
pub moved: Bools,
/// What it has done so far, in additions.
pub work: i32,
{decl}}}
impl Block {{
#[inline(always)]
pub unsafe fn load(b: &Batch, i: usize, s: *const State) -> Self {{ Self {{
position: Vec3s::gather(|j| position(b, i + j)),
moved: Bools::of(false),
work: 0,
{load}}} }}
#[inline(always)]
pub unsafe fn store(&self, b: &Batch, i: usize, s: *mut State) {{
if self.moved.any() {{ self.position.scatter(|j| position(b, i + j)); }}
{store}}}
{methods}}}
}}
"#
    ))
}

/// `None` for what no block can hold.
fn ty(t: &TypeRef) -> Option<Ty> {
    Some(match t.name.as_str() {
        "float" => Ty::Float,
        "int" => Ty::Int,
        "bool" => Ty::Bool,
        "Vec3" => Ty::Vec3,
        "void" => Ty::Void,
        _ => return None,
    })
}

fn lanes(ty: Ty) -> &'static str {
    match ty {
        Ty::Float => "Floats",
        Ty::Int => "Ints",
        Ty::Bool => "Bools",
        Ty::Vec3 => "Vec3s",
        _ => "()",
    }
}

fn convert((code, from): Typed, to: Ty) -> String {
    if (from, to) == (Ty::Int, Ty::Float) {
        format!("{code}.to_floats()")
    } else {
        code
    }
}

/// A guess how often a loop goes round: `i < 3` is taken at its word, and
/// everything else for eight.
fn turns(cond: &Expr) -> i32 {
    let ExprKind::Binary(op, _, most) = &cond.kind else {
        return 8;
    };
    match (*op, &most.kind) {
        ("<", ExprKind::Int(n)) => *n.max(&1),
        ("<=", ExprKind::Int(n)) => n.saturating_add(1).max(1),
        _ => 8,
    }
}

/// Whether nobody gets past it.
fn ends(s: &Stmt) -> bool {
    match &s.kind {
        StmtKind::Return(_) | StmtKind::Break | StmtKind::Continue => true,
        StmtKind::Block(b) => b.iter().any(ends),
        StmtKind::If(_, then, Some(other)) => ends(then) && ends(other),
        _ => false,
    }
}

impl<'a> Gen<'a> {
    /// Writes it if that has not been done, and says what a call costs.
    fn function(&mut self, name: &str) -> Option<Work> {
        if let Some(cost) = self.costs.get(name) {
            return *cost;
        }
        let (&name, &f) = self.functions.get_key_value(name)?;
        self.costs.insert(name, None);
        let ret = ty(&f.ret)?;
        let (mut params, mut scope) = (String::new(), HashMap::new());
        for (t, name) in &f.params {
            let ty = ty(t)?;
            let _ = write!(params, ", mut l_{name}: {}", lanes(ty));
            scope.insert(name.clone(), (ty, 0));
        }
        let frame = Frame {
            scopes: vec![scope],
            ret: Some(ret),
            ..Frame::default()
        };
        let outer = std::mem::replace(&mut self.frame, frame);
        let body = self.block(&f.body, Tail::Function);
        let count = self.count(1);
        let Frame { out, work, .. } = std::mem::replace(&mut self.frame, outer);
        body?;
        let ty = lanes(ret);
        let (zero, result) = match ret {
            Ty::Void => (String::new(), "()"),
            Ty::Vec3 => ("let mut ret = Vec3s::of(Vec3::default());\n".into(), "ret"),
            _ => (
                format!("let mut ret = {ty}::of(Default::default());\n"),
                "ret",
            ),
        };
        let _ = write!(
            self.methods,
            "#[inline]\npub fn m_{name}(&mut self, m: Bools{params}) -> Option<{ty}> {{\n\
             let whole = m;\n{count}{zero}{out}Some({result})\n}}\n"
        );
        self.costs.insert(name, Some(work));
        Some(work)
    }

    // --- statements --------------------------------------------------------

    fn line(&mut self, code: impl AsRef<str>) {
        self.frame.out.push_str(code.as_ref());
        self.frame.out.push('\n');
    }

    /// Gives up unless everyone in `mask` is here.
    fn together(&mut self, mask: &str) {
        self.line(format!("if ({mask} & !m).any() {{ return None; }}"));
    }

    /// `None` when that is too deep, see [`DEEPEST`].
    fn deeper<T>(&mut self, inside: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        if self.deep == DEEPEST {
            return None;
        }
        self.deep += 1;
        let out = inside(self);
        self.deep -= 1;
        out
    }

    fn block(&mut self, body: &[Stmt], tail: Tail) -> Option<()> {
        self.deeper(|g| g.statements(body, tail))
    }

    fn statements(&mut self, body: &[Stmt], tail: Tail) -> Option<()> {
        self.frame.scopes.push(HashMap::new());
        for (i, s) in body.iter().enumerate() {
            let rest = &body[i + 1..];
            // `if (done) return;` and more after it: that is for the others.
            if let StmtKind::If(cond, then, other) = &s.kind {
                if ends(then) && !rest.is_empty() {
                    self.branch(cond, then, other.as_deref(), rest, tail)?;
                    break;
                }
            }
            let ends = ends(s);
            let last = ends || rest.is_empty();
            self.stmt(s, if last { tail } else { Tail::No })?;
            if ends {
                break;
            }
        }
        self.frame.scopes.pop();
        Some(())
    }

    fn nested(&mut self, s: &Stmt, tail: Tail) -> Option<()> {
        match &s.kind {
            StmtKind::Block(b) => self.block(b, tail),
            _ => self.block(std::slice::from_ref(s), tail),
        }
    }

    /// The code that counts the work from here on when it is done, one part of
    /// `part`.
    fn count(&mut self, part: i32) -> String {
        match std::mem::take(&mut self.frame.work.here) / part {
            0 => String::new(),
            n => format!("self.work = self.work.wrapping_add({n});\n"),
        }
    }

    /// Ends what is behind a condition, `before` came ahead of it. The code to
    /// start it with: a block takes as long for one or two as for eight.
    fn behind(&mut self, before: Work) -> String {
        let count = self.count(2);
        let all = self.frame.work.all;
        self.frame.work = before.and(Work {
            here: 0,
            all: all / 2,
        });
        if all >= COSTLY {
            format!("if m.few() {{ return None; }}\n{count}")
        } else {
            count
        }
    }

    /// Writes one side of an `if`. If it cannot be done in a block, that is
    /// found out by the first entity that goes there: `false`.
    fn side(&mut self, mask: &str, body: impl FnOnce(&mut Self) -> Option<()>) -> bool {
        self.line(format!("{{ let m = m & {mask}; if m.any() {{"));
        let f = &mut self.frame;
        f.depth += 1;
        let (out, scopes, loops) = (f.out.len(), f.scopes.len(), f.loops.len());
        let before = std::mem::take(&mut f.work);
        let works = f.depth <= MASKS && body(self).is_some();
        let costly = self.behind(before);
        let f = &mut self.frame;
        f.depth -= 1;
        f.out.insert_str(out, &costly);
        if !works {
            f.out.truncate(out);
            f.scopes.truncate(scopes);
            f.loops.truncate(loops);
            f.out.push_str("return None;\n");
        }
        self.line("} }");
        works
    }

    /// An `if`, and what comes after it if `then` does not get there.
    fn branch(
        &mut self,
        cond: &Expr,
        then: &Stmt,
        other: Option<&Stmt>,
        rest: &[Stmt],
        tail: Tail,
    ) -> Option<()> {
        let (cond, _) = self.expr(cond)?;
        self.line(format!("{{ let c = {cond};"));
        let first = self.side("c", |g| g.nested(then, tail));
        let mut second = true;
        if other.is_some() || !rest.is_empty() {
            second = self.side("!c", |g| {
                if let Some(o) = other {
                    let last = rest.is_empty() || ends(o);
                    g.nested(o, if last { tail } else { Tail::No })?;
                    if last {
                        return Some(());
                    }
                }
                g.block(rest, tail)
            });
        }
        self.line("}");
        (first || second).then_some(())
    }

    fn stmt(&mut self, s: &Stmt, tail: Tail) -> Option<()> {
        match &s.kind {
            StmtKind::Block(b) => {
                self.line("{");
                self.block(b, tail)?;
                self.line("}");
            }
            StmtKind::Let(t, name, value) => {
                let value = self.expr(value)?;
                let ty = match t {
                    Some(t) => ty(t)?,
                    None => value.1,
                };
                let value = convert(value, ty);
                self.line(format!("let mut l_{name}: {} = {value};", lanes(ty)));
                let depth = self.frame.depth;
                let scope = self.frame.scopes.last_mut()?;
                scope.insert(name.clone(), (ty, depth));
            }
            StmtKind::Assign(target, op, value) => {
                let (place, ty, everyone) = self.place(target)?;
                let before = if op.is_empty() {
                    String::new()
                } else {
                    format!("let a = {}; ", self.expr(target)?.0)
                };
                let (code, from) = self.expr(value)?;
                let v = ("v".to_string(), from);
                let new = if op.is_empty() {
                    v
                } else {
                    self.binary(op, ("a".into(), ty), v, value)?
                };
                let new = convert(new, ty);
                let new = if everyone {
                    new
                } else {
                    format!("{}::pick(m, {new}, {place})", lanes(ty))
                };
                self.line(format!("{{ {before}let v = {code}; {place} = {new}; }}"));
                if place.starts_with("self.position") {
                    self.line("self.moved = self.moved | m;");
                }
            }
            StmtKind::Expr(e) => {
                let (code, _) = self.expr(e)?;
                self.line(format!("{code};"));
            }
            StmtKind::If(cond, then, other) => {
                self.branch(cond, then, other.as_deref(), &[], tail)?;
            }
            StmtKind::While(cond, body, step) => {
                self.labels += 1;
                let turn = self.labels;
                let outside = std::mem::take(&mut self.frame.work);
                self.line(format!("let turn{turn} = m;\n'l{turn}: loop {{"));
                let (code, _) = self.expr(cond)?;
                self.line(format!(
                    "let c = m & {code};\nif !c.any() {{ break 'l{turn}; }}"
                ));
                self.line("if (m & !c).any() { return None; }");
                let start = self.frame.out.len();
                self.line(format!("'b{turn}: {{"));
                self.frame.loops.push(turn);
                self.nested(body, Tail::Turn)?;
                self.frame.loops.pop();
                self.line("}");
                if let Some(s) = step {
                    self.nested(s, Tail::No)?;
                }
                self.line("}");
                // Each turn counts itself: maybe there are none.
                let count = self.count(1);
                self.frame.out.insert_str(start, &count);
                let inside = self.frame.work.all.saturating_mul(turns(cond));
                self.frame.work = outside.and(Work {
                    here: 0,
                    all: inside,
                });
            }
            StmtKind::Return(value) => {
                let value = match value {
                    Some(e) => {
                        let v = self.expr(e)?;
                        convert(v, self.frame.ret?)
                    }
                    None => "()".into(),
                };
                if tail != Tail::Function {
                    self.together("whole");
                    self.line(format!("return Some({value});"));
                } else if value != "()" {
                    let ty = lanes(self.frame.ret?);
                    self.line(format!("ret = {ty}::pick(m, {value}, ret);"));
                }
            }
            StmtKind::Break => {
                let turn = *self.frame.loops.last()?;
                self.together(&format!("turn{turn}"));
                self.line(format!("break 'l{turn};"));
            }
            StmtKind::Continue if tail == Tail::Turn => {}
            StmtKind::Continue => {
                let turn = *self.frame.loops.last()?;
                self.together(&format!("turn{turn}"));
                self.line(format!("break 'b{turn};"));
            }
        }
        Some(())
    }

    /// Something that can stand left of `=`, and whether everyone who has it
    /// is here.
    fn place(&mut self, e: &Expr) -> Option<(String, Ty, bool)> {
        match &e.kind {
            ExprKind::Name(n) => {
                if let Some((ty, depth)) = self.local(n) {
                    return Some((format!("l_{n}"), ty, depth == self.frame.depth));
                }
                if let Some((&name, &ty)) = self.fields.get_key_value(n.as_str()) {
                    self.used.insert(name, true);
                    return Some((format!("self.f_{n}"), ty, false));
                }
                (n == "Position").then(|| ("self.position".into(), Ty::Vec3, false))
            }
            ExprKind::Member(of, axis) => {
                let (place, ty, everyone) = self.place(of)?;
                let axis = axis_of(axis, ty, e.line).ok()?;
                Some((format!("{place}.{axis}"), Ty::Float, everyone))
            }
            _ => None,
        }
    }

    // --- expressions -------------------------------------------------------

    fn local(&self, name: &str) -> Option<(Ty, u32)> {
        let scopes = self.frame.scopes.iter().rev();
        scopes.into_iter().find_map(|s| s.get(name)).copied()
    }

    /// Whether it is the same for every entity, going by the name of `dt`.
    fn steady(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Int(_) | ExprKind::Float(_) => true,
            ExprKind::Name(n) => *n == self.dt,
            ExprKind::Unary(_, v) | ExprKind::Cast(_, v) => self.steady(v),
            ExprKind::Binary(_, a, b) => self.steady(a) && self.steady(b),
            _ => false,
        }
    }

    /// Notes work that a block does eight times at once.
    fn work(&mut self, n: i32) {
        self.frame.work = self.frame.work.and(Work { here: n, all: n });
    }

    fn expr(&mut self, e: &Expr) -> Option<Typed> {
        self.deeper(|g| g.value(e))
    }

    fn value(&mut self, e: &Expr) -> Option<Typed> {
        Some(match &e.kind {
            ExprKind::Int(v) => (format!("Ints::of({v})"), Ty::Int),
            ExprKind::Float(v) => (format!("Floats::of({v:?})"), Ty::Float),
            ExprKind::Bool(v) => (format!("Bools::of({v})"), Ty::Bool),
            ExprKind::None | ExprKind::Str(_) | ExprKind::Is(..) => return None,
            ExprKind::Name(n) => {
                if let Some((ty, _)) = self.local(n) {
                    (format!("l_{n}"), ty)
                } else if let Some((&name, &ty)) = self.fields.get_key_value(n.as_str()) {
                    self.used.entry(name).or_insert(false);
                    // A copy, so that a call after it can change the field.
                    (format!("({{ self.f_{n} }})"), ty)
                } else if n == "Position" {
                    ("({ self.position })".into(), Ty::Vec3)
                } else {
                    return None;
                }
            }
            ExprKind::Member(of, axis) => {
                let (code, ty) = self.expr(of)?;
                let axis = axis_of(axis, ty, e.line).ok()?;
                (format!("{code}.{axis}"), Ty::Float)
            }
            ExprKind::Unary(op, v) => {
                let (code, ty) = self.expr(v)?;
                self.work(1);
                match (*op, ty) {
                    ("-", Ty::Int) => (format!("{code}.wrapping_neg()"), ty),
                    ("-", _) => (format!("(-{code})"), ty),
                    _ => (format!("(!{code})"), ty),
                }
            }
            ExprKind::Cast(to, v) => {
                let (code, ty) = self.expr(v)?;
                self.work(1);
                match (to.as_str(), ty) {
                    ("int", Ty::Float) => (format!("{code}.to_ints()"), Ty::Int),
                    ("int", _) => (code, Ty::Int),
                    _ => (convert((code, ty), Ty::Float), Ty::Float),
                }
            }
            ExprKind::Binary(op @ ("&&" | "||"), a, b) => {
                let (a, _) = self.expr(a)?;
                self.work(1);
                let before = std::mem::take(&mut self.frame.work);
                let (b, _) = self.expr(b)?;
                let costly = self.behind(before);
                // The right side is only for those the left did not decide.
                let (who, join) = if *op == "&&" { ("a", '&') } else { ("!a", '|') };
                let code = format!(
                    "({{ let a = {a}; let m = m & {who}; \
                     let b = if m.any() {{ {costly}{b} }} else {{ Bools::of(false) }}; a {join} b }})"
                );
                (code, Ty::Bool)
            }
            ExprKind::Binary(op, a, b) => {
                let (a, right) = (self.expr(a)?, self.expr(b)?);
                self.binary(op, a, right, b)?
            }
            ExprKind::Call(f, args) => return self.call(f, args),
        })
    }

    /// `right` is what `b` was written as.
    fn binary(&mut self, op: &str, a: Typed, b: Typed, right: &Expr) -> Option<Typed> {
        use Ty::*;
        let number = if (a.1, b.1) == (Int, Int) { Int } else { Float };
        let wide = if Vec3 == a.1 || Vec3 == b.1 { 3 } else { 1 };
        self.work(match op {
            "%" if number == Float => CALLS,
            // `rustc` knows a way without dividing.
            "/" | "%" if number == Int && matches!(right.kind, ExprKind::Int(_)) => 0,
            "/" | "%" if number == Int => APART,
            "/" => 4 * wide,
            _ => wide,
        });
        let compared = match op {
            "==" => "eq",
            "!=" => "ne",
            "<" => "lt",
            ">" => "gt",
            "<=" => "le",
            ">=" => "ge",
            _ => "",
        };
        if !compared.is_empty() {
            let (a, b) = match a.1 {
                Bool | Vec3 => (a.0, b.0),
                _ => (convert(a, number), convert(b, number)),
            };
            return Some((format!("{a}.{compared}({b})"), Bool));
        }
        Some(match (a.1, b.1) {
            (Vec3, Vec3) => (format!("({} {op} {})", a.0, b.0), Vec3),
            (Vec3, _) => (format!("({} {op} {})", a.0, convert(b, Float)), Vec3),
            (_, Vec3) => (
                format!("({{ let k = {}; {} * k }})", convert(a, Float), b.0),
                Vec3,
            ),
            _ if number == Int => {
                let (a, b) = (a.0, b.0);
                let code = match op {
                    "+" => format!("{a}.wrapping_add({b})"),
                    "-" => format!("{a}.wrapping_sub({b})"),
                    "*" => format!("{a}.wrapping_mul({b})"),
                    "/" => format!("{a}.div({b}, m)?"),
                    "%" => format!("{a}.rem({b}, m)?"),
                    _ => return None,
                };
                (code, Int)
            }
            _ => {
                let (a, b) = (convert(a, Float), convert(b, Float));
                let code = match op {
                    "%" => format!("{a}.rem({b}, m)"),
                    _ => format!("({a} {op} {b})"),
                };
                (code, Float)
            }
        })
    }

    fn call(&mut self, f: &Expr, args: &[Expr]) -> Option<Typed> {
        let name = match &f.kind {
            ExprKind::Member(of, _) => {
                let (code, _) = self.expr(of)?;
                self.work(9);
                return Some((format!("{code}.length()"), Ty::Float));
            }
            ExprKind::Name(n) => n.as_str(),
            _ => return None,
        };
        let mut v = Vec::new();
        for a in args {
            v.push(self.expr(a)?);
        }
        if let Some(&f) = self.functions.get(name) {
            let work = self.function(name)?;
            self.frame.work = self.frame.work.and(work);
            let (mut lets, mut names) = (String::new(), String::new());
            for (i, (v, (t, _))) in v.into_iter().zip(&f.params).enumerate() {
                let _ = write!(lets, "let a{i} = {}; ", convert(v, ty(t)?));
                let _ = write!(names, ", a{i}");
            }
            return Some((
                format!("({{ {lets}self.m_{name}(m{names})? }})"),
                ty(&f.ret)?,
            ));
        }
        let number = if v.iter().all(|v| v.1 == Ty::Int) {
            Ty::Int
        } else {
            Ty::Float
        };
        let to = match name {
            "Abs" | "Min" | "Max" | "Clamp" => number,
            _ => Ty::Float,
        };
        if let (
            "Sin" | "Cos",
            [Expr {
                kind: ExprKind::Float(n),
                ..
            }],
        ) = (name, args)
        {
            // `rustc` calculates it, but only for one.
            let function = name.to_lowercase();
            return Some((format!("Floats::of({function}({n:?}))"), Ty::Float));
        }
        let mut v = v.into_iter();
        let mut next = move || Some(convert(v.next()?, to));
        self.work(match name {
            "Sqrt" | "Floor" => 4,
            "Vec3" => 0,
            // The loop over single entities does it once for all of them.
            "Sin" | "Cos" if args.iter().all(|a| self.steady(a)) => 0,
            "Sin" | "Cos" => 8,
            _ => 1,
        });
        Some(match name {
            "Abs" if number == Ty::Int => (format!("{}.wrapping_abs()", next()?), Ty::Int),
            "Sqrt" | "Floor" | "Abs" | "Sin" | "Cos" => {
                let function = name.to_lowercase();
                (format!("{}.{function}()", next()?), Ty::Float)
            }
            "Vec3" => (
                format!("Vec3s::new({}, {}, {})", next()?, next()?, next()?),
                Ty::Vec3,
            ),
            "Min" => (format!("{}.min({})", next()?, next()?), number),
            "Max" => (format!("{}.max({})", next()?, next()?), number),
            "Clamp" => (
                format!("{}.max({}).min({})", next()?, next()?, next()?),
                number,
            ),
            // Those that ask the engine something or tell it something.
            _ => return None,
        })
    }
}

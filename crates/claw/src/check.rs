//! Tree to Rust, checking on the way.
//!
//! Script names get a prefix in the output (`l_` local, `f_` field, `m_`
//! method), so none can collide with a Rust keyword or with generated code.

use std::collections::{HashMap, HashSet};
use std::fmt::Write;

use crate::syntax::*;
use crate::{blocks, Error, NodeFn, Script};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ty {
    Float,
    Int,
    Bool,
    Vec3,
    Entity,
    MaybeEntity,
    Text,
    Void,
}

impl Ty {
    pub fn name(self) -> &'static str {
        match self {
            Ty::Float => "float",
            Ty::Int => "int",
            Ty::Bool => "bool",
            Ty::Vec3 => "Vec3",
            Ty::Entity => "Entity",
            Ty::MaybeEntity => "Entity?",
            Ty::Text => "text",
            Ty::Void => "nothing",
        }
    }
    /// With its article, for messages.
    fn a(self) -> &'static str {
        match self {
            Ty::Float => "a float",
            Ty::Int => "an int",
            Ty::Bool => "a bool",
            Ty::Vec3 => "a Vec3",
            Ty::Entity => "an Entity",
            Ty::MaybeEntity => "an `Entity?`",
            Ty::Text => "text",
            Ty::Void => "nothing",
        }
    }
    fn rust(self) -> &'static str {
        match self {
            Ty::Float => "f32",
            Ty::Int => "i32",
            Ty::Bool => "bool",
            Ty::Vec3 => "Vec3",
            Ty::Entity => "Entity",
            Ty::MaybeEntity => "Option<Entity>",
            Ty::Text => "String",
            Ty::Void => "()",
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Realm {
    Client,
    Server,
    Shared,
}

#[derive(Clone)]
struct Sig {
    params: Vec<Ty>,
    ret: Ty,
    realm: Realm,
}

type Res<T> = Result<T, Error>;
type Typed = (String, Ty);

fn err<T>(line: u32, message: impl Into<String>) -> Res<T> {
    Err(Error::new(line, message))
}

const TYPES: [&str; 5] = ["float", "int", "bool", "Vec3", "Entity"];
const BUILTINS: [&str; 15] = [
    "PositionOf",
    "Distance",
    "FindEntity",
    "Print",
    "Fail",
    "Sqrt",
    "Sin",
    "Cos",
    "Floor",
    "Abs",
    "Min",
    "Max",
    "Clamp",
    "Position",
    "Self",
];

/// Words of the language, so no variable, field or function has their name.
const WORDS: [&str; 15] = [
    "if", "else", "while", "for", "break", "continue", "return", "true", "false", "none", "null",
    "is", "var", "void", "public",
];

fn taken(name: &str) -> bool {
    BUILTINS.contains(&name)
        || TYPES.contains(&name)
        || WORDS.contains(&name)
        || habit(name).is_some()
}

struct Gen<'a> {
    fields: HashMap<&'a str, Ty>,
    methods: HashMap<&'a str, Sig>,
    functions: HashMap<&'a str, Sig>,
    /// Inside a component, so `Position`, fields and the engine are there.
    in_component: bool,
    realm: Realm,
    ret: Ty,
    scopes: Vec<HashMap<String, Ty>>,
    loops: Vec<u32>,
    labels: u32,
    out: String,
    errors: Vec<Error>,
}

pub fn generate(file: &File) -> Result<Script, Vec<Error>> {
    let mut g = Gen {
        fields: HashMap::new(),
        methods: HashMap::new(),
        functions: HashMap::new(),
        in_component: false,
        realm: Realm::Client,
        ret: Ty::Void,
        scopes: Vec::new(),
        loops: Vec::new(),
        labels: 0,
        out: String::new(),
        errors: Vec::new(),
    };

    // Signatures first, so that order in the file does not matter.
    for f in &file.functions {
        let sig = g.signature(f, false);
        g.declare(f, sig, false);
    }
    let mut nodes = Vec::new();
    let mut edits = Vec::new();
    if let Some(c) = &file.component {
        for f in &c.fields {
            match g.field(f) {
                Ok(ty) => {
                    if g.fields.insert(&f.name, ty).is_some() {
                        g.errors.push(Error::new(
                            f.line,
                            format!("`{}` is already a field", f.name),
                        ));
                    }
                    if f.marks.iter().any(|(m, _)| m == "Edit") {
                        edits.push((f.name.clone(), ty));
                    }
                }
                Err(e) => g.errors.push(e),
            }
        }
        for m in &c.methods {
            let sig = g.signature(m, true);
            if let Ok(s) = &sig {
                if m.marks.iter().any(|(m, _)| m == "Node") {
                    let names = m.params.iter().map(|(_, n)| n.clone());
                    let params = names.zip(s.params.iter().copied()).collect();
                    nodes.push(NodeFn {
                        name: m.name.clone(),
                        params,
                    });
                }
            }
            g.declare(m, sig, true);
        }
    }

    let (mut client_fns, mut server_fns) = (String::new(), String::new());
    let mut exports = String::new();
    for f in &file.functions {
        let Some(realm) = g.functions.get(f.name.as_str()).map(|s| s.realm) else {
            continue;
        };
        g.realm = realm;
        let code = g.function(f, false);
        if realm != Realm::Server {
            client_fns.push_str(&code);
        }
        if realm != Realm::Client {
            server_fns.push_str(&code);
            let _ = writeln!(exports, "pub use script::f_{0} as {0};", f.name);
        }
    }

    g.realm = Realm::Client;
    // `component` may still find mistakes, and then this is not used.
    let blocks = g
        .errors
        .is_empty()
        .then(|| blocks::generate(file))
        .flatten();
    let body = file
        .component
        .as_ref()
        .map(|c| g.component(c, &nodes, blocks.is_some()))
        .unwrap_or_default();
    if !g.errors.is_empty() {
        g.errors.sort_by_key(|e| e.line);
        g.errors.dedup();
        return Err(g.errors);
    }

    let allow = "dead_code, unused_mut, unused_variables, unused_labels, unused_parens, \
                 unused_braces, unused_imports, unreachable_code, non_snake_case, \
                 non_camel_case_types, unused_assignments, clippy::all";
    let core = include_str!("rt_core.rs");
    let helpers = include_str!("rt_helpers.rs");
    let blocks = blocks.map_or(String::new(), |code| {
        let source = include_str!("rt_blocks.rs");
        format!(
            "mod rt_blocks {{\nuse super::rt_core::*;\nuse super::rt_host::*;\n\
             use super::rt_script::everybody;\n{source}}}\n{code}"
        )
    });
    let client = format!(
        "#![allow({allow})]\nmod rt_core {{\n{core}\n{helpers}}}\n\
         mod rt_host {{\n{}\n}}\n\
         mod rt_script {{\nuse super::rt_core::*;\nuse super::rt_host::*;\n{}\n}}\n{blocks}\
         use rt_core::*;\nuse rt_host::*;\nuse rt_script::*;\n\n{client_fns}{body}",
        include_str!("rt_host.rs"),
        include_str!("rt_script.rs"),
    );
    let server = if server_fns.is_empty() {
        String::new()
    } else {
        format!(
        "mod rt_core {{\n#![allow({allow})]\n{core}\n{helpers}}}\n\
         #[allow({allow})]\nmod script {{\nuse super::rt_core::*;\n\
         #[cold]\nfn fail(line: u32, why: String) -> ! {{ panic!(\"claw script, line {{line}}: {{why}}\") }}\n\
         {server_fns}}}\npub use rt_core::Vec3;\n{exports}"
        )
    };
    let component = file.component.as_ref().map(|c| c.name.clone());
    Ok(Script {
        component,
        nodes,
        edits,
        client,
        server,
    })
}

impl<'a> Gen<'a> {
    // --- declarations ------------------------------------------------------

    fn ty(&self, t: &TypeRef) -> Res<Ty> {
        let line = t.line;
        let ty = match t.name.as_str() {
            "float" => Ty::Float,
            "int" => Ty::Int,
            "bool" => Ty::Bool,
            "Vec3" => Ty::Vec3,
            "Entity" if t.optional => return Ok(Ty::MaybeEntity),
            "Entity" => Ty::Entity,
            "void" if !t.optional => Ty::Void,
            other => {
                return err(
                    line,
                    format!(
                        "there is no type `{other}`{}",
                        unity(other).unwrap_or_else(|| suggest(other, TYPES))
                    ),
                )
            }
        };
        if t.optional {
            return err(
                line,
                format!("only `Entity` can be optional for now, not `{}`", t.name),
            );
        }
        Ok(ty)
    }

    fn field(&self, f: &FieldDecl) -> Res<Ty> {
        if taken(&f.name) {
            return err(f.line, format!("the name `{}` is already taken", f.name));
        }
        for (m, line) in &f.marks {
            if m != "Edit" {
                return err(*line, format!("[{m}] cannot mark a field; [Edit] can"));
            }
        }
        match self.ty(&f.ty)? {
            Ty::Void => err(f.line, "a field cannot be `void`"),
            Ty::Entity => err(f.line, "a field must be `Entity?`: it starts out empty"),
            ty => Ok(ty),
        }
    }

    fn signature(&self, f: &Function, method: bool) -> Res<Sig> {
        let mut params = Vec::new();
        for (t, name) in &f.params {
            match self.ty(t)? {
                Ty::Void => return err(f.line, format!("`{name}` cannot be `void`")),
                ty => params.push(ty),
            }
        }
        let ret = self.ty(&f.ret)?;
        let mut chosen = None;
        for (m, line) in &f.marks {
            let line = *line;
            let mut choose = |realm| match chosen.replace(realm) {
                Some(before) if before != realm => err(
                    line,
                    format!(
                        "choose one of [Client], [Server] and [Shared] for `{}`",
                        f.name
                    ),
                ),
                _ => Ok(()),
            };
            match (m.as_str(), method) {
                ("Node", true) => {
                    if ret != Ty::Void {
                        return err(line, "a [Node] function cannot return a value yet");
                    }
                    if let Some(p) = params
                        .iter()
                        .position(|p| matches!(p, Ty::Entity | Ty::MaybeEntity))
                    {
                        return err(
                            f.line,
                            format!(
                                "a [Node] function cannot take an Entity yet (`{}`)",
                                f.params[p].1
                            ),
                        );
                    }
                }
                ("Node", false) => {
                    return err(line, "[Node] works on functions inside a component")
                }
                ("Client", false) => choose(Realm::Client)?,
                ("Server", false) => choose(Realm::Server)?,
                ("Shared", false) => choose(Realm::Shared)?,
                ("Edit", _) => return err(line, "[Edit] marks a field, not a function"),
                ("Client" | "Server" | "Shared", true) => {
                    return err(
                        f.line,
                        format!("[{m}] works on functions outside a component for now"),
                    )
                }
                _ => {
                    return err(
                        line,
                        format!(
                            "there is no mark [{m}]{}",
                            suggest(m, ["Node", "Shared", "Client", "Server"])
                        ),
                    )
                }
            }
        }
        if method {
            let wanted: Option<&[Ty]> = match f.name.as_str() {
                "Start" => Some(&[]),
                "Update" => Some(&[Ty::Float]),
                _ => None,
            };
            if wanted.is_some_and(|w| params != w || ret != Ty::Void) {
                return err(f.line, "the engine calls `void Start()` and `void Update(float dt)`; this does not match");
            }
        }
        let realm = chosen.unwrap_or(Realm::Client);
        Ok(Sig { params, ret, realm })
    }

    fn declare(&mut self, f: &'a Function, sig: Res<Sig>, method: bool) {
        let taken = taken(&f.name)
            || self.functions.contains_key(f.name.as_str())
            || self.methods.contains_key(f.name.as_str())
            || RUST_WORDS.contains(&f.name.as_str());
        match sig {
            _ if taken => self.errors.push(Error::new(
                f.line,
                format!("the name `{}` is already taken", f.name),
            )),
            Err(e) => self.errors.push(e),
            Ok(s) if method => drop(self.methods.insert(&f.name, s)),
            Ok(s) => drop(self.functions.insert(&f.name, s)),
        }
    }

    fn function(&mut self, f: &Function, method: bool) -> String {
        let table = if method {
            &self.methods
        } else {
            &self.functions
        };
        let Some(sig) = table.get(f.name.as_str()).cloned() else {
            return String::new();
        };
        self.in_component = method;
        self.ret = sig.ret;
        self.scopes = vec![HashMap::new()];
        self.loops.clear();
        self.out.clear();
        for ((_, name), ty) in f.params.iter().zip(&sig.params) {
            if let Err(e) = self.bind(name, *ty, f.line) {
                self.errors.push(e);
            }
        }
        let ends = self.block(&f.body);
        if sig.ret != Ty::Void && !ends {
            self.errors.push(Error::new(
                f.end_line,
                format!(
                    "`{}` can get here without returning {}",
                    f.name,
                    sig.ret.a()
                ),
            ));
        }
        let mut params: Vec<String> = Vec::new();
        if method {
            params.push("&mut self, cx: Cx".into());
        }
        for ((_, name), ty) in f.params.iter().zip(&sig.params) {
            params.push(format!("mut l_{name}: {}", ty.rust()));
        }
        // Checked above; Rust cannot see it through the labelled blocks.
        let tail = if sig.ret == Ty::Void {
            ""
        } else {
            "unreachable!()\n"
        };
        let name = if method {
            format!("m_{}", f.name)
        } else {
            format!("f_{}", f.name)
        };
        format!(
            "pub fn {name}({}) -> {} {{\n{}{tail}}}\n",
            params.join(", "),
            sig.ret.rust(),
            self.out
        )
    }

    fn component(&mut self, c: &Component, nodes: &[NodeFn], blocks: bool) -> String {
        // Defaults see no fields and no engine: they run before either exists.
        let (mut decl, mut init, mut info) = (String::new(), String::new(), String::new());
        for f in &c.fields {
            let Some(&ty) = self.fields.get(f.name.as_str()) else {
                continue;
            };
            self.in_component = false;
            self.scopes = vec![HashMap::new()];
            let value = match &f.default {
                None => Ok(match ty {
                    Ty::Vec3 => "Vec3::default()",
                    Ty::Bool => "false",
                    Ty::Int => "0",
                    Ty::MaybeEntity => "None",
                    _ => "0.0",
                }
                .to_string()),
                Some(e) => self.expr(e).and_then(|v| convert(v, ty, e.line)),
            };
            match value {
                Ok(v) => {
                    let _ = writeln!(init, "f_{}: {v},", f.name);
                }
                Err(e) => self.errors.push(e),
            }
            let (name, rust) = (&f.name, ty.rust());
            let _ = writeln!(decl, "f_{name}: {rust},");
            let _ = writeln!(
                info,
                "Field {{ name: Text::new({name:?}), ty: Text::new({:?}), offset: core::mem::offset_of!(State, f_{name}), size: core::mem::size_of::<{rust}>() }},",
                ty.name(),
            );
        }
        let mut methods = String::new();
        for m in &c.methods {
            methods.push_str(&self.function(m, true));
        }
        let has = |n: &str| c.methods.iter().any(|m| m.name == n);
        let start = if has("Start") {
            "(*s).m_Start(cx);"
        } else {
            ""
        };
        let update = if has("Update") {
            "(*s).m_Update(cx, b.dt);"
        } else {
            ""
        };
        let (inline, run) = if blocks {
            ("#[inline(never)]", BLOCKS)
        } else {
            ("#[inline(always)]", "rows(b, &at, 0, b.len, 0, 0)")
        };
        let (mut names, mut arms) = (String::new(), String::new());
        for (i, n) in nodes.iter().enumerate() {
            let _ = write!(names, "Text::new({:?}), ", n.signature());
            let args: Vec<String> = n
                .params
                .iter()
                .enumerate()
                .map(|(a, (_, ty))| match ty {
                    Ty::Int => format!("args[{a}][0] as i32"),
                    Ty::Bool => format!("args[{a}][0] != 0"),
                    Ty::Vec3 => format!("Vec3::new(f32::from_bits(args[{a}][0]), f32::from_bits(args[{a}][1]), f32::from_bits(args[{a}][2]))"),
                    _ => format!("f32::from_bits(args[{a}][0])"),
                })
                .collect();
            let _ = writeln!(
                arms,
                "{i} => {{ let args = core::slice::from_raw_parts(args, {}); s.m_{}(cx, {}) }}",
                n.params.len(),
                n.name,
                args.join(", ")
            );
        }
        format!(
            r#"
#[repr(C)]
pub struct State {{
{decl}}}
impl State {{
fn new() -> Self {{ Self {{ {init} }} }}
{methods}}}

unsafe extern "C" fn init(at: *mut u8) -> u32 {{
    match std::panic::catch_unwind(State::new) {{
        Ok(s) => {{ (at as *mut State).write(s); 0 }}
        Err(e) => e.downcast::<Failure>().map_or(1, |f| f.0.max(1)),
    }}
}}

type At = core::cell::Cell<(usize, usize)>;

/// Runs the rows from `i` on, `slot` is where the fields of that one should be.
/// Gives how far it came, and how many have moved by then.
{inline}
unsafe fn rows(b: &Batch, at: &At, i: usize, until: usize, slot: u32, mut movers: usize) -> (usize, usize) {{
    let started = |slot| Row::word(&Row::new(0, b.script, STARTED, slot));
    // What the next row reads as if it is a started one of this script and
    // its fields come right after those of the row before it. Most do.
    // `s` is always at the fields of the slot in `next`, so a row that
    // reads so needs no other test. The first may be of another script, whose
    // slots say nothing about these fields.
    let (mut next, mut s) = (started(slot), (b.states as *mut State).wrapping_add(slot as usize));
    let mut last = NOBODY;
    for i in i..until {{
        let mut moved = false;
        let cx = Cx::of(b, i, &mut moved, &mut last);
        let row = cx.row;
        let here = OnUnwind((i, movers), at);
        if Row::word(row) != next {{
            cold();
            let Row {{ script, flags, slot, .. }} = *row;
            if script != b.script || flags & !STARTED != 0 {{ return (i, movers); }}
            next = started(slot);
            s = (b.states as *mut State).add(slot as usize);
            if flags != STARTED {{
                {start}
                (*row).flags = STARTED;
            }}
        }}
        {update}
        next = next.wrapping_add(Row::NEXT_SLOT);
        s = s.wrapping_add(1);
        core::mem::forget(here);
        // While everybody moves nobody is written down, see `Batch::moved`.
        if movers != i {{
            *b.moved.add(movers) = (*row).entity;
        }} else if !moved {{
            everybody(b, i);
        }}
        movers += moved as usize;
    }}
    (until, movers)
}}

unsafe extern "C" fn update(b: *const Batch) -> usize {{
    let b = &*b;
    let at = At::new((0, 0));
    let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {{
        {run}
    }}));
    let (done, movers) = run.unwrap_or_else(|e| {{
        let (i, movers) = at.get();
        let (mut moved, mut last) = (true, NOBODY);
        let cx = Cx::of(b, i, &mut moved, &mut last);
        cx.stop(e);
        // It may have moved before it failed.
        *b.moved.add(movers) = (*cx.row).entity;
        (i + 1, movers + 1)
    }});
    *b.moved_len = movers;
    done
}}

unsafe extern "C" fn call(b: *const Batch, which: usize, args: *const [u32; 4]) {{
    let b = &*b;
    let (mut moved, mut last) = (false, NOBODY);
    let cx = Cx::of(b, 0, &mut moved, &mut last);
    let s = &mut *(b.states as *mut State).add((*cx.row).slot as usize);
    let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match which {{
        {arms}
        _ => {{}}
    }}));
    if let Err(e) = run {{ cx.stop(e) }}
    *b.moved_len = moved as usize;
}}

struct Shareable<T>(T);
unsafe impl<T> Sync for Shareable<T> {{}}
static FIELDS: Shareable<&[Field]> = Shareable(&[{info}]);
static NODES: Shareable<&[Text]> = Shareable(&[{names}]);
static MODULE: Shareable<Module> = Shareable(Module {{
    abi: ABI_VERSION,
    name: Text::new({name:?}),
    size: core::mem::size_of::<State>(),
    align: core::mem::align_of::<State>(),
    fields: FIELDS.0.as_ptr(),
    field_count: FIELDS.0.len(),
    nodes: NODES.0.as_ptr(),
    node_count: NODES.0.len(),
    init,
    update,
    call,
}});
#[no_mangle]
pub extern "C" fn claw_module() -> *const Module {{ &MODULE.0 }}
"#,
            name = c.name
        )
    }

    // --- statements --------------------------------------------------------

    fn local(&self, name: &str) -> Option<Ty> {
        self.scopes.iter().rev().find_map(|s| s.get(name)).copied()
    }

    fn bind(&mut self, name: &str, ty: Ty, line: u32) -> Res<()> {
        if self.local(name).is_some() {
            return err(
                line,
                format!("`{name}` already exists here; pick another name"),
            );
        }
        if taken(name) {
            return err(line, format!("the name `{name}` is already taken"));
        }
        if let Some(s) = self.scopes.last_mut() {
            s.insert(name.to_string(), ty);
        }
        Ok(())
    }

    fn label(&mut self) -> u32 {
        self.labels += 1;
        self.labels
    }

    /// Whether every way through it returns.
    fn block(&mut self, body: &[Stmt]) -> bool {
        self.scopes.push(HashMap::new());
        let mut ends = false;
        for s in body {
            // One bad statement should not hide the next one's mistake.
            match self.stmt(s) {
                Ok(e) => ends |= e,
                Err(e) => {
                    self.errors.push(e);
                    ends |= matches!(s.kind, StmtKind::Return(_));
                    // …nor cause a second message about what it declares.
                    if let StmtKind::Let(t, name, _) = &s.kind {
                        let ty = t.as_ref().and_then(|t| self.ty(t).ok());
                        if let (Some(ty), None) = (ty, self.local(name)) {
                            let _ = self.bind(name, ty, s.line);
                        }
                    }
                }
            }
        }
        self.scopes.pop();
        ends
    }

    fn stmt(&mut self, s: &Stmt) -> Res<bool> {
        let line = s.line;
        match &s.kind {
            StmtKind::Block(b) => {
                self.out.push_str("{\n");
                let ends = self.block(b);
                self.out.push_str("}\n");
                return Ok(ends);
            }
            StmtKind::Let(t, name, value) => {
                let value = self.expr(value)?;
                let (code, ty) = match t {
                    Some(t) => {
                        let ty = self.ty(t)?;
                        (convert(value, ty, line)?, ty)
                    }
                    None => value,
                };
                if ty == Ty::Void {
                    return err(line, "this gives no value to keep");
                }
                self.bind(name, ty, line)?;
                let _ = writeln!(self.out, "let mut l_{name}: {} = {code};", ty.rust());
            }
            StmtKind::Assign(target, op, value) => {
                let (place, ty) = self.place(target)?;
                let value = self.expr(value)?;
                let new = if op.is_empty() {
                    convert(value, ty, line)?
                } else {
                    // Read first, as written: the value may change the place.
                    let (before, _) = self.expr(target)?;
                    let (vcode, vty) = value;
                    let r = binary(op, ("a".into(), ty), ("v".into(), vty), line)?;
                    let code = convert(r, ty, line)?;
                    let _ = writeln!(
                        self.out,
                        "{{ let a = {before}; let v = {vcode}; let v = {code}; {place} = v; }}"
                    );
                    return Ok(false);
                };
                let _ = writeln!(self.out, "{{ let v = {new}; {place} = v; }}");
            }
            StmtKind::Expr(e) => {
                let ExprKind::Call(f, _) = &e.kind else {
                    return err(
                        line,
                        "this line does nothing; did you mean to assign it with `=`?",
                    );
                };
                let (code, _) = self.expr(e)?;
                let _ = writeln!(self.out, "{code};");
                return Ok(matches!(&f.kind, ExprKind::Name(n) if n == "Fail"));
            }
            StmtKind::If(cond, then, other) => {
                let done = self.label();
                let _ = writeln!(self.out, "'c{done}: {{");
                self.scopes.push(HashMap::new());
                let parens = self.condition(cond);
                let parens = parens.map(|n| (n, self.nested(then)));
                self.scopes.pop();
                let (parens, mut ends) = parens?;
                let _ = writeln!(self.out, "break 'c{done};\n{}", "}".repeat(parens));
                match other {
                    Some(o) => ends &= self.nested(o),
                    None => ends = false,
                }
                self.out.push_str("}\n");
                return Ok(ends);
            }
            StmtKind::While(cond, body, step) => {
                let turn = self.label();
                let _ = writeln!(self.out, "'l{turn}: loop {{");
                self.scopes.push(HashMap::new());
                let parens = self.condition(cond);
                let r = parens.inspect(|_| {
                    let _ = writeln!(self.out, "'b{turn}: {{");
                    self.loops.push(turn);
                    self.nested(body);
                    self.loops.pop();
                    self.out.push_str("}\n");
                    if let Some(s) = step {
                        self.nested(s);
                    }
                });
                self.scopes.pop();
                let _ = writeln!(
                    self.out,
                    "continue 'l{turn};\n{}break 'l{turn};\n}}",
                    "}".repeat(r?)
                );
            }
            StmtKind::Return(value) => {
                let code = match (value, self.ret) {
                    (None, Ty::Void) => String::new(),
                    (None, ty) => return err(line, format!("this function returns {}", ty.a())),
                    (Some(_), Ty::Void) => {
                        return err(line, "this function is `void` and returns nothing")
                    }
                    (Some(e), ty) => {
                        let v = self.expr(e)?;
                        convert(v, ty, line)?
                    }
                };
                let _ = writeln!(self.out, "return {code};");
                return Ok(true);
            }
            StmtKind::Break | StmtKind::Continue => {
                let brk = matches!(s.kind, StmtKind::Break);
                let Some(turn) = self.loops.last() else {
                    let word = if brk { "break" } else { "continue" };
                    return err(line, format!("`{word}` only works inside a loop"));
                };
                let _ = writeln!(self.out, "break '{}{turn};", if brk { 'l' } else { 'b' });
            }
        }
        Ok(false)
    }

    /// The body of an `if` or a loop: a scope of its own, braces or not.
    fn nested(&mut self, s: &Stmt) -> bool {
        match &s.kind {
            StmtKind::Block(b) => self.block(b),
            _ => self.block(std::slice::from_ref(s)),
        }
    }

    /// Opens an `if` for each part of an `&&` chain, so that a name bound by
    /// `is` is there for the parts after it. Returns the `}`s owed.
    fn condition(&mut self, cond: &Expr) -> Res<usize> {
        fn flatten<'e>(e: &'e Expr, out: &mut Vec<&'e Expr>) {
            match &e.kind {
                ExprKind::Binary("&&", a, b) => {
                    flatten(a, out);
                    flatten(b, out);
                }
                _ => out.push(e),
            }
        }
        let mut parts = Vec::new();
        flatten(cond, &mut parts);
        for p in &parts {
            if let ExprKind::Is(value, ty, name) = &p.kind {
                if ty != "Entity" {
                    return err(p.line, "`is` can only look for an `Entity` for now");
                }
                let (code, from) = self.expr(value)?;
                if from != Ty::MaybeEntity {
                    return err(
                        p.line,
                        format!(
                            "this is {}, not an `Entity?`, so there is nothing to check",
                            from.a()
                        ),
                    );
                }
                if !self.in_component {
                    return err(p.line, "entities only exist inside a component");
                }
                self.bind(name, Ty::Entity, p.line)?;
                let _ = writeln!(self.out, "if let Some(mut l_{name}) = cx.live({code}) {{");
            } else {
                let v = self.expr(p)?;
                if v.1 != Ty::Bool {
                    return err(
                        p.line,
                        format!("a condition must be true or false, this is {}", v.1.a()),
                    );
                }
                let _ = writeln!(self.out, "if {} {{", v.0);
            }
        }
        Ok(parts.len())
    }

    /// Something that can stand left of `=`.
    fn place(&mut self, e: &Expr) -> Res<Typed> {
        match &e.kind {
            ExprKind::Name(n) => {
                if let Some(ty) = self.local(n) {
                    return Ok((format!("l_{n}"), ty));
                }
                if self.in_component {
                    if let Some(ty) = self.fields.get(n.as_str()) {
                        return Ok((format!("self.f_{n}"), *ty));
                    }
                    if n == "Position" {
                        return Ok(("(*cx.position_mut())".into(), Ty::Vec3));
                    }
                }
                // For its message about a name that does not exist.
                self.expr(e)?;
                err(e.line, format!("`{n}` cannot be changed"))
            }
            ExprKind::Member(of, axis) => {
                let (place, ty) = self.place(of)?;
                Ok((format!("{place}.{}", axis_of(axis, ty, e.line)?), Ty::Float))
            }
            _ => err(e.line, "only a variable can stand left of `=`"),
        }
    }

    // --- expressions -------------------------------------------------------

    fn expr(&mut self, e: &Expr) -> Res<Typed> {
        let line = e.line;
        Ok(match &e.kind {
            // In parentheses, or `-2i32.wrapping_abs()` negates last.
            ExprKind::Int(v) => (format!("({v}i32)"), Ty::Int),
            ExprKind::Float(v) if v.is_finite() => (format!("{v:?}f32"), Ty::Float),
            ExprKind::Float(_) => return err(line, "this number is too large for a float"),
            ExprKind::Bool(v) => (v.to_string(), Ty::Bool),
            ExprKind::None => ("None::<Entity>".into(), Ty::MaybeEntity),
            ExprKind::Str(parts) => {
                let (mut pattern, mut args) = (String::new(), String::new());
                for p in parts {
                    match p {
                        StrPart::Text(t) => {
                            pattern.push_str(&t.replace('{', "{{").replace('}', "}}"))
                        }
                        StrPart::Expr(src) => {
                            let (code, ty) = self.expr(&parse_expr(src, line)?)?;
                            if matches!(ty, Ty::Entity | Ty::MaybeEntity | Ty::Void) {
                                return err(
                                    line,
                                    format!("`{src}` cannot be shown as text ({})", ty.name()),
                                );
                            }
                            pattern.push_str("{}");
                            let _ = write!(args, ", {code}");
                        }
                    }
                }
                (format!("format!({pattern:?}{args})"), Ty::Text)
            }
            ExprKind::Name(n) => self.name(n, line)?,
            ExprKind::Member(of, axis) => {
                let (code, ty) = self.expr(of)?;
                (format!("{code}.{}", axis_of(axis, ty, line)?), Ty::Float)
            }
            ExprKind::Unary(op, v) => {
                let (code, ty) = self.expr(v)?;
                match (*op, ty) {
                    ("-", Ty::Int) => (format!("({code}).wrapping_neg()"), ty),
                    ("-", Ty::Float | Ty::Vec3) => (format!("(-{code})"), ty),
                    ("!", Ty::Bool) => (format!("(!{code})"), ty),
                    _ => return err(line, format!("`{op}` does not work on {}", ty.a())),
                }
            }
            ExprKind::Cast(to, v) => {
                let (code, ty) = self.expr(v)?;
                if !matches!(ty, Ty::Int | Ty::Float) {
                    return err(line, format!("{} cannot become `{to}`", ty.a()));
                }
                match to.as_str() {
                    "int" => (format!("({code} as i32)"), Ty::Int),
                    _ => (format!("({code} as f32)"), Ty::Float),
                }
            }
            ExprKind::Binary(op, a, b) => {
                let (a, b) = (self.expr(a)?, self.expr(b)?);
                binary(op, a, b, line)?
            }
            ExprKind::Is(..) => {
                return err(
                    line,
                    "`is` works directly in the condition of an `if` or `while`, joined with `&&`",
                )
            }
            ExprKind::Call(f, args) => self.call(f, args, line)?,
        })
    }

    fn name(&mut self, n: &str, line: u32) -> Res<Typed> {
        if let Some(ty) = self.local(n) {
            // Every value is a copy; text is the only one Rust would move.
            let copy = if ty == Ty::Text { ".clone()" } else { "" };
            return Ok((format!("l_{n}{copy}"), ty));
        }
        if self.in_component {
            if let Some(ty) = self.fields.get(n) {
                // In braces it is a copy. Without them Rust borrows the
                // component, and `Field == Function()` would not build.
                return Ok((format!("({{ self.f_{n} }})"), *ty));
            }
            match n {
                "Position" => return Ok(("cx.position()".into(), Ty::Vec3)),
                "Self" => return Ok(("cx.entity()".into(), Ty::Entity)),
                _ => {}
            }
        } else if n == "Position" || n == "Self" || self.fields.contains_key(n) {
            return err(
                line,
                format!("`{n}` only exists inside the component's functions"),
            );
        }
        if self.methods.contains_key(n) || self.functions.contains_key(n) {
            return err(line, format!("`{n}` is a function; call it with `{n}()`"));
        }
        let known: HashSet<&str> = self
            .scopes
            .iter()
            .flat_map(|s| s.keys().map(String::as_str))
            .chain(self.fields.keys().copied())
            .chain(["Position", "Self"])
            .collect();
        let hint = unity(n).unwrap_or_else(|| suggest(n, known));
        err(line, format!("there is no `{n}` here{hint}"))
    }

    fn call(&mut self, f: &Expr, args: &[Expr], line: u32) -> Res<Typed> {
        if let ExprKind::Member(of, name) = &f.kind {
            let (code, ty) = self.expr(of)?;
            return match (ty, name.as_str(), args.len()) {
                (Ty::Vec3, "Length", given) => {
                    count("Length", 0, given, line)?;
                    Ok((format!("{code}.length()"), Ty::Float))
                }
                _ => err(line, format!("{} has no function `{name}`", ty.a())),
            };
        }
        let ExprKind::Name(name) = &f.kind else {
            return err(line, "this cannot be called");
        };
        let mut values = Vec::new();
        for a in args {
            values.push(self.expr(a)?);
        }

        let method = self.methods.get(name.as_str()).cloned();
        if method.is_some() && !self.in_component {
            return err(
                line,
                format!("`{name}` only exists inside the component's functions"),
            );
        }
        if let Some(sig) = method
            .clone()
            .or_else(|| self.functions.get(name.as_str()).cloned())
        {
            if sig.realm != Realm::Shared && sig.realm != self.realm {
                let place = |r| match r {
                    Realm::Client => "in the game",
                    Realm::Server => "on the server",
                    Realm::Shared => "on both sides",
                };
                return err(
                    line,
                    format!(
                        "`{name}` only runs {}, and this runs {}; mark `{name}` [Shared] to use it here",
                        place(sig.realm),
                        place(self.realm)
                    ),
                );
            }
            count(name, sig.params.len(), args.len(), line)?;
            let (mut lets, mut names) = (String::new(), Vec::new());
            for (i, (v, ty)) in values.into_iter().zip(&sig.params).enumerate() {
                let _ = write!(lets, "let a{i} = {}; ", convert(v, *ty, args[i].line)?);
                names.push(format!("a{i}"));
            }
            let target = if method.is_some() {
                names.insert(0, "cx".into());
                format!("self.m_{name}")
            } else {
                format!("self::f_{name}")
            };
            return Ok((
                format!("({{ {lets}{target}({}) }})", names.join(", ")),
                sig.ret,
            ));
        }
        let lines = args.iter().map(|a| a.line).collect();
        self.builtin(name, values, lines, line)
    }

    fn builtin(&mut self, name: &str, mut v: Vec<Typed>, lines: Vec<u32>, line: u32) -> Res<Typed> {
        let needs_engine = matches!(name, "Distance" | "PositionOf" | "FindEntity" | "Print");
        if needs_engine && !self.in_component {
            return err(line, format!("`{name}` only works inside a component"));
        }
        let given = v.len();
        // The next argument, with its own line for the message.
        let take = |v: &mut Vec<Typed>, ty: Ty| {
            let at = lines[given - v.len()];
            convert(v.remove(0), ty, at)
        };
        Ok(match name {
            "Abs" if given == 1 && v[0].1 == Ty::Int => {
                (format!("{}.wrapping_abs()", v[0].0), Ty::Int)
            }
            "Distance" | "PositionOf" | "FindEntity" | "Print" | "Fail" | "Sqrt" | "Sin"
            | "Cos" | "Floor" | "Abs" => {
                count(name, 1, given, line)?;
                match name {
                    "Distance" => (
                        format!(
                            "(cx.there({}, {line}) - cx.position()).length()",
                            take(&mut v, Ty::Entity)?
                        ),
                        Ty::Float,
                    ),
                    "PositionOf" => (
                        format!("cx.there({}, {line})", take(&mut v, Ty::Entity)?),
                        Ty::Vec3,
                    ),
                    "FindEntity" => (
                        format!("cx.find(&{})", take(&mut v, Ty::Text)?),
                        Ty::MaybeEntity,
                    ),
                    "Print" => (format!("cx.print(&{})", take(&mut v, Ty::Text)?), Ty::Void),
                    "Fail" => (
                        format!("fail({line}, {})", take(&mut v, Ty::Text)?),
                        Ty::Void,
                    ),
                    "Sin" | "Cos" => (
                        format!("{}({})", name.to_lowercase(), take(&mut v, Ty::Float)?),
                        Ty::Float,
                    ),
                    _ => (
                        format!("{}.{}()", take(&mut v, Ty::Float)?, name.to_lowercase()),
                        Ty::Float,
                    ),
                }
            }
            "Vec3" => {
                count(name, 3, given, line)?;
                (
                    format!(
                        "Vec3::new({}, {}, {})",
                        take(&mut v, Ty::Float)?,
                        take(&mut v, Ty::Float)?,
                        take(&mut v, Ty::Float)?
                    ),
                    Ty::Vec3,
                )
            }
            "Min" | "Max" | "Clamp" => {
                count(name, if name == "Clamp" { 3 } else { 2 }, given, line)?;
                let ty = if v.iter().all(|a| a.1 == Ty::Int) {
                    Ty::Int
                } else {
                    Ty::Float
                };
                let mut args = Vec::new();
                while !v.is_empty() {
                    args.push(take(&mut v, ty)?);
                }
                let code = match (name, ty) {
                    ("Clamp", Ty::Float) => {
                        format!("min(max({}, {}), {})", args[0], args[1], args[2])
                    }
                    // Not Rust's `clamp`, which panics when low is above high.
                    ("Clamp", _) => format!("{}.max({}).min({})", args[0], args[1], args[2]),
                    (_, Ty::Float) => {
                        format!("{}({}, {})", name.to_lowercase(), args[0], args[1])
                    }
                    _ => format!("{}.{}({})", args[0], name.to_lowercase(), args[1]),
                };
                (code, ty)
            }
            _ => {
                let known: HashSet<&str> = BUILTINS
                    .into_iter()
                    .chain(["Vec3"])
                    .chain(self.methods.keys().copied())
                    .chain(self.functions.keys().copied())
                    .collect();
                return err(
                    line,
                    format!(
                        "there is no function `{name}`{}",
                        unity(name).unwrap_or_else(|| suggest(name, known))
                    ),
                );
            }
        })
    }
}

/// The rows of a script that also runs in blocks. It goes from block to block
/// for as long as they are good, and then on for some rows as every script does.
///
/// Entities that seldom go together should not pay for trying it, nor those
/// with little to do. Each block that gives up or was not worth it is followed
/// by more single rows than the last, until four were good one after the other.
/// After a call in which none was, the next calls do not try.
const BLOCKS: &str = "\
use rt_blocks::{Bools, Floats, Lanes, LANES};
        use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
        static PAUSE: AtomicU32 = AtomicU32::new(0);
        let pause = PAUSE.load(Relaxed);
        if pause > 0 {
            PAUSE.store(pause - 1, Relaxed);
            return rows(b, &at, 0, b.len, 0, 0);
        }
        let (mut i, mut movers) = (0, 0);
        let (mut wait, mut works, mut in_line) = (LANES, false, 0);
        while i < b.len {
            let mut singles = LANES;
            if rt_blocks::in_a_row(b, i) {
                let s = (b.states as *mut State).add((*b.rows.add(i)).slot as usize);
                let mut block = blocks::Block::load(b, i, s);
                if block.m_Update(Bools::of(true), Floats::of(b.dt)).is_some() {
                    block.store(b, i, s);
                    movers = rt_blocks::block_moved(b, i, movers, block.moved);
                    i += LANES;
                    if block.work >= blocks::ENOUGH {
                        in_line += 1;
                        if in_line == 4 {
                            wait = LANES;
                        }
                        if !works {
                            works = true;
                            PAUSE.store(0, Relaxed);
                        }
                        continue;
                    }
                }
                if !works {
                    PAUSE.store(15, Relaxed);
                }
                in_line = 0;
                singles = wait;
                wait *= 4;
            }
            if i < b.len {
                let until = b.len.min(i + singles);
                let done;
                (done, movers) = rows(b, &at, i, until, (*b.rows.add(i)).slot, movers);
                if done < until {
                    return (done, movers);
                }
                i = done;
            }
        }
        (i, movers)";

/// Function names that Rust would refuse, where the server calls them.
const RUST_WORDS: [&str; 43] = [
    "as", "async", "await", "const", "crate", "dyn", "enum", "extern", "fn", "impl", "in", "let",
    "loop", "match", "mod", "move", "mut", "pub", "ref", "self", "static", "struct", "super",
    "trait", "type", "unsafe", "use", "where", "yield", "abstract", "become", "box", "do", "final",
    "gen", "try", "Self", "macro", "override", "priv", "typeof", "unsized", "virtual",
];

fn count(name: &str, wanted: usize, given: usize, line: u32) -> Res<()> {
    if wanted == given {
        return Ok(());
    }
    let s = if wanted == 1 { "" } else { "s" };
    err(
        line,
        format!("`{name}` takes {wanted} value{s}, this gives it {given}"),
    )
}

pub(crate) fn axis_of(name: &str, ty: Ty, line: u32) -> Res<&'static str> {
    match (ty, name) {
        (Ty::Vec3, "X") => Ok("x"),
        (Ty::Vec3, "Y") => Ok("y"),
        (Ty::Vec3, "Z") => Ok("z"),
        (Ty::Vec3, "Length") => err(line, "`Length` is a function; call it with `Length()`"),
        (Ty::Vec3, _) => err(line, format!("a Vec3 has `X`, `Y` and `Z`, not `{name}`")),
        _ => err(line, format!("{} has no `{name}`", ty.a())),
    }
}

/// `value` as a `to`: the same type, or one of the two safe widenings.
fn convert((code, from): Typed, to: Ty, line: u32) -> Res<String> {
    match (from, to) {
        _ if from == to => Ok(code),
        (Ty::Int, Ty::Float) => Ok(format!("({code} as f32)")),
        (Ty::Entity, Ty::MaybeEntity) => Ok(format!("Some({code})")),
        (Ty::Float, Ty::Int) => err(
            line,
            "a float does not fit in an int; drop the fraction with `(int)`",
        ),
        (Ty::MaybeEntity, Ty::Entity) => err(
            line,
            "this may be empty; check it first with `if (value is Entity name)`",
        ),
        (Ty::Int | Ty::Float | Ty::Bool | Ty::Vec3, Ty::Text) => {
            err(line, "this needs text; show a value with `$\"{value}\"`")
        }
        _ => err(line, format!("this needs {}, not {}", to.a(), from.a())),
    }
}

fn binary(op: &str, a: Typed, b: Typed, line: u32) -> Res<Typed> {
    use Ty::*;
    let bad = || {
        if op == "+" && (a.1 == Text || b.1 == Text) {
            return err(line, "put text together with `$\"{first}{second}\"`");
        }
        err(
            line,
            format!("`{op}` does not work between {} and {}", a.1.a(), b.1.a()),
        )
    };
    let both_numbers = matches!((a.1, b.1), (Int | Float, Int | Float));
    let ty = if a.1 == Int && b.1 == Int { Int } else { Float };
    match op {
        "&&" | "||" if a.1 == Bool && b.1 == Bool => Ok((format!("({} {op} {})", a.0, b.0), Bool)),
        "==" | "!=" if a.1 == b.1 && matches!(a.1, Bool | Entity | MaybeEntity | Vec3) => {
            Ok((format!("({} {op} {})", a.0, b.0), Bool))
        }
        "==" | "!=" if matches!((a.1, b.1), (Entity, MaybeEntity) | (MaybeEntity, Entity)) => {
            let (a, b) = (
                convert(a, MaybeEntity, line)?,
                convert(b, MaybeEntity, line)?,
            );
            Ok((format!("({a} {op} {b})"), Bool))
        }
        "==" | "!=" | "<" | ">" | "<=" | ">=" if both_numbers => {
            // Parenthesised, or Rust reads `x as f32 < y` as a type.
            Ok((
                format!(
                    "(({}) {op} ({}))",
                    convert(a, ty, line)?,
                    convert(b, ty, line)?
                ),
                Bool,
            ))
        }
        "+" | "-" if a.1 == Vec3 && b.1 == Vec3 => Ok((format!("({} {op} {})", a.0, b.0), Vec3)),
        "*" | "/" if a.1 == Vec3 && matches!(b.1, Int | Float) => {
            Ok((format!("({} {op} {})", a.0, convert(b, Float, line)?), Vec3))
        }
        "*" if b.1 == Vec3 && matches!(a.1, Int | Float) => {
            // Left before right, as written.
            Ok((
                format!("({{ let k = {}; {} * k }})", convert(a, Float, line)?, b.0),
                Vec3,
            ))
        }
        "+" | "-" | "*" | "/" | "%" if both_numbers && ty == Int => Ok((
            match op {
                "+" => format!("({}).wrapping_add({})", a.0, b.0),
                "-" => format!("({}).wrapping_sub({})", a.0, b.0),
                "*" => format!("({}).wrapping_mul({})", a.0, b.0),
                // `fail` differs between the game and the server.
                "/" => format!(
                    "div({}, {}).unwrap_or_else(|| fail({line}, \"divided by zero\".into()))",
                    a.0, b.0
                ),
                _ => format!(
                    "rem({}, {}).unwrap_or_else(|| fail({line}, \"divided by zero\".into()))",
                    a.0, b.0
                ),
            },
            Int,
        )),
        "+" | "-" | "*" | "/" | "%" if both_numbers => Ok((
            format!(
                "({} {op} {})",
                convert(a, Float, line)?,
                convert(b, Float, line)?
            ),
            Float,
        )),
        _ => bad(),
    }
}

/// What takes the place of a name that Unity or C# would have here.
fn unity(name: &str) -> Option<String> {
    let hint = match name {
        "transform" | "Transform" => "this entity's place is `Position`, others' `PositionOf(it)`",
        "gameObject" | "this" => "this entity is `Self`",
        "GameObject" => "it is an `Entity?` here",
        "Debug" | "Console" => "write to the console with `Print(\"…\")`",
        "Mathf" | "Math" | "MathF" => "maths needs no prefix: `Sqrt(x)`, `Clamp(x, 0, 1)`",
        "Time" => "the seconds since the last frame are the `dt` of `Update(float dt)`",
        "Vector3" => "it is `Vec3` here",
        "Input" => "scripts cannot read input yet; let a graph call a [Node] function",
        "string" | "String" => {
            "text only lives in a `var` inside a function for now: `var name = \"…\";`"
        }
        "double" => "use `float`",
        "var" => "a field needs its type, as in `float speed = 1;`",
        _ => return None,
    };
    Some(format!("; {hint}"))
}

/// `; did you mean …?`, if some name is close.
fn suggest<'s>(got: &str, names: impl IntoIterator<Item = &'s str>) -> String {
    let distance = |a: &str, b: &str| {
        let (a, b) = (a.to_lowercase(), b.to_lowercase());
        let b: Vec<char> = b.chars().collect();
        let mut row: Vec<usize> = (0..=b.len()).collect();
        for (i, ca) in a.chars().enumerate() {
            let mut diagonal = row[0];
            row[0] = i + 1;
            for (j, cb) in b.iter().enumerate() {
                let cost = diagonal + usize::from(ca != *cb);
                diagonal = row[j + 1];
                row[j + 1] = cost.min(diagonal + 1).min(row[j] + 1);
            }
        }
        row[b.len()]
    };
    names
        .into_iter()
        .map(|n| (distance(got, n), n))
        .filter(|(d, _)| *d <= 1 + got.len() / 4)
        .min()
        .map(|(_, n)| format!("; did you mean `{n}`?"))
        .unwrap_or_default()
}

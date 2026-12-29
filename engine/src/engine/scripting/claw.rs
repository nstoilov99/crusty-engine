//! Running Claw scripts (M21.1, prototype).
//!
//! A `.claw` file becomes Rust (the `claw` crate), `rustc` makes that a
//! library, and this module loads it and calls it. A saved script goes the
//! same way on a background thread while the game runs, and takes over between
//! two frames.
//!
//! # Where a script's fields live
//!
//! Next to each other in [`ClawRuntime`], one block per script, laid out by
//! the compiled script. Its library describes them ([`Module::fields`]), which
//! is how their values move into the next version. The entity carries only a
//! [`ClawInstance`] that says which script and which slot.
//!
//! # What is unsafe here, and why it holds
//!
//! - A library is never unloaded, so nothing it handed out can dangle.
//! - Scripts run while the system has the world to itself. Column pointers are
//!   taken under hecs' borrow and used after it, which is sound as long as
//!   nothing changes the world's structure in between: scripts cannot, and
//!   what they ask for is applied after the last one ran.
//! - A library trusts the slot in a row. Only [`ClawScriptSystem`] makes rows,
//!   with a slot its runtime has, and slots only grow in number. Rows that
//!   another [`ClawRuntime`] numbered are gone before a script runs, see
//!   [`ClawScriptSystem::looked`].

use std::collections::{BTreeMap, HashSet};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use claw::rt_core::Vec3 as ScriptVec3;
use claw::rt_host::{Batch, Field, Host, Module, Row, Seen, ABI_VERSION, SEEN, STARTED, STOPPED};
use node_graph_exec::{LogLevel, Value};

use super::log_sink::{flush_logs, GraphLogEntry};
use super::{claw_script_changes, ClawScript};
use crate::engine::ecs::commands::CommandBuffer;
use crate::engine::ecs::components::{name_of, Name, Transform};
use crate::engine::ecs::resources::{Resources, Time};
use crate::engine::ecs::schedule::System;

/// Scripts live here, below the content root.
pub const SCRIPT_DIR: &str = "scripts";

/// How often the background thread looks for a saved file.
const POLL: Duration = Duration::from_millis(30);
/// How long a changed file is left alone before it is read.
const SETTLE: Duration = Duration::from_millis(10);

/// How many entities one call runs at most: as many as `moved` has room for,
/// and few enough that going over them again to mark them is quick.
const PER_CALL: usize = 256;

/// In how many frames everybody's [`ClawScript`] is looked at once.
const TURNS: usize = 64;

/// A running script on its entity. Never serialized: its absence is what makes
/// the runner start the script.
#[repr(transparent)]
#[derive(Debug)]
pub struct ClawInstance(Row);

impl ClawInstance {
    /// Which of its script's blocks of fields it has.
    pub fn slot(&self) -> u32 {
        self.0.slot
    }
}

/// A graph's call to a `[Node]` function, waiting for the scripts to run.
#[derive(Debug, Clone)]
pub struct ScriptCall {
    pub entity: hecs::Entity,
    pub component: String,
    /// As in [`node_graph_exec::Effect::CallScript`].
    pub signature: String,
    pub args: Vec<Value>,
}

// ---------------------------------------------------------------------------
// Building
// ---------------------------------------------------------------------------

/// A loaded library's description. It lives as long as the process.
#[derive(Clone, Copy)]
struct Library(&'static Module);
// SAFETY: the pointers inside lead to the library's read-only data.
unsafe impl Send for Library {}
unsafe impl Sync for Library {}

impl Library {
    fn fields(&self) -> &'static [Field] {
        // SAFETY: the library says so, and `load` checked its version.
        unsafe { std::slice::from_raw_parts(self.0.fields, self.0.field_count) }
    }
    fn node(&self, signature: &str) -> Option<usize> {
        // SAFETY: as above.
        let nodes = unsafe { std::slice::from_raw_parts(self.0.nodes, self.0.node_count) };
        nodes.iter().position(|n| unsafe { n.get() } == signature)
    }
    fn name(&self) -> &'static str {
        // SAFETY: as above.
        unsafe { self.0.name.get() }
    }
}

/// A finished build, good or bad.
struct Built {
    path: String,
    /// `None` for a file that only holds functions.
    result: Result<Option<Library>, String>,
    noticed: Instant,
}

/// `.claw` files below the content root, as `scripts/Door.claw`.
fn script_files(content_root: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let mut dirs = vec![content_root.join(SCRIPT_DIR)];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|e| e == "claw") {
                if let Ok(rel) = path.strip_prefix(content_root) {
                    out.push((super::normalize_graph_path(&rel.to_string_lossy()), path));
                }
            }
        }
    }
    out.sort();
    out
}

/// Every script that compiles. Quick: this stops before `rustc`.
fn scan(content_root: &Path) -> Vec<claw::Script> {
    script_files(content_root)
        .iter()
        .filter_map(|(_, path)| claw::compile(&std::fs::read_to_string(path).ok()?).ok())
        .collect()
}

/// A node for each `[Node]` function, `claw.Door.Lock`. Of two scripts whose
/// components share a name, the first by path has it.
pub fn graph_nodes(
    content_root: &Path,
) -> Vec<(node_graph_types::NodeDescriptor, node_graph_exec::NodeImpl)> {
    use node_graph_types::{
        NodeDescriptor, NodeRealm, PinDescriptor, PinType, EXEC_IN_PIN, EXEC_OUT_PIN,
        SCRIPT_ARG_PREFIX, SCRIPT_NODE_PREFIX,
    };
    let mut out = Vec::new();
    let mut taken = HashSet::new();
    for script in scan(content_root) {
        let Some(component) = script.component else {
            continue;
        };
        for f in script.nodes {
            let id = format!("{SCRIPT_NODE_PREFIX}{component}.{}", f.name);
            if !taken.insert(id.clone()) {
                println!(
                    "[script] two scripts have a `{component}` with a [Node] `{}`; graphs get the first",
                    f.name
                );
                continue;
            }
            let entity = PinDescriptor::new("entity", "Entity", PinType::Entity)
                .with_doc("Whose script to call. Left open, the graph's own entity.");
            let mut inputs = vec![
                PinDescriptor::new(EXEC_IN_PIN, "Exec", PinType::Exec),
                entity,
            ];
            let mut pins = Vec::new();
            for (name, ty) in &f.params {
                let ty = match ty {
                    claw::Ty::Int => PinType::Int,
                    claw::Ty::Bool => PinType::Bool,
                    claw::Ty::Vec3 => PinType::Vec3,
                    claw::Ty::Float => PinType::Float,
                    // The compiler lets no other type into a [Node] function.
                    _ => continue,
                };
                let slug = format!("{SCRIPT_ARG_PREFIX}{name}");
                inputs.push(PinDescriptor::new(&slug, name, ty));
                pins.push(slug);
            }
            let descriptor = NodeDescriptor {
                id,
                name: format!("{component}: {}", f.name),
                category: "Scripts".into(),
                version: 1,
                inputs,
                outputs: vec![PinDescriptor::new(EXEC_OUT_PIN, "Exec", PinType::Exec)],
                pure: false,
                realm: NodeRealm::Client,
                deterministic: false,
                doc: Some(format!("Calls `{}` of the {component} script.", f.name)),
                preview: None,
            };
            let node = node_graph_exec::nodes::CallScript {
                component: component.clone(),
                signature: f.signature(),
                pins,
            };
            out.push((descriptor, node_graph_exec::NodeImpl::impure(node)));
        }
    }
    out
}

fn build(source: &str, stem: &str, cache: &Path) -> Result<Option<Library>, String> {
    let script = claw::compile(source).map_err(|errors| {
        let lines: Vec<String> = errors.iter().map(|e| e.to_string()).collect();
        lines.join("\n")
    })?;
    if script.component.is_none() {
        return Ok(None);
    }
    // Named by content, so an unchanged script needs no build and no name is
    // ever reused for a library that is already loaded.
    let hash = script
        .client
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
        });
    let library = cache.join(format!(
        "{stem}-{hash:016x}{}",
        std::env::consts::DLL_SUFFIX
    ));
    // Each open scene has a runtime, and all of them see the script change: the
    // first builds it and the others wait for that.
    static BUILDING: Mutex<BTreeMap<PathBuf, Arc<Mutex<()>>>> = Mutex::new(BTreeMap::new());
    let turn = {
        let mut all = BUILDING.lock().unwrap_or_else(|e| e.into_inner());
        all.entry(library.clone()).or_default().clone()
    };
    let _turn = turn.lock().unwrap_or_else(|e| e.into_inner());
    // One that does not load was damaged on disk, and is built again.
    let cached = library.exists().then(|| load(&library));
    let loaded = match cached {
        Some(Ok(l)) => l,
        _ => {
            rustc(&script.client, &library, cache)?;
            load(&library)?
        }
    };
    // Defaults give the same answer every time, so one that fails is found
    // here and not in the running game.
    let mut state = vec![0u64; loaded.0.size.div_ceil(8)];
    // SAFETY: room for one state, aligned as `load` checked.
    match unsafe { (loaded.0.init)(state.as_mut_ptr().cast()) } {
        0 => Ok(Some(loaded)),
        line => Err(format!(
            "line {line}: a field's default value cannot be worked out: it divides by zero or calls `Fail`"
        )),
    }
}

/// Builds in a folder of its own and moves the finished library into place:
/// two copies of a script, or two editors, may be building the same one.
fn rustc(source: &str, library: &Path, cache: &Path) -> Result<(), String> {
    static BUILDS: AtomicU32 = AtomicU32::new(0);
    let n = BUILDS.fetch_add(1, Ordering::Relaxed);
    let dir = cache.join(format!("building-{}-{n}", std::process::id()));
    let result = rustc_in(&dir, source, library);
    let _ = std::fs::remove_dir_all(&dir);
    result
}

fn rustc_in(dir: &Path, source: &str, library: &Path) -> Result<(), String> {
    let io = |e: std::io::Error| format!("cannot write the compiled script: {e}");
    std::fs::create_dir_all(dir).map_err(io)?;
    let (rust, partial) = (dir.join("script.rs"), dir.join("library"));
    std::fs::write(&rust, source).map_err(io)?;
    let output = std::process::Command::new("rustc")
        .args([
            "--edition=2021",
            "--crate-type=cdylib",
            "--crate-name=script",
        ])
        .args(["-Copt-level=3", "-Ccodegen-units=1", "-Cpanic=abort"])
        // Of the standard library, ten times the size of the script.
        .arg("-Cstrip=debuginfo")
        .arg("-o")
        .args([&partial, &rust])
        .output()
        .map_err(|e| format!("Claw needs the Rust compiler, and `rustc` did not start: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "this is a bug in the Claw compiler, not in the script; rustc said:\n{}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    match std::fs::rename(&partial, library) {
        // Another build of the same source was first, and Windows does not
        // replace a library in use.
        Err(_) if load(library).is_ok() => Ok(()),
        r => r.map_err(io),
    }
}

fn load(path: &Path) -> Result<Library, String> {
    // An absolute path, or the system would search its own folders for it.
    let path = std::path::absolute(path).map_err(|e| e.to_string())?;
    // SAFETY: the library was built by `rustc` above from generated code. It
    // has no constructors, and `claw_module` returns a pointer to a static.
    unsafe {
        let library = libloading::Library::new(&path).map_err(|e| e.to_string())?;
        let library = Box::leak(Box::new(library));
        let module: libloading::Symbol<unsafe extern "C" fn() -> *const Module> =
            library.get(b"claw_module").map_err(|e| e.to_string())?;
        let module = &*module();
        if module.abi != ABI_VERSION || module.align > align_of::<u64>() {
            return Err("the compiled script is for another engine version".into());
        }
        Ok(Library(module))
    }
}

/// Builds every script once, then whichever changes, until told to stop.
fn worker(root: PathBuf, cache: PathBuf, out: Sender<Option<Built>>, stop: Arc<AtomicBool>) {
    let mut seen: BTreeMap<String, (SystemTime, u64)> = BTreeMap::new();
    let mut first = true;
    while !stop.load(Ordering::Relaxed) {
        let changed: Vec<(String, PathBuf)> = script_files(&root)
            .into_iter()
            .filter(|(rel, path)| {
                let Ok(meta) = std::fs::metadata(path) else {
                    return false;
                };
                let now = (
                    meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                    meta.len(),
                );
                // Empty means an editor has opened it to write and is not done.
                now.1 > 0 && seen.insert(rel.clone(), now) != Some(now)
            })
            .collect();
        let noticed = Instant::now();
        // Whoever writes a file in two steps gets the time for the second.
        if !first && !changed.is_empty() {
            std::thread::sleep(SETTLE);
        }
        // Side by side, but no more than half the machine: a game is running.
        let threads = std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).max(1));
        for group in changed.chunks(threads) {
            std::thread::scope(|s| {
                for (rel, path) in group {
                    let (out, cache) = (out.clone(), &cache);
                    s.spawn(move || {
                        let result = std::fs::read_to_string(path)
                            .map_err(|e| e.to_string())
                            .and_then(|source| {
                                let stem = path.file_stem().unwrap_or_default().to_string_lossy();
                                build(&source, &stem, cache)
                            });
                        let _ = out.send(Some(Built {
                            path: rel.clone(),
                            result,
                            noticed,
                        }));
                    });
                }
            });
        }
        if first {
            // Marks the end of the first round, see `ClawRuntime::receive`.
            first = false;
            if out.send(None).is_err() {
                return;
            }
        }
        std::thread::sleep(POLL);
    }
}

// ---------------------------------------------------------------------------
// Runtime
// ---------------------------------------------------------------------------

struct LoadedScript {
    path: String,
    library: Option<Library>,
    /// The fields of every instance. `u64`s for the alignment.
    states: Vec<u64>,
    /// Who has each slot; `None` is free, and then it is in `free` too.
    owners: Vec<Option<hecs::Entity>>,
    free: Vec<usize>,
    /// Why nothing can run it, until somebody who wants to has been told.
    unusable: Option<&'static str>,
}

impl LoadedScript {
    fn state(&mut self, slot: usize, size: usize) -> *mut u8 {
        // SAFETY: `states` is grown with `owners`, so the slot is inside.
        unsafe { self.states.as_mut_ptr().cast::<u8>().add(slot * size) }
    }

    fn take_slot(&mut self, library: Library, entity: hecs::Entity) -> u32 {
        let slot = self.free.pop().unwrap_or_else(|| {
            self.owners.push(None);
            self.owners.len() - 1
        });
        self.owners[slot] = Some(entity);
        let size = library.0.size;
        self.states
            .resize((self.owners.len() * size).div_ceil(8), 0);
        // SAFETY: a slot of this library's size and alignment.
        unsafe { (library.0.init)(self.state(slot, size)) };
        slot as u32
    }

    /// Put a new version in place. A field keeps its value if the new version
    /// has one of the same name and type; one still at its old default takes
    /// the new default, so that editing a default shows at once.
    fn replace(&mut self, new: Library) {
        let Some(old) = self.library.replace(new) else {
            return;
        };
        let (old_size, new_size) = (old.0.size, new.0.size);
        let kept: Vec<(&Field, &Field)> = new
            .fields()
            .iter()
            .filter_map(|n| {
                // SAFETY: text in libraries that stay loaded.
                let same = |o: &&Field| unsafe {
                    o.name.get() == n.name.get() && o.ty.get() == n.ty.get()
                };
                old.fields().iter().find(same).map(|o| (o, n))
            })
            .collect();
        let mut defaults = vec![0u64; old_size.div_ceil(8)];
        let mut states = vec![0u64; (self.owners.len() * new_size).div_ceil(8)];
        // SAFETY: both buffers hold a state of their library's size per slot,
        // and a field lies inside the state it was described for.
        unsafe {
            (old.0.init)(defaults.as_mut_ptr().cast());
            let defaults = defaults.as_ptr().cast::<u8>();
            for slot in 0..self.owners.len() {
                let from = self.states.as_ptr().cast::<u8>().add(slot * old_size);
                let to = states.as_mut_ptr().cast::<u8>().add(slot * new_size);
                (new.0.init)(to);
                for (o, n) in &kept {
                    let bytes =
                        |at: *const u8| std::slice::from_raw_parts(at.add(o.offset), o.size);
                    if bytes(from) != bytes(defaults) {
                        std::ptr::copy_nonoverlapping(from.add(o.offset), to.add(n.offset), o.size);
                    }
                }
            }
        }
        self.states = states;
    }
}

/// Resource: every script and the state of everything that runs one.
pub struct ClawRuntime {
    scripts: Vec<LoadedScript>,
    calls: Vec<ScriptCall>,
    /// No other runtime of this process has it.
    id: u64,
    builds: Mutex<Receiver<Option<Built>>>,
    /// The first round of builds is in.
    ready: bool,
    stop: Arc<AtomicBool>,
    /// From noticing the last changed file to running it.
    pub last_reload: Option<Duration>,
    /// Good builds put in place so far, first ones included.
    pub loads: u64,
    /// The last thing that went wrong, for tests and tools.
    pub last_error: Option<String>,
}

impl Drop for ClawRuntime {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl ClawRuntime {
    /// Starts building the scripts below `content_root` in the background.
    pub fn new(content_root: &Path, cache: &Path) -> Self {
        let (sender, receiver) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let args = (
            content_root.to_path_buf(),
            cache.to_path_buf(),
            stop.clone(),
        );
        std::thread::spawn(move || worker(args.0, args.1, sender, args.2));
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        Self {
            scripts: Vec::new(),
            calls: Vec::new(),
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            builds: Mutex::new(receiver),
            ready: false,
            stop,
            last_reload: None,
            loads: 0,
            last_error: None,
        }
    }

    pub fn call(&mut self, call: ScriptCall) {
        self.calls.push(call);
    }

    fn index(&mut self, path: &str) -> usize {
        if let Some(at) = self.scripts.iter().position(|s| s.path == path) {
            return at;
        }
        self.scripts.push(LoadedScript {
            path: path.to_string(),
            library: None,
            states: Vec::new(),
            owners: Vec::new(),
            free: Vec::new(),
            unusable: Some("will not run: there is no such script"),
        });
        self.scripts.len() - 1
    }

    /// Finished builds. The first round is waited for, so that a scene starts
    /// with its scripts and a headless run is the same every time; later ones
    /// are picked up when they are done.
    fn receive(&mut self) -> Vec<Built> {
        let mut out = Vec::new();
        let builds = match self.builds.get_mut() {
            Ok(b) => b,
            Err(poisoned) => poisoned.into_inner(),
        };
        while !self.ready {
            match builds.recv() {
                Ok(Some(b)) => out.push(b),
                Ok(None) | Err(_) => self.ready = true,
            }
        }
        out.extend(builds.try_iter().flatten());
        out
    }
}

/// What the callbacks below work on while scripts run.
struct HostCtx<'a> {
    world: &'a hecs::World,
    said: Vec<(hecs::Entity, LogLevel, u32, String)>,
}

unsafe fn text(ptr: *const u8, len: usize) -> String {
    String::from_utf8_lossy(std::slice::from_raw_parts(ptr, len)).into_owned()
}

unsafe extern "C" fn host_position(ctx: *mut c_void, entity: u64) -> *const ScriptVec3 {
    let world = (*ctx.cast::<HostCtx>()).world;
    let transform = hecs::Entity::from_bits(entity).and_then(|e| world.get::<&Transform>(e).ok());
    // `glam::Vec3` is three `f32`s in `repr(C)`, as the script's is.
    transform.map_or(std::ptr::null(), |t| (&raw const t.position).cast())
}

unsafe extern "C" fn host_find(ctx: *mut c_void, ptr: *const u8, len: usize) -> u64 {
    let world = (*ctx.cast::<HostCtx>()).world;
    let wanted = std::slice::from_raw_parts(ptr, len);
    // The lowest id, not the first met: hecs' order changes from run to run.
    let found = world
        .query::<&Name>()
        .iter()
        .filter(|(_, n)| n.0.as_bytes() == wanted)
        .map(|(e, _)| e)
        .min();
    found.map_or(0, |e| e.to_bits().get())
}

unsafe extern "C" fn host_print(ctx: *mut c_void, entity: u64, ptr: *const u8, len: usize) {
    if let Some(e) = hecs::Entity::from_bits(entity) {
        let line = (e, LogLevel::Info, 0, text(ptr, len));
        (*ctx.cast::<HostCtx>()).said.push(line);
    }
}

unsafe extern "C" fn host_failed(
    ctx: *mut c_void,
    entity: u64,
    line: u32,
    ptr: *const u8,
    len: usize,
) {
    if let Some(e) = hecs::Entity::from_bits(entity) {
        let line = (e, LogLevel::Error, line, text(ptr, len));
        (*ctx.cast::<HostCtx>()).said.push(line);
    }
}

fn report(logs: &mut Vec<GraphLogEntry>, level: LogLevel, script: &str, who: &str, what: String) {
    GraphLogEntry::script(level, script, who, what).emit(logs);
}

/// Runs every [`ClawScript`].
#[derive(Default)]
pub struct ClawScriptSystem {
    /// Entities already told that they need a Transform.
    unplaced: HashSet<hecs::Entity>,
    /// The runtime, and [`claw_script_changes`], when all scripts were last
    /// looked at.
    looked: Option<(u64, u32)>,
    /// Which of every [`TURNS`] blocks is looked at in this frame.
    turn: usize,
}

impl System for ClawScriptSystem {
    /// Puts finished builds in place and starts whatever has no instance yet.
    fn prepare(
        &mut self,
        world: &hecs::World,
        resources: &mut Resources,
        commands: &mut CommandBuffer,
    ) {
        let Some(rt) = resources.get_mut::<ClawRuntime>() else {
            return;
        };
        let mut logs = Vec::new();
        let starting = !rt.ready;
        for built in rt.receive() {
            let at = rt.index(&built.path);
            rt.scripts[at].unusable = None;
            let result = match built.result {
                Ok(None) if rt.scripts[at].library.is_some() => {
                    Err("there is no `component` in it any more".into())
                }
                r => r,
            };
            match result {
                Err(why) => {
                    let kept = if rt.scripts[at].library.is_some() {
                        "\nThe version before it keeps running."
                    } else {
                        ""
                    };
                    rt.last_error = Some(why.clone());
                    report(&mut logs, LogLevel::Error, &built.path, "save", why + kept);
                }
                Ok(None) => {
                    let why = "will not run: there is no `component` in the script";
                    rt.scripts[at].unusable = Some(why);
                }
                Ok(Some(library)) => {
                    rt.scripts[at].replace(library);
                    // A new version is a new chance for whoever had stopped.
                    for (_, i) in world.query::<&mut ClawInstance>().iter() {
                        if i.0.script as usize == at {
                            i.0.flags &= !STOPPED;
                        }
                    }
                    rt.loads += 1;
                    let took = built.noticed.elapsed();
                    rt.last_reload = Some(took);
                    // The first round is not news.
                    if !starting {
                        let what = format!("new version running after {} ms", took.as_millis());
                        report(&mut logs, LogLevel::Info, &built.path, "save", what);
                    }
                }
            }
        }

        // Taken off, switched off or pointed at another script while playing.
        // Looking at every script costs more than running a small one, so that
        // is only done after a change. A component moved here from another entity
        // is not noticed as one, so every frame looks at a few in turn as well.
        // The same look takes off what another runtime left on an entity.
        let without = world.query::<()>().with::<&ClawInstance>();
        for (entity, ()) in without.without::<&ClawScript>().iter() {
            commands.remove::<ClawInstance>(entity);
        }
        let now = Some((rt.id, claw_script_changes()));
        let before = std::mem::replace(&mut self.looked, now);
        let changed = before != now;
        if before.is_none_or(|(id, _)| id != rt.id) {
            // Another world, where the same ids are other entities.
            self.unplaced.clear();
        }
        self.turn = (self.turn + 1) % TURNS;
        let mut running = world.query::<(&ClawInstance, &ClawScript)>();
        for (n, batch) in running.iter_batched(PER_CALL as u32).enumerate() {
            if !changed && n % TURNS != self.turn {
                continue;
            }
            for (entity, (i, script)) in batch {
                let of = rt.scripts.get(i.0.script as usize);
                let right = of.is_some_and(|of| {
                    of.owners.get(i.0.slot as usize) == Some(&Some(entity))
                        && script.is_runnable()
                        && script.script() == of.path
                });
                if !right {
                    commands.remove::<ClawInstance>(entity);
                }
            }
        }

        let mut swept = false;
        for (entity, (script, placed)) in world
            .query::<(&ClawScript, hecs::Satisfies<&Transform>)>()
            .without::<&ClawInstance>()
            .iter()
        {
            if !script.is_runnable() {
                continue;
            }
            if !placed {
                if self.unplaced.insert(entity) {
                    let why = "will not run: a script needs an entity with a Transform".into();
                    let who = name_of(world, entity);
                    report(&mut logs, LogLevel::Error, script.script(), &who, why);
                }
                continue;
            }
            // Free what despawned entities left behind, once, and only on a
            // frame that needs room.
            if !std::mem::replace(&mut swept, true) {
                for (at, s) in rt.scripts.iter_mut().enumerate() {
                    for (slot, owner) in s.owners.iter_mut().enumerate() {
                        let Some(entity) = *owner else {
                            continue;
                        };
                        let here = world.get::<&ClawInstance>(entity);
                        if !here.is_ok_and(|i| (i.0.script, i.0.slot) == (at as u16, slot as u32)) {
                            *owner = None;
                            s.free.push(slot);
                        }
                    }
                }
            }
            let at = rt.index(script.script());
            // A build that failed has been reported.
            if let Some(why) = rt.scripts[at].unusable.take() {
                rt.last_error = Some(why.into());
                let who = name_of(world, entity);
                report(
                    &mut logs,
                    LogLevel::Error,
                    script.script(),
                    &who,
                    why.into(),
                );
            }
            let Some(library) = rt.scripts[at].library else {
                continue;
            };
            // A row has 16 bits for it, so the 65,537th script does not run.
            let Ok(number) = u16::try_from(at) else {
                continue;
            };
            let slot = rt.scripts[at].take_slot(library, entity);
            let row = Row::new(entity.to_bits().get(), number, 0, slot);
            commands.insert(entity, ClawInstance(row));
        }
        flush_logs(resources, logs);
    }

    fn run(
        &mut self,
        world: &hecs::World,
        resources: &mut Resources,
        commands: &mut CommandBuffer,
    ) {
        crate::profile_scope!("claw_scripts");
        let Some(dt) = resources.get::<Time>().map(|t| t.delta) else {
            return;
        };
        let Some(rt) = resources.get_mut::<ClawRuntime>() else {
            return;
        };
        let mut ctx = HostCtx {
            world,
            said: Vec::new(),
        };
        let mut host = Host {
            ctx: (&mut ctx as *mut HostCtx).cast(),
            position: host_position,
            find: host_find,
            print: host_print,
            failed: host_failed,
            seen: [Seen::NONE; SEEN],
        };
        let host = &raw mut host;
        let (mut moved, mut moved_len) = ([0u64; PER_CALL], 0usize);
        let (movers, movers_len) = ((&raw mut moved).cast::<u64>(), &raw mut moved_len);
        let batch = |rows: *mut Row, len, positions, script: &mut LoadedScript, at| Batch {
            rows,
            len,
            positions,
            stride: size_of::<Transform>(),
            states: script.states.as_mut_ptr().cast(),
            script: at,
            dt,
            moved: movers,
            moved_len: movers_len,
            host,
        };

        for archetype in world.archetypes() {
            let (Some(mut rows), Some(mut transforms)) = (
                archetype.get::<&mut ClawInstance>(),
                archetype.get::<&mut Transform>(),
            ) else {
                continue;
            };
            let len = rows.len();
            let (rows_at, transforms_at) = (rows.as_mut_ptr(), transforms.as_mut_ptr());
            // Given back, so that a script can read other entities' positions.
            drop((rows, transforms));

            // One call runs neighbours with the same script.
            let mut from = 0;
            while from < len {
                // SAFETY: inside both columns, which nothing else uses now.
                unsafe {
                    let rows = rows_at.add(from).cast::<Row>();
                    // One that has stopped ends a call, see `Module::update`.
                    if (*rows).flags & STOPPED != 0 {
                        from += 1;
                        continue;
                    }
                    let at = (*rows).script;
                    let script = &mut rt.scripts[at as usize];
                    // A row exists only once its script is loaded.
                    let Some(library) = script.library else {
                        from += 1;
                        continue;
                    };
                    let position = &raw mut (*transforms_at.add(from)).position;
                    let n = (len - from).min(PER_CALL);
                    let ran = (library.0.update)(&batch(rows, n, position.cast(), script, at));
                    mark_moved(rows, ran, &moved[..moved_len], commands);
                    // Never stand still, whatever a library answers.
                    from += ran.max(1);
                }
            }
        }

        let mut lost = Vec::new();
        for call in std::mem::take(&mut rt.calls) {
            let target = world.query_one::<(&mut ClawInstance, &mut Transform)>(call.entity);
            let pointers = target
                .ok()
                .and_then(|mut q| q.get().map(|(i, t)| (&raw mut i.0, &raw mut t.position)));
            let Some((row, position)) = pointers else {
                lost.push((
                    call.entity,
                    format!("runs no script, so `{}` was not called", call.signature),
                ));
                continue;
            };
            // SAFETY: the query found both, and its borrow has ended.
            unsafe {
                if (*row).flags & (STARTED | STOPPED) != STARTED {
                    let what = format!("has stopped, so `{}` was not called", call.signature);
                    lost.push((call.entity, what));
                    continue;
                }
                let script = &mut rt.scripts[(*row).script as usize];
                let Some(library) = script.library else {
                    continue;
                };
                let node = library.node(&call.signature);
                let Some(node) = node.filter(|_| library.name() == call.component) else {
                    lost.push((
                        call.entity,
                        format!("`{}` has no `{}` any more", call.component, call.signature),
                    ));
                    continue;
                };
                let args: Vec<[u32; 4]> = call.args.iter().map(argument).collect();
                let at = (*row).script;
                let b = batch(row, 1, position.cast(), script, at);
                (library.0.call)(&b, node, args.as_ptr());
                mark_moved(row, 1, &moved[..moved_len], commands);
            }
        }

        let mut logs = Vec::new();
        for (entity, level, line, what) in ctx.said {
            let who = name_of(world, entity);
            let at = world.get::<&ClawInstance>(entity).map(|i| i.0.script);
            let path = at.map_or("", |at| &rt.scripts[at as usize].path);
            let what = match line {
                0 => what,
                _ => format!("stopped at line {line}: {what}"),
            };
            if level == LogLevel::Error {
                rt.last_error = Some(what.clone());
            }
            report(&mut logs, level, path, &who, what);
        }
        for (entity, what) in lost {
            let who = name_of(world, entity);
            report(&mut logs, LogLevel::Warning, "", &who, what);
        }
        flush_logs(resources, logs);
    }

    fn name(&self) -> &str {
        "ClawScriptSystem"
    }
}

/// Marks who of the `ran` rows moved: `moved`, or all of them if that is as
/// many.
///
/// # Safety
/// `rows` leads to `ran` rows that nothing else uses.
unsafe fn mark_moved(rows: *const Row, ran: usize, moved: &[u64], commands: &mut CommandBuffer) {
    if moved.len() == ran {
        let rows = std::slice::from_raw_parts(rows, ran);
        commands.mark_transforms_dirty_bits(rows.iter().map(|r| r.entity));
    } else {
        commands.mark_transforms_dirty_bits(moved.iter().copied());
    }
}

fn argument(v: &Value) -> [u32; 4] {
    match v {
        Value::Float(f) => [f.to_bits(), 0, 0, 0],
        Value::Int(i) => [*i as u32, 0, 0, 0],
        Value::Bool(b) => [u32::from(*b), 0, 0, 0],
        Value::Vec3([x, y, z]) => [x.to_bits(), y.to_bits(), z.to_bits(), 0],
        _ => [0; 4],
    }
}

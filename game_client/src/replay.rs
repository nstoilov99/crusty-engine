//! `--replay <file>`: drive a headless run from a script.
//!
//! A replay is a RON list of steps, each tied to a frame number:
//!
//! ```text
//! (steps: [
//!     (frame: 10, do: Click(widget: "dock/hierarchy/Player")),
//!     (frame: 20, do: Tap(key: Delete)),
//!     (frame: 30, do: Tap(key: KeyZ, with: [ControlLeft])),
//!     (frame: 40, do: Capture("after_undo")),
//!     (frame: 40, do: AssertWidget(widget: "dock/hierarchy/Player")),
//! ])
//! ```
//!
//! **When things happen.** The input of frame N is delivered before frame N
//! starts, as a window's would be, and a widget it names is looked up in
//! the UI tree of frame N-1. `Capture` and the asserts describe frame N
//! itself. A press and its release are never on the same frame: gameplay
//! reads held keys, and the editor reads Ctrl+Z when the frame runs, so
//! both would miss a key that came and went between two frames.
//!
//! | Step | Frames | What is sent |
//! |---|---|---|
//! | `KeyDown`, `KeyUp` | N | One key, as written |
//! | `Tap` | N, N+1 | `with` keys and the key down; then all of them up |
//! | `Type` | N | The text, into whichever field has focus |
//! | `MoveTo`, `MouseDown`, `MouseUp`, `Scroll` | N | One pointer event |
//! | `DropFiles` | N | The files, dropped on the window as from a file manager |
//! | `ShowBuild` | N | The Build Game window as in a build (`Running`, `Stopping`, `Stopped`, `Ready`, `Failed`); a headless editor only |
//! | `Replace` | N | Nothing: `file` gets what is in `with`, as when another program saves it |
//! | `Delete` | N | Nothing: another program deletes `file` |
//! | `Click`, `RightClick`, `ViewportClick` | N to N+2 | Move, press, release |
//! | `DoubleClick` | N to N+4 | Move, press, release, press, release |
//! | `Drag` | N to N+5 | Move to `from`, press, nudge, move to `to`, hold, release |
//!
//! `AssertNamed` holds when every widget of frame N has a path of its own
//! and none was left unnamed: the check for a panel that a replay is to
//! drive.
//!
//! Keys are the engine's `KeyCode` names. The logical key and the text a
//! key types follow a US layout, and no text is sent while Ctrl, Alt or
//! Super is held, as with a real keyboard.

#[cfg(feature = "editor")]
use rust_engine::engine::editor::build_dialog::BuildSample;
use rust_engine::engine::input::action::{KeyCode, MouseButton};
use rust_engine::engine::input::key_convert::{to_winit_keycode, to_winit_mouse_button};
use rust_engine::engine::input::HostInput;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::Path;
use winit::event::MouseScrollDelta;
use winit::keyboard::{Key, ModifiersState, NamedKey, NativeKey};

/// What the UI makes of the timing and travel of the pointer. A build with
/// no UI has nothing that times a double-click or tells a drag from a
/// click, so it has no limits to keep to.
#[cfg(any(feature = "hud", feature = "editor"))]
mod pointer {
    use rust_engine::engine::gui::crusty::{DOUBLE_CLICK_TIME, DRAG_THRESHOLD};

    /// How far a `Drag` first moves from where it pressed, to become one.
    pub const DRAG_NUDGE: f32 = 2.0 * DRAG_THRESHOLD;

    /// True when two presses `seconds` apart are still a double-click.
    pub fn is_double_click(seconds: f32) -> bool {
        f64::from(seconds) <= DOUBLE_CLICK_TIME
    }
}

#[cfg(not(any(feature = "hud", feature = "editor")))]
mod pointer {
    pub const DRAG_NUDGE: f32 = 0.0;

    pub fn is_double_click(_seconds: f32) -> bool {
        true
    }
}

/// What the replay drives: the editor or the standalone client. What
/// differs between the two is input, the camera and the counters; the UI
/// queries are the same over whichever [`Gui`] the host has.
pub trait Host {
    fn input(&mut self, input: &HostInput);
    /// A Z-up world position on screen, or why it is not on screen.
    fn world_point(&self, world: [f32; 3]) -> Result<[f32; 2], String>;
    /// A render counter of the frame just finished.
    fn counter(&self, name: &str) -> Option<u64>;
    /// Drop a file on the window, as a file manager does. An app that
    /// does nothing with a dropped file refuses, which is the default.
    fn drop_file(&mut self, _path: &Path) -> Result<(), String> {
        Err("this app takes no dropped files".into())
    }
    /// Another program has written this file. A headless run does not watch any.
    fn file_changed(&mut self, _path: &Path) -> Result<(), String> {
        Err("this app watches no files".into())
    }
    /// Show the Build Game window as it is in a build, which a headless run does not start.
    #[cfg(feature = "editor")]
    fn show_build(&mut self, _sample: BuildSample) -> Result<(), String> {
        Err("this app builds no game".into())
    }
    /// What the frame just finished did that a headless run cannot do (a
    /// tab dropped where a window would open). It stops the run. Taking it
    /// clears it: a second call says `None`.
    fn take_script_error(&mut self) -> Option<String> {
        None
    }
    /// The UI, in a build and an app that have one.
    fn gui(&self) -> Option<&Gui>;
    fn gui_mut(&mut self) -> Option<&mut Gui>;

    /// Where a click on the widget lands, or why a click cannot reach it.
    fn widget_point(&self, path: &str) -> Result<[f32; 2], String> {
        ui::point(self.gui(), path)
    }
    fn widget(&self, path: &str) -> Found {
        ui::widget(self.gui(), path)
    }
    /// Start naming the widgets of every frame.
    fn record_ui(&mut self) {
        ui::record(self.gui_mut());
    }
    /// What was wrong with how the frame just finished was named.
    fn ui_problems(&self) -> Vec<String> {
        ui::problems(self.gui())
    }
    /// `Err` with the widgets of the frame just finished that share a path
    /// or were given no name.
    fn ui_names(&self) -> Result<(), String> {
        ui::names(self.gui())
    }
    /// The UI tree of the frame just finished as JSON text; `None` in a
    /// build with no UI.
    fn ui_json(&self) -> Option<String> {
        ui::json(self.gui())
    }
}

pub use ui::Gui;

const NO_UI: &str = "this build has no UI";

/// A run stopped by its script: a replay step, an assert, or the names of
/// the UI. `main` gives it an exit code of its own, so that `verify` can
/// tell it from a run that could not render.
#[derive(Debug)]
pub struct ScriptFailed(pub String);

impl ScriptFailed {
    pub const EXIT_CODE: u8 = 3;
}

impl std::fmt::Display for ScriptFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ScriptFailed {}

/// The UI half of a [`Host`], over the app's `CrustyGui` when it has one.
#[cfg(any(feature = "hud", feature = "editor"))]
mod ui {
    use super::{Found, Widget, NO_UI};
    use rust_engine::engine::gui::crusty::Lookup;

    pub use rust_engine::engine::gui::crusty::is_drop_target;
    pub use rust_engine::engine::gui::crusty::CrustyGui as Gui;

    /// In physical pixels, where a real pointer would be.
    pub fn point(gui: Option<&Gui>, path: &str) -> Result<[f32; 2], String> {
        let gui = gui.ok_or(NO_UI)?;
        let point = gui
            .context()
            .widget_point(path)
            .map_err(|why| why.to_string())?;
        Ok(gui.to_pixels(point).into())
    }

    pub fn widget(gui: Option<&Gui>, path: &str) -> Found {
        let Some(gui) = gui else {
            return Found::Missing(NO_UI.into());
        };
        let Some(tree) = gui.context().ui_tree() else {
            return Found::Missing("the UI tree is not being recorded".into());
        };
        match tree.find(path) {
            Ok(node) => Found::One(Widget {
                text: node.text.clone(),
                value: node.value.clone(),
                checked: node.checked,
                enabled: node.enabled,
            }),
            Err(why @ Lookup::Ambiguous { .. }) => Found::Ambiguous(why.to_string()),
            Err(why) => Found::Missing(why.to_string()),
        }
    }

    pub fn record(gui: Option<&mut Gui>) {
        if let Some(gui) = gui {
            gui.context_mut().record_ui_tree(true);
        }
    }

    pub fn problems(gui: Option<&Gui>) -> Vec<String> {
        let tree = gui.and_then(|gui| gui.context().ui_tree());
        tree.map(|tree| tree.problems.clone()).unwrap_or_default()
    }

    pub fn names(gui: Option<&Gui>) -> Result<(), String> {
        let tree = gui.ok_or(NO_UI)?.context().ui_tree();
        let tree = tree.ok_or("the UI tree is not being recorded")?;
        let shared = tree.duplicates().into_iter();
        let mut wrong: Vec<String> = shared
            .map(|path| format!("'{path}' is the path of more than one widget"))
            .collect();
        wrong.extend(tree.unnamed().map(|widget| {
            let at = widget.center();
            let kind = widget.kind.as_str();
            format!(
                "'{}' ({kind} at {:.0},{:.0}) has no name",
                widget.path, at.x, at.y
            )
        }));
        // The whole list is in the UI dump a failed run leaves.
        const SHOWN: usize = 8;
        match wrong.len() {
            0 => Ok(()),
            n if n > SHOWN => Err(format!(
                "{}; and {} more",
                wrong[..SHOWN].join("; "),
                n - SHOWN
            )),
            _ => Err(wrong.join("; ")),
        }
    }

    pub fn json(gui: Option<&Gui>) -> Option<String> {
        let tree = gui?.context().ui_tree()?;
        let mut json = serde_json::to_string_pretty(&tree.to_json()).ok()?;
        json.push('\n');
        Some(json)
    }
}

/// A build with no UI: no host has a [`Gui`], and every query says so.
#[cfg(not(any(feature = "hud", feature = "editor")))]
mod ui {
    use super::{Found, NO_UI};

    /// No value of this type exists.
    pub enum Gui {}

    /// No dock, so nothing is a drop target.
    pub fn is_drop_target(_: &str) -> bool {
        false
    }

    pub fn point(_: Option<&Gui>, _: &str) -> Result<[f32; 2], String> {
        Err(NO_UI.into())
    }

    pub fn widget(_: Option<&Gui>, _: &str) -> Found {
        Found::Missing(NO_UI.into())
    }

    pub fn record(_: Option<&mut Gui>) {}

    pub fn problems(_: Option<&Gui>) -> Vec<String> {
        Vec::new()
    }

    pub fn names(_: Option<&Gui>) -> Result<(), String> {
        Err(NO_UI.into())
    }

    pub fn json(_: Option<&Gui>) -> Option<String> {
        None
    }
}

/// What an assert reads of a widget.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Widget {
    pub text: String,
    pub value: Option<String>,
    pub checked: Option<bool>,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq)]
// A build with no UI only ever finds nothing.
#[cfg_attr(not(any(feature = "hud", feature = "editor")), allow(dead_code))]
pub enum Found {
    One(Widget),
    /// With the reason, which names the nearest paths.
    Missing(String),
    Ambiguous(String),
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    steps: Vec<Step>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    frame: u64,
    #[serde(rename = "do")]
    action: Action,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
enum Action {
    KeyDown(KeyCode),
    KeyUp(KeyCode),
    Tap {
        key: KeyCode,
        #[serde(default)]
        with: Vec<KeyCode>,
    },
    Type(String),
    MoveTo(Target),
    MouseDown(MouseButton),
    MouseUp(MouseButton),
    /// Wheel lines; positive scrolls up.
    Scroll(f32),
    /// Paths from the working directory, dropped on the window together.
    /// What the app does with them is the app's: the editor opens the
    /// Import dialog for a model file and copies any other file into the
    /// folder the Assets tab shows.
    DropFiles(Vec<String>),
    /// Paths from the working directory.
    Replace {
        file: String,
        with: String,
    },
    Delete {
        file: String,
    },
    /// `Running`, `Ready` or `Failed`: the Build Game window in that state.
    #[cfg(feature = "editor")]
    ShowBuild(BuildSample),
    Click {
        widget: String,
    },
    DoubleClick {
        widget: String,
    },
    RightClick {
        widget: String,
    },
    Drag {
        from: Target,
        to: Target,
    },
    /// A Z-up world position, seen through the active camera.
    ViewportClick {
        world: (f32, f32, f32),
    },
    Capture(String),
    AssertWidget {
        widget: String,
        #[serde(default = "yes")]
        exists: bool,
        text: Option<String>,
        value: Option<String>,
        checked: Option<bool>,
        enabled: Option<bool>,
    },
    AssertCounter {
        name: String,
        equals: Option<u64>,
        at_least: Option<u64>,
        at_most: Option<u64>,
    },
    /// Every widget of the frame has a path of its own, and none is one of
    /// the `?<n>` a widget gets when nobody named it.
    AssertNamed,
}

fn yes() -> bool {
    true
}

/// A step as it is written in the file, without the fields left out.
impl std::fmt::Display for Action {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        fn field<T: std::fmt::Debug>(name: &str, value: &Option<T>) -> String {
            value
                .as_ref()
                .map(|value| format!(", {name}: {value:?}"))
                .unwrap_or_default()
        }
        match self {
            Action::Click { widget } => write!(f, "Click(widget: {widget:?})"),
            Action::DoubleClick { widget } => write!(f, "DoubleClick(widget: {widget:?})"),
            Action::RightClick { widget } => write!(f, "RightClick(widget: {widget:?})"),
            Action::Tap { key, with } if with.is_empty() => write!(f, "Tap(key: {key:?})"),
            Action::Tap { key, with } => write!(f, "Tap(key: {key:?}, with: {with:?})"),
            Action::Replace { file, with } => write!(f, "Replace(file: {file:?}, with: {with:?})"),
            Action::Delete { file } => write!(f, "Delete(file: {file:?})"),
            Action::Drag { from, to } => write!(f, "Drag(from: {from:?}, to: {to:?})"),
            Action::ViewportClick { world } => write!(f, "ViewportClick(world: {world:?})"),
            Action::AssertWidget {
                widget,
                exists,
                text,
                value,
                checked,
                enabled,
            } => {
                let exists = if *exists { "" } else { ", exists: false" };
                write!(
                    f,
                    "AssertWidget(widget: {widget:?}{exists}{}{}{}{})",
                    field("text", text),
                    field("value", value),
                    field("checked", checked),
                    field("enabled", enabled),
                )
            }
            Action::AssertCounter {
                name,
                equals,
                at_least,
                at_most,
            } => write!(
                f,
                "AssertCounter(name: {name:?}{}{}{})",
                field("equals", equals),
                field("at_least", at_least),
                field("at_most", at_most),
            ),
            // One value in brackets: its debug form is the file's form.
            other => write!(f, "{other:?}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
enum Target {
    Widget(String),
    /// Pixels from the top-left corner.
    At(f32, f32),
}

/// One thing sent before a frame. Positions and the text of a key are
/// worked out when it is sent: they depend on the frame before it.
#[derive(Debug, Clone, PartialEq)]
enum Op {
    Key(KeyCode, bool),
    Text(String),
    PointAt(Target),
    PointAtWorld([f32; 3]),
    Nudge(f32, f32),
    Button(winit::event::MouseButton, bool),
    Scroll(f32),
    DropFile(String),
    #[cfg(feature = "editor")]
    ShowBuild(BuildSample),
    Replace {
        file: String,
        with: String,
    },
    Delete {
        file: String,
    },
}

/// A parsed replay and where it is in its run.
pub struct Replay {
    steps: Vec<Step>,
    /// What to send before each frame, with the step it comes from.
    before: BTreeMap<u64, Vec<(usize, Op)>>,
    /// The asserts to check after each frame, by step.
    after: BTreeMap<u64, Vec<usize>>,
    captures: BTreeMap<u64, String>,
    cursor: Option<[f32; 2]>,
    modifiers: ModifiersState,
}

impl Replay {
    /// Read `path`. `dt` is the run's frame step, which decides whether a
    /// double-click is quick enough to be one.
    pub fn load(path: &Path, dt: f32) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::parse(&text, dt).map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn parse(text: &str, dt: f32) -> Result<Self, String> {
        // `text: "x"` for an optional field, not `text: Some("x")`.
        let file: File = ron::Options::default()
            .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
            .from_str(text)
            .map_err(|e| e.to_string())?;
        let mut replay = Self {
            steps: file.steps,
            before: BTreeMap::new(),
            after: BTreeMap::new(),
            captures: BTreeMap::new(),
            cursor: None,
            modifiers: ModifiersState::empty(),
        };
        replay.schedule(dt)?;
        Ok(replay)
    }

    /// Frames to capture, with the name each file gets.
    pub fn captures(&self) -> &BTreeMap<u64, String> {
        &self.captures
    }

    /// How many frames the run must have for every step to happen.
    pub fn frames_needed(&self) -> u64 {
        let last = |frames: Option<&u64>| frames.map_or(0, |f| f + 1);
        last(self.before.keys().next_back())
            .max(last(self.after.keys().next_back()))
            .max(last(self.captures.keys().next_back()))
    }

    fn schedule(&mut self, dt: f32) -> Result<(), String> {
        // The first frame on which the pointer is free again.
        let mut pointer_free = 0;
        // The frame each key last went down on.
        let mut went_down: Vec<(KeyCode, u64)> = Vec::new();
        let mut earlier = 0;
        for (index, step) in self.steps.iter().enumerate() {
            let at = step.frame;
            let fail = |why: &str| Err(format!("step {index} {}: {why}", step.action));
            if at < earlier {
                return fail("steps must be in frame order");
            }
            earlier = at;
            let (ops, pointer_frames): (Vec<(u64, Op)>, u64) = match &step.action {
                Action::KeyDown(key) => {
                    went_down.push((*key, at));
                    (vec![(0, Op::Key(*key, true))], 0)
                }
                Action::KeyUp(key) => {
                    if went_down.contains(&(*key, at)) {
                        return fail("the key went down on this frame: nothing would see it held");
                    }
                    (vec![(0, Op::Key(*key, false))], 0)
                }
                Action::Tap { key, with } => {
                    let down = with.iter().chain([key]).map(|k| (0, Op::Key(*k, true)));
                    let up = [key].into_iter().chain(with.iter().rev());
                    (down.chain(up.map(|k| (1, Op::Key(*k, false)))).collect(), 0)
                }
                Action::Type(text) => (vec![(0, Op::Text(text.clone()))], 0),
                Action::MoveTo(target) => (vec![(0, Op::PointAt(target.clone()))], 1),
                Action::MouseDown(button) => (
                    vec![(0, Op::Button(to_winit_mouse_button(*button), true))],
                    1,
                ),
                Action::MouseUp(button) => (
                    vec![(0, Op::Button(to_winit_mouse_button(*button), false))],
                    1,
                ),
                Action::Scroll(lines) => (vec![(0, Op::Scroll(*lines))], 1),
                Action::DropFiles(files) => {
                    if files.is_empty() {
                        return fail("name at least one file");
                    }
                    let drops = files.iter().map(|file| (0, Op::DropFile(file.clone())));
                    (drops.collect(), 0)
                }
                Action::Replace { file, with } => {
                    let (file, with) = (file.clone(), with.clone());
                    (vec![(0, Op::Replace { file, with })], 0)
                }
                Action::Delete { file } => {
                    let file = file.clone();
                    (vec![(0, Op::Delete { file })], 0)
                }
                #[cfg(feature = "editor")]
                Action::ShowBuild(sample) => (vec![(0, Op::ShowBuild(*sample))], 0),
                Action::Click { widget } => (click(widget_target(widget), MouseButton::Left, 1), 3),
                Action::RightClick { widget } => {
                    (click(widget_target(widget), MouseButton::Right, 1), 3)
                }
                Action::DoubleClick { widget } => {
                    if !pointer::is_double_click(2.0 * dt) {
                        return fail("two presses two frames apart are too slow for a double-click at this --dt");
                    }
                    (click(widget_target(widget), MouseButton::Left, 2), 5)
                }
                Action::ViewportClick { world } => {
                    let point = Op::PointAtWorld([world.0, world.1, world.2]);
                    (click(point, MouseButton::Left, 1), 3)
                }
                Action::Drag { from, to } => {
                    // The dock's targets exist only once the tab has left
                    // its bar, which the nudge below does not do.
                    if matches!(to, Target::Widget(path) if ui::is_drop_target(path)) {
                        return fail(
                            "a dock tab is moved in single steps: MouseDown on the tab, \
                             MoveTo off its tab bar, two frames later MoveTo the target, MouseUp",
                        );
                    }
                    let left = winit::event::MouseButton::Left;
                    let ops = vec![
                        (0, Op::PointAt(from.clone())),
                        (1, Op::Button(left, true)),
                        // Far enough to become a drag, so that a target
                        // that only exists during one (a row that accepts
                        // the drop) is in the tree `to` is looked up in.
                        (2, Op::Nudge(pointer::DRAG_NUDGE, pointer::DRAG_NUDGE)),
                        (3, Op::PointAt(to.clone())),
                        // One frame over the target before letting go.
                        (5, Op::Button(left, false)),
                    ];
                    (ops, 6)
                }
                Action::Capture(name) => {
                    if name.is_empty()
                        || !name
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                    {
                        return fail("a capture name is letters, digits, '_' and '-'");
                    }
                    if self.captures.insert(at, name.clone()).is_some() {
                        return fail("this frame is already captured under another name");
                    }
                    (Vec::new(), 0)
                }
                Action::AssertWidget { .. } | Action::AssertNamed => {
                    self.after.entry(at).or_default().push(index);
                    (Vec::new(), 0)
                }
                Action::AssertCounter {
                    equals,
                    at_least,
                    at_most,
                    ..
                } => {
                    if equals.is_none() && at_least.is_none() && at_most.is_none() {
                        return fail("give equals, at_least or at_most");
                    }
                    self.after.entry(at).or_default().push(index);
                    (Vec::new(), 0)
                }
            };
            if pointer_frames > 0 {
                if at < pointer_free {
                    return fail("the pointer is still busy with an earlier step");
                }
                pointer_free = at + pointer_frames;
            }
            for (offset, op) in ops {
                self.before
                    .entry(at + offset)
                    .or_default()
                    .push((index, op));
            }
        }
        Ok(())
    }

    /// Send the input of `frame`. Call before the frame starts.
    pub fn before_frame(&mut self, frame: u64, host: &mut impl Host) -> Result<(), String> {
        let Some(ops) = self.before.remove(&frame) else {
            return Ok(());
        };
        for (index, op) in ops {
            self.send(op, host)
                .map_err(|why| self.failure(frame, index, &why))?;
        }
        Ok(())
    }

    /// Check the asserts of `frame`. Call once the frame has finished.
    pub fn after_frame(&self, frame: u64, host: &impl Host) -> Result<(), String> {
        for index in self.after.get(&frame).into_iter().flatten() {
            self.check(&self.steps[*index].action, host)
                .map_err(|why| self.failure(frame, *index, &why))?;
        }
        Ok(())
    }

    /// One line: `verify` shows only the end of a failed run's output.
    fn failure(&self, frame: u64, index: usize, why: &str) -> String {
        format!(
            "frame {frame}: step {index} {}: {why}",
            self.steps[index].action
        )
    }

    fn send(&mut self, op: Op, host: &mut impl Host) -> Result<(), String> {
        match op {
            Op::Key(key, pressed) => {
                for input in self.key(key, pressed) {
                    host.input(&input);
                }
            }
            Op::Text(text) => {
                if self.chord_held() {
                    return Err(
                        "a keyboard types nothing while Ctrl, Alt or Super is held: \
                                release it first"
                            .into(),
                    );
                }
                for c in text.chars() {
                    for pressed in [true, false] {
                        host.input(&HostInput::Key {
                            physical: None,
                            logical: Key::Character(c.to_string().into()),
                            text: Some(c.to_string()),
                            pressed,
                            repeat: false,
                        });
                    }
                }
            }
            Op::PointAt(Target::At(x, y)) => self.point(host, [x, y]),
            Op::PointAt(Target::Widget(path)) => {
                let point = host
                    .widget_point(&path)
                    .map_err(|why| format!("'{path}': {why}"))?;
                self.point(host, point);
            }
            Op::PointAtWorld(world) => {
                let point = host.world_point(world)?;
                self.point(host, point);
            }
            Op::Nudge(dx, dy) => {
                let [x, y] = self.cursor.ok_or("the pointer has no position yet")?;
                self.point(host, [x + dx, y + dy]);
            }
            Op::Button(button, pressed) => {
                if self.cursor.is_none() {
                    return Err("the pointer has no position yet: move it first".into());
                }
                host.input(&HostInput::MouseButton { button, pressed });
            }
            Op::Scroll(lines) => {
                host.input(&HostInput::Wheel(MouseScrollDelta::LineDelta(0.0, lines)));
            }
            Op::DropFile(file) => {
                let path = Path::new(&file);
                if !path.is_file() {
                    return Err(format!("'{file}' is not a file"));
                }
                host.drop_file(path)?;
            }
            Op::Replace { file, with } => {
                std::fs::copy(&with, &file).map_err(|e| format!("'{with}' to '{file}': {e}"))?;
                host.file_changed(Path::new(&file))?;
            }
            #[cfg(feature = "editor")]
            Op::ShowBuild(sample) => host.show_build(sample)?,
            Op::Delete { file } => {
                std::fs::remove_file(&file).map_err(|e| format!("'{file}': {e}"))?;
                host.file_changed(Path::new(&file))?;
            }
        }
        Ok(())
    }

    fn point(&mut self, host: &mut impl Host, [x, y]: [f32; 2]) {
        self.cursor = Some([x, y]);
        host.input(&HostInput::CursorMoved { x, y });
    }

    /// True while a key that makes the next one a shortcut is held.
    fn chord_held(&self) -> bool {
        self.modifiers.control_key() || self.modifiers.alt_key() || self.modifiers.super_key()
    }

    /// A key event as a keyboard sends it: the key, then, for a modifier
    /// key, the new modifier state.
    fn key(&mut self, key: KeyCode, pressed: bool) -> Vec<HostInput> {
        let (logical, text) = us_layout(key, self.modifiers.shift_key());
        let chord = self.chord_held();
        let mut inputs = vec![HostInput::Key {
            physical: Some(to_winit_keycode(key)),
            logical,
            text: text.filter(|_| pressed && !chord),
            pressed,
            repeat: false,
        }];
        if let Some(modifier) = modifier_of(key) {
            self.modifiers.set(modifier, pressed);
            inputs.push(HostInput::Modifiers(self.modifiers));
        }
        inputs
    }

    fn check(&self, action: &Action, host: &impl Host) -> Result<(), String> {
        match action {
            Action::AssertWidget {
                widget,
                exists,
                text,
                value,
                checked,
                enabled,
            } => {
                let found = match (host.widget(widget), exists) {
                    (Found::One(found), true) => found,
                    (Found::Missing(_), false) => return Ok(()),
                    (Found::One(_), false) => return Err("the widget exists".into()),
                    (Found::Missing(why) | Found::Ambiguous(why), _) => return Err(why),
                };
                differs("text", text.as_ref(), &found.text)?;
                differs("enabled", enabled.as_ref(), &found.enabled)?;
                // A button that is not a toggle has no checked state, which
                // reads as "not checked".
                differs("checked", checked.as_ref(), &found.checked.unwrap_or(false))?;
                match (value, &found.value) {
                    (Some(wanted), Some(have)) => differs("value", Some(wanted), have),
                    (Some(wanted), None) => Err(format!("value is not \"{wanted}\": it has none")),
                    (None, _) => Ok(()),
                }
            }
            Action::AssertCounter {
                name,
                equals,
                at_least,
                at_most,
            } => {
                let have = host
                    .counter(name)
                    .ok_or_else(|| format!("no counter named '{name}'"))?;
                let holds = equals.is_none_or(|n| have == n)
                    && at_least.is_none_or(|n| have >= n)
                    && at_most.is_none_or(|n| have <= n);
                if holds {
                    Ok(())
                } else {
                    Err(format!("{name} is {have}"))
                }
            }
            Action::AssertNamed => host.ui_names(),
            _ => Ok(()),
        }
    }
}

fn differs<T: PartialEq + std::fmt::Debug>(
    what: &str,
    wanted: Option<&T>,
    have: &T,
) -> Result<(), String> {
    match wanted {
        Some(wanted) if wanted != have => Err(format!("{what} is {have:?}, not {wanted:?}")),
        _ => Ok(()),
    }
}

fn widget_target(path: &str) -> Op {
    Op::PointAt(Target::Widget(path.to_string()))
}

/// Move, then `presses` press-and-release pairs, each event a frame after
/// the one before.
fn click(point: Op, button: MouseButton, presses: u64) -> Vec<(u64, Op)> {
    let button = to_winit_mouse_button(button);
    let mut ops = vec![(0, point)];
    for press in 0..presses {
        ops.push((1 + press * 2, Op::Button(button, true)));
        ops.push((2 + press * 2, Op::Button(button, false)));
    }
    ops
}

fn modifier_of(key: KeyCode) -> Option<ModifiersState> {
    match key {
        KeyCode::ShiftLeft | KeyCode::ShiftRight => Some(ModifiersState::SHIFT),
        KeyCode::ControlLeft | KeyCode::ControlRight => Some(ModifiersState::CONTROL),
        KeyCode::AltLeft | KeyCode::AltRight => Some(ModifiersState::ALT),
        KeyCode::SuperLeft | KeyCode::SuperRight => Some(ModifiersState::SUPER),
        _ => None,
    }
}

const LETTERS: [(KeyCode, char); 26] = {
    use KeyCode as K;
    [
        (K::KeyA, 'a'),
        (K::KeyB, 'b'),
        (K::KeyC, 'c'),
        (K::KeyD, 'd'),
        (K::KeyE, 'e'),
        (K::KeyF, 'f'),
        (K::KeyG, 'g'),
        (K::KeyH, 'h'),
        (K::KeyI, 'i'),
        (K::KeyJ, 'j'),
        (K::KeyK, 'k'),
        (K::KeyL, 'l'),
        (K::KeyM, 'm'),
        (K::KeyN, 'n'),
        (K::KeyO, 'o'),
        (K::KeyP, 'p'),
        (K::KeyQ, 'q'),
        (K::KeyR, 'r'),
        (K::KeyS, 's'),
        (K::KeyT, 't'),
        (K::KeyU, 'u'),
        (K::KeyV, 'v'),
        (K::KeyW, 'w'),
        (K::KeyX, 'x'),
        (K::KeyY, 'y'),
        (K::KeyZ, 'z'),
    ]
};

/// The digit row: the key, what it types, and what it types with Shift.
const DIGITS: [(KeyCode, &str, &str); 10] = {
    use KeyCode as K;
    [
        (K::Digit0, "0", ")"),
        (K::Digit1, "1", "!"),
        (K::Digit2, "2", "@"),
        (K::Digit3, "3", "#"),
        (K::Digit4, "4", "$"),
        (K::Digit5, "5", "%"),
        (K::Digit6, "6", "^"),
        (K::Digit7, "7", "&"),
        (K::Digit8, "8", "*"),
        (K::Digit9, "9", "("),
    ]
};

/// What a key means on a US keyboard: its logical key, and the text it
/// types if it types any. Control characters (Enter, Tab, Backspace) send
/// no text: the UI's text fields drop them and read the key instead.
fn us_layout(key: KeyCode, shift: bool) -> (Key, Option<String>) {
    use KeyCode as K;
    let named = |key: NamedKey| (Key::Named(key), None);
    let typed = |plain: &str, shifted: &str| {
        let text = if shift { shifted } else { plain };
        (Key::Character(text.into()), Some(text.to_string()))
    };
    if let Some((_, letter)) = LETTERS.iter().find(|(code, _)| *code == key) {
        return typed(
            &letter.to_string(),
            &letter.to_ascii_uppercase().to_string(),
        );
    }
    if let Some((_, digit, shifted)) = DIGITS.iter().find(|(code, ..)| *code == key) {
        return typed(digit, shifted);
    }
    match key {
        K::Space => (Key::Named(NamedKey::Space), Some(" ".into())),
        K::Enter => named(NamedKey::Enter),
        K::Escape => named(NamedKey::Escape),
        K::Backspace => named(NamedKey::Backspace),
        K::Tab => named(NamedKey::Tab),
        K::Delete => named(NamedKey::Delete),
        K::Insert => named(NamedKey::Insert),
        K::Home => named(NamedKey::Home),
        K::End => named(NamedKey::End),
        K::PageUp => named(NamedKey::PageUp),
        K::PageDown => named(NamedKey::PageDown),
        K::ArrowUp => named(NamedKey::ArrowUp),
        K::ArrowDown => named(NamedKey::ArrowDown),
        K::ArrowLeft => named(NamedKey::ArrowLeft),
        K::ArrowRight => named(NamedKey::ArrowRight),
        K::F1 => named(NamedKey::F1),
        K::F2 => named(NamedKey::F2),
        K::F3 => named(NamedKey::F3),
        K::F4 => named(NamedKey::F4),
        K::F5 => named(NamedKey::F5),
        K::F6 => named(NamedKey::F6),
        K::F7 => named(NamedKey::F7),
        K::F8 => named(NamedKey::F8),
        K::F9 => named(NamedKey::F9),
        K::F10 => named(NamedKey::F10),
        K::F11 => named(NamedKey::F11),
        K::F12 => named(NamedKey::F12),
        K::ShiftLeft | K::ShiftRight => named(NamedKey::Shift),
        K::ControlLeft | K::ControlRight => named(NamedKey::Control),
        K::AltLeft | K::AltRight => named(NamedKey::Alt),
        K::SuperLeft | K::SuperRight => named(NamedKey::Super),
        K::Comma => typed(",", "<"),
        K::Period => typed(".", ">"),
        K::Semicolon => typed(";", ":"),
        K::Quote => typed("'", "\""),
        K::BracketLeft => typed("[", "{"),
        K::BracketRight => typed("]", "}"),
        K::Backslash => typed("\\", "|"),
        K::Slash => typed("/", "?"),
        K::Minus => typed("-", "_"),
        K::Equal => typed("=", "+"),
        K::Backquote => typed("`", "~"),
        _ => (Key::Unidentified(NativeKey::Unidentified), None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::keyboard::KeyCode as W;

    const DT: f32 = 1.0 / 60.0;

    /// A host that writes down what it was sent.
    #[derive(Default)]
    struct Fake {
        log: Vec<String>,
        widgets: BTreeMap<&'static str, ([f32; 2], Widget)>,
        counters: BTreeMap<&'static str, u64>,
        unnamed: Option<&'static str>,
    }

    impl Fake {
        fn with(mut self, path: &'static str, at: [f32; 2], widget: Widget) -> Self {
            self.widgets.insert(path, (at, widget));
            self
        }
    }

    impl Host for Fake {
        fn input(&mut self, input: &HostInput) {
            self.log.push(match input {
                HostInput::Key {
                    physical,
                    logical,
                    text,
                    pressed,
                    ..
                } => {
                    let key = match (physical, logical) {
                        (Some(code), _) => format!("{code:?}"),
                        (None, Key::Character(c)) => format!("'{c}'"),
                        (None, other) => format!("{other:?}"),
                    };
                    let text = text
                        .as_ref()
                        .map(|t| format!(" \"{t}\""))
                        .unwrap_or_default();
                    format!("{key} {}{text}", if *pressed { "down" } else { "up" })
                }
                HostInput::MouseButton { button, pressed } => {
                    format!("{button:?} {}", if *pressed { "down" } else { "up" })
                }
                HostInput::CursorMoved { x, y } => format!("move {x},{y}"),
                HostInput::Modifiers(state) => format!("mods {state:?}"),
                HostInput::Wheel(delta) => format!("wheel {delta:?}"),
                other => format!("{other:?}"),
            });
        }

        fn widget_point(&self, path: &str) -> Result<[f32; 2], String> {
            self.widgets
                .get(path)
                .map(|(at, _)| *at)
                .ok_or_else(|| "no such widget; nearest: a/b".to_string())
        }

        fn widget(&self, path: &str) -> Found {
            match self.widgets.get(path) {
                Some((_, widget)) => Found::One(widget.clone()),
                None => Found::Missing("no such widget; nearest: a/b".into()),
            }
        }

        fn world_point(&self, world: [f32; 3]) -> Result<[f32; 2], String> {
            Ok([world[0] * 10.0, world[1] * 10.0])
        }

        fn counter(&self, name: &str) -> Option<u64> {
            self.counters.get(name).copied()
        }

        fn ui_names(&self) -> Result<(), String> {
            self.unnamed.map_or(Ok(()), |why| Err(why.to_string()))
        }

        fn drop_file(&mut self, path: &Path) -> Result<(), String> {
            self.log.push(format!("drop {}", path.display()));
            Ok(())
        }

        fn file_changed(&mut self, path: &Path) -> Result<(), String> {
            self.log.push(match std::fs::read_to_string(path) {
                Ok(text) => format!("changed to {text}"),
                Err(_) => "deleted".into(),
            });
            Ok(())
        }

        fn gui(&self) -> Option<&Gui> {
            None
        }

        fn gui_mut(&mut self) -> Option<&mut Gui> {
            None
        }
    }

    /// What each frame of `text` sends to a host with a widget `ok` at
    /// (50, 60).
    fn frames(text: &str) -> Vec<(u64, Vec<String>)> {
        let mut replay = Replay::parse(text, DT).expect("parses");
        let mut host = Fake::default().with("ok", [50.0, 60.0], Widget::default());
        let mut sent = Vec::new();
        for frame in 0..replay.frames_needed() {
            replay.before_frame(frame, &mut host).expect("sends");
            if !host.log.is_empty() {
                sent.push((frame, std::mem::take(&mut host.log)));
            }
        }
        sent
    }

    fn lines(frames: &[(u64, Vec<String>)]) -> Vec<String> {
        frames
            .iter()
            .map(|(frame, log)| format!("{frame}: {}", log.join(", ")))
            .collect()
    }

    #[test]
    fn a_tap_holds_the_key_for_a_frame() {
        let sent = frames("(steps: [(frame: 3, do: Tap(key: Space))])");
        assert_eq!(lines(&sent), ["3: Space down \" \"", "4: Space up"]);
    }

    /// Ctrl+Z as the editor needs it: `ControlLeft` held on the frame Z goes
    /// down, the modifier state the UI reads sent after the modifier key,
    /// and no text typed.
    #[test]
    fn a_chord_wraps_the_key_in_its_modifiers() {
        let sent =
            frames("(steps: [(frame: 0, do: Tap(key: KeyZ, with: [ControlLeft, ShiftLeft]))])");
        assert_eq!(
            lines(&sent),
            [
                "0: ControlLeft down, mods ModifiersState(CONTROL), ShiftLeft down, \
                 mods ModifiersState(SHIFT | CONTROL), KeyZ down",
                "1: KeyZ up, ShiftLeft up, mods ModifiersState(CONTROL), ControlLeft up, \
                 mods ModifiersState(0x0)",
            ]
        );
    }

    #[test]
    fn keys_type_what_a_us_keyboard_types() {
        let sent = frames(
            "(steps: [
                (frame: 0, do: KeyDown(KeyA)),
                (frame: 1, do: KeyUp(KeyA)),
                (frame: 2, do: KeyDown(ShiftLeft)),
                (frame: 3, do: KeyDown(KeyA)),
                (frame: 4, do: KeyDown(Digit1)),
                (frame: 5, do: KeyDown(Slash)),
                (frame: 6, do: KeyDown(Enter)),
            ])",
        );
        assert_eq!(
            lines(&sent),
            [
                "0: KeyA down \"a\"",
                "1: KeyA up",
                "2: ShiftLeft down, mods ModifiersState(SHIFT)",
                "3: KeyA down \"A\"",
                "4: Digit1 down \"!\"",
                "5: Slash down \"?\"",
                "6: Enter down",
            ]
        );
        assert_eq!(
            us_layout(KeyCode::KeyQ, false).0,
            Key::Character("q".into())
        );
        assert_eq!(us_layout(KeyCode::F5, false).0, Key::Named(NamedKey::F5));
        assert_eq!(to_winit_keycode(KeyCode::Delete), W::Delete);
    }

    #[test]
    fn typing_under_a_held_control_key_is_refused() {
        let mut replay = Replay::parse(
            "(steps: [(frame: 0, do: KeyDown(ControlLeft)), (frame: 1, do: Type(\"a\"))])",
            DT,
        )
        .expect("parses");
        let mut host = Fake::default();
        replay.before_frame(0, &mut host).expect("the key");
        let error = replay.before_frame(1, &mut host).expect_err("refused");
        assert!(error.contains("types nothing while Ctrl"), "{error}");
    }

    #[test]
    fn every_letter_and_digit_key_types_itself() {
        for (key, letter) in LETTERS {
            let (logical, text) = us_layout(key, false);
            assert_eq!(logical, Key::Character(letter.to_string().into()));
            assert_eq!(text, Some(letter.to_string()));
            assert_eq!(
                format!("{key:?}"),
                format!("Key{}", letter.to_ascii_uppercase())
            );
        }
        for (key, digit, shifted) in DIGITS {
            assert_eq!(us_layout(key, false).1.as_deref(), Some(digit));
            assert_eq!(us_layout(key, true).1.as_deref(), Some(shifted));
            assert_eq!(format!("{key:?}"), format!("Digit{digit}"));
        }
    }

    #[test]
    fn typing_sends_text_and_no_physical_key() {
        let sent = frames("(steps: [(frame: 2, do: Type(\"1.5\"))])");
        assert_eq!(
            lines(&sent),
            ["2: '1' down \"1\", '1' up \"1\", '.' down \".\", '.' up \".\", '5' down \"5\", '5' up \"5\""]
        );
    }

    #[test]
    fn a_click_is_move_press_release_on_three_frames() {
        let sent = frames("(steps: [(frame: 5, do: Click(widget: \"ok\"))])");
        assert_eq!(
            lines(&sent),
            ["5: move 50,60", "6: Left down", "7: Left up"]
        );
        let sent = frames("(steps: [(frame: 5, do: RightClick(widget: \"ok\"))])");
        assert_eq!(
            lines(&sent),
            ["5: move 50,60", "6: Right down", "7: Right up"]
        );
        let sent = frames("(steps: [(frame: 0, do: ViewportClick(world: (1.0, 2.0, 0.0)))])");
        assert_eq!(
            lines(&sent),
            ["0: move 10,20", "1: Left down", "2: Left up"]
        );
    }

    #[test]
    fn a_double_click_presses_again_right_after_the_release() {
        let step = "(steps: [(frame: 0, do: DoubleClick(widget: \"ok\"))])";
        assert_eq!(
            lines(&frames(step)),
            [
                "0: move 50,60",
                "1: Left down",
                "2: Left up",
                "3: Left down",
                "4: Left up"
            ]
        );
        // Two frames at 5 frames per second are 0.4 s: two single clicks.
        let error = Replay::parse(step, 0.2).err().expect("refused");
        assert!(error.contains("too slow for a double-click"), "{error}");
    }

    /// `to` is looked up on frame 3, after the drag has begun on frame 2.
    #[test]
    fn a_drag_looks_up_each_end_when_it_gets_there() {
        let text = "(steps: [(frame: 0, do: Drag(from: At(10.0, 10.0), to: Widget(\"drop\")))])";
        let mut replay = Replay::parse(text, DT).expect("parses");
        let mut host = Fake::default();
        let mut sent = Vec::new();
        for frame in 0..replay.frames_needed() {
            if frame == 3 {
                // The target appears once the drag is under way.
                host = host.with("drop", [200.0, 90.0], Widget::default());
            }
            replay.before_frame(frame, &mut host).expect("sends");
            sent.push(std::mem::take(&mut host.log).join(", "));
        }
        assert_eq!(
            sent,
            [
                "move 10,10",
                "Left down",
                "move 18,18",
                "move 200,90",
                "",
                "Left up"
            ]
        );
    }

    #[test]
    fn the_pointer_does_one_thing_at_a_time() {
        let error = Replay::parse(
            "(steps: [
                (frame: 0, do: Click(widget: \"a\")),
                (frame: 2, do: Click(widget: \"b\")),
            ])",
            DT,
        )
        .err()
        .expect("refused");
        assert!(
            error.contains("step 1") && error.contains("still busy"),
            "{error}"
        );
        // The frame after the release is free, and keys never wait.
        Replay::parse(
            "(steps: [
                (frame: 0, do: Click(widget: \"a\")),
                (frame: 1, do: Tap(key: ShiftLeft)),
                (frame: 3, do: Click(widget: \"b\")),
            ])",
            DT,
        )
        .expect("accepted");
    }

    #[test]
    fn bad_files_are_refused_with_the_step() {
        for (text, names) in [
            ("(steps: [(frame: 1, do: Jump)])", "Jump"),
            (
                "(steps: [(frame: 1, do: Click(widget: \"a\", button: Left))])",
                "button",
            ),
            (
                "(steps: [(frame: 5, do: Type(\"a\")), (frame: 4, do: Type(\"b\"))])",
                "frame order",
            ),
            (
                "(steps: [(frame: 1, do: Capture(\"a b\"))])",
                "capture name",
            ),
            (
                "(steps: [(frame: 1, do: Drag(from: Widget(\"dock/tabs/a\"), \
                 to: Widget(\"dock/drop/b/east\")))])",
                "single steps",
            ),
            (
                "(steps: [(frame: 1, do: Capture(\"a\")), (frame: 1, do: Capture(\"b\"))])",
                "already captured",
            ),
            (
                "(steps: [(frame: 1, do: AssertCounter(name: \"draw_calls\"))])",
                "equals",
            ),
            (
                "(steps: [(frame: 1, do: KeyDown(KeyW)), (frame: 1, do: KeyUp(KeyW))])",
                "nothing would see it held",
            ),
        ] {
            let error = Replay::parse(text, DT).err().expect(text);
            assert!(error.contains(names), "{text}: {error}");
        }
    }

    #[test]
    fn captures_and_the_frames_a_replay_needs() {
        let replay = Replay::parse(
            "(steps: [
                (frame: 4, do: Capture(\"selected\")),
                (frame: 9, do: Click(widget: \"ok\")),
                (frame: 20, do: AssertWidget(widget: \"ok\")),
            ])",
            DT,
        )
        .expect("parses");
        assert_eq!(
            replay.captures().get(&4).map(String::as_str),
            Some("selected")
        );
        assert_eq!(replay.frames_needed(), 21);
        let click_only = Replay::parse("(steps: [(frame: 9, do: Click(widget: \"ok\"))])", DT);
        assert_eq!(click_only.expect("parses").frames_needed(), 12);
    }

    #[test]
    fn a_step_that_cannot_run_names_itself_on_one_line() {
        let mut replay = Replay::parse("(steps: [(frame: 7, do: Click(widget: \"gone\"))])", DT)
            .expect("parses");
        let error = replay
            .before_frame(7, &mut Fake::default())
            .expect_err("no such widget");
        assert_eq!(
            error,
            "frame 7: step 0 Click(widget: \"gone\"): 'gone': no such widget; nearest: a/b"
        );
        let mut replay =
            Replay::parse("(steps: [(frame: 0, do: MouseDown(Left))])", DT).expect("parses");
        let error = replay
            .before_frame(0, &mut Fake::default())
            .expect_err("nowhere");
        assert!(error.contains("no position yet"), "{error}");
    }

    #[test]
    fn a_step_prints_as_it_is_written() {
        let text = "(steps: [
            (frame: 0, do: Tap(key: KeyZ, with: [ControlLeft])),
            (frame: 2, do: Type(\"1.5\")),
            (frame: 3, do: Drag(from: At(1.0, 2.0), to: Widget(\"a/b\"))),
            (frame: 9, do: AssertWidget(widget: \"a\", value: \"9\", checked: true)),
            (frame: 9, do: AssertWidget(widget: \"a\", exists: false)),
            (frame: 9, do: AssertCounter(name: \"draw_calls\", at_most: 5)),
            (frame: 9, do: AssertNamed),
        ])";
        let replay = Replay::parse(text, DT).expect("parses");
        let printed: Vec<String> = replay.steps.iter().map(|s| s.action.to_string()).collect();
        assert_eq!(
            printed,
            [
                "Tap(key: KeyZ, with: [ControlLeft])",
                "Type(\"1.5\")",
                "Drag(from: At(1.0, 2.0), to: Widget(\"a/b\"))",
                "AssertWidget(widget: \"a\", value: \"9\", checked: true)",
                "AssertWidget(widget: \"a\", exists: false)",
                "AssertCounter(name: \"draw_calls\", at_most: 5)",
                "AssertNamed",
            ]
        );
    }

    /// The files of one `DropFiles` arrive before the same frame; a path
    /// that is no file stops the run instead of dropping nothing.
    #[test]
    fn dropped_files_are_handed_to_the_host() {
        // Tests run in the crate's directory, where these two files are.
        let text = "(steps: [(frame: 2, do: DropFiles([\"Cargo.toml\", \"build.rs\"]))])";
        let mut replay = Replay::parse(text, DT).expect("parses");
        let mut host = Fake::default();
        assert_eq!(replay.before_frame(1, &mut host), Ok(()));
        assert_eq!(host.log, Vec::<String>::new());
        assert_eq!(replay.before_frame(2, &mut host), Ok(()));
        assert_eq!(host.log, ["drop Cargo.toml", "drop build.rs"]);

        let missing = "(steps: [(frame: 0, do: DropFiles([\"no/such.fbx\"]))])";
        let mut replay = Replay::parse(missing, DT).expect("parses");
        let error = replay.before_frame(0, &mut host).expect_err("refused");
        assert!(error.ends_with("'no/such.fbx' is not a file"), "{error}");
        assert!(Replay::parse("(steps: [(frame: 0, do: DropFiles([]))])", DT).is_err());
    }

    #[test]
    fn a_file_is_replaced_or_gone_when_the_host_hears_of_it() {
        let folder = std::env::temp_dir().join(format!("replay_replace_{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("a folder");
        let [file, with] = ["file", "with"].map(|name| folder.join(name));
        std::fs::write(&file, "old").expect("written");
        std::fs::write(&with, "new").expect("written");
        let step = |with: &Path| {
            format!("(steps: [(frame: 0, do: Replace(file: {file:?}, with: {with:?}))])")
        };
        assert_eq!(frames(&step(&with)), [(0, vec!["changed to new".into()])]);
        let mut replay = Replay::parse(&step(&folder.join("none")), DT).expect("parses");
        assert!(replay.before_frame(0, &mut Fake::default()).is_err());
        let delete = format!("(steps: [(frame: 0, do: Delete(file: {file:?}))])");
        assert_eq!(frames(&delete), [(0, vec!["deleted".into()])]);
        assert!(!file.exists());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn asserts_read_the_frame_they_are_on() {
        let field = Widget {
            text: "Position".into(),
            value: Some("1.5".into()),
            checked: None,
            enabled: true,
        };
        let mut host = Fake::default().with("x", [0.0, 0.0], field);
        host.counters.insert("draw_calls", 12);
        let check = |host: &Fake, step: &str| {
            let replay =
                Replay::parse(&format!("(steps: [(frame: 3, do: {step})])"), DT).expect(step);
            assert_eq!(replay.after_frame(2, host), Ok(()), "not this frame's");
            replay.after_frame(3, host)
        };
        for passes in [
            "AssertWidget(widget: \"x\")",
            "AssertWidget(widget: \"x\", text: \"Position\", value: \"1.5\", enabled: true)",
            "AssertWidget(widget: \"x\", checked: false)",
            "AssertWidget(widget: \"gone\", exists: false)",
            "AssertCounter(name: \"draw_calls\", equals: 12)",
            "AssertCounter(name: \"draw_calls\", at_least: 1, at_most: 12)",
            "AssertNamed",
        ] {
            assert_eq!(check(&host, passes), Ok(()), "{passes}");
        }
        for (fails, why) in [
            (
                "AssertWidget(widget: \"x\", value: \"2\")",
                "value is \"1.5\", not \"2\"",
            ),
            (
                "AssertWidget(widget: \"x\", text: \"Scale\")",
                "text is \"Position\", not \"Scale\"",
            ),
            (
                "AssertWidget(widget: \"x\", checked: true)",
                "checked is false, not true",
            ),
            (
                "AssertWidget(widget: \"x\", exists: false)",
                "the widget exists",
            ),
            (
                "AssertWidget(widget: \"gone\")",
                "no such widget; nearest: a/b",
            ),
            (
                "AssertCounter(name: \"draw_calls\", at_most: 5)",
                "draw_calls is 12",
            ),
            (
                "AssertCounter(name: \"lights\", equals: 1)",
                "no counter named 'lights'",
            ),
        ] {
            let error = check(&host, fails).expect_err(fails);
            assert!(
                error.starts_with("frame 3: step 0 ") && error.ends_with(why),
                "{error}"
            );
        }
        host.unnamed = Some("'a/?1' (region at 4,8) has no name");
        assert_eq!(
            check(&host, "AssertNamed"),
            Err("frame 3: step 0 AssertNamed: 'a/?1' (region at 4,8) has no name".into())
        );
    }
}

//! The widgets of a frame, by name.
//!
//! An [`Id`] is a hash: a key into [`Memory`](crate::context::Memory) that
//! differs between processes and moves with the layout. A script that drives
//! the UI needs something it can write down, so every interactive widget
//! also has a **path** such as `dock/inspector/Transform/Position/x`.
//!
//! A path is the names of the scopes a widget is drawn in
//! ([`Ui::named`](crate::context::Ui::named)), then the widget's own
//! segment: the name given just before it with
//! [`Ui::name_next`](crate::context::Ui::name_next), or else its label. A
//! widget with neither gets `?<n>`, which the checks below report.
//!
//! Recording is off until [`Context::record_ui_tree`](crate::context::Context::record_ui_tree)
//! turns it on. [`Context::ui_tree`](crate::context::Context::ui_tree) is
//! then the list of the last finished frame, in draw order.

use std::collections::HashMap;

use crate::id::Id;
use crate::math::{Pos2, Rect};

/// What a recorded widget is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WidgetKind {
    Button,
    Checkbox,
    Toggle,
    Radio,
    Slider,
    DragValue,
    TextEdit,
    ComboBox,
    /// A selectable row or option.
    Selectable,
    Chip,
    Header,
    Menu,
    MenuItem,
    Tab,
    TreeNode,
    Column,
    Splitter,
    /// The thumb of a scroll bar.
    Scrollbar,
    Window,
    Canvas,
    /// A node on a canvas.
    Node,
    /// A pin of a node: where a wire starts or ends.
    Pin,
    Image,
    /// Text given a name so that a script can read it.
    Label,
    /// A custom-drawn interactive rectangle
    /// ([`Ui::interact`](crate::context::Ui::interact)).
    Region,
}

impl WidgetKind {
    pub fn as_str(self) -> &'static str {
        match self {
            WidgetKind::Button => "button",
            WidgetKind::Checkbox => "checkbox",
            WidgetKind::Toggle => "toggle",
            WidgetKind::Radio => "radio",
            WidgetKind::Slider => "slider",
            WidgetKind::DragValue => "drag_value",
            WidgetKind::TextEdit => "text_edit",
            WidgetKind::ComboBox => "combo_box",
            WidgetKind::Selectable => "selectable",
            WidgetKind::Chip => "chip",
            WidgetKind::Header => "header",
            WidgetKind::Menu => "menu",
            WidgetKind::MenuItem => "menu_item",
            WidgetKind::Tab => "tab",
            WidgetKind::TreeNode => "tree_node",
            WidgetKind::Column => "column",
            WidgetKind::Splitter => "splitter",
            WidgetKind::Scrollbar => "scrollbar",
            WidgetKind::Window => "window",
            WidgetKind::Canvas => "canvas",
            WidgetKind::Node => "node",
            WidgetKind::Pin => "pin",
            WidgetKind::Image => "image",
            WidgetKind::Label => "label",
            WidgetKind::Region => "region",
        }
    }
}

/// One widget of a frame.
#[derive(Clone, Debug)]
pub struct WidgetNode {
    pub path: String,
    pub kind: WidgetKind,
    /// The part of the widget that can be seen and clicked: its rectangle
    /// cut to the clip of the `Ui` it was drawn in. Not
    /// [valid](Rect::is_valid) when the widget is scrolled out of view, and
    /// empty when it was not drawn at all
    /// ([`Ui::record_hidden`](crate::context::Ui::record_hidden)).
    pub rect: Rect,
    /// The label, or what a text field or value shows when it has no label.
    pub text: String,
    pub enabled: bool,
    pub focused: bool,
    /// Checkboxes, toggles, radios, selectable rows, open headers.
    pub checked: Option<bool>,
    /// What a field holds, as it is displayed.
    pub value: Option<String>,
    /// The floating area the widget was drawn in (`None` = the root UI).
    area: Option<Id>,
}

impl WidgetNode {
    /// False when no part of the widget is inside its clip.
    pub fn visible(&self) -> bool {
        self.rect.width() > 0.0 && self.rect.height() > 0.0
    }

    /// Where a click on the widget lands.
    pub fn center(&self) -> Pos2 {
        self.rect.center()
    }

    /// The floating area the widget belongs to (`None` = the root UI).
    pub fn area(&self) -> Option<Id> {
        self.area
    }

    /// The widget's own segment, the last of its path. A widget that holds
    /// others opens a scope with it.
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }

    /// Its text is its name, for one whose label is beside it: a checkbox in a row of a form.
    pub(crate) fn say_its_name(&mut self) {
        if self.text.is_empty() && !self.unnamed() {
            self.text = self.name().to_string();
        }
    }

    /// True for a widget that was given neither a name nor a label.
    pub fn unnamed(&self) -> bool {
        is_unnamed(self.name())
    }
}

/// Why a path did not resolve to one widget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lookup {
    /// No widget has the path. `nearest` are the paths that come closest.
    Missing { nearest: Vec<String> },
    /// More than one widget has the path.
    Ambiguous { count: usize },
    /// The widget is scrolled away or clipped: no part of it shows.
    OutOfView,
    /// A popup, menu or window is over the widget.
    Covered,
    /// The UI tree is not being recorded.
    NotRecording,
}

impl std::fmt::Display for Lookup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Lookup::Missing { nearest } if nearest.is_empty() => write!(f, "no such widget"),
            Lookup::Missing { nearest } => {
                write!(f, "no such widget; nearest: {}", nearest.join(", "))
            }
            Lookup::Ambiguous { count } => write!(f, "{count} widgets share this path"),
            Lookup::OutOfView => write!(f, "it is out of view (scrolled away or clipped)"),
            Lookup::Covered => write!(f, "it is covered by a popup, menu or window"),
            Lookup::NotRecording => write!(f, "the UI tree is not being recorded"),
        }
    }
}

/// The widgets of one frame, in draw order.
#[derive(Clone, Debug, Default)]
pub struct UiTree {
    pub widgets: Vec<WidgetNode>,
    /// Mistakes in how names were given, such as a
    /// [`name_next`](crate::context::Ui::name_next) no widget took.
    pub problems: Vec<String>,
}

impl UiTree {
    /// The one widget with `path`.
    pub fn find(&self, path: &str) -> Result<&WidgetNode, Lookup> {
        let mut found = self.widgets.iter().filter(|w| w.path == path);
        match (found.next(), found.count()) {
            (Some(widget), 0) => Ok(widget),
            (Some(_), more) => Err(Lookup::Ambiguous { count: more + 1 }),
            (None, _) => Err(Lookup::Missing {
                nearest: self.nearest(path, 3),
            }),
        }
    }

    /// Paths that more than one widget has, sorted, each once.
    pub fn duplicates(&self) -> Vec<&str> {
        let mut paths: Vec<&str> = self.widgets.iter().map(|w| w.path.as_str()).collect();
        paths.sort_unstable();
        let mut duplicates: Vec<&str> = paths
            .windows(2)
            .filter(|pair| pair[0] == pair[1])
            .map(|pair| pair[0])
            .collect();
        duplicates.dedup();
        duplicates
    }

    /// Widgets that were given neither a name nor a label.
    pub fn unnamed(&self) -> impl Iterator<Item = &WidgetNode> {
        self.widgets.iter().filter(|w| w.unnamed())
    }

    /// Up to `limit` existing paths that look most like `path`: the same last
    /// segment first, then the most leading segments in common.
    fn nearest(&self, path: &str, limit: usize) -> Vec<String> {
        let wanted: Vec<&str> = path.split('/').collect();
        let mut scored: Vec<(usize, &str)> = self
            .widgets
            .iter()
            .map(|w| {
                let have: Vec<&str> = w.path.split('/').collect();
                let shared = wanted.iter().zip(&have).take_while(|(a, b)| a == b).count();
                let same_leaf = usize::from(wanted.last() == have.last());
                (shared + same_leaf * wanted.len(), w.path.as_str())
            })
            .filter(|(score, _)| *score > 0)
            .collect();
        // Best first; equal scores by path, so the list is the same every run.
        scored.sort_unstable_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
        scored.dedup_by(|a, b| a.1 == b.1);
        scored
            .into_iter()
            .take(limit)
            .map(|(_, p)| p.to_string())
            .collect()
    }

    /// The tree as JSON, for a file a person or a script reads: no `Id`
    /// appears in it, and rectangles are `[x, y, width, height]`.
    #[cfg(feature = "serde")]
    pub fn to_json(&self) -> serde_json::Value {
        let widgets: Vec<serde_json::Value> = self
            .widgets
            .iter()
            .map(|w| {
                let mut entry = serde_json::json!({
                    "path": w.path,
                    "kind": w.kind.as_str(),
                    "rect": [w.rect.min.x, w.rect.min.y, w.rect.width().max(0.0), w.rect.height().max(0.0)],
                    "visible": w.visible(),
                    "text": w.text,
                    "enabled": w.enabled,
                    "focused": w.focused,
                });
                if let Some(checked) = w.checked {
                    entry["checked"] = checked.into();
                }
                if let Some(value) = &w.value {
                    entry["value"] = value.as_str().into();
                }
                entry
            })
            .collect();
        serde_json::json!({
            "widgets": widgets,
            "duplicates": self.duplicates(),
            "problems": self.problems,
        })
    }
}

/// Marks the segment of a widget with no name: `?` and its number in the
/// frame.
const UNNAMED: char = '?';

fn is_unnamed(segment: &str) -> bool {
    segment
        .strip_prefix(UNNAMED)
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// A label or name as a path segment: trimmed, and with no `/` in it (tab
/// ids and asset paths have them). `None` when nothing in it can be read as
/// a name, as for `+`, an icon glyph or an empty label. A panel that names
/// rows from data (entity names) builds their segments with it.
pub fn path_segment(text: &str) -> Option<String> {
    let text = text.trim();
    text.chars()
        .any(char::is_alphanumeric)
        .then(|| unslashed(text))
}

/// `text` with no path separator in it. `/` separates the segments of a
/// widget's path. An asset path has `\` in its place on Windows, where a
/// script written on Linux must find the same widget.
fn unslashed(text: &str) -> String {
    text.replace(['/', '\\'], "|")
}

/// A path segment for each of `names`, each its own: for the rows of a
/// list that are named by what they show (entities, graph nodes). A name
/// becomes a segment as [`path_segment`] makes it, or `unnamed` when there
/// is nothing in it to read. The second and later rows of one segment take
/// the first free `#2`, `#3`, …, in the order given. Every name is set
/// aside before a number is given out, so a row that is itself called
/// `Player#2` keeps that, wherever it stands in the list.
pub fn unique_segments<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let segments: Vec<String> = names
        .into_iter()
        .map(|name| path_segment(name).unwrap_or_else(|| "unnamed".to_string()))
        .collect();
    let mut taken: std::collections::HashSet<String> = segments.iter().cloned().collect();
    let mut first_use = std::collections::HashSet::new();
    segments
        .iter()
        .map(|segment| {
            if first_use.insert(segment.as_str()) {
                return segment.clone();
            }
            let mut n = 2;
            loop {
                let numbered = format!("{segment}#{n}");
                if taken.insert(numbered.clone()) {
                    return numbered;
                }
                n += 1;
            }
        })
        .collect()
}

/// An open scope, and the way back out of it.
struct Mark {
    /// What `scope` was before: its length, when the scope only added to
    /// it, or the whole of it, when the scope replaced it.
    before: Before,
    /// A field still waiting for its widget.
    field: bool,
}

enum Before {
    Length(usize),
    Scope(String),
}

/// Builds a frame's [`UiTree`] and keeps the last finished one.
#[derive(Default)]
pub(crate) struct Recorder {
    /// Path of the scope being drawn, with no trailing `/`.
    scope: String,
    /// One per open scope: how to get back to the scope it was opened in.
    marks: Vec<Mark>,
    /// The name the next widget takes.
    pending: Option<String>,
    frame: UiTree,
    last: UiTree,
    unnamed: usize,
    /// The entries [`Ui::interact`](crate::context::Ui::interact) made
    /// this frame that no widget has completed yet, by `Id`. Only ever
    /// looked up, never walked: an `Id` is a hash with no stable order.
    regions: HashMap<Id, usize>,
}

impl Recorder {
    pub(crate) fn last(&self) -> &UiTree {
        &self.last
    }

    pub(crate) fn begin_frame(&mut self) {
        self.scope.clear();
        self.marks.clear();
        self.pending = None;
        self.frame.widgets.clear();
        self.frame.problems.clear();
        self.unnamed = 0;
        self.regions.clear();
    }

    pub(crate) fn end_frame(&mut self) {
        self.drop_pending();
        if !self.marks.is_empty() {
            self.frame
                .problems
                .push(format!("scope '{}' was never closed", self.scope));
        }
        std::mem::swap(&mut self.frame, &mut self.last);
    }

    /// Open the scope `name`. A `field` is a scope that is itself a
    /// widget: the first widget in it with no label and no given name
    /// takes the scope's path, and any others are under it.
    pub(crate) fn push(&mut self, name: &str, field: bool) {
        self.drop_pending();
        self.marks.push(Mark {
            before: Before::Length(self.scope.len()),
            field,
        });
        let name = path_segment(name).unwrap_or_else(|| {
            self.frame.problems.push(format!(
                "scope name '{name}' under '{}' is empty",
                self.scope
            ));
            UNNAMED.to_string()
        });
        if !self.scope.is_empty() {
            self.scope.push('/');
        }
        self.scope.push_str(&name);
    }

    /// Open the scope of the widget just recorded, whose `path` it is:
    /// what the widget holds is named under it. The path need not start
    /// with the current scope (a region may be completed in another scope
    /// than `interact` recorded it in), so the scope it replaces is kept
    /// whole for [`pop`](Self::pop) to put back.
    pub(crate) fn push_path(&mut self, path: &str) {
        self.drop_pending();
        let before = std::mem::replace(&mut self.scope, path.to_string());
        self.marks.push(Mark {
            before: Before::Scope(before),
            field: false,
        });
    }

    pub(crate) fn pop(&mut self) {
        self.drop_pending();
        match self.marks.pop().map(|mark| mark.before) {
            Some(Before::Length(len)) => self.scope.truncate(len),
            Some(Before::Scope(before)) => self.scope = before,
            None => self
                .frame
                .problems
                .push("a scope was closed that was never opened".into()),
        }
    }

    /// True while a [`name_next`](Self::name_next) waits for its widget.
    pub(crate) fn has_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// True when the next widget gets its name from outside: a name is
    /// waiting for it, or it is the value of a field
    /// ([`Ui::named_field`](crate::context::Ui::named_field)) whose own
    /// widget has not been drawn yet.
    pub(crate) fn next_is_named(&self) -> bool {
        self.pending.is_some() || self.marks.last().is_some_and(|mark| mark.field)
    }

    pub(crate) fn name_next(&mut self, name: &str) {
        self.drop_pending();
        self.pending = Some(name.to_string());
    }

    /// A name still waiting here went to no widget: the widget it was meant
    /// for was not drawn, and without this it would name whatever comes next.
    fn drop_pending(&mut self) {
        if let Some(name) = self.pending.take() {
            self.frame.problems.push(format!(
                "name '{name}' under '{}' was given to no widget",
                self.scope
            ));
        }
    }

    /// Record a widget, or complete the entry [`Ui::interact`] already made
    /// for the same `id` this frame.
    ///
    /// [`Ui::interact`]: crate::context::Ui::interact
    pub(crate) fn record(
        &mut self,
        id: Id,
        kind: WidgetKind,
        label: &str,
        rect: Rect,
        area: Option<Id>,
        focused: bool,
    ) -> &mut WidgetNode {
        let at = self.record_at(id, kind, label, rect, area, focused);
        &mut self.frame.widgets[at]
    }

    /// [`record`](Self::record) as `scopes…/name`, in the root UI, for a
    /// widget drawn by code with no `Ui`.
    pub(crate) fn record_under(
        &mut self,
        scopes: &[&str],
        name: &str,
        id: Id,
        kind: WidgetKind,
        label: &str,
        rect: Rect,
    ) -> &mut WidgetNode {
        for scope in scopes {
            self.push(scope, false);
        }
        self.name_next(&unslashed(name));
        let at = self.record_at(id, kind, label, rect, None, false);
        for _ in scopes {
            self.pop();
        }
        &mut self.frame.widgets[at]
    }

    /// The index of the entry [`record`](Self::record) made or completed.
    fn record_at(
        &mut self,
        id: Id,
        kind: WidgetKind,
        label: &str,
        rect: Rect,
        area: Option<Id>,
        focused: bool,
    ) -> usize {
        // A widget drawn through `interact` has an entry already, which
        // this completes. A region is completed once: two widgets that
        // share an `Id` are still two entries.
        let earlier = self.regions.remove(&id);
        // A given name is one segment, as a label is: a name that comes
        // from data (an entity, an asset) needs no escaping by its caller.
        let given = self.pending.take();
        let named = path_segment(given.as_deref().unwrap_or(label));
        if let Some(at) = earlier {
            let node = &mut self.frame.widgets[at];
            node.kind = kind;
            node.rect = rect;
            if node.text.is_empty() {
                node.text = label.to_string();
            }
            match (node.unnamed(), named, given) {
                (true, Some(named), _) => node.path = join(&self.scope, &named),
                // It was named when `interact` recorded it: a second name
                // would be lost without a word.
                (false, _, Some(given)) => self.frame.problems.push(format!(
                    "name '{given}' was given to '{}', which has a name",
                    node.path
                )),
                _ => {}
            }
            return at;
        }
        // A field's own widget is the scope itself.
        let is_field = named.is_none()
            && self
                .marks
                .last_mut()
                .is_some_and(|mark| std::mem::take(&mut mark.field));
        let path = match named {
            Some(leaf) => join(&self.scope, &leaf),
            None if is_field => self.scope.clone(),
            None => {
                self.unnamed += 1;
                join(&self.scope, &format!("{UNNAMED}{}", self.unnamed))
            }
        };
        self.frame.widgets.push(WidgetNode {
            path,
            kind,
            rect,
            text: label.to_string(),
            enabled: true,
            focused,
            checked: None,
            value: None,
            area,
        });
        self.frame.widgets.len() - 1
    }

    /// The entry of a region drawn by hand, which a
    /// [`record`](Self::record) for the same `id` may complete later in
    /// the frame.
    pub(crate) fn record_region(&mut self, id: Id, rect: Rect, area: Option<Id>, focused: bool) {
        let at = self.record_at(id, WidgetKind::Region, "", rect, area, focused);
        if id != Id::NULL {
            self.regions.insert(id, at);
        }
    }
}

fn join(scope: &str, leaf: &str) -> String {
    if scope.is_empty() {
        leaf.to_string()
    } else {
        format!("{scope}/{leaf}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECT: Rect = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(10.0, 10.0));

    fn record(recorder: &mut Recorder, id: u64, label: &str) -> String {
        recorder
            .record(Id(id), WidgetKind::Button, label, RECT, None, false)
            .path
            .clone()
    }

    fn finished(mut recorder: Recorder) -> UiTree {
        recorder.end_frame();
        recorder.last
    }

    #[test]
    fn rows_named_from_data_each_get_a_segment_of_their_own() {
        let segments = |names: &[&str]| unique_segments(names.iter().copied());
        assert_eq!(
            segments(&["Player", "Props/Tree", "Player", "Player"]),
            ["Player", "Props|Tree", "Player#2", "Player#3"]
        );
        // Nothing to read as a name.
        assert_eq!(
            segments(&["", " + ", "unnamed"]),
            ["unnamed", "unnamed#2", "unnamed#3"]
        );
        // Two names that become one segment.
        assert_eq!(
            segments(&["A/B", "A|B", " A|B "]),
            ["A|B", "A|B#2", "A|B#3"]
        );
        // A name that reads like a number keeps it, before or after the
        // rows a number would be given to.
        assert_eq!(
            segments(&["Foo#2", "Foo", "Foo"]),
            ["Foo#2", "Foo", "Foo#3"]
        );
        assert_eq!(
            segments(&["Foo", "Foo", "Foo#2"]),
            ["Foo", "Foo#3", "Foo#2"]
        );
    }

    #[test]
    fn a_path_is_the_scopes_then_the_label() {
        let mut r = Recorder::default();
        r.begin_frame();
        assert_eq!(record(&mut r, 1, "Save"), "Save");
        r.push("dock", false);
        r.push("inspector", false);
        assert_eq!(
            record(&mut r, 2, "Add Component"),
            "dock/inspector/Add Component"
        );
        r.pop();
        assert_eq!(record(&mut r, 3, "Close"), "dock/Close");
        r.pop();
        assert!(finished(r).problems.is_empty());
    }

    #[test]
    fn a_given_name_replaces_the_label_once() {
        let mut r = Recorder::default();
        r.begin_frame();
        r.name_next("undo");
        assert_eq!(record(&mut r, 1, "Undo Move Entity"), "undo");
        assert_eq!(record(&mut r, 2, "Redo"), "Redo");
        let tree = finished(r);
        assert_eq!(tree.widgets[0].text, "Undo Move Entity");
        assert!(tree.problems.is_empty());
    }

    #[test]
    fn a_given_name_is_one_segment_like_a_label() {
        let mut r = Recorder::default();
        r.begin_frame();
        r.push("assets", false);
        // A name from data needs no escaping by whoever gives it.
        r.name_next(" textures/wall.png ");
        let node = r.record(Id(1), WidgetKind::Button, "", RECT, None, false);
        assert_eq!(
            (node.path.as_str(), node.name()),
            ("assets/textures|wall.png", "textures|wall.png")
        );
        // A name with nothing to read names nothing.
        r.name_next(" + ");
        assert_eq!(record(&mut r, 2, ""), "assets/?1");
    }

    #[test]
    fn a_field_is_its_first_widget_without_a_name() {
        let mut r = Recorder::default();
        r.begin_frame();
        r.push("Rigidbody", false);
        // One value: the row is the widget.
        r.push("Mass", true);
        assert_eq!(record(&mut r, 1, ""), "Rigidbody/Mass");
        r.pop();
        // A named part first, then the value; a labelled widget keeps its
        // label, and a second nameless one is still nameless.
        r.push("Damping", true);
        r.name_next("slider");
        assert_eq!(record(&mut r, 2, ""), "Rigidbody/Damping/slider");
        assert_eq!(record(&mut r, 3, "Reset"), "Rigidbody/Damping/Reset");
        assert_eq!(record(&mut r, 4, ""), "Rigidbody/Damping");
        assert_eq!(record(&mut r, 5, ""), "Rigidbody/Damping/?1");
        r.pop();
        // A field with no widget is not a mistake: a row may only show text.
        r.push("Status", true);
        r.pop();
        r.pop();
        assert!(finished(r).problems.is_empty());
    }

    #[test]
    fn segments_are_trimmed_and_hold_no_slash() {
        let mut r = Recorder::default();
        r.begin_frame();
        r.push("graph:graphs/runner_demo.graph", false);
        assert_eq!(
            record(&mut r, 1, " Console "),
            "graph:graphs|runner_demo.graph/Console"
        );
        r.pop();
        // The same asset as Windows spells its path: the same widget.
        r.push("graph:graphs\\runner_demo.graph", false);
        r.name_next("content\\a.scene");
        assert_eq!(
            record(&mut r, 2, ""),
            "graph:graphs|runner_demo.graph/content|a.scene"
        );
    }

    #[test]
    fn a_widget_with_nothing_to_call_it_is_numbered_and_reported() {
        let mut r = Recorder::default();
        r.begin_frame();
        r.push("toolbar", false);
        assert_eq!(record(&mut r, 1, "+"), "toolbar/?1");
        assert_eq!(record(&mut r, 2, ""), "toolbar/?2");
        assert_eq!(record(&mut r, 3, "Play"), "toolbar/Play");
        r.pop();
        let tree = finished(r);
        let unnamed: Vec<&str> = tree.unnamed().map(|w| w.path.as_str()).collect();
        assert_eq!(unnamed, ["toolbar/?1", "toolbar/?2"]);
        // A label that is a question mark and digits is still a label of
        // its own scope; only the generated form counts.
        assert!(!is_unnamed("?"));
        assert!(!is_unnamed("?x"));
    }

    #[test]
    fn a_name_no_widget_took_is_a_problem() {
        let mut r = Recorder::default();
        r.begin_frame();
        r.push("panel", false);
        r.name_next("save");
        r.pop();
        r.name_next("first");
        r.name_next("second");
        assert_eq!(record(&mut r, 1, "X"), "second");
        r.name_next("last");
        let tree = finished(r);
        assert_eq!(
            tree.problems,
            [
                "name 'save' under 'panel' was given to no widget",
                "name 'first' under '' was given to no widget",
                "name 'last' under '' was given to no widget",
            ]
        );
    }

    #[test]
    fn scopes_that_do_not_pair_are_problems() {
        let mut r = Recorder::default();
        r.begin_frame();
        r.pop();
        r.push("open", false);
        let tree = finished(r);
        assert_eq!(
            tree.problems,
            [
                "a scope was closed that was never opened",
                "scope 'open' was never closed",
            ]
        );
    }

    #[test]
    fn duplicates_are_listed_once_and_sorted() {
        let mut r = Recorder::default();
        r.begin_frame();
        for (id, label) in [
            (1, "Remove"),
            (2, "Add"),
            (3, "Remove"),
            (4, "Remove"),
            (5, "Add"),
        ] {
            record(&mut r, id, label);
        }
        record(&mut r, 6, "Only");
        assert_eq!(finished(r).duplicates(), ["Add", "Remove"]);
    }

    #[test]
    fn find_tells_missing_from_ambiguous() {
        let mut r = Recorder::default();
        r.begin_frame();
        r.push("dock", false);
        r.push("inspector", false);
        record(&mut r, 1, "Remove");
        record(&mut r, 2, "Remove");
        record(&mut r, 3, "Add Component");
        r.pop();
        r.push("hierarchy", false);
        record(&mut r, 4, "Player");
        r.pop();
        r.pop();
        let tree = finished(r);
        assert_eq!(
            tree.find("dock/hierarchy/Player").map(|w| w.kind),
            Ok(WidgetKind::Button)
        );
        assert_eq!(
            tree.find("dock/inspector/Remove").map(|w| w.kind),
            Err(Lookup::Ambiguous { count: 2 })
        );
        // The same leaf elsewhere comes first, then the closest scope.
        assert_eq!(
            tree.find("dock/outliner/Player").map(|w| w.kind),
            Err(Lookup::Missing {
                nearest: vec![
                    "dock/hierarchy/Player".into(),
                    "dock/inspector/Add Component".into(),
                    "dock/inspector/Remove".into(),
                ]
            })
        );
        assert_eq!(
            tree.find("nothing/like/it").map(|w| w.kind),
            Err(Lookup::Missing { nearest: vec![] })
        );
    }

    #[test]
    fn record_completes_what_interact_started() {
        let mut r = Recorder::default();
        r.begin_frame();
        // `interact` first, with no name; the widget then says what it is.
        r.record_region(Id(7), RECT, None, false);
        let node = r.record(Id(7), WidgetKind::Splitter, "divider", RECT, None, false);
        node.value = Some("0.5".into());
        // A name given before `interact` is kept, however much is drawn
        // before the widget says what it is.
        r.name_next("Player");
        r.record_region(Id(8), RECT, None, false);
        for id in 100..140 {
            record(&mut r, id, "Filler");
        }
        r.record(
            Id(8),
            WidgetKind::TreeNode,
            "Player the First",
            RECT,
            None,
            false,
        );
        let tree = finished(r);
        let seen: Vec<(&str, WidgetKind, &str)> = tree
            .widgets
            .iter()
            .filter(|w| w.text != "Filler")
            .map(|w| (w.path.as_str(), w.kind, w.text.as_str()))
            .collect();
        assert_eq!(
            seen,
            [
                ("divider", WidgetKind::Splitter, "divider"),
                ("Player", WidgetKind::TreeNode, "Player the First"),
            ]
        );
        assert_eq!(tree.widgets.len(), 42);
        assert!(tree.problems.is_empty());
    }

    /// Completing is for a region: two widgets that share an `Id` by
    /// mistake are still both in the tree, where the mistake shows.
    #[test]
    fn two_widgets_with_one_id_are_two_entries() {
        let mut r = Recorder::default();
        r.begin_frame();
        record(&mut r, 7, "First");
        record(&mut r, 7, "Second");
        r.record_region(Id(9), RECT, None, false);
        record(&mut r, 9, "Row");
        record(&mut r, 9, "Row again");
        let paths: Vec<String> = finished(r).widgets.into_iter().map(|w| w.path).collect();
        assert_eq!(paths, ["First", "Second", "Row", "Row again"]);
    }

    /// A header with a given name, or one that took a field's path, holds
    /// its children under its whole path.
    #[test]
    fn a_widgets_scope_is_its_whole_path() {
        let mut r = Recorder::default();
        r.begin_frame();
        r.push("panel", false);
        r.name_next("first");
        let path = record(&mut r, 1, "");
        assert_eq!(path, "panel/first");
        r.push_path(&path);
        assert_eq!(record(&mut r, 2, "Reset"), "panel/first/Reset");
        r.pop();
        r.push("Mass", true);
        let path = record(&mut r, 3, "");
        assert_eq!(path, "panel/Mass");
        r.push_path(&path);
        assert_eq!(record(&mut r, 4, "Reset"), "panel/Mass/Reset");
        r.pop();
        r.pop();
        assert_eq!(record(&mut r, 5, "After"), "panel/After");
        r.pop();
        assert!(finished(r).problems.is_empty());
    }

    /// A region completed in another scope than `interact` recorded it in
    /// keeps its path, holds its contents under it, and leaves the scope it
    /// was completed in as it found it: whether that scope is shorter than
    /// the path or longer.
    #[test]
    fn a_scope_opened_elsewhere_is_closed_back_to_where_it_was() {
        let mut r = Recorder::default();
        r.begin_frame();
        r.push("list", false);
        for (id, name) in [(7, "first"), (8, "second")] {
            r.name_next(name);
            r.record_region(Id(id), RECT, None, false);
        }
        r.pop();
        for (id, row, scope) in [
            (7, "list/first", "dock"),
            (8, "list/second", "a scope much longer than the path"),
        ] {
            r.push(scope, false);
            let node = r.record(Id(id), WidgetKind::TreeNode, "", RECT, None, false);
            let path = node.path.clone();
            assert_eq!(path, row);
            r.push_path(&path);
            assert_eq!(record(&mut r, 20, "inside"), format!("{row}/inside"));
            r.pop();
            assert_eq!(record(&mut r, 21, "after"), format!("{scope}/after"));
            r.pop();
        }
        assert_eq!(record(&mut r, 22, "top"), "top");
        assert!(finished(r).problems.is_empty());
    }

    #[test]
    fn a_second_name_for_one_widget_is_a_problem() {
        let mut r = Recorder::default();
        r.begin_frame();
        r.name_next("row");
        r.record_region(Id(7), RECT, None, false);
        r.name_next("again");
        r.record(Id(7), WidgetKind::TreeNode, "Player", RECT, None, false);
        let tree = finished(r);
        assert_eq!(tree.widgets[0].path, "row");
        assert_eq!(
            tree.problems,
            ["name 'again' was given to 'row', which has a name"]
        );
    }

    #[test]
    fn the_last_finished_frame_is_kept_while_the_next_is_drawn() {
        let mut r = Recorder::default();
        r.begin_frame();
        record(&mut r, 1, "First");
        r.end_frame();
        r.begin_frame();
        record(&mut r, 2, "Second");
        assert_eq!(r.last().widgets[0].path, "First");
        r.end_frame();
        assert_eq!(r.last().widgets[0].path, "Second");
        assert_eq!(r.last().widgets.len(), 1);
    }

    #[test]
    fn a_widget_outside_its_clip_is_not_visible() {
        let mut r = Recorder::default();
        r.begin_frame();
        let clip = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(100.0, 20.0));
        let below = Rect::from_min_max(Pos2::new(0.0, 40.0), Pos2::new(50.0, 60.0));
        let half = Rect::from_min_max(Pos2::new(0.0, 10.0), Pos2::new(50.0, 30.0));
        let hidden = r.record(
            Id(1),
            WidgetKind::Button,
            "Hidden",
            below.intersect(clip),
            None,
            false,
        );
        assert!(!hidden.visible());
        let cut = r.record(
            Id(2),
            WidgetKind::Button,
            "Cut",
            half.intersect(clip),
            None,
            false,
        );
        assert!(cut.visible());
        assert_eq!(cut.center(), Pos2::new(25.0, 15.0));
    }
}

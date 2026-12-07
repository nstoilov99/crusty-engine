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
    Window,
    Canvas,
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
            WidgetKind::Window => "window",
            WidgetKind::Canvas => "canvas",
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
    /// [valid](Rect::is_valid) when the widget is scrolled out of view.
    pub rect: Rect,
    /// The label, or what a text field or value shows when it has no label.
    pub text: String,
    pub enabled: bool,
    pub focused: bool,
    /// Checkboxes, toggles, radios, selectable rows, open headers.
    pub checked: Option<bool>,
    /// What a field holds, as it is displayed.
    pub value: Option<String>,
    /// Never written out: it differs between runs.
    id: Id,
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
}

impl std::fmt::Display for Lookup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Lookup::Missing { nearest } if nearest.is_empty() => write!(f, "no such widget"),
            Lookup::Missing { nearest } => {
                write!(f, "no such widget; nearest: {}", nearest.join(", "))
            }
            Lookup::Ambiguous { count } => write!(f, "{count} widgets share this path"),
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
/// a name, as for `+`, an icon glyph or an empty label.
fn segment(text: &str) -> Option<String> {
    let text = text.trim();
    text.chars()
        .any(char::is_alphanumeric)
        .then(|| text.replace('/', "|"))
}

/// Builds a frame's [`UiTree`] and keeps the last finished one.
#[derive(Default)]
pub(crate) struct Recorder {
    /// Path of the scope being drawn, with no trailing `/`.
    scope: String,
    /// For each open scope: the length of `scope` before it was pushed, and
    /// whether it is a field still waiting for its widget.
    marks: Vec<(usize, bool)>,
    /// The name the next widget takes, and the scope it was given in.
    pending: Option<String>,
    frame: UiTree,
    last: UiTree,
    unnamed: usize,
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
        self.marks.push((self.scope.len(), field));
        let name = segment(name).unwrap_or_else(|| {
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

    pub(crate) fn pop(&mut self) {
        self.drop_pending();
        match self.marks.pop() {
            Some((len, _)) => self.scope.truncate(len),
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
        // A widget drawn through `interact` is a few entries back at most.
        let earlier = self
            .frame
            .widgets
            .iter()
            .rposition(|w| w.id == id && id != Id::NULL)
            .filter(|at| self.frame.widgets.len() - at <= 16);
        // A name from code is taken as written, and may be several
        // segments (`Player/visible`); a label is made into one.
        let named = match self.pending.take() {
            Some(given) => Some(given.trim().to_string()).filter(|name| !name.is_empty()),
            None => segment(label),
        };
        if let Some(at) = earlier {
            let node = &mut self.frame.widgets[at];
            node.kind = kind;
            node.rect = rect;
            if node.text.is_empty() {
                node.text = label.to_string();
            }
            if let (true, Some(named)) = (node.unnamed(), named) {
                node.path = join(&self.scope, &named);
            }
            return node;
        }
        // A field's own widget is the scope itself.
        let is_field = named.is_none()
            && self
                .marks
                .last_mut()
                .is_some_and(|(_, waiting)| std::mem::take(waiting));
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
            id,
            area,
        });
        let last = self.frame.widgets.len() - 1;
        &mut self.frame.widgets[last]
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
    fn a_given_name_may_be_several_segments() {
        let mut r = Recorder::default();
        r.begin_frame();
        r.push("hierarchy", false);
        r.name_next("Player/visible");
        let node = r.record(Id(1), WidgetKind::Button, "", RECT, None, false);
        assert_eq!(
            (node.path.as_str(), node.name()),
            ("hierarchy/Player/visible", "visible")
        );
        // An empty name names nothing.
        r.name_next("  ");
        assert_eq!(record(&mut r, 2, ""), "hierarchy/?1");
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
        r.record(Id(7), WidgetKind::Region, "", RECT, None, false);
        let node = r.record(Id(7), WidgetKind::Splitter, "divider", RECT, None, false);
        node.value = Some("0.5".into());
        // A name given before `interact` is kept.
        r.name_next("row:Player");
        r.record(Id(8), WidgetKind::Region, "", RECT, None, false);
        r.record(Id(8), WidgetKind::TreeNode, "Player", RECT, None, false);
        let tree = finished(r);
        let seen: Vec<(&str, WidgetKind, &str)> = tree
            .widgets
            .iter()
            .map(|w| (w.path.as_str(), w.kind, w.text.as_str()))
            .collect();
        assert_eq!(
            seen,
            [
                ("divider", WidgetKind::Splitter, "divider"),
                ("row:Player", WidgetKind::TreeNode, "Player"),
            ]
        );
        assert!(tree.problems.is_empty());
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

//! The layout menu at the right end of the menu bar, and the dialog that asks
//! for the name of a layout.

use crusty_gui::context::Ui;
use crusty_gui::input::Key;
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::text::Elide;
use crusty_gui::widgets::{Button, Label, Popup, SelectableValue, TextEdit};

use super::dialogs_crusty::{dialog_window, BUTTON_SIZE};
use super::dock_crusty::{CrustyDockLayout, LayoutName, NameClash, ReadyLayout};
use super::menu_bar::MenuAction;

const BUTTON_H: f32 = 24.0;
const MARGIN: f32 = 8.0;
const MENU_W: f32 = 220.0;
/// The widest a layout's name gets on the button.
const NAME_W: f32 = 160.0;

/// `bar` is the menu bar and `menus_end` where its menus end: without the room
/// beside them there is no button. The View menu can still reset the layout.
pub fn layout_menu(
    ui: &mut Ui,
    bar: Rect,
    menus_end: f32,
    dock: &CrustyDockLayout,
    action: &mut MenuAction,
) {
    let current = dock.current_layout();
    let size = ui.style().fonts.body;
    let name = ui
        .painter()
        .elide(current.label(), size, NAME_W, Elide::End);
    let button = Button::new(format!("Layout: {name}"))
        .ghost()
        .caret()
        .takes_focus(false)
        .tooltip("Where the panels are, for this kind of document");
    let size = Vec2::new(button.desired_size(ui).x, BUTTON_H);
    let min = Pos2::new(bar.max.x - MARGIN - size.x, bar.center().y - BUTTON_H * 0.5);
    if min.x < menus_end + MARGIN {
        return;
    }
    let rect = Rect::from_min_size(min, size);
    let popup = ui.alloc_id("layout_popup");
    ui.name_next("layout");
    if button.at(rect).show(ui).clicked {
        Popup::toggle(ui, popup);
    }
    ui.named("layout", |ui| {
        Popup::new(popup, rect, MENU_W).show(ui, |ui| layout_rows(ui, dock, &current, action));
    });
}

fn layout_rows(
    ui: &mut Ui,
    dock: &CrustyDockLayout,
    current: &LayoutName,
    action: &mut MenuAction,
) {
    let row = |ui: &mut Ui, layout: &LayoutName, action: &mut MenuAction| {
        let mut chosen = current;
        // The row goes with the menu. With the focus, it would keep the keys
        // from the editor.
        SelectableValue::new(&mut chosen, layout, layout.label())
            .takes_focus(false)
            .show(ui);
        if chosen != current {
            *action = MenuAction::ChooseLayout(layout.clone());
        }
    };
    for ready in ReadyLayout::ALL {
        row(ui, &LayoutName::Ready(ready), action);
    }
    ui.separator();
    if ui.menu_item("Save layout as...") {
        *action = MenuAction::SaveLayoutAs;
    }
    if ui.menu_item("Reset this layout") {
        *action = MenuAction::ResetLayout;
    }
    if let LayoutName::Own(name) = current {
        if ui.menu_item("Delete this layout") {
            *action = MenuAction::DeleteLayout(name.clone());
        }
    }
    let own = dock.own_layouts();
    if own.len() == 0 {
        return;
    }
    // Last, since they scroll when there are many.
    ui.separator();
    ui.menu_list(own, |ui, name| {
        // Under a name of its own: a layout may be called "Reset this layout".
        ui.named("own", |ui| {
            row(ui, &LayoutName::Own(name.to_string()), action);
        });
    });
}

/// "Save layout as...": the name being typed.
pub struct SaveLayoutDialog {
    pub name: String,
    just_opened: bool,
}

pub enum SaveLayoutAnswer {
    Save(String),
    Cancel,
}

impl SaveLayoutDialog {
    pub fn new(current: &LayoutName) -> Self {
        let name = match current {
            LayoutName::Own(name) => name.clone(),
            LayoutName::Ready(_) => String::new(),
        };
        Self {
            name,
            just_opened: true,
        }
    }
}

/// Ask for the name. One that another layout of the user's has needs a click
/// on Replace: Enter does not give it, as in Save Scene As. The rules for a
/// name are [`CrustyDockLayout::name_clash`].
pub fn save_layout_panel(
    ui: &mut Ui,
    dialog: &mut SaveLayoutDialog,
    dock: &CrustyDockLayout,
) -> Option<SaveLayoutAnswer> {
    let mut answer = None;
    dialog_window("Save Layout As", 360.0).show(ui, |ui| {
        Label::new("Name:").show(ui);
        ui.name_next("name");
        let out = TextEdit::new(&mut dialog.name)
            .width(300.0)
            .keep_focus_on_submit(true)
            .request_focus(std::mem::take(&mut dialog.just_opened))
            .show_full(ui);
        // Also when the name does not have the focus.
        if out.cancelled || ui.ctx().input.key_pressed(Key::Escape) {
            answer = Some(SaveLayoutAnswer::Cancel);
        }
        let clash = dock.name_clash(&dialog.name);
        // A replaced layout keeps its spelling.
        let name = match &clash {
            Some(NameClash::Own(own)) => own.clone(),
            _ => dialog.name.trim().to_string(),
        };
        let save = || Some(SaveLayoutAnswer::Save(name.clone()));
        let free = clash.is_none();
        let taken = matches!(clash, Some(NameClash::Own(_)));
        if out.submitted && free {
            answer = save();
        }
        let warning = match &clash {
            Some(NameClash::Ready(ready)) => Some(format!(
                "{} comes with the editor. Choose another name.",
                ready.label()
            )),
            Some(NameClash::Own(own)) => {
                Some(format!("There is a layout called {own}. Replace it?"))
            }
            Some(NameClash::Empty) | None => None,
        };
        if let Some(text) = warning {
            let color = super::theme::Palette::invariant_status().warning;
            ui.add_space(4.0);
            Label::new(text).color(color).show(ui);
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let button = match taken {
                true => Button::new("Replace").danger(),
                false => Button::new("Save").primary().enabled(free),
            };
            if button.min_size(BUTTON_SIZE).show(ui).clicked {
                answer = save();
            }
            ui.add_space(8.0);
            let cancel = Button::new("Cancel").ghost().min_size(BUTTON_SIZE);
            if cancel.show(ui).clicked {
                answer = Some(SaveLayoutAnswer::Cancel);
            }
        });
    });
    if answer.is_some() {
        // The dialog is gone in the next frame, and the keys are the editor's.
        ui.ctx_mut().clear_focus();
    }
    answer
}

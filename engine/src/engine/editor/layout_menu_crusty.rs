//! The layout menu at the right end of the menu bar, and the dialog that asks
//! for the name of a layout.

use crusty_gui::context::Ui;
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::text::Elide;
use crusty_gui::widgets::{Button, Popup, SelectableValue};

use super::dialogs_crusty::{name_dialog, NameAnswer, NameState};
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
    let popup = ui.alloc_id("layout_popup");
    if min.x < menus_end + MARGIN {
        Popup::close(ui, popup);
        return;
    }
    let rect = Rect::from_min_size(min, size);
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

/// Ask for the name; the rules for it are [`CrustyDockLayout::name_clash`].
pub fn save_layout_panel(
    ui: &mut Ui,
    dialog: &mut SaveLayoutDialog,
    dock: &CrustyDockLayout,
) -> Option<SaveLayoutAnswer> {
    let answer = name_dialog(
        ui,
        ["Save Layout As", "Name:"],
        dialog,
        |dialog| (&mut dialog.name, &mut dialog.just_opened),
        |dialog| match dock.name_clash(&dialog.name) {
            None => NameState::Free,
            Some(NameClash::Empty) => NameState::Incomplete,
            Some(NameClash::Ready(ready)) => NameState::Blocked(format!(
                "{} comes with the editor. Choose another name.",
                ready.label()
            )),
            Some(NameClash::Own(own)) => {
                NameState::Taken(format!("There is a layout called {own}. Replace it?"))
            }
        },
    )?;
    // The dialog is gone in the next frame, and the keys are the editor's.
    ui.ctx_mut().clear_focus();
    if answer == NameAnswer::Cancel {
        return Some(SaveLayoutAnswer::Cancel);
    }
    // A replaced layout keeps its spelling.
    Some(SaveLayoutAnswer::Save(
        match dock.name_clash(&dialog.name) {
            Some(NameClash::Own(own)) => own,
            _ => dialog.name.trim().to_string(),
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::rendering::GpuContext;
    use crusty_gui::context::Context;
    use crusty_gui::input::{Event, Modifiers, MouseButton, RawInput};
    use crusty_gui::text::TextRenderer;

    /// The window gets too narrow for the button while the menu is open, and
    /// wide again: the menu does not open by itself.
    #[test]
    fn the_menu_goes_with_its_button() {
        let Some(gpu) = GpuContext::for_tests() else {
            return;
        };
        let mut text = TextRenderer::new(gpu.device.clone(), [1024, 1024]);
        let mut ctx = Context::new();
        let dock = CrustyDockLayout::new();
        let mut time = 0.0;
        let mut is_open = |width: f32, click: bool| {
            time += 1.0 / 60.0;
            let at = Pos2::new(width - 30.0, 15.0);
            let press = |pressed| Event::PointerButton {
                pos: at,
                button: MouseButton::Primary,
                pressed,
                modifiers: Modifiers::empty(),
            };
            let screen_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 600.0));
            ctx.begin_frame(RawInput {
                screen_rect,
                pixels_per_point: 1.0,
                time,
                predicted_dt: 1.0 / 60.0,
                modifiers: Modifiers::empty(),
                events: match click {
                    true => vec![Event::PointerMoved(at), press(true), press(false)],
                    false => vec![],
                },
            });
            ctx.run_root(&mut text, screen_rect, |ui| {
                let bar = Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 30.0));
                layout_menu(ui, bar, 200.0, &dock, &mut MenuAction::None);
            });
            ctx.end_frame();
            ctx.input_blocked_by_modal()
        };
        is_open(1280.0, false);
        is_open(1280.0, true);
        assert!(is_open(1280.0, false));
        is_open(300.0, false);
        assert!(!is_open(1280.0, false));
    }
}

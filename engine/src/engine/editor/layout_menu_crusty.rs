//! The layout menu at the right end of the top row, and the dialog that asks
//! for the name of a layout.

use crusty_gui::context::Ui;
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::text::Elide;
use crusty_gui::widgets::{Button, Popup, MENU_WIDTH};

use super::dialogs_crusty::{name_dialog, NameAnswer, NameState};
use super::dock_crusty::{CrustyDockLayout, LayoutName, NameClash, ReadyLayout};
use super::menu_bar::MenuAction;

const BUTTON_H: f32 = 24.0;
const MARGIN: f32 = 8.0;
/// The widest a layout's name gets on the button.
const NAME_W: f32 = 160.0;

/// `bar` is the menu bar and `menus_end` where its menus end: without the room
/// beside them there is no button. The View menu can still reset the layout.
/// Returns where the button begins, or the end of the bar without one.
pub fn layout_menu(
    ui: &mut Ui,
    bar: Rect,
    menus_end: f32,
    dock: &CrustyDockLayout,
    action: &mut MenuAction,
) -> f32 {
    let current = dock.current_layout();
    let size = ui.style().fonts.body;
    let name = ui
        .painter()
        .elide(current.label(), size, NAME_W, Elide::End);
    let button = |name: &str| {
        Button::new(format!("Layout: {name}"))
            .caret()
            .takes_focus(false)
            // The last stop of the menu bar: Right goes to it from Help.
            .tab_stop()
            .tooltip("Layout\nWhere the panels are, for this kind of document.")
    };
    // As wide for each ready layout: the search beside it stays where it is.
    let names = ReadyLayout::ALL.map(ReadyLayout::label).into_iter();
    let widths = names
        .chain([&*name])
        .map(|it| button(it).desired_size(ui).x);
    let size = Vec2::new(widths.fold(0.0, f32::max), BUTTON_H);
    let min = Pos2::new(bar.max.x - MARGIN - size.x, bar.center().y - BUTTON_H * 0.5);
    let popup = ui.alloc_id("layout_popup");
    if min.x < menus_end + MARGIN {
        Popup::close(ui, popup);
        return bar.max.x;
    }
    let rect = Rect::from_min_size(min, size);
    ui.name_next("layout");
    if button(&name).at(rect).show(ui).clicked {
        Popup::toggle(ui, popup);
    }
    ui.named("layout", |ui| {
        Popup::new(popup, rect, MENU_WIDTH).show(ui, |ui| layout_rows(ui, dock, &current, action));
    });
    rect.min.x
}

fn layout_rows(
    ui: &mut Ui,
    dock: &CrustyDockLayout,
    current: &LayoutName,
    action: &mut MenuAction,
) {
    let row = |ui: &mut Ui, layout: &LayoutName, action: &mut MenuAction| {
        if ui.menu_choice(layout.label(), layout == current) && layout != current {
            *action = MenuAction::ChooseLayout(layout.clone());
        }
    };
    for ready in ReadyLayout::ALL {
        row(ui, &LayoutName::Ready(ready), action);
    }
    ui.separator();
    if ui.menu_item("Save Layout As\u{2026}") {
        *action = MenuAction::SaveLayoutAs;
    }
    if ui.menu_item("Reset This Layout") {
        *action = MenuAction::ResetLayout;
    }
    let own = dock.own_layouts();
    if own.len() > 0 {
        // After the commands, since they scroll when there are many.
        ui.separator();
        ui.menu_list(own, |ui, name| {
            // Under a name of its own: a layout may be called "Reset This Layout".
            ui.named("own", |ui| {
                row(ui, &LayoutName::Own(name.to_string()), action);
            });
        });
    }
    // What destroys comes last, after a line. Not in red: it asks first.
    ui.separator();
    if ui.menu_item("Reset All Layouts\u{2026}") {
        *action = MenuAction::ResetAllLayouts;
    }
    if let LayoutName::Own(name) = current {
        if ui.menu_item_danger("Delete This Layout", None, None) {
            *action = MenuAction::DeleteLayout(name.clone());
        }
    }
}

/// "Save Layout As…": the name being typed.
pub struct SaveLayoutDialog {
    pub name: String,
    just_opened: bool,
}

pub enum SaveLayoutAnswer {
    /// The name as it was typed.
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
        ["Save Layout As", "Save", "Name"],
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
                let mut number = 1;
                while dock.name_clash(&format!("{own}_{number}")).is_some() {
                    number += 1;
                }
                NameState::Taken(format!("{own}_{number}"))
            }
        },
    )?;
    Some(match answer {
        NameAnswer::Save | NameAnswer::Replace => SaveLayoutAnswer::Save(dialog.name.clone()),
        NameAnswer::Cancel => SaveLayoutAnswer::Cancel,
    })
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

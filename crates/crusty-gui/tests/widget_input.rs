//! Who gets the pointer and the keyboard around a caller's own button in a
//! field, and after a list has closed.

#![cfg(feature = "vulkano-renderer")]

#[macro_use]
mod common;

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::input::{Event, Key, Modifiers, MouseButton};
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::widgets::{
    Button, Checkbox, ColorPicker, ComboBox, DragValue, MENU_WIDTH, Popup, SegmentedControl,
    SelectableValue, Splitter, TextEdit, Window, context_menu_for,
};

fn key(key: Key) -> Vec<Event> {
    vec![Event::Key {
        key,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::empty(),
    }]
}

#[test]
fn the_callers_button_ends_the_typing_in_a_number_field() {
    let mut h = harness_or_skip!([300, 200]);
    let mut value = 3.0f32;
    let mut field = Rect::from_min_size(Pos2::ZERO, Vec2::ZERO);
    let mut frame = |h: &mut common::Harness, events| {
        h.frame(events, |ui: &mut Ui| {
            field = DragValue::new(&mut value)
                .width(120.0)
                .height(20.0)
                .inert_end(20.0)
                .show(ui)
                .rect;
        });
        (value, field)
    };
    let (_, field) = frame(&mut h, Vec::new());
    let middle = field.center();
    frame(&mut h, common::click(middle));
    frame(&mut h, common::release(middle));
    frame(&mut h, Vec::new());
    assert!(h.ctx.memory.focused_widget.is_some(), "typing");
    frame(&mut h, vec![Event::Text("8".into())]);

    let button = Pos2::new(field.max.x - 10.0, field.center().y);
    let (now, _) = frame(&mut h, common::click(button));
    assert_eq!(h.ctx.memory.focused_widget, None);
    frame(&mut h, common::release(button));
    // What was typed counts at the press: nothing comes later, over what the
    // button does.
    let (later, _) = frame(&mut h, Vec::new());
    assert_eq!(later, now);
    assert_ne!(now, 3.0);
}

#[test]
fn a_number_field_that_is_off_takes_no_click_and_no_drag() {
    for enabled in [true, false] {
        let mut h = harness_or_skip!([300, 200]);
        let mut value = 3.0f32;
        let mut field = Rect::from_min_size(Pos2::ZERO, Vec2::ZERO);
        let mut frame = |h: &mut common::Harness, events| {
            h.frame(events, |ui: &mut Ui| {
                let number = DragValue::new(&mut value).width(120.0);
                field = number.enabled(enabled).show(ui).rect;
            });
            (value, field)
        };
        let (_, field) = frame(&mut h, Vec::new());
        let middle = field.center();
        frame(&mut h, common::click(middle));
        let there = Pos2::new(middle.x + 20.0, middle.y);
        frame(&mut h, vec![Event::PointerMoved(there)]);
        let (dragged, _) = frame(&mut h, common::release(there));
        assert_eq!(dragged != 3.0, enabled, "drag");
        frame(&mut h, common::click(middle));
        frame(&mut h, common::release(middle));
        frame(&mut h, Vec::new());
        assert_eq!(h.ctx.memory.focused_widget.is_some(), enabled, "click");
    }
}

#[test]
fn a_number_field_takes_no_nan_and_no_infinity() {
    for text in ["nan", "inf", "-inf", "1e99"] {
        let mut h = harness_or_skip!([300, 200]);
        let mut value = 3.0f32;
        let mut field = Rect::from_min_size(Pos2::ZERO, Vec2::ZERO);
        let mut frame = |h: &mut common::Harness, events| {
            h.frame(events, |ui: &mut Ui| {
                field = DragValue::new(&mut value).width(120.0).show(ui).rect;
            });
            (value, field)
        };
        let (_, field) = frame(&mut h, Vec::new());
        frame(&mut h, common::click(field.center()));
        frame(&mut h, common::release(field.center()));
        frame(&mut h, Vec::new());
        assert!(h.ctx.memory.focused_widget.is_some(), "typing");
        frame(&mut h, key(Key::Backspace));
        frame(&mut h, vec![Event::Text(text.into())]);
        frame(&mut h, key(Key::Enter));
        assert_eq!(h.ctx.memory.focused_widget, None, "{text}");
        assert_eq!(frame(&mut h, Vec::new()).0, 3.0, "{text}");
    }
}

/// A mouse can press, go and let go between two frames, or come back to where it began.
#[test]
fn a_quick_drag_is_no_click() {
    // Where the pointer is in each frame. The button goes up in the last one.
    for (start, places, expected) in [
        (3.0, &[20.0][..], 5.0),
        (3.0, &[0.0, 20.0], 5.0),
        (3.0, &[0.0, 20.0, 0.0], 3.0),
        // Slowly: some of the way is in the dead zone.
        (3.0, &[0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 3.0, 0.0], 3.0),
        // This one is between two steps.
        (1.2345, &[0.0, 4.0, 5.0], 1.7),
        (1.2345, &[0.0, 4.0, 5.0, 0.0], 1.2345),
        (f32::INFINITY, &[0.0, 10.0, 20.0], 2.0),
        (f32::NEG_INFINITY, &[0.0, 10.0, 20.0], 2.0),
        (f32::INFINITY, &[0.0, 10.0, 20.0, 0.0], 0.0),
        (f32::NAN, &[0.0, 10.0, 20.0, 0.0], 0.0),
        // Beyond the range.
        (20_000.0, &[0.0, -10.0, 0.0], 20_000.0),
    ] {
        let mut h = harness_or_skip!([300, 200]);
        let mut value = start;
        let mut field = Rect::from_min_size(Pos2::ZERO, Vec2::ZERO);
        let mut frame = |h: &mut common::Harness, events| {
            h.frame(events, |ui: &mut Ui| {
                let number = DragValue::new(&mut value).speed(0.1).width(120.0);
                field = number.range(-10_000.0..=10_000.0).show(ui).rect;
            });
            (value, field)
        };
        let (_, field) = frame(&mut h, Vec::new());
        let at = |x: f32| Pos2::new(field.min.x + 20.0 + x, field.center().y);
        let mut events = common::click(at(0.0));
        for (place, x) in places.iter().enumerate() {
            events.push(Event::PointerMoved(at(*x)));
            if place + 1 == places.len() {
                events.extend(common::release(at(*x)));
            }
            frame(&mut h, std::mem::take(&mut events));
        }
        for _ in 0..4 {
            frame(&mut h, Vec::new());
        }
        assert_eq!(h.ctx.memory.focused_widget, None, "no typing");
        let (now, _) = frame(&mut h, Vec::new());
        assert!((now - expected).abs() < 0.0001, "{start}: {now}");
    }
}

#[test]
fn a_whole_number_is_dragged_by_whole_steps() {
    let mut h = harness_or_skip!([300, 200]);
    // No `f32` has it.
    let start = 123_456_789;
    let mut value = start;
    let mut field = Rect::from_min_size(Pos2::ZERO, Vec2::ZERO);
    let mut frame = |h: &mut common::Harness, events| {
        h.frame(events, |ui: &mut Ui| {
            field = DragValue::int(&mut value, i32::MIN..=start + 3)
                .speed(0.05)
                .width(120.0)
                .show(ui)
                .rect;
        });
        (value, field)
    };
    let (_, field) = frame(&mut h, Vec::new());
    let at = |x: f32| Pos2::new(field.min.x + 20.0 + x, field.center().y);
    frame(&mut h, common::click(at(0.0)));
    // Slowly: no single frame is worth a step.
    let mut seen = Vec::new();
    for x in 1..=50 {
        let (now, _) = frame(&mut h, vec![Event::PointerMoved(at(x as f32))]);
        seen.push(now - start);
    }
    assert!(seen.is_sorted(), "{seen:?}");
    assert_eq!(seen.last(), Some(&2), "{seen:?}");
}

/// As a drag does, whatever the speed has to do with: often it is the width of the field.
#[test]
fn an_arrow_key_changes_a_number_by_one_step() {
    let mut h = harness_or_skip!([300, 200]);
    for (speed, start, expected) in [
        (0.0033, 0.12345, [0.124, 0.125, 0.124]),
        (50.0, 100.0, [150.0, 200.0, 150.0]),
    ] {
        let mut value = start;
        let mut frame = |h: &mut common::Harness, events| {
            h.frame(events, |ui: &mut Ui| {
                DragValue::new(&mut value).speed(speed).show(ui);
            });
            value
        };
        frame(&mut h, Vec::new());
        frame(&mut h, key(Key::Tab));
        let mut press = |of| frame(&mut h, key(of));
        let values = [Key::ArrowUp, Key::ArrowUp, Key::ArrowDown].map(&mut press);
        assert_eq!(values, expected);
        frame(&mut h, key(Key::Escape));
    }
}

/// A combo box whose list starts with a search field, as tall as in a graph
/// seen from afar. Gives the box, and its room for a button.
fn combo(ui: &mut Ui, picked: &mut u8, open: &mut bool) -> (Rect, Rect) {
    ui.ctx_mut().style.slot_fields = true;
    let style = ui.style();
    let was_open = std::mem::take(open);
    let field = ComboBox::new("Mode")
        .width(120.0)
        .height(10.0)
        .inert_end(10.0)
        .show_ui(ui, |ui| {
            *open = true;
            let mut search = String::new();
            TextEdit::new(&mut search).request_focus(!was_open).show(ui);
            SelectableValue::new(picked, 1, "One").show(ui);
        })
        .rect;
    (field, ComboBox::inert_rect(&style, field, 10.0))
}

#[test]
fn a_list_that_closes_gives_the_keyboard_back() {
    let mut h = harness_or_skip!([300, 200]);
    h.ctx.record_ui_tree(true);
    let (mut picked, mut open) = (0u8, false);
    let mut frame = |h: &mut common::Harness, events| {
        let mut rects = None;
        h.frame(events, |ui| rects = Some(combo(ui, &mut picked, &mut open)));
        rects.expect("drawn")
    };
    let is_open = |h: &common::Harness| {
        let tree = h.ctx.ui_tree().expect("on");
        tree.widgets.iter().any(|w| w.text == "One")
    };
    let (field, button) = frame(&mut h, Vec::new());
    let left = Pos2::new(field.min.x + 8.0, field.center().y);
    let mut tab = false;
    for by_escape in [true, true, false] {
        frame(&mut h, common::click(left));
        frame(&mut h, common::release(left));
        frame(&mut h, Vec::new());
        assert!(is_open(&h) && h.ctx.memory.focused_widget.is_some());
        if by_escape {
            // The second time, Tab takes the keyboard to the row before.
            if std::mem::replace(&mut tab, true) {
                frame(&mut h, key(Key::Tab));
            }
            frame(&mut h, key(Key::Escape));
        } else {
            let tree = h.ctx.ui_tree().expect("on");
            let row = tree.widgets.iter().find(|w| w.text == "One");
            let row = row.expect("the row").center();
            frame(&mut h, common::click(row));
            frame(&mut h, common::release(row));
        }
        frame(&mut h, Vec::new());
        assert!(!is_open(&h));
        assert_eq!(h.ctx.memory.focused_widget, None, "escape: {by_escape}");
    }
    // The keyboard of another widget stays with it.
    let other = Some(Id::new("other"));
    h.ctx.memory.focused_widget = other;
    frame(&mut h, Vec::new());
    assert_eq!(h.ctx.memory.focused_widget, other);

    // The room for the button does not open the list; what is beside it does.
    assert!((button.width() - 10.0).abs() < 1e-3);
    frame(&mut h, common::click(button.center()));
    frame(&mut h, common::release(button.center()));
    assert!(!is_open(&h));
    let beside = Pos2::new(button.min.x - 1.0, button.center().y);
    frame(&mut h, common::click(beside));
    assert!(is_open(&h));
}

#[test]
fn a_surface_that_is_no_area_is_told_from_one_that_is() {
    let mut h = harness_or_skip!([300, 200]);
    let (own, drawn) = (Id::new("own"), Id::new("drawn"));
    let rect = Rect::from_min_size(Pos2::new(100.0, 100.0), Vec2::new(50.0, 50.0));
    let inside = rect.center();
    let mut picked = 0u8;
    let mut field = rect;
    h.frame(Vec::new(), |ui| {
        field = combo(ui, &mut picked, &mut false).0
    });
    let left = Pos2::new(field.min.x + 8.0, field.center().y);
    h.frame(common::click(left), |ui| {
        let all = Rect::from_min_size(Pos2::ZERO, Vec2::splat(300.0));
        ui.ctx_mut().modal_push(own, all);
        ui.ctx_mut().modal_push(drawn, rect);
        combo(ui, &mut picked, &mut true);
        let ctx = ui.ctx();
        // The list of the combo box is an area; it hides nothing here.
        assert!(ctx.modal_contains(left) && ctx.modal_any_open_above(drawn));
        assert!(!ctx.modal_without_area_contains(Some(own), left));
        assert!(ctx.modal_without_area_contains(Some(own), inside));
        assert!(!ctx.modal_without_area_contains(Some(drawn), inside));
        assert!(ctx.modal_without_area_contains(None, left));
    });
}

#[test]
fn the_width_of_a_list_is_asked_only_while_it_is_open() {
    let mut h = harness_or_skip!([300, 200]);
    let mut asked = 0;
    let mut field = Rect::from_min_size(Pos2::ZERO, Vec2::ZERO);
    let mut frame = |h: &mut common::Harness, events| {
        h.frame(events, |ui| {
            let width = |_: &mut Ui| {
                asked += 1;
                180.0
            };
            field = ComboBox::new("Mode")
                .width(120.0)
                .show_fitted_ui(ui, width, |_| {})
                .rect;
        });
        (asked, field)
    };
    let (closed, field) = frame(&mut h, Vec::new());
    assert_eq!(closed, 0);
    let (open, _) = frame(&mut h, common::click(field.center()));
    assert_eq!(open, 1);
}

#[test]
fn a_row_that_its_click_takes_away_leaves_no_keyboard_behind() {
    let mut h = harness_or_skip!([300, 200]);
    h.ctx.record_ui_tree(true);
    let mut on = true;
    let mut field = Rect::from_min_size(Pos2::ZERO, Vec2::ZERO);
    let mut frame = |h: &mut common::Harness, events| {
        h.frame(events, |ui| {
            let list = |ui: &mut Ui| {
                if on {
                    Checkbox::new(&mut on, "Gone").show(ui);
                }
                Checkbox::new(&mut true, "Stays").show(ui);
            };
            field = ComboBox::new("Mode").width(120.0).show_ui(ui, list).rect;
        });
        field
    };
    let field = frame(&mut h, Vec::new());
    frame(&mut h, common::click(field.center()));
    frame(&mut h, common::release(field.center()));
    frame(&mut h, Vec::new());
    let tree = h.ctx.ui_tree().expect("on");
    let row = tree.widgets.iter().find(|w| w.text == "Gone");
    let row = row.expect("the row").center();
    frame(&mut h, common::click(row));
    frame(&mut h, common::release(row));
    frame(&mut h, Vec::new());
    frame(&mut h, Vec::new());
    assert!(h.ctx.memory.focused_widget.is_some(), "still in the list");
    frame(&mut h, key(Key::Escape));
    frame(&mut h, Vec::new());
    assert_eq!(h.ctx.memory.focused_widget, None);
}

/// A window that closes, or gives the keyboard to another one, does not wait for the keys
/// that it has yet to draw. They were typed before.
#[test]
fn a_field_that_is_left_takes_the_last_keys_first() {
    let mut h = harness_or_skip!([300, 200]);
    let mut value = 3.0f32;
    let mut field = Rect::from_min_size(Pos2::ZERO, Vec2::ZERO);
    let mut frame = |h: &mut common::Harness, events| {
        h.frame(events, |ui: &mut Ui| {
            field = DragValue::new(&mut value).width(120.0).show(ui).rect;
        });
        (value, field)
    };
    let (_, field) = frame(&mut h, Vec::new());
    // Also a field that was only just opened.
    for (before, last, number) in [(Some("7"), "1.5", 71.5), (None, "8", 8.0)] {
        frame(&mut h, common::click(field.center()));
        frame(&mut h, common::release(field.center()));
        if let Some(before) = before {
            frame(&mut h, vec![Event::Text(before.into())]);
        }
        assert!(h.ctx.text_focused() && !h.ctx.is_leaving_text());
        let (now, _) = frame(&mut h, vec![Event::Text(last.into()), Event::LeaveText]);
        assert_eq!(now, number);
        assert!(!h.ctx.is_leaving_text());
        assert_eq!(h.ctx.memory.focused_widget, None);
        frame(&mut h, Vec::new());
        assert!(!h.ctx.text_focused());
    }
}

/// The keyboard is taken from the field that had it, and not from the one that the user
/// clicks meanwhile.
#[test]
fn a_field_that_is_clicked_while_another_one_is_left_keeps_the_keyboard() {
    let mut h = harness_or_skip!([300, 200]);
    let (mut one, mut other) = (String::new(), String::new());
    let mut fields = [Rect::from_min_size(Pos2::ZERO, Vec2::ZERO); 2];
    let mut frame = |h: &mut common::Harness, events| {
        h.frame(events, |ui: &mut Ui| {
            for (rect, text) in fields.iter_mut().zip([&mut one, &mut other]) {
                *rect = TextEdit::new(text).width(120.0).show(ui).rect;
            }
        });
        (fields, other.clone())
    };
    let ([one, two], _) = frame(&mut h, Vec::new());
    frame(&mut h, common::click(one.center()));
    frame(&mut h, common::release(one.center()));
    // Also when the whole click is there before the field is left.
    for text in ["a", "b"] {
        h.ctx.leave_text_first();
        assert!(h.ctx.is_leaving_text());
        let click = [common::click(two.center()), common::release(two.center())];
        match text {
            "a" => frame(&mut h, click.concat()),
            _ => click.map(|event| frame(&mut h, event))[1].clone(),
        };
        assert!(!h.ctx.is_leaving_text());
        while h.ctx.has_waiting_input() {
            frame(&mut h, Vec::new());
        }
        let (_, other) = frame(&mut h, vec![Event::Text(text.into())]);
        assert!(other.contains(text), "{other}");
    }
}

/// A number field opens on the release, and takes the keyboard when it is drawn next. By
/// then somebody may have clicked another field.
#[test]
fn a_number_field_does_not_take_the_keyboard_from_the_next_click() {
    let mut h = harness_or_skip!([300, 200]);
    let (mut number, mut name) = (3.0f32, String::new());
    let mut fields = [Rect::from_min_size(Pos2::ZERO, Vec2::ZERO); 2];
    let mut frame = |h: &mut common::Harness, events| {
        h.frame(events, |ui: &mut Ui| {
            let name = TextEdit::new(&mut name).width(120.0).show(ui).rect;
            fields = [name, DragValue::new(&mut number).width(120.0).show(ui).rect];
        });
        (fields.map(|field| field.center()), number, name.clone())
    };
    let ([name_at, number_at], ..) = frame(&mut h, Vec::new());
    for at in [number_at, name_at] {
        frame(&mut h, common::click(at));
        frame(&mut h, common::release(at));
    }
    frame(&mut h, vec![Event::Text("71".into())]);
    let (_, number, name) = frame(&mut h, key(Key::Enter));
    assert_eq!((number, name.as_str()), (3.0, "71"));
}

/// What is typed before a click elsewhere is for the field that had the keyboard, and what
/// comes after it for the one that has it then, also when all of it comes at once.
#[test]
fn a_click_as_quick_as_the_last_keys_leaves_them_to_their_field() {
    let mut h = harness_or_skip!([300, 200]);
    let (mut number, mut name) = (3.0f32, String::new());
    let mut fields = [Rect::from_min_size(Pos2::ZERO, Vec2::ZERO); 2];
    let mut run = |h: &mut common::Harness, batch: &[Vec<Event>]| {
        for frame in 0..16 {
            let events = if frame == 0 {
                batch.concat()
            } else {
                Vec::new()
            };
            h.frame(events, |ui: &mut Ui| {
                let name = TextEdit::new(&mut name).width(120.0).show(ui).rect;
                context_menu_for(ui, "menu", name, |ui| {
                    ui.menu_item("Item");
                });
                fields = [DragValue::new(&mut number).width(120.0).show(ui).rect, name];
            });
        }
        (fields.map(|field| field.center()), number, name.clone())
    };
    let text = |text: &str| vec![Event::Text(text.into())];
    let click = |at| [common::click(at), common::release(at)].concat();
    let ([number_at, name_at], ..) = run(&mut h, &[]);
    let beside = click(Pos2::new(290.0, 190.0));

    let (_, now, _) = run(&mut h, &[click(number_at), text("7"), beside.clone()]);
    assert_eq!(now, 7.0);
    assert_eq!(h.ctx.memory.focused_widget, None);

    // On another field, with keys on both sides of the click.
    let batch = [
        click(number_at),
        text("12"),
        key(Key::Backspace),
        click(name_at),
        text("ab"),
        key(Key::Backspace),
    ];
    let (_, now, name) = run(&mut h, &batch);
    // The text of a frame comes before its keys.
    assert_eq!((now, name.as_str()), (1.0, "a"));
    let (_, now, name) = run(&mut h, &[text("bcd")]);
    assert_eq!((now, name.as_str()), (1.0, "abcd"));

    // The press closes a menu and is nobody else's: the key counts once.
    let menu = [true, false].map(|pressed| Event::PointerButton {
        pos: name_at,
        button: MouseButton::Secondary,
        pressed,
        modifiers: Modifiers::empty(),
    });
    let menu = menu.to_vec();
    run(&mut h, std::slice::from_ref(&menu));
    assert!(h.ctx.input_blocked_by_modal());
    let batch = [
        key(Key::ArrowUp),
        key(Key::Backspace),
        beside.clone(),
        text("e"),
    ];
    let (_, _, name) = run(&mut h, &batch);
    assert_eq!(name, "abce");
    assert!(!h.ctx.input_blocked_by_modal());

    // Escape is the menu's, and what was typed stays; else it takes that back.
    run(&mut h, &[click(number_at), text("71"), menu]);
    let end = Pos2::new(name_at.x + 55.0, name_at.y);
    let batch = [key(Key::Escape), click(end), key(Key::Backspace)];
    let (_, now, name) = run(&mut h, &batch);
    assert_eq!((now, name.as_str()), (71.0, "abc"));
    let (_, now, _) = run(&mut h, &[click(number_at), text("5"), key(Key::Escape)]);
    assert_eq!(now, 71.0);
}

/// A host may ask before the field is drawn that Tab went to.
#[test]
fn a_field_that_tab_goes_to_takes_the_next_key_before_it_is_left() {
    let mut h = harness_or_skip!([300, 200]);
    let mut name = String::new();
    let mut on = false;
    let mut frame = |h: &mut common::Harness, events| {
        h.frame(events, |ui: &mut Ui| {
            TextEdit::new(&mut name).width(120.0).show(ui);
            Checkbox::new(&mut on, "On").show(ui);
        });
        name.clone()
    };
    let back = vec![Event::Key {
        key: Key::Tab,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::SHIFT,
    }];
    frame(&mut h, back.clone());
    frame(&mut h, Vec::new());
    assert!(!h.ctx.text_focused(), "the box has the keyboard");
    h.ctx.leave_text_first();
    assert!(!h.ctx.is_leaving_text());
    frame(&mut h, back);
    assert!(h.ctx.text_focused());
    let name = frame(&mut h, vec![Event::Text("a".into()), Event::LeaveText]);
    assert_eq!(name, "a");
    assert_eq!(h.ctx.memory.focused_widget, None);
}

/// A toolbar is one stop for Tab. Left and Right go through its widgets, and
/// Tab comes back to the one of them that had the keyboard.
#[test]
fn a_toolbar_is_one_stop_for_tab() {
    let mut h = harness_or_skip!([300, 200]);
    let mut on = [false; 4];
    let mut frame = |h: &mut common::Harness, events| {
        h.frame(events, |ui: &mut Ui| {
            let [first, left, right, last] = &mut on;
            Checkbox::new(first, "First").show(ui);
            ui.tab_group("bar", |ui| {
                Checkbox::new(left, "Left").show(ui);
                Checkbox::new(right, "Right").show(ui);
            });
            Checkbox::new(last, "Last").show(ui);
        });
        on
    };
    frame(&mut h, Vec::new());
    let back = vec![Event::Key {
        key: Key::Tab,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::SHIFT,
    }];
    // To the first box, to the bar and its second box, past it, and back.
    let to_the_bar = [Key::Tab, Key::Tab, Key::ArrowRight, Key::Space];
    for pressed in to_the_bar.into_iter().chain([Key::Tab, Key::Space]) {
        frame(&mut h, key(pressed));
    }
    assert_eq!(frame(&mut h, back), [false, false, true, true]);
    assert_eq!(frame(&mut h, key(Key::Space)), [false, false, false, true]);
    frame(&mut h, key(Key::Escape));
}

#[test]
fn a_divider_stays_where_it_was_put() {
    let mut h = harness_or_skip!([400, 200]);
    let frame = |h: &mut common::Harness, events| {
        let mut left = 0.0;
        h.frame(events, |ui: &mut Ui| {
            let sides = Splitter::horizontal("sides").min_sizes(20.0, 20.0);
            sides.show(ui, |ui| left = ui.available_size().x, |_| {});
        });
        left
    };
    let default = frame(&mut h, Vec::new());
    let middle = Pos2::new(200.0, 100.0);
    let to = Pos2::new(100.0, 100.0);
    frame(&mut h, vec![Event::PointerMoved(middle)]);
    frame(&mut h, common::click(middle));
    frame(&mut h, vec![Event::PointerMoved(to)]);
    let put = frame(&mut h, common::release(to));
    assert!(put < default - 80.0, "{put} of {default}");
    // Long after the drag, with nothing that touches it.
    let mut later = put;
    for _ in 0..30 {
        later = frame(&mut h, Vec::new());
    }
    assert_eq!(later, put);
    // And after a time without the second part.
    h.run_frames(30, |ui| {
        Splitter::horizontal("sides").show_first(ui, |_| {});
    });
    assert_eq!(frame(&mut h, Vec::new()), put);
}

#[test]
fn an_arrow_key_chooses_the_first_segment_when_none_is_chosen() {
    for (pressed, active, expected) in [
        (Key::ArrowRight, usize::MAX, Some(0)),
        (Key::ArrowLeft, usize::MAX, Some(0)),
        (Key::ArrowRight, 2, Some(0)),
        (Key::ArrowRight, 0, Some(1)),
        (Key::ArrowRight, 1, None),
        (Key::ArrowLeft, 1, Some(0)),
        (Key::ArrowLeft, 0, None),
    ] {
        let mut h = harness_or_skip!([300, 200]);
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(200.0, 24.0));
        let frame = |h: &mut common::Harness, events| {
            let mut chosen = None;
            h.frame(events, |ui: &mut Ui| {
                chosen = SegmentedControl::new("brush", &["Raise", "Lower"]).show(ui, rect, active);
            });
            chosen
        };
        frame(&mut h, Vec::new());
        frame(&mut h, key(Key::Tab));
        let chosen = frame(&mut h, key(pressed));
        assert_eq!(chosen, expected, "{pressed:?} at {active}");
    }
}

/// The arrows are of the choice while it has another segment, and then of the toolbar.
#[test]
fn an_arrow_key_in_a_toolbar_does_one_thing() {
    let mut h = harness_or_skip!([300, 200]);
    let (mut active, mut on) = (0, false);
    let mut frame = |h: &mut common::Harness, events| {
        h.frame(events, |ui: &mut Ui| {
            ui.tab_group("bar", |ui| {
                let rect = ui.allocate(Vec2::new(200.0, 24.0));
                let space = SegmentedControl::new("space", &["World", "Local"]);
                active = space.show(ui, rect, active).unwrap_or(active);
                Checkbox::new(&mut on, "Snap").show(ui);
            });
        });
        (active, on)
    };
    frame(&mut h, Vec::new());
    frame(&mut h, key(Key::Tab));
    assert_eq!(frame(&mut h, key(Key::ArrowRight)), (1, false));
    // Still at the choice: Space is not for the box after it.
    assert_eq!(frame(&mut h, key(Key::Space)), (1, false));
    frame(&mut h, key(Key::ArrowRight));
    assert_eq!(frame(&mut h, key(Key::Space)), (1, true));
}

/// Opened with a key, the popup has the keyboard, Tab stays in it, and Escape gives the keyboard
/// back to the swatch.
#[test]
fn a_color_is_changed_with_the_keyboard_alone() {
    let mut h = harness_or_skip!([600, 600]);
    let mut color = Color::from_srgb_u8(10, 20, 30, 255);
    let mut frame = |h: &mut common::Harness, events| {
        let mut swatch = Id::new("none");
        h.frame(events, |ui: &mut Ui| {
            swatch = ColorPicker::new("tint", &mut color).show(ui).id;
        });
        (swatch, color.to_srgb_u8())
    };
    frame(&mut h, Vec::new());
    frame(&mut h, key(Key::Tab));
    let (swatch, _) = frame(&mut h, key(Key::Enter));
    let mut seen = Vec::new();
    for _ in 0..12 {
        let at = h.ctx.memory.focused_widget.expect("something in the popup");
        assert_ne!(at, swatch);
        seen.push(at);
        frame(&mut h, key(Key::Tab));
    }
    assert!(seen.iter().filter(|it| **it == seen[0]).count() > 1);
    while !h.ctx.text_focused() {
        frame(&mut h, key(Key::Tab));
    }
    frame(&mut h, key(Key::Escape));
    assert_eq!(h.ctx.memory.focused_widget, Some(swatch));
}

/// Escape is for the popup of the colour alone: the panel that draws before it sees none.
#[test]
fn escape_closes_a_color_and_nothing_else() {
    let mut h = harness_or_skip!([600, 600]);
    let mut color = Color::from_srgb_u8(10, 20, 30, 255);
    let mut frame = |h: &mut common::Harness, events| {
        let mut seen = false;
        h.frame(events, |ui: &mut Ui| {
            seen = ui.ctx().input.key_pressed(Key::Escape);
            ColorPicker::new("tint", &mut color).show(ui);
        });
        seen
    };
    frame(&mut h, Vec::new());
    frame(&mut h, key(Key::Tab));
    frame(&mut h, key(Key::Enter));
    frame(&mut h, Vec::new());
    assert!(!frame(&mut h, key(Key::Escape)));
    frame(&mut h, Vec::new());
    assert!(frame(&mut h, key(Key::Escape)), "it is closed");
}

/// What a button did may have put another one in its place.
#[test]
fn a_key_that_is_held_clicks_once() {
    let mut h = harness_or_skip!([300, 200]);
    let mut clicks = 0;
    let mut frame = |h: &mut common::Harness, events| {
        h.frame(events, |ui: &mut Ui| {
            clicks += i32::from(Button::new("Remove").show(ui).clicked);
        });
        clicks
    };
    frame(&mut h, Vec::new());
    frame(&mut h, key(Key::Tab));
    assert_eq!(frame(&mut h, key(Key::Enter)), 1);
    let held = Event::Key {
        key: Key::Enter,
        pressed: true,
        repeat: true,
        modifiers: Modifiers::empty(),
    };
    assert_eq!(frame(&mut h, vec![held]), 1);
    assert_eq!(frame(&mut h, key(Key::Enter)), 2);
}

/// A popup that a key opens has the keyboard, and its button has it after that.
#[test]
fn a_popup_is_used_with_the_keyboard_alone() {
    let mut h = harness_or_skip!([300, 300]);
    let mut on = false;
    let mut frame = |h: &mut common::Harness, events| {
        let mut button = None;
        h.frame(events, |ui: &mut Ui| {
            let id = Id::new("menu");
            let opener = Button::new("Settings").show(ui);
            if opener.clicked {
                Popup::toggle(ui, id);
            }
            Popup::new(id, opener.rect, 100.0).show(ui, |ui| {
                Checkbox::new(&mut on, "Snap").show(ui);
            });
            button = Some(opener.id);
        });
        (button, on)
    };
    frame(&mut h, Vec::new());
    frame(&mut h, key(Key::Tab));
    frame(&mut h, key(Key::Enter));
    let (button, on) = frame(&mut h, key(Key::Space));
    assert!(on);
    frame(&mut h, key(Key::Escape));
    assert_eq!(h.ctx.memory.focused_widget, button);
    // Also when Escape comes right after Enter.
    frame(&mut h, key(Key::Enter));
    frame(&mut h, key(Key::Escape));
    assert_eq!(h.ctx.memory.focused_widget, button);
}

/// A window that opens over a popup takes the keyboard from it, and it does not go back behind
/// the window.
#[test]
fn a_popup_under_a_window_gives_its_button_no_keys() {
    let mut h = harness_or_skip!([600, 400]);
    let mut on = false;
    let mut frame = |h: &mut common::Harness, asks: bool, events| {
        h.frame(events, |ui: &mut Ui| {
            let id = Id::new("menu");
            let opener = Button::new("Layout").show(ui);
            if opener.clicked {
                Popup::toggle(ui, id);
            }
            Popup::new(id, opener.rect, 100.0).show(ui, |ui| {
                Checkbox::new(&mut on, "Snap").show(ui);
            });
            if asks {
                Window::new("Save?").modal(true).show(ui, |ui| {
                    Button::new("Save").show(ui);
                });
            }
        });
    };
    frame(&mut h, false, Vec::new());
    frame(&mut h, false, key(Key::Tab));
    frame(&mut h, false, key(Key::Enter));
    frame(&mut h, false, Vec::new());
    assert!(h.ctx.memory.focused_widget.is_some());
    for _ in 0..3 {
        frame(&mut h, true, Vec::new());
        assert_eq!(h.ctx.memory.focused_widget, None);
    }
}

/// What was typed for a part of the colour goes with Escape, also if the popup opens again at once.
#[test]
fn escape_in_a_color_drops_the_number_that_was_typed() {
    let mut h = harness_or_skip!([600, 600]);
    let before = Color::from_srgb_u8(10, 20, 30, 255);
    let mut color = before;
    let mut frame = |h: &mut common::Harness, events| {
        h.frame(events, |ui: &mut Ui| {
            ColorPicker::new("tint", &mut color).show(ui);
        });
        color
    };
    frame(&mut h, Vec::new());
    frame(&mut h, key(Key::Tab));
    frame(&mut h, key(Key::Enter));
    // Past the code of the colour, to its first number.
    frame(&mut h, Vec::new());
    while h.ctx.text_focused() {
        frame(&mut h, key(Key::Tab));
    }
    while !h.ctx.text_focused() {
        frame(&mut h, key(Key::Enter));
        if !h.ctx.text_focused() {
            frame(&mut h, key(Key::Tab));
        }
    }
    frame(&mut h, vec![Event::Text("99".into())]);
    frame(&mut h, key(Key::Escape));
    frame(&mut h, key(Key::Enter));
    for _ in 0..3 {
        assert_eq!(frame(&mut h, Vec::new()), before);
    }
}

/// Its rows are others from the second frame on, in which it scrolls.
#[test]
fn a_long_list_that_a_key_opened_keeps_the_keyboard() {
    let mut h = harness_or_skip!([300, 400]);
    let mut picked = 3;
    let mut frame = |h: &mut common::Harness, events| {
        h.frame(events, |ui: &mut Ui| {
            let list = ComboBox::new("Clip").max_popup_height(80.0);
            list.show_ui(ui, |ui| {
                for at in 0..12 {
                    SelectableValue::new(&mut picked, at, at.to_string()).show(ui);
                }
            });
        });
        picked
    };
    frame(&mut h, Vec::new());
    frame(&mut h, key(Key::Tab));
    frame(&mut h, key(Key::Enter));
    frame(&mut h, Vec::new());
    frame(&mut h, key(Key::ArrowDown));
    assert_eq!(frame(&mut h, key(Key::Enter)), 4);
}

/// The window behind a question gets no click and no Tab.
#[test]
fn a_modal_window_blocks_the_one_behind_it() {
    let mut h = harness_or_skip!([600, 400]);
    let (mut asks, mut behind, mut before) = (false, 0, 0);
    let mut frame = |h: &mut common::Harness, events| {
        let mut other = Pos2::ZERO;
        h.frame(events, |ui: &mut Ui| {
            let back = Window::new("Preferences")
                .modal(true)
                .default_size(Vec2::new(500.0, 300.0));
            back.default_pos(Pos2::new(20.0, 20.0)).show(ui, |ui| {
                asks |= Button::new("Reset").show(ui).clicked;
                let page = Button::new("Page").show(ui);
                behind += i32::from(page.clicked);
                other = page.rect.center();
            });
            if asks {
                let question = Window::new("Reset?")
                    .modal(true)
                    .default_size(Vec2::new(150.0, 100.0));
                question
                    .default_pos(Pos2::new(300.0, 200.0))
                    .show(ui, |ui| {
                        before += i32::from(Button::new("Yes").show(ui).clicked);
                    });
            }
        });
        (other, behind, before)
    };
    frame(&mut h, Vec::new());
    frame(&mut h, key(Key::Tab));
    while h.ctx.memory.focused_widget.is_none() {
        frame(&mut h, key(Key::Tab));
    }
    frame(&mut h, key(Key::Enter));
    // At once, before the question was ever under the pointer.
    frame(&mut h, key(Key::Tab));
    let (other, _, before) = frame(&mut h, key(Key::Enter));
    assert_eq!(before, 1);
    frame(&mut h, common::click(other));
    frame(&mut h, common::release(other));
    assert_eq!(frame(&mut h, Vec::new()).1, 0);
    frame(&mut h, key(Key::Tab));
    let (_, behind, before) = frame(&mut h, key(Key::Enter));
    assert_eq!((behind, before), (0, 2));
}

#[test]
fn mono_click_places_the_caret_at_the_displayed_character_boundary() {
    use crusty_gui::text::FontFamily;
    let mut h = harness_or_skip!([300, 200]);
    let mut value = String::from("iiiiWWWW");
    let mut point = Pos2::ZERO;
    h.frame(Vec::new(), |ui| {
        let family = ui
            .text_mut()
            .load_font(include_bytes!("../fonts/JetBrainsMono-Regular.ttf").to_vec())
            .expect("bundled mono face");
        ui.text_mut().set_mono_family(family);
        let font = ui.style().fonts.body;
        let width = ui
            .painter()
            .measure_text_family("iiii", font, None, FontFamily::Mono)
            .x;
        let rect = TextEdit::new(&mut value).mono().show(ui).rect;
        point = Pos2::new(rect.min.x + 6.0 + width, rect.center().y);
    });
    for events in [
        common::click(point),
        common::release(point),
        vec![Event::Text("!".into())],
    ] {
        h.frame(events, |ui| {
            TextEdit::new(&mut value).mono().show(ui);
        });
    }
    assert_eq!(value, "iiii!WWWW");
}

#[test]
fn only_a_key_shows_which_button_has_the_keyboard() {
    let mut h = harness_or_skip!([300, 200]);
    let frame = |h: &mut common::Harness, events| {
        let mut out = (Pos2::ZERO, false);
        h.frame(events, |ui: &mut Ui| {
            out = (ui.button("Fit").rect.center(), ui.shows_focus());
        });
        out
    };
    let (at, _) = frame(&mut h, Vec::new());
    frame(&mut h, common::click(at));
    frame(&mut h, common::release(at));
    let (_, shown) = frame(&mut h, Vec::new());
    assert!(h.ctx.memory.focused_widget.is_some(), "Enter presses it");
    assert!(!shown, "it would look as if it were on");
    let (_, shown) = frame(&mut h, key(Key::Tab));
    assert!(shown);
}

/// A panel with a button in it at `x`, and the menu of that button, which has another one in it.
/// Gives where the two menus are.
fn menus_at(h: &mut common::Harness, panel: Rect, x: f32, row: &str) -> [Rect; 2] {
    let ids = ["menu", "inner"].map(|name| Id::new((name, x as i32)));
    let button = Rect::from_min_size(Pos2::new(x, 20.0), Vec2::new(40.0, 20.0));
    // The width of a menu is that of the words in the frame before.
    for _ in 0..3 {
        h.frame(Vec::new(), |ui| {
            for id in ids {
                if !Popup::is_open(ui, id) {
                    Popup::toggle(ui, id);
                }
            }
            ui.run_at(
                panel,
                Direction::TopDown,
                Id::new("panel"),
                UiOptions::default(),
                |ui| {
                    ui.set_clip(panel);
                    Popup::new(ids[0], button, MENU_WIDTH).show(ui, |ui| {
                        ui.menu_item(row);
                        let row = Rect::from_min_size(ui.cursor(), Vec2::new(40.0, 20.0));
                        Popup::new(ids[1], row, MENU_WIDTH).show(ui, |ui| {
                            ui.menu_item("In it");
                        });
                    });
                },
            );
        });
    }
    ids.map(|id| {
        let area = h.ctx.memory.area(id.with("popup_area")).expect("open");
        Rect::from_min_size(area.pos, area.size)
    })
}

#[test]
fn a_menu_is_as_wide_as_its_words_and_stays_over_its_panel() {
    let mut h = harness_or_skip!([900, 400]);
    let panel = Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 300.0));
    let [menu, inner] = menus_at(&mut h, panel, 20.0, "Short");
    assert_eq!((menu.min.x, menu.width()), (20.0, MENU_WIDTH));
    assert!(inner.min.x >= menu.max.x, "beside the menu that it is of");

    let long = "A command with some more words";
    let [menu, _] = menus_at(&mut h, panel, 100.0, long);
    assert_eq!(menu.min.x, 100.0);
    assert!(menu.width() > MENU_WIDTH);

    // It would cover the panel beside: the right edges meet.
    let [menu, _] = menus_at(&mut h, panel, 340.0, "Short");
    assert_eq!(menu.max.x, 380.0);
}

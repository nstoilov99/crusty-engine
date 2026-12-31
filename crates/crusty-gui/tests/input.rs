//! Headless unit tests for input semantics: press/release edge flags,
//! double-click detection, per-frame event lists and their reset. Pure
//! `Context` frames — no GPU, no text renderer.

use crusty_gui::context::Context;
use crusty_gui::input::{Event, Key, Modifiers, MouseButton, RawInput};
use crusty_gui::math::{Pos2, Rect, Vec2};

fn input_at(time: f64, events: Vec<Event>) -> RawInput {
    RawInput {
        screen_rect: Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0)),
        pixels_per_point: 1.0,
        time,
        predicted_dt: 1.0 / 60.0,
        modifiers: Modifiers::empty(),
        events,
    }
}

fn button(pos: Pos2, button: MouseButton, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: Modifiers::empty(),
    }
}

fn primary(pos: Pos2, pressed: bool) -> Event {
    button(pos, MouseButton::Primary, pressed)
}

#[test]
fn pointer_press_and_release_edges() {
    let mut ctx = Context::new();
    let p = Pos2::new(10.0, 10.0);

    ctx.begin_frame(input_at(0.0, vec![primary(p, true)]));
    assert!(
        ctx.input.pointer_pressed,
        "press edge fires on the press frame"
    );
    assert!(ctx.input.pointer_down);
    assert!(!ctx.input.pointer_released);
    ctx.end_frame();

    ctx.begin_frame(input_at(1.0, vec![]));
    assert!(!ctx.input.pointer_pressed, "press edge resets next frame");
    assert!(ctx.input.pointer_down, "held flag persists");
    ctx.end_frame();

    ctx.begin_frame(input_at(2.0, vec![primary(p, false)]));
    assert!(ctx.input.pointer_released);
    assert!(!ctx.input.pointer_down);
    ctx.end_frame();
}

#[test]
fn double_click_needs_quick_and_near_presses() {
    let mut ctx = Context::new();
    let p = Pos2::new(50.0, 50.0);

    // First press: never a double.
    ctx.begin_frame(input_at(0.00, vec![primary(p, true)]));
    assert!(!ctx.input.press_was_double);
    ctx.end_frame();
    ctx.begin_frame(input_at(0.05, vec![primary(p, false)]));
    ctx.end_frame();

    // Second quick press nearby: double.
    ctx.begin_frame(input_at(0.15, vec![primary(Pos2::new(52.0, 51.0), true)]));
    assert!(ctx.input.press_was_double);
    ctx.end_frame();
    ctx.begin_frame(input_at(0.20, vec![primary(p, false)]));
    ctx.end_frame();

    // Third quick press starts a fresh cycle instead of chaining.
    ctx.begin_frame(input_at(0.30, vec![primary(p, true)]));
    assert!(!ctx.input.press_was_double);
    ctx.end_frame();
}

#[test]
fn slow_or_far_second_press_is_not_a_double_click() {
    let mut ctx = Context::new();
    let p = Pos2::new(50.0, 50.0);

    // Too slow.
    ctx.begin_frame(input_at(0.0, vec![primary(p, true)]));
    ctx.end_frame();
    ctx.begin_frame(input_at(0.1, vec![primary(p, false)]));
    ctx.end_frame();
    ctx.begin_frame(input_at(1.0, vec![primary(p, true)]));
    assert!(
        !ctx.input.press_was_double,
        "second press after 1s is not a double"
    );
    ctx.end_frame();
    ctx.begin_frame(input_at(1.1, vec![primary(p, false)]));
    ctx.end_frame();

    // Quick but far away.
    ctx.begin_frame(input_at(1.2, vec![primary(Pos2::new(200.0, 200.0), true)]));
    assert!(
        !ctx.input.press_was_double,
        "second press 150px away is not a double"
    );
    ctx.end_frame();
}

#[test]
fn typed_text_and_key_presses_reset_each_frame() {
    let mut ctx = Context::new();

    ctx.begin_frame(input_at(
        0.0,
        vec![
            Event::Text("ab".into()),
            Event::Text("c".into()),
            Event::Key {
                key: Key::Enter,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::CTRL,
            },
            Event::Key {
                key: Key::Escape,
                pressed: false,
                repeat: false,
                modifiers: Modifiers::empty(),
            },
        ],
    ));
    assert_eq!(
        ctx.input.typed_text, "abc",
        "text events concatenate within a frame"
    );
    assert_eq!(
        ctx.input.key_presses.len(),
        1,
        "key releases are not recorded"
    );
    assert!(matches!(ctx.input.key_presses[0].key, Key::Enter));
    assert!(ctx.input.key_presses[0].modifiers.contains(Modifiers::CTRL));
    ctx.end_frame();

    ctx.begin_frame(input_at(0.1, vec![]));
    assert!(ctx.input.typed_text.is_empty());
    assert!(ctx.input.key_presses.is_empty());
    ctx.end_frame();
}

#[test]
fn scroll_accumulates_within_a_frame_and_resets() {
    let mut ctx = Context::new();

    ctx.begin_frame(input_at(
        0.0,
        vec![
            Event::Scroll(Vec2::new(0.0, -30.0)),
            Event::Scroll(Vec2::new(10.0, -10.0)),
        ],
    ));
    assert_eq!(ctx.input.scroll_delta, Vec2::new(10.0, -40.0));
    ctx.end_frame();

    ctx.begin_frame(input_at(0.1, vec![]));
    assert_eq!(ctx.input.scroll_delta, Vec2::ZERO);
    ctx.end_frame();
}

#[test]
fn secondary_and_middle_buttons() {
    let mut ctx = Context::new();
    let p = Pos2::new(10.0, 10.0);

    ctx.begin_frame(input_at(
        0.0,
        vec![
            button(p, MouseButton::Secondary, true),
            button(p, MouseButton::Middle, true),
        ],
    ));
    assert!(ctx.input.right_pressed);
    assert!(!ctx.input.middle_down, "a frame of its own");
    assert!(
        !ctx.input.pointer_pressed,
        "non-primary buttons don't set the primary press edge"
    );
    assert_eq!(ctx.input.button_presses, vec![MouseButton::Secondary]);
    ctx.end_frame();

    ctx.begin_frame(input_at(0.05, vec![]));
    assert_eq!(ctx.input.button_presses, vec![MouseButton::Middle]);
    assert!(!ctx.input.right_pressed, "right press edge resets");
    ctx.end_frame();

    ctx.begin_frame(input_at(0.1, vec![]));
    assert!(ctx.input.middle_down, "middle held flag persists");
    assert!(ctx.input.button_presses.is_empty());
    ctx.end_frame();

    ctx.begin_frame(input_at(0.2, vec![button(p, MouseButton::Middle, false)]));
    assert!(!ctx.input.middle_down);
    ctx.end_frame();
}

#[test]
fn modifiers_come_from_raw_input() {
    let mut ctx = Context::new();
    let mut raw = input_at(0.0, vec![]);
    raw.modifiers = Modifiers::SHIFT | Modifiers::ALT;
    ctx.begin_frame(raw);
    assert!(
        ctx.input
            .modifiers
            .contains(Modifiers::SHIFT | Modifiers::ALT)
    );
    assert!(!ctx.input.modifiers.contains(Modifiers::CTRL));
    ctx.end_frame();
}

#[test]
fn click_clears_keyboard_focus() {
    let mut ctx = Context::new();
    let id = crusty_gui::id::Id::new("field");
    ctx.memory.focused_widget = Some(id);

    ctx.begin_frame(input_at(0.0, vec![]));
    assert_eq!(
        ctx.memory.focused_widget,
        Some(id),
        "focus persists without clicks"
    );
    ctx.end_frame();

    ctx.begin_frame(input_at(0.1, vec![primary(Pos2::new(5.0, 5.0), true)]));
    assert_eq!(
        ctx.memory.focused_widget, None,
        "a press anywhere clears focus (widgets re-claim during the frame)"
    );
    ctx.end_frame();
}

#[test]
fn a_hidden_widget_loses_focus_on_request_only() {
    let mut ctx = Context::new();
    let id = crusty_gui::id::Id::new("field");

    // Drawn (registered as focusable): focus stays.
    ctx.begin_frame(input_at(0.0, vec![]));
    ctx.memory.register_focusable(id, None);
    ctx.memory.focused_widget = Some(id);
    ctx.end_frame();
    assert_eq!(ctx.memory.focused_widget, Some(id));

    // Scrolled away (not registered): a rename in that row goes on.
    ctx.begin_frame(input_at(0.1, vec![]));
    ctx.end_frame();
    assert_eq!(ctx.memory.focused_widget, Some(id));

    // Hidden: the host takes the keyboard from it.
    ctx.begin_frame(input_at(0.2, vec![]));
    ctx.drop_absent_focus();
    let out = ctx.end_frame();
    assert_eq!(ctx.memory.focused_widget, None);
    assert!(!out.wants_keyboard);
}

fn tab(shift: bool) -> Event {
    Event::Key {
        key: Key::Tab,
        pressed: true,
        repeat: false,
        modifiers: if shift {
            Modifiers::SHIFT
        } else {
            Modifiers::empty()
        },
    }
}

#[test]
fn tab_cycles_focus_in_registration_order() {
    let mut ctx = Context::new();
    let ids: Vec<_> = ["a", "b", "c"]
        .iter()
        .map(crusty_gui::id::Id::new)
        .collect();

    // Tab with nothing focused lands on the first widget.
    ctx.begin_frame(input_at(0.0, vec![tab(false)]));
    for id in &ids {
        ctx.memory.register_focusable(*id, None);
    }
    ctx.end_frame();
    assert_eq!(ctx.memory.focused_widget, Some(ids[0]));

    // Next Tab advances; wrap after the last.
    for expected in [ids[1], ids[2], ids[0]] {
        ctx.begin_frame(input_at(0.1, vec![tab(false)]));
        for id in &ids {
            ctx.memory.register_focusable(*id, None);
        }
        ctx.end_frame();
        assert_eq!(ctx.memory.focused_widget, Some(expected));
    }

    // Shift-Tab goes back.
    ctx.begin_frame(input_at(0.2, vec![tab(true)]));
    for id in &ids {
        ctx.memory.register_focusable(*id, None);
    }
    ctx.end_frame();
    assert_eq!(ctx.memory.focused_widget, Some(ids[2]));
}

#[test]
fn tab_traversal_stays_within_the_focused_scope() {
    let mut ctx = Context::new();
    let root_a = crusty_gui::id::Id::new("root_a");
    let root_b = crusty_gui::id::Id::new("root_b");
    let win = crusty_gui::id::Id::new("win");
    let win_a = crusty_gui::id::Id::new("win_a");
    let win_b = crusty_gui::id::Id::new("win_b");
    ctx.memory.focused_widget = Some(win_a);

    ctx.begin_frame(input_at(0.0, vec![tab(false)]));
    ctx.memory.register_focusable(root_a, None);
    ctx.memory.register_focusable(win_a, Some(win));
    ctx.memory.register_focusable(win_b, Some(win));
    ctx.memory.register_focusable(root_b, None);
    ctx.end_frame();
    assert_eq!(
        ctx.memory.focused_widget,
        Some(win_b),
        "Tab from a window widget skips root widgets"
    );

    // Wraps within the window scope, never escaping to root.
    ctx.begin_frame(input_at(0.1, vec![tab(false)]));
    ctx.memory.register_focusable(root_a, None);
    ctx.memory.register_focusable(win_a, Some(win));
    ctx.memory.register_focusable(win_b, Some(win));
    ctx.memory.register_focusable(root_b, None);
    ctx.end_frame();
    assert_eq!(ctx.memory.focused_widget, Some(win_a));
}

#[test]
fn widget_focus_requests_move_and_enter_scope() {
    let mut ctx = Context::new();
    let a = crusty_gui::id::Id::new("a");
    let b = crusty_gui::id::Id::new("b");
    let popup = crusty_gui::id::Id::new("popup");
    let row = crusty_gui::id::Id::new("row");
    ctx.memory.focused_widget = Some(a);

    // Arrow-key style request: step forward without a Tab press.
    ctx.begin_frame(input_at(0.0, vec![]));
    ctx.memory.register_focusable(a, None);
    ctx.memory.register_focusable(b, None);
    ctx.memory.focus_move_requested = Some(false);
    ctx.end_frame();
    assert_eq!(ctx.memory.focused_widget, Some(b));

    // Scope request (combo ArrowDown): first widget of the popup scope.
    ctx.begin_frame(input_at(0.1, vec![]));
    ctx.memory.register_focusable(a, None);
    ctx.memory.register_focusable(row, Some(popup));
    ctx.memory.focus_scope_requested = Some(popup);
    ctx.end_frame();
    assert_eq!(ctx.memory.focused_widget, Some(row));
}

/// Runs `batches`, one for each frame, and then empty ones until nothing waits.
fn run<R>(ctx: &mut Context, batches: Vec<RawInput>, look: impl Fn(&Context) -> R) -> Vec<R> {
    let mut seen = Vec::new();
    let mut batches = batches.into_iter();
    loop {
        let next = batches.next();
        if next.is_none() && !ctx.has_waiting_input() {
            return seen;
        }
        ctx.begin_frame(next.unwrap_or_else(|| input_at(9.0, vec![])));
        seen.push(look(ctx));
        let repaints = ctx.end_frame().repaint_after == Some(std::time::Duration::ZERO);
        assert!(repaints || !ctx.has_waiting_input());
    }
}

/// A frame has no order among what it gets: a click is a frame of its own, and so are the
/// keys before it and after it.
#[test]
fn keys_and_clicks_keep_their_order() {
    let mut ctx = Context::new();
    let p = Pos2::new(10.0, 10.0);
    let text = |text: &str| Event::Text(text.into());
    let mut first = input_at(
        0.0,
        vec![
            text("a"),
            Event::PointerMoved(p),
            text("b"),
            primary(p, true),
            primary(p, false),
            text("c"),
            Event::Scroll(Vec2::new(0.0, 1.0)),
            Event::LeaveText,
        ],
    );
    first.modifiers = Modifiers::CTRL;
    // What comes in the meantime does not catch up: Backspace would go for the "c".
    let second = input_at(0.1, vec![text("d")]);
    let seen = run(&mut ctx, vec![first, second], |ctx| {
        let now = &ctx.input;
        let clicks = (now.pointer_pressed, now.pointer_released);
        let scrolls = now.scroll_delta != Vec2::ZERO;
        let has_ctrl = now.modifiers.contains(Modifiers::CTRL);
        let leaves = ctx.is_leaving_text();
        (now.typed_text.clone(), clicks, scrolls, has_ctrl, leaves)
    });
    let none = (false, false);
    let expected = [
        ("ab", none, false, true, true),
        // The buttons say themselves what was down.
        ("", (true, false), false, false, true),
        ("", (false, true), false, false, true),
        ("c", none, true, true, false),
        ("d", none, false, false, false),
    ];
    let expected = expected.map(|(a, b, c, d, e)| (a.to_string(), b, c, d, e));
    assert_eq!(seen, expected);
}

/// These keys end a text, and what is typed after them is for the next one.
#[test]
fn what_comes_after_the_end_of_a_text_has_a_frame_of_its_own() {
    for end in [Key::Tab, Key::Enter, Key::Escape] {
        let press = |pressed| Event::Key {
            key: end,
            pressed,
            repeat: false,
            modifiers: Modifiers::empty(),
        };
        let text = |text: &str| Event::Text(text.into());
        let batch = vec![text("a"), press(true), press(false), text("b"), text("c")];
        let mut ctx = Context::new();
        let seen = run(&mut ctx, vec![input_at(0.0, batch)], |ctx| {
            (ctx.input.typed_text.clone(), ctx.input.key_pressed(end))
        });
        assert_eq!(seen, [("a".to_string(), true), ("bc".to_string(), false)]);
    }
}

/// Another window has to go first: this one goes on drawing, and what is held stays held.
#[test]
fn input_that_is_held_back_comes_a_frame_later() {
    let mut ctx = Context::new();
    let p = Pos2::new(10.0, 10.0);
    let look = |ctx: &Context| {
        let now = &ctx.input;
        (
            now.pointer_down,
            now.pointer_released,
            now.typed_text.clone(),
        )
    };
    run(&mut ctx, vec![input_at(0.0, vec![primary(p, true)])], look);
    ctx.hold_input();
    let batch = input_at(0.1, vec![Event::Text("a".into()), primary(p, false)]);
    let expected = [(true, false, ""), (true, false, "a"), (false, true, "")];
    let expected = expected.map(|(down, up, text)| (down, up, text.to_string()));
    assert_eq!(run(&mut ctx, vec![batch], look), expected);
}

/// The wheel turned while Shift was down, and that was let go before the frame.
#[test]
fn a_wheel_that_waits_keeps_its_keys() {
    let mut ctx = Context::new();
    let p = Pos2::new(10.0, 10.0);
    let wheel = Event::Scroll(Vec2::new(0.0, 1.0));
    let mut first = input_at(0.0, vec![primary(p, false), wheel]);
    first.modifiers = Modifiers::SHIFT;
    let second = input_at(0.1, vec![Event::PointerMoved(Pos2::new(20.0, 10.0))]);
    let seen = run(&mut ctx, vec![first, second], |ctx| {
        let scrolls = ctx.input.scroll_delta != Vec2::ZERO;
        (scrolls, ctx.input.modifiers.contains(Modifiers::SHIFT))
    });
    assert_eq!(seen, [(false, false), (true, true), (false, false)]);
}

/// A click that was drawn late is still the one that the user made.
#[test]
fn a_click_that_waits_keeps_its_place_its_keys_and_its_time() {
    let mut ctx = Context::new();
    let (p, away) = (Pos2::new(10.0, 10.0), Pos2::new(10.0, 90.0));
    let with_ctrl = |pressed| Event::PointerButton {
        pos: p,
        button: MouseButton::Primary,
        pressed,
        modifiers: Modifiers::CTRL,
    };
    let look = |ctx: &Context| {
        let now = &ctx.input;
        let ctrl = now.modifiers.contains(Modifiers::CTRL);
        (now.pointer_pos, now.pointer_released, ctrl)
    };
    let batches = vec![
        input_at(0.0, vec![with_ctrl(true), with_ctrl(false)]),
        input_at(0.1, vec![Event::PointerMoved(away)]),
    ];
    let seen = run(&mut ctx, batches, look);
    let expected = [
        (Some(p), false, true),
        (Some(p), true, true),
        (Some(away), false, false),
    ];
    assert_eq!(seen, expected);

    // The key takes the frame in which the second press came.
    let batches = vec![
        input_at(1.0, vec![primary(p, true)]),
        input_at(1.08, vec![primary(p, false)]),
        input_at(1.32, vec![Event::Text("a".into()), primary(p, true)]),
        input_at(1.4, vec![primary(p, false)]),
    ];
    let seen = run(&mut ctx, batches, |ctx| {
        ctx.input
            .pointer_pressed
            .then_some(ctx.input.press_was_double)
    });
    assert_eq!(seen, [Some(false), None, None, Some(true), None]);
}

/// A pointer that moves all the time does not keep the frames behind.
#[test]
fn moves_do_not_wait_for_a_frame_of_their_own() {
    let mut ctx = Context::new();
    let at = |x: f32| Pos2::new(x, 10.0);
    let mut batches = vec![input_at(
        0.0,
        vec![primary(at(0.0), true), primary(at(0.0), false)],
    )];
    let moves = (1..6).map(|x| input_at(x as f64 * 0.1, vec![Event::PointerMoved(at(x as f32))]));
    batches.extend(moves);
    let seen = run(&mut ctx, batches, |ctx| ctx.input.pointer_pos.map(|p| p.x));
    let expected = [0.0, 0.0, 2.0, 3.0, 4.0, 5.0];
    assert_eq!(seen, expected.map(Some));
}

/// A brush that a slow frame gives many moves goes where the pointer went.
#[test]
fn a_frame_has_the_whole_way_of_the_pointer() {
    let mut ctx = Context::new();
    let moved = |x: f32| Event::PointerMoved(Pos2::new(x, 10.0));
    let release = primary(Pos2::new(4.0, 10.0), false);
    let batches = vec![
        input_at(
            0.0,
            vec![moved(1.0), Event::PointerGone, moved(3.0), release],
        ),
        input_at(0.1, vec![]),
        // Nothing of a drag is lost if it begins in the middle of a batch.
        input_at(
            1.0,
            vec![
                moved(5.0),
                primary(Pos2::new(6.0, 10.0), true),
                moved(9.0),
                moved(7.0),
            ],
        ),
    ];
    let way = |ctx: &Context| {
        let way = ctx.input.pointer_path.iter();
        way.map(|at| at.map(|at| at.x)).collect::<Vec<_>>()
    };
    let seen = run(&mut ctx, batches, way);
    let first = vec![Some(1.0), None, Some(3.0), Some(4.0)];
    let (until_the_press, drag) = (vec![Some(5.0), Some(6.0)], vec![Some(9.0), Some(7.0)]);
    assert_eq!(seen, [first, vec![], until_the_press, drag]);
}

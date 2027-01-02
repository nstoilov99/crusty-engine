//! Layout unit tests: widget rect placement (vertical stacking, horizontal
//! rows, spacing) asserted through real `Ui` frames on the shared headless
//! harness. Rects come from widget `Response`s, so these exercise the same
//! layout code paths the renderer sees — without comparing pixels.

#![cfg(feature = "vulkano-renderer")]

#[macro_use]
mod common;

use std::cell::Cell;

use crusty_gui::context::Ui;
use crusty_gui::math::{Rect, Vec2};
use crusty_gui::widgets::ScrollArea;

#[test]
fn vertical_stacking_with_uniform_spacing() {
    let mut h = harness_or_skip!([300, 200]);
    let rects: [Cell<Rect>; 3] = Default::default();
    h.frame(Vec::new(), |ui| {
        rects[0].set(ui.button("First").rect);
        rects[1].set(ui.button("Second").rect);
        rects[2].set(ui.button("Third").rect);
    });
    let [a, b, c] = rects.map(Cell::into_inner);

    assert_eq!(a.min.x, b.min.x, "top-down layout left-aligns widgets");
    assert_eq!(b.min.x, c.min.x);
    let gap_ab = b.min.y - a.max.y;
    let gap_bc = c.min.y - b.max.y;
    assert!(gap_ab > 0.0, "widgets don't touch (gap {gap_ab})");
    assert!(
        (gap_ab - gap_bc).abs() < 0.01,
        "item spacing is uniform ({gap_ab} vs {gap_bc})"
    );
}

#[test]
fn add_space_widens_the_gap_exactly() {
    let mut h = harness_or_skip!([300, 200]);
    let plain = Cell::new(0.0f32);
    let spaced = Cell::new(0.0f32);
    h.frame(Vec::new(), |ui| {
        let a = ui.button("A").rect;
        let b = ui.button("B").rect;
        plain.set(b.min.y - a.max.y);
        ui.add_space(24.0);
        let c = ui.button("C").rect;
        spaced.set(c.min.y - b.max.y);
    });
    assert!(
        (spaced.get() - (plain.get() + 24.0)).abs() < 0.01,
        "add_space(24) adds exactly 24 on top of item spacing \
         (plain {}, spaced {})",
        plain.get(),
        spaced.get()
    );
}

#[test]
fn horizontal_row_places_widgets_left_to_right() {
    let mut h = harness_or_skip!([400, 100]);
    let left = Cell::new(Rect::ZERO);
    let right = Cell::new(Rect::ZERO);
    h.frame(Vec::new(), |ui| {
        ui.horizontal(|ui| {
            left.set(ui.button("Left").rect);
            right.set(ui.button("Right").rect);
        });
    });
    let (l, r) = (left.get(), right.get());
    assert!(
        r.min.x >= l.max.x,
        "second widget sits to the right ({} vs {})",
        r.min.x,
        l.max.x
    );
    let v_overlap = l.max.y.min(r.max.y) - l.min.y.max(r.min.y);
    assert!(v_overlap > 0.0, "row widgets overlap vertically");
}

#[test]
fn label_width_grows_with_text() {
    let mut h = harness_or_skip!([400, 100]);
    let short = Cell::new(Rect::ZERO);
    let long = Cell::new(Rect::ZERO);
    h.frame(Vec::new(), |ui| {
        short.set(ui.label("hi").rect);
        long.set(ui.label("a much longer label with more glyphs").rect);
    });
    assert!(short.get().width() > 0.0);
    assert!(short.get().height() > 0.0);
    assert!(
        long.get().width() > short.get().width() * 3.0,
        "longer text produces a wider rect ({} vs {})",
        long.get().width(),
        short.get().width()
    );
}

#[test]
fn layout_is_stable_across_frames() {
    let mut h = harness_or_skip!([300, 200]);
    let mut checked = false;
    let mut slider = 0.5f32;
    let rects = Cell::new([Rect::ZERO; 3]);
    let mut build = |ui: &mut Ui| {
        let a = ui.button("Button").rect;
        let b = ui.checkbox(&mut checked, "Check").rect;
        let c = ui.slider(&mut slider, 0.0..=1.0).rect;
        rects.set([a, b, c]);
    };
    h.frame(Vec::new(), &mut build);
    let first = rects.get();
    for _ in 0..5 {
        h.frame(Vec::new(), &mut build);
    }
    let last = rects.get();
    assert_eq!(first, last, "rects must not drift across identical frames");
}

/// A list whose selection is moved with the keys scrolls just enough to show
/// it, and leaves the wheel alone afterwards.
#[test]
fn a_scroll_area_reveals_a_row() {
    const ROW: f32 = 20.0;
    let mut h = harness_or_skip!([300, 200]);
    let top = Cell::new(0.0f32);
    let show = |h: &mut common::Harness, reveal: Option<usize>| {
        // The offset it changes is drawn a frame later.
        for reveal in [reveal, None] {
            h.frame(Vec::new(), |ui| {
                let mut area = ScrollArea::new(100.0).spacing(0.0).auto_shrink(false);
                if let Some(row) = reveal {
                    area = area.reveal(row as f32 * ROW, (row + 1) as f32 * ROW);
                }
                let start = ui.cursor().y;
                area.show(ui, |ui| {
                    top.set(start - ui.cursor().y);
                    for _ in 0..20 {
                        ui.allocate(Vec2::new(50.0, ROW));
                    }
                });
            });
        }
        top.get()
    };
    let steps = [
        (None, 0.0),
        (Some(4), 0.0),
        (Some(5), 20.0),
        (Some(3), 20.0),
        (Some(0), 0.0),
        (Some(19), 300.0),
        (None, 300.0),
    ];
    for (reveal, offset) in steps {
        assert_eq!(show(&mut h, reveal), offset, "{reveal:?}");
    }
}

/// A text drawn line by line has the lines and the height of one that is drawn whole.
#[test]
fn the_lines_of_a_text_are_those_it_is_drawn_with() {
    let mut h = harness_or_skip!([400, 100]);
    h.frame(Vec::new(), |ui| {
        let text = ui.text_mut();
        let note = "A name  with two spaces, Gr\u{f6}\u{df}e and averyveryverylongwordwithoutanend";
        let lines = text.wrap(note, 13.0, 90.0);
        assert!(lines.len() > 3, "{lines:?}");
        for line in &lines {
            assert!(text.measure(&line.text, 13.0, None).x <= 91.0, "{line:?}");
        }
        let last = lines.last().expect("some");
        let height = last.top + text.measure(&last.text, 13.0, None).y;
        let whole = text.measure(note, 13.0, Some(90.0)).y;
        assert!((height - whole).abs() <= 1.0, "{height} {whole}");
        let letters = |text: &str| text.split_whitespace().collect::<String>();
        let all: String = lines.iter().map(|line| letters(&line.text)).collect();
        assert_eq!(all, letters(note));
        assert_eq!(text.wrap("One", 13.0, 90.0)[0].top, 0.0);
    });
}

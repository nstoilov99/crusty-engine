//! The table: which rows and cells it builds, and what a click reaches in it.

#![cfg(feature = "vulkano-renderer")]

#[macro_use]
mod common;

use crusty_gui::context::Ui;
use crusty_gui::input::{Event, Modifiers, MouseButton};
use crusty_gui::math::{Pos2, Vec2};
use crusty_gui::widgets::{Button, Column, SortDir, Table};

const ROW: f32 = 20.0;

/// What one frame built: row, column, and whether its button was clicked.
type Built = Vec<(usize, usize, bool)>;

/// Three columns of 100, each cell with a button, in a body of 100 by 200.
fn draw(ui: &mut Ui, rows: usize, table: Table) -> (Built, Option<(usize, SortDir)>) {
    let mut built = Vec::new();
    let out = table
        .row_height(ROW)
        .column(Column::new("Key", 100.0).sortable(true))
        .column(Column::new("One", 100.0).sortable(true).resizable(true))
        .column(Column::new("Two", 100.0))
        .show(ui, |body| {
            body.rows_named(
                rows,
                |r| format!("r{r}"),
                |r, row| {
                    for column in 0..3 {
                        let button = Button::new("b").exact_size(Vec2::new(88.0, 14.0));
                        if let Some(clicked) = row.cell(|ui| button.show(ui).clicked) {
                            built.push((r, column, clicked));
                        }
                    }
                },
            );
        });
    (built, out.sort)
}

fn rows_of(built: &Built) -> Vec<usize> {
    let keys = built.iter().filter(|(_, column, _)| *column == 0);
    keys.map(|(row, ..)| *row).collect()
}

fn click(at: Pos2) -> [Vec<Event>; 2] {
    let button = |pressed| Event::PointerButton {
        pos: at,
        button: MouseButton::Primary,
        pressed,
        modifiers: Modifiers::empty(),
    };
    [
        vec![Event::PointerMoved(at), button(true)],
        vec![button(false)],
    ]
}

#[test]
fn only_the_rows_that_cross_the_body_are_built() {
    let mut h = harness_or_skip!([400, 300]);
    let mut frame = |events: Vec<Event>, reveal: Option<usize>| {
        let mut rows = Vec::new();
        h.frame(events, |ui| {
            let table = Table::new("t").max_height(5.0 * ROW).max_width(320.0);
            rows = rows_of(&draw(ui, 10_000, table.reveal_row(reveal)).0);
        });
        rows
    };
    let over = Event::PointerMoved(Pos2::new(50.0, 80.0));
    assert_eq!(frame(vec![over], None), [0, 1, 2, 3, 4]);
    // Down to a row, which is then the last, and up to one, which is the first.
    assert_eq!(frame(vec![], Some(5000)), [4996, 4997, 4998, 4999, 5000]);
    assert_eq!(frame(vec![], Some(4000)), [4000, 4001, 4002, 4003, 4004]);
    // Half a row: a wheel line is 30.
    let half = Event::Scroll(Vec2::new(0.0, -1.0));
    assert_eq!(
        frame(vec![half], None),
        [4001, 4002, 4003, 4004, 4005, 4006]
    );
    assert_eq!(frame(vec![], Some(9_999)), [9995, 9996, 9997, 9998, 9999]);
}

#[test]
fn wide_columns_scroll_beside_the_first_one() {
    let mut h = harness_or_skip!([400, 300]);
    let mut frame = |events: Vec<Event>, reveal: Option<usize>| {
        let mut built = Vec::new();
        h.frame(events, |ui| {
            let table = Table::new("t").max_height(200.0).max_width(200.0);
            built = draw(ui, 1, table.reveal_column(reveal)).0;
        });
        built
            .iter()
            .map(|(_, column, _)| *column)
            .collect::<Vec<_>>()
    };
    // 186 without the scrollbar: 86 beside the first one.
    assert_eq!(frame(vec![], None), [0, 1]);
    assert_eq!(frame(vec![], Some(2)), [0, 2]);
    let over = Event::PointerMoved(Pos2::new(50.0, 40.0));
    // The wheel shows its new place in the next frame.
    frame(vec![over, Event::Scroll(Vec2::new(100.0, 0.0))], None);
    assert_eq!(frame(vec![], None), [0, 1]);
}

#[test]
fn what_is_not_seen_is_not_clicked() {
    let mut h = harness_or_skip!([400, 300]);
    let mut clicked = |at: Pos2, reveal: Option<usize>| {
        let mut clicked = Vec::new();
        for events in click(at) {
            h.frame(events, |ui| {
                let table = Table::new("t").max_height(2.0 * ROW).max_width(200.0);
                let (built, _) = draw(ui, 50, table.reveal_column(reveal));
                clicked.extend(built.iter().filter(|it| it.2).map(|it| (it.0, it.1)));
            });
        }
        clicked
    };
    // The header is as high as a row or a bit more.
    let y = 35.0;
    assert_eq!(clicked(Pos2::new(50.0, y), None), [(0, 0)]);
    // Scrolled, the second column is partly below the first, which has the click.
    assert_eq!(clicked(Pos2::new(90.0, y), Some(2)), [(0, 0)]);
    assert_eq!(clicked(Pos2::new(150.0, y), Some(2)), [(0, 2)]);
    // Below the body, where the third row would be.
    assert_eq!(clicked(Pos2::new(50.0, y + 3.0 * ROW), None), []);
}

#[test]
fn a_third_click_on_a_header_ends_the_sort() {
    let mut h = harness_or_skip!([400, 300]);
    let mut sort = None;
    let mut seen = Vec::new();
    for _ in 0..4 {
        for events in click(Pos2::new(50.0, 25.0)) {
            h.frame(events, |ui| {
                sort = draw(ui, 1, Table::new("t").sort(sort)).1;
            });
        }
        seen.push(sort);
    }
    let (up, down) = (SortDir::Ascending, SortDir::Descending);
    assert_eq!(seen, [Some((0, up)), Some((0, down)), None, Some((0, up))]);
    // A drag of a border is no click on the header.
    let border = Pos2::new(209.0, 25.0);
    let [press, _] = click(border);
    let release = Event::PointerButton {
        pos: Pos2::new(230.0, 25.0),
        button: MouseButton::Primary,
        pressed: false,
        modifiers: Modifiers::empty(),
    };
    let moved = Event::PointerMoved(Pos2::new(230.0, 25.0));
    for events in [press, vec![moved], vec![release]] {
        h.frame(events, |ui| {
            sort = draw(ui, 1, Table::new("t").sort(sort)).1;
        });
    }
    assert_eq!(sort, Some((0, up)));
}

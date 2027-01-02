//! A screen without a window, for tests that draw a part of the editor and click on it.

use crate::engine::rendering::GpuContext;
use crusty_gui::context::{Context, Ui};
use crusty_gui::input::{Event, Modifiers, MouseButton, RawInput};
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::text::TextRenderer;
use crusty_gui::ui_tree::UiTree;

pub(super) struct TestScreen {
    pub ctx: Context,
    text: TextRenderer,
    pub time: f64,
    pub size: Vec2,
}

impl TestScreen {
    /// `None` on a machine without a Vulkan device: the test has nothing to do then.
    pub fn new(size: Vec2) -> Option<Self> {
        let gpu = GpuContext::for_tests()?;
        let mut ctx = Context::new();
        ctx.record_ui_tree(true);
        Some(Self {
            ctx,
            text: TextRenderer::new(gpu.device.clone(), [1024, 1024]),
            time: 0.0,
            size,
        })
    }

    pub fn frame(&mut self, events: Vec<Event>, draw: impl FnOnce(&mut Ui)) {
        self.time += 1.0 / 60.0;
        let screen_rect = Rect::from_min_size(Pos2::ZERO, self.size);
        self.ctx.begin_frame(RawInput {
            screen_rect,
            pixels_per_point: 1.0,
            time: self.time,
            predicted_dt: 1.0 / 60.0,
            modifiers: Modifiers::empty(),
            events,
        });
        self.ctx.run_root(&mut self.text, screen_rect, draw);
        self.ctx.end_frame();
    }

    /// Goes to the widget of this name and clicks it, with a frame before and after.
    pub fn click(&mut self, widget: &str, mut draw: impl FnMut(&mut Ui)) {
        self.frame(vec![], &mut draw);
        let pos = self.ctx.widget_point(widget);
        let pos = pos.unwrap_or_else(|e| panic!("{widget}: {e:?}"));
        self.frame(vec![Event::PointerMoved(pos)], &mut draw);
        for pressed in [true, false] {
            let button = Event::PointerButton {
                pos,
                button: MouseButton::Primary,
                pressed,
                modifiers: Modifiers::empty(),
            };
            self.frame(vec![button], &mut draw);
        }
        self.frame(vec![], &mut draw);
    }

    pub fn tree(&self) -> &UiTree {
        self.ctx.ui_tree().expect("recorded")
    }
}

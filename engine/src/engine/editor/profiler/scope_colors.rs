//! Stable scope categories. Duration is indicated separately at the edge.

use super::budget::FRAME_BUDGET;
use crate::engine::editor::theme;

pub(in crate::engine::editor) fn scope_category(name: &str) -> (theme::Hue, Option<f64>) {
    let budget = FRAME_BUDGET
        .categories
        .iter()
        .find(|c| c.scopes.contains(&name));
    let budget_ms = budget.map(|c| c.budget_ms);
    // Only colours that stay clear when they are dark: gold and orange turn to brown, and red is
    // for a frame that took too long. What belongs to no system is gray.
    let slot = if name.contains("physics") || name.contains("transform") {
        4
    } else if name.contains("anim") || name.contains("foot") {
        11
    } else if name.contains("ecs") || name.contains("update") {
        9
    } else if name.contains("light") {
        7
    } else if name.contains("geometry") || name.contains("mesh") {
        10
    } else if name.contains("ui") || name.contains("editor") || name.contains("crusty") {
        5
    } else if name.starts_with("App::") {
        8
    } else if name.contains("render") || name.contains("pass") {
        6
    } else {
        return (theme::neutral(), budget_ms);
    };
    (theme::ramp()[slot], budget_ms)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn known_scopes_share_the_budget_views_limits() {
        assert_eq!(scope_category("physics_step").1, Some(4.0));
        assert_ne!(
            scope_category("App::render").0,
            scope_category("render_frame").0
        );
        assert!(scope_category("custom").1.is_none());
    }
}

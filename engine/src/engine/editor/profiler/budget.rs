//! Frame-budget category tables and the `scope_total_ms` helper.
//!
//! The old `render` fn was removed; the crusty analog lives in
//! `profiler_crusty::budget_view_panel` (which reads `FRAME_BUDGET` +
//! `scope_total_ms` from here).

use super::data::ProfileFrame;

pub(crate) struct BudgetCategory {
    pub(crate) name: &'static str,
    pub(crate) budget_ms: f64,
    pub(crate) scopes: &'static [&'static str],
}

pub(crate) struct FrameBudget {
    pub(crate) total_budget_ms: f64,
    pub(crate) categories: &'static [BudgetCategory],
}

pub(crate) const FRAME_BUDGET: FrameBudget = FrameBudget {
    total_budget_ms: 16.67,
    categories: &[
        BudgetCategory {
            name: "ECS Systems",
            budget_ms: 2.0,
            scopes: &["ecs_systems"],
        },
        BudgetCategory {
            name: "Transforms",
            budget_ms: 1.5,
            scopes: &["transform_propagation"],
        },
        BudgetCategory {
            name: "Physics",
            budget_ms: 4.0,
            scopes: &["physics_step"],
        },
        BudgetCategory {
            name: "Geometry",
            budget_ms: 4.5,
            scopes: &["geometry_pass"],
        },
        BudgetCategory {
            name: "Lighting",
            budget_ms: 1.5,
            scopes: &["lighting_pass"],
        },
        BudgetCategory {
            name: "Grid",
            budget_ms: 0.5,
            scopes: &["grid_pass"],
        },
        BudgetCategory {
            name: "Present",
            budget_ms: 1.0,
            scopes: &["swapchain_present"],
        },
        BudgetCategory {
            name: "Profiler UI",
            budget_ms: 1.0,
            scopes: &["profiler_ui"],
        },
    ],
};
/// A missing scope means the category was not measured, even when other
/// scopes in this frame ran. A recorded zero is still a measurement.
pub(crate) fn scope_total_ms(frame: &ProfileFrame, names: &[&str]) -> Option<f64> {
    fn visit(scopes: &[super::data::ProfileScope], names: &[&str], total: &mut Option<f64>) {
        for scope in scopes {
            if names.contains(&scope.name.as_ref()) {
                *total.get_or_insert(0.0) += scope.duration_ms();
            }
            visit(&scope.children, names, total);
        }
    }
    let mut total = None;
    for thread in &frame.threads {
        visit(&thread.scopes, names, &mut total);
    }
    total
}

/// How long any of the categories ran. Time in which several did, on two threads or one inside
/// the other, counts once.
pub(crate) fn measured_ms(frame: &ProfileFrame) -> f64 {
    fn visit(scopes: &[super::data::ProfileScope], spans: &mut Vec<(i64, i64)>) {
        for scope in scopes {
            let mut all = FRAME_BUDGET.categories.iter();
            // What is inside of one that counts is a part of it.
            match all.any(|it| it.scopes.contains(&scope.name.as_ref())) {
                true => spans.push((scope.start_ns, scope.start_ns + scope.duration_ns)),
                false => visit(&scope.children, spans),
            }
        }
    }
    let mut spans = Vec::new();
    for thread in &frame.threads {
        visit(&thread.scopes, &mut spans);
    }
    spans.sort_unstable();
    let (mut total, mut end) = (0, i64::MIN);
    for (from, to) in spans {
        total += (to - from.max(end)).max(0);
        end = end.max(to);
    }
    total as f64 / 1_000_000.0
}

#[cfg(test)]
mod tests {
    use super::super::{ProfileScope, ProfileThread};
    use super::*;

    #[test]
    fn missing_and_zero_are_distinct() {
        let scope = ProfileScope {
            id: "grid".into(),
            name: "grid_pass".into(),
            title: "Grid Pass".into(),
            location: "".into(),
            start_ns: 0,
            duration_ns: 0,
            depth: 0,
            children: vec![],
        };
        let mut frame = ProfileFrame {
            frame_number: 1,
            duration_ns: 1_000_000,
            total_scopes: 1,
            data_size_bytes: 0,
            render_counters: None,
            resource_counters: None,
            threads: vec![ProfileThread {
                name: "main".into(),
                scopes: vec![scope.clone()],
                max_depth: 0,
            }],
        };
        assert_eq!(scope_total_ms(&frame, &["physics_step"]), None);
        assert_eq!(scope_total_ms(&frame, &["grid_pass"]), Some(0.0));
        frame.threads[0].scopes[0].children.push(ProfileScope {
            duration_ns: 250_000,
            ..scope
        });
        assert_eq!(scope_total_ms(&frame, &["grid_pass"]), Some(0.25));
    }
}

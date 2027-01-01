//! The calls of a frame as the rows of a table: those of one thread together, and each call
//! below the one that made it. Calls of one function from one place are one row.

use std::collections::HashSet;
use std::sync::Arc;

use super::data::{ProfileFrame, ProfileScope, SortColumn, SortDirection};

/// One function, as called from one place.
#[derive(Clone, Debug)]
pub struct CallRow {
    /// The way to it from its thread: what stays the same from frame to frame.
    pub path: String,
    pub name: Arc<str>,
    /// The name as the panel shows it.
    pub title: Arc<str>,
    pub location: Arc<str>,
    /// How many calls are around it.
    pub depth: usize,
    pub calls: usize,
    pub total_ns: i64,
    /// Without what it calls itself.
    pub own_ns: i64,
    pub longest_ns: i64,
    /// Whether it has rows below it, and whether they are shown.
    pub children: Option<bool>,
}

impl CallRow {
    pub fn mean_ns(&self) -> i64 {
        self.total_ns / self.calls.max(1) as i64
    }
}

/// The rows of one thread, which has the same index in the frame.
pub struct ThreadRows {
    pub thread: usize,
    pub rows: Vec<CallRow>,
}

/// What is shown of the tree, and in which order.
pub struct TreeView<'a> {
    /// In small letters. What it finds is shown with the calls around it, folded or not.
    pub query: &'a str,
    /// The paths whose rows are put away.
    pub folded: &'a HashSet<String>,
    pub sort: (SortColumn, SortDirection),
}

impl TreeView<'_> {
    /// Threads in which nothing was found are left out.
    pub fn rows(&self, frame: &ProfileFrame) -> Vec<ThreadRows> {
        let threads = frame.threads.iter().enumerate();
        threads
            .map(|(thread, it)| {
                let mut rows = Vec::new();
                self.visit(&mut rows, it.scopes.iter().collect(), &it.name, 0, false);
                ThreadRows { thread, rows }
            })
            .filter(|it| !it.rows.is_empty())
            .collect()
    }

    /// `is_found`: a call around these was found, so they all belong to it.
    fn visit(
        &self,
        out: &mut Vec<CallRow>,
        scopes: Vec<&ProfileScope>,
        parent: &str,
        depth: usize,
        is_found: bool,
    ) {
        let mut groups: Vec<Vec<&ProfileScope>> = Vec::new();
        for scope in scopes {
            let same = |it: &&mut Vec<&ProfileScope>| {
                it[0].name == scope.name && it[0].location == scope.location
            };
            match groups.iter_mut().find(same) {
                Some(group) => group.push(scope),
                None => groups.push(vec![scope]),
            }
        }
        let mut rows: Vec<_> = groups
            .into_iter()
            .map(|group| (row_of(&group, parent, depth), group))
            .collect();
        rows.sort_by(|(a, _), (b, _)| self.order(a, b));
        for (mut row, group) in rows {
            let found = is_found || group[0].matches_filter(self.query);
            let inside: Vec<_> = group.iter().flat_map(|it| &it.children).collect();
            if !found
                && !inside
                    .iter()
                    .any(|it| it.matches_filter_recursive(self.query))
            {
                continue;
            }
            let is_open = !self.query.is_empty() || !self.folded.contains(&row.path);
            row.children = (!inside.is_empty()).then_some(is_open);
            let path = row.path.clone();
            out.push(row);
            if is_open {
                self.visit(out, inside, &path, depth + 1, found);
            }
        }
    }

    fn order(&self, a: &CallRow, b: &CallRow) -> std::cmp::Ordering {
        let (column, direction) = self.sort;
        let order = match column {
            SortColumn::Location => a.location.cmp(&b.location),
            SortColumn::Name => a.title.cmp(&b.title),
            SortColumn::SelfTime => a.own_ns.cmp(&b.own_ns),
            SortColumn::TotalTime => a.total_ns.cmp(&b.total_ns),
            SortColumn::CallCount => a.calls.cmp(&b.calls),
            SortColumn::MeanTime => a.mean_ns().cmp(&b.mean_ns()),
            SortColumn::MaxTime => a.longest_ns.cmp(&b.longest_ns),
        };
        match direction {
            SortDirection::Ascending => order,
            SortDirection::Descending => order.reverse(),
        }
    }
}

fn row_of(group: &[&ProfileScope], parent: &str, depth: usize) -> CallRow {
    let own = |it: &ProfileScope| {
        let inside = it.children.iter().map(|child| child.duration_ns);
        (it.duration_ns - inside.sum::<i64>()).max(0)
    };
    let lengths = group.iter().map(|it| it.duration_ns);
    CallRow {
        path: format!("{parent}/{}@{}", group[0].name, group[0].location),
        name: group[0].name.clone(),
        title: group[0].title.clone(),
        location: group[0].location.clone(),
        depth,
        calls: group.len(),
        total_ns: lengths.clone().sum(),
        own_ns: group.iter().map(|it| own(it)).sum(),
        longest_ns: lengths.max().unwrap_or_default(),
        children: None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::data::ProfileThread;
    use super::*;

    fn call(name: &str, ms: i64, children: Vec<ProfileScope>) -> ProfileScope {
        ProfileScope {
            id: String::new(),
            name: name.into(),
            title: name.into(),
            location: "test.rs:1".into(),
            start_ns: 0,
            duration_ns: ms * 1_000_000,
            depth: 0,
            children,
        }
    }

    fn frame() -> ProfileFrame {
        let passes = vec![
            call("sky", 2, vec![]),
            call("geometry", 9, vec![call("cull", 1, vec![])]),
            call("sky", 3, vec![]),
        ];
        let thread = |name: &str, scopes| ProfileThread {
            name: name.into(),
            scopes,
            max_depth: 2,
        };
        ProfileFrame {
            frame_number: 1,
            duration_ns: 20_000_000,
            threads: vec![
                thread("main", vec![call("update", 4, vec![])]),
                thread("renderer", vec![call("render", 16, passes)]),
            ],
            total_scopes: 6,
            data_size_bytes: 0,
            render_counters: None,
            resource_counters: None,
        }
    }

    fn names(query: &str, folded: &[&str], sort: (SortColumn, SortDirection)) -> Vec<String> {
        let folded = folded.iter().map(|it| it.to_string()).collect();
        let view = TreeView {
            query,
            folded: &folded,
            sort,
        };
        let row = |it: &CallRow| format!("{}{} ×{}", "-".repeat(it.depth), it.name, it.calls);
        let rows = view.rows(&frame());
        let rows = rows.iter().flat_map(|it| &it.rows);
        rows.map(row).collect()
    }

    const LONGEST: (SortColumn, SortDirection) = (SortColumn::TotalTime, SortDirection::Descending);

    #[test]
    fn calls_stand_below_their_caller_and_equal_ones_together() {
        let all = [
            "update ×1",
            "render ×1",
            "-geometry ×1",
            "--cull ×1",
            "-sky ×2",
        ];
        assert_eq!(names("", &[], LONGEST), all);
        let by_name = (SortColumn::Name, SortDirection::Descending);
        assert_eq!(names("", &[], by_name)[2], "-sky ×2");
        let folded = names("", &["renderer/render@test.rs:1"], LONGEST);
        assert_eq!(folded, ["update ×1", "render ×1"]);
    }

    #[test]
    fn what_is_found_is_shown_with_the_calls_around_and_inside_it() {
        let render = "renderer/render@test.rs:1";
        assert_eq!(
            names("cull", &[render], LONGEST),
            ["render ×1", "-geometry ×1", "--cull ×1"]
        );
        assert_eq!(names("geom", &[], LONGEST).len(), 3);
        assert!(names("nothing", &[], LONGEST).is_empty());
    }

    #[test]
    fn a_row_has_its_own_time_without_that_of_its_calls() {
        let folded = HashSet::new();
        let view = TreeView {
            query: "",
            folded: &folded,
            sort: LONGEST,
        };
        let threads = view.rows(&frame());
        let rows = &threads[1].rows;
        let ms = |ns: i64| ns / 1_000_000;
        assert_eq!((ms(rows[0].total_ns), ms(rows[0].own_ns)), (16, 2));
        let sky = &rows[3];
        assert_eq!((ms(sky.total_ns), ms(sky.longest_ns)), (5, 3));
        assert_eq!(sky.mean_ns(), 2_500_000);
        assert_eq!((rows[0].children, sky.children), (Some(true), None));
    }
}

//! Who has an asset in it, for the "Used by" lists of all tabs. A tab asks for its list while
//! it is drawn and reads no file. The host looks once for all that asked, beside the editor.

use std::collections::BTreeMap;
use std::sync::Arc;

use crusty_gui::context::Context;

/// A kind of tab and the file in it: a model can be open in two.
pub type UserOf = (&'static str, String);

#[derive(Debug, Default)]
pub struct UsedBy(BTreeMap<UserOf, List>);

#[derive(Debug, Default)]
struct List {
    /// As the last search found them. `None` before the first one.
    files: Option<Arc<[String]>>,
    /// The next search is for this one, too.
    is_wanted: bool,
    /// The files were like this when it was asked for, in `AssetRegistry::references_revision`.
    revision: u64,
    /// The last frame in which the tab was drawn.
    drawn: u64,
}

impl UsedBy {
    /// The files that have the one at `path` in them, for a tab of this `kind` that is drawn
    /// now. They can be old while somebody looks again, and are `None` before the first time.
    pub(crate) fn of(
        &mut self,
        gui: &Context,
        kind: &'static str,
        path: &str,
        revision: u64,
    ) -> Option<Arc<[String]>> {
        let frame = gui.frame_index();
        let list = self.0.entry((kind, path.to_string())).or_insert(List {
            is_wanted: true,
            revision,
            drawn: frame,
            files: None,
        });
        // Or the user did something in another tab meanwhile.
        let was_away = frame.wrapping_sub(list.drawn) > 1;
        list.is_wanted |= was_away || list.revision != revision;
        (list.revision, list.drawn) = (revision, frame);
        list.files.clone()
    }

    /// This editor has written a file, and the registry does not know yet.
    pub fn changed(&mut self) {
        for list in self.0.values_mut() {
            list.is_wanted = true;
        }
    }

    /// What to look for now.
    pub fn take_wanted(&mut self) -> Vec<UserOf> {
        let lists = self.0.iter_mut();
        lists
            .filter_map(|(of, list)| std::mem::take(&mut list.is_wanted).then(|| of.clone()))
            .collect()
    }

    pub fn found(&mut self, of: &UserOf, files: Vec<String>) {
        if let Some(list) = self.0.get_mut(of) {
            list.files = Some(files.into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_is_looked_for_again_when_it_can_be_another_one() {
        let mut used_by = UsedBy::default();
        let mut gui = Context::new();
        let mut draw = |used_by: &mut UsedBy, frames: usize, revision: u64| {
            for _ in 0..frames {
                gui.begin_frame(Default::default());
                gui.end_frame();
            }
            let files = used_by.of(&gui, "mesh", "a.fbx", revision);
            (files.map(|it| it.to_vec()), used_by.take_wanted().len())
        };
        assert_eq!(draw(&mut used_by, 1, 0), (None, 1));
        assert_eq!(
            draw(&mut used_by, 1, 0),
            (None, 0),
            "somebody looks already"
        );
        let of: UserOf = ("mesh", "a.fbx".into());
        used_by.found(&of, vec!["a.scene".into()]);
        let files = Some(vec!["a.scene".to_string()]);
        assert_eq!(draw(&mut used_by, 1, 0), (files.clone(), 0));
        // The files are others; another tab was in front; the editor saved one.
        assert_eq!(draw(&mut used_by, 1, 1), (files.clone(), 1));
        assert_eq!(draw(&mut used_by, 1, 1), (files.clone(), 0));
        assert_eq!(draw(&mut used_by, 5, 1), (files.clone(), 1));
        used_by.changed();
        assert_eq!(draw(&mut used_by, 1, 1), (files, 1));
    }
}

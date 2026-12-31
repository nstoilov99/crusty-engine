//! What can be done with the file of a document. The button for it is in the header of the
//! document, which is drawn while the panel has all that this needs: so it is done afterwards.

use std::cell::Cell;
use std::path::Path;

use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::math::{Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::widgets::Popup;

use super::asset_browser::{AssetBrowserEvent, AssetBrowserPanel};
use super::row_layout::icon_button;
use crate::engine::assets::import::is_source;
use crate::engine::assets::AssetId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileAction {
    Show,
    OpenFolder,
    CopyPath,
    OpenInApp,
    Reimport,
}

pub struct FileMenu {
    path: String,
    /// `None` for a file that the asset browser does not know.
    asset: Option<AssetId>,
    chosen: Cell<Option<FileAction>>,
    own: Vec<Own>,
    chosen_own: Cell<Option<usize>>,
}

/// An entry of the document itself, above those of its file: what it says, and why it is
/// off now.
pub struct Own {
    pub label: &'static str,
    pub why_not: Option<&'static str>,
}

impl FileMenu {
    pub fn new(path: &str, assets: &AssetBrowserPanel) -> Self {
        let asset = assets.registry.get_by_path(Path::new(path));
        Self {
            path: path.into(),
            asset: asset.map(|it| it.id),
            chosen: Cell::new(None),
            own: Vec::new(),
            chosen_own: Cell::new(None),
        }
    }

    /// Entries for what the details are about, such as the row of a table. They come first,
    /// with a line after them. [`take_own`](Self::take_own) says which one was chosen.
    pub fn with(mut self, own: Vec<Own>) -> Self {
        self.own = own;
        self
    }

    /// The place in the list of [`with`](Self::with) of the entry that was chosen in this
    /// frame.
    pub fn take_own(&self) -> Option<usize> {
        self.chosen_own.take()
    }

    /// The button at `rect`, and its menu.
    pub(super) fn show(&self, ui: &mut Ui, rect: Rect, icon: Option<TextureId>) {
        const NAME: &str = "File Actions";
        let menu = Id::new(("file actions", &self.path));
        ui.name_next(NAME);
        let button = icon_button(ui, icon, NAME)
            .tab_stop()
            .open(Popup::is_open(ui, menu))
            .at(rect)
            .show(ui);
        if button.clicked {
            Popup::toggle(ui, menu);
        }
        let missing = self.asset.is_none();
        let missing = missing.then_some("The asset browser does not know the file");
        let chosen = &self.chosen;
        // The longest of the own ones: "Reset Row to Defaults".
        let width = if self.own.is_empty() { 168.0 } else { 196.0 };
        Popup::new(menu, button.rect, width)
            .opener(button.id)
            .show(ui, |ui| {
                use FileAction::*;
                for (at, own) in self.own.iter().enumerate() {
                    if ui.menu_item_blocked(own.label, None, own.why_not) {
                        self.chosen_own.set(Some(at));
                    }
                }
                if !self.own.is_empty() {
                    ui.separator();
                }
                for (label, action) in [
                    ("Show in Assets", Show),
                    ("Open Folder", OpenFolder),
                    ("Copy Path", CopyPath),
                    ("Open in Default App", OpenInApp),
                    ("Reimport", Reimport),
                ] {
                    let missing = missing.filter(|_| action != CopyPath);
                    let is_there = action != Reimport || is_source(&self.path);
                    if is_there && ui.menu_item_blocked(label, None, missing) {
                        chosen.set(Some(action));
                    }
                }
            });
    }

    /// Whether `action` was chosen in this frame, for the one that does it itself.
    pub fn take_if(&self, action: FileAction) -> bool {
        let is_it = self.chosen.get() == Some(action);
        if is_it {
            self.chosen.set(None);
        }
        is_it
    }

    /// Does what was chosen in this frame.
    pub fn act(&self, assets: &mut AssetBrowserPanel) {
        let path = || self.path.clone().into();
        let event = match self.chosen.take() {
            None => return,
            Some(FileAction::Show) => {
                if let Some(id) = self.asset {
                    assets.show_asset(id);
                }
                return;
            }
            Some(FileAction::CopyPath) => return crusty_gui::clipboard::set_text(&self.path),
            Some(FileAction::OpenFolder) => AssetBrowserEvent::RevealInExplorer { path: path() },
            Some(FileAction::OpenInApp) => AssetBrowserEvent::OpenInSystem { path: path() },
            Some(FileAction::Reimport) => AssetBrowserEvent::Reimport { path: path() },
        };
        assets.events.push(event);
    }
}

/// Of the button.
pub(super) const SIZE: Vec2 = Vec2::new(24.0, 24.0);

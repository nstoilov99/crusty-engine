//! Asset Browser Panel state.
//!
//! The old rendering fns (`show`, `render_toolbar`, `render_folder_tree`,
//! `render_content`, `render_breadcrumb`, `render_delete_confirmation`,
//! `handle_view_response`, `handle_keyboard`) and the `views` submodule
//! (`FolderTreeView`, `GridView`, `ListView`) were removed as part of the UI
//! teardown. The crusty analog lives in `asset_browser_crusty`. This module
//! now only exports the panel state + supporting types.

mod duplicate;
pub(crate) use duplicate::Duplicate;
mod events;
mod import;
pub use import::{copy_destination, COPY_EXTENSIONS};
mod registry;
mod selection;
mod used_by;
pub use used_by::{UsedBy, UserOf};
mod uses;
pub use uses::{file_ref, files_with_links, AssetUses};
pub mod templates;
mod thumbnail;
pub mod thumbnail_renderer;

pub use events::{AssetBrowserEvent, AssetEventQueue};
pub use registry::{AssetFilter, AssetRegistry, FolderNode, ScanResult, SortCriteria};
pub use selection::AssetSelection;
pub use thumbnail::{RgbaImage, ThumbnailCache, ThumbnailCacheStats, THUMBNAIL_SIZE};
pub use thumbnail_renderer::GpuThumbnailContext;

use crate::engine::assets::asset_source::with_slashes;
use crate::engine::assets::{AssetId, AssetMetadata, AssetType};
use crate::engine::scene::is_prefab;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// View mode for the asset browser
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewMode {
    #[default]
    Grid,
    List,
}

/// Target for rename operation (asset or folder)
#[derive(Debug, Clone)]
pub enum RenameTarget {
    /// Renaming an asset file
    Asset { id: AssetId, current_name: String },
    /// Renaming a folder
    Folder { path: PathBuf, current_name: String },
}

/// Target for delete operation
#[derive(Debug, Clone)]
pub enum DeleteTarget {
    /// Deleting an asset file
    Asset { id: AssetId, path: PathBuf },
    /// Deleting a folder
    Folder { path: PathBuf, is_empty: bool },
}

/// State for delete confirmation dialog
#[derive(Debug, Clone)]
pub struct DeleteConfirmation {
    /// What is being deleted
    pub target: DeleteTarget,
    /// Number of files in folder (for non-empty folder warnings)
    pub file_count: usize,
    /// Do not show the question until direct references have been checked.
    pub users: Option<AssetUses>,
    pub(crate) shown: bool,
}

impl DeleteConfirmation {
    pub fn new(target: DeleteTarget, file_count: usize) -> Self {
        Self {
            target,
            file_count,
            users: None,
            shown: false,
        }
    }

    /// What goes, in the content folder.
    pub fn path(&self) -> String {
        match &self.target {
            DeleteTarget::Asset { path, .. } | DeleteTarget::Folder { path, .. } => {
                with_slashes(path)
            }
        }
    }
}

/// How many scenes and prefabs lose the one at `path`, or what is in that folder, and the first
/// of them.
pub fn who_uses(users: &[String], path: &str) -> String {
    const MOST: usize = 4;
    let prefabs = users.iter().filter(|it| is_prefab(it)).count();
    let counts = [(users.len() - prefabs, "scene"), (prefabs, "prefab")];
    let counts = counts.into_iter().filter(|(count, _)| *count > 0);
    let counts: Vec<_> = counts
        .map(|(count, what)| format!("{count} {what}{}", if count == 1 { "" } else { "s" }))
        .collect();
    let counts = counts.join(" and ");
    let first = match is_prefab(path) {
        true => format!("Used by {counts}, where it will be missing:"),
        false => format!("Prefabs in it are used by {counts}, where they will be missing:"),
    };
    let shown = users.iter().take(MOST).cloned();
    let more = users.len().saturating_sub(MOST);
    let more = (more > 0).then(|| format!("and {more} more"));
    let lines = std::iter::once(first).chain(shown).chain(more);
    lines.collect::<Vec<_>>().join("\n")
}

/// Payload for drag-and-drop operations
#[derive(Debug, Clone)]
pub enum DragPayload {
    /// Dragging an asset
    Asset(AssetDragPayload),
    /// Dragging a folder
    Folder { path: PathBuf, name: String },
}

/// What the browser lists and filters. A source may supply a mesh or only
/// animations. Its original type still controls opening, import and dragging.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct BrowserKind {
    pub ty: AssetType,
    pub name: &'static str,
    pub icon: &'static str,
}

impl BrowserKind {
    pub(super) fn of_type(ty: AssetType) -> Self {
        Self {
            ty,
            name: ty.display_name(),
            icon: ty.icon(),
        }
    }

    pub(super) fn material(path: &str) -> Self {
        Self {
            ty: AssetType::Material,
            name: AssetType::name_of(path),
            icon: AssetType::icon_of(path),
        }
    }

    pub(super) fn all() -> impl Iterator<Item = Self> {
        AssetType::all()
            .iter()
            .copied()
            .filter(|ty| *ty != AssetType::Model)
            .flat_map(|ty| {
                let instance =
                    (ty == AssetType::Material).then(|| Self::material("instance.matinst"));
                std::iter::once(Self::of_type(ty)).chain(instance)
            })
    }

    pub(super) fn of_file(registry: &AssetRegistry, asset: &AssetMetadata) -> Self {
        match asset.asset_type {
            AssetType::Material => Self::material(&asset.path.to_string_lossy()),
            AssetType::Model
                if registry.has_mesh(&asset.path) == Some(false)
                    && registry.has_clips(&asset.path) =>
            {
                Self::of_type(AssetType::Animation)
            }
            AssetType::Model => Self::of_type(AssetType::Mesh),
            ty => Self::of_type(ty),
        }
    }
}

/// Main asset browser panel
pub struct AssetBrowserPanel {
    pub(crate) import_path: Option<String>,
    pub(crate) import_folder: String,
    pub(super) import_check: Option<super::asset_toolbar_crusty::ImportCheck>,
    /// What the user called the copy, without its ending. `None`: as the source file.
    pub(crate) import_name: Option<String>,
    pub(crate) replace: super::import_name::ReplacePrompt,
    wants_to_show: bool,
    /// Asset registry with metadata
    pub registry: AssetRegistry,
    /// For the tabs of assets, which all have this panel.
    pub used_by: UsedBy,
    /// Thumbnail cache
    pub thumbnails: ThumbnailCache,
    /// Current asset selection
    pub selection: AssetSelection,
    /// Current view mode
    pub view_mode: ViewMode,
    /// Current folder being viewed
    pub current_folder: PathBuf,
    /// Expanded folders in the tree
    pub folder_expanded: HashSet<PathBuf>,
    /// Search text filter
    pub search_text: String,
    /// The types that are shown; none for all of them
    pub type_filter: Vec<BrowserKind>,
    /// Grid item size (zoom)
    pub grid_item_size: f32,
    /// Asset or folder being renamed
    pub renaming: Option<RenameTarget>,
    /// Delete confirmation dialog state
    pub delete_confirmation: Option<DeleteConfirmation>,
    /// Current drag payload (if dragging)
    pub drag_payload: Option<DragPayload>,
    /// Folder being hovered for drop target
    pub drop_target_folder: Option<PathBuf>,
    /// Event queue for cross-panel communication
    pub events: AssetEventQueue,
    /// The path that "Copy Reference" of an asset field took.
    pub(crate) copied_reference: Option<String>,
    /// Show folder panel
    pub show_folders: bool,
    /// Folder panel width
    pub folder_panel_width: f32,
    /// Needs rescan flag
    needs_rescan: bool,
    /// Path to select after a rescan, and whether to start renaming it.
    pending_select: Option<(PathBuf, bool)>,
    /// The asset that the panel scrolls to when it is next drawn.
    pub(crate) scrolls_to: Option<AssetId>,
    /// How many tiles are beside each other, as of the last frame: one in the list.
    pub(crate) columns: usize,
    /// The view that was drawn last.
    pub(crate) shown_mode: ViewMode,
    /// A key opened another folder: if nothing is chosen in it, that is its first one.
    pub(crate) chooses_first: bool,
    /// The search field: Down leads from it to what it found.
    pub(crate) search_id: Option<crusty_gui::id::Id>,
}

impl AssetBrowserPanel {
    /// Create a new asset browser panel
    pub fn new(assets_root: PathBuf, gpu_ctx: Option<GpuThumbnailContext>) -> Self {
        let mut registry = AssetRegistry::new(assets_root.clone());

        // Initial scan
        let _ = registry.scan_directory();

        Self {
            import_path: None,
            import_folder: String::new(),
            import_check: None,
            import_name: None,
            replace: Default::default(),
            wants_to_show: false,
            registry,
            used_by: UsedBy::default(),
            thumbnails: ThumbnailCache::new(assets_root, gpu_ctx),
            selection: AssetSelection::new(),
            view_mode: ViewMode::Grid,
            current_folder: PathBuf::new(),
            folder_expanded: HashSet::from([PathBuf::new()]),
            search_text: String::new(),
            type_filter: Vec::new(),
            grid_item_size: 96.0,
            renaming: None,
            delete_confirmation: None,
            drag_payload: None,
            drop_target_folder: None,
            events: AssetEventQueue::new(),
            copied_reference: None,
            show_folders: true,
            folder_panel_width: 180.0,
            needs_rescan: false,
            pending_select: None,
            scrolls_to: None,
            columns: 1,
            shown_mode: ViewMode::Grid,
            chooses_first: false,
            search_id: None,
        }
    }

    /// Request a rescan of the assets directory
    pub fn request_rescan(&mut self) {
        self.needs_rescan = true;
    }

    /// Select the asset at registry-relative `path` and enter inline rename
    /// after the next rescan registers it (the Create menu's Unreal-style
    /// "name it now" flow). Requests the rescan.
    pub fn select_and_rename_after_rescan(&mut self, path: PathBuf) {
        self.pending_select = Some((path, true));
        self.request_rescan();
    }

    pub(crate) fn select_copy(&mut self, path: PathBuf) {
        self.pending_select = Some((path, false));
        self.request_rescan();
    }

    /// Run a pending rescan, if one was requested.
    pub fn process_rescan(&mut self) {
        if self.needs_rescan {
            self.needs_rescan = false;
            self.thumbnails.retry_missing();
            let _ = self.registry.scan_directory();
        }
        self.thumbnails.sync_meshes(&self.registry);
        if let Some((path, rename)) = self.pending_select.take() {
            if let Some(meta) = self.registry.get_by_path(&path) {
                let (id, name) = (meta.id, meta.display_name.clone());
                // A search that does not find it would leave the field for its name unseen.
                self.search_text.clear();
                if !self
                    .type_filter
                    .contains(&BrowserKind::of_file(&self.registry, meta))
                {
                    self.type_filter.clear();
                }
                let folder = path.parent().unwrap_or(Path::new(""));
                if folder != self.current_folder {
                    self.current_folder = folder.to_path_buf();
                }
                self.selection.select(id);
                self.scrolls_to = Some(id);
                self.events.push(AssetBrowserEvent::AssetSelected { id });
                self.renaming = rename.then_some(RenameTarget::Asset {
                    id,
                    current_name: name,
                });
            }
        }
    }

    /// Build an `AssetFilter` from the panel's current search / type / folder
    /// state. Used by the crusty view to run registry queries.
    pub(crate) fn build_filter(&self) -> AssetFilter {
        let finds = !self.search_text.is_empty() || !self.type_filter.is_empty();
        AssetFilter {
            search_text: if self.search_text.is_empty() {
                None
            } else {
                Some(self.search_text.clone())
            },
            // The browser filters the displayed kind, including material instances.
            asset_types: None,
            tags: None,
            // A search and a filter are for all of the project, whatever folder is open.
            folder: (!finds).then(|| self.current_folder.clone()),
            include_subfolders: finds,
            sort_by: SortCriteria::Name,
            sort_ascending: true,
        }
    }

    /// Get selected asset metadata
    pub fn selected_assets(&self) -> Vec<&AssetMetadata> {
        self.selection
            .all()
            .filter_map(|id| self.registry.get(id))
            .collect()
    }

    /// Navigate to a specific folder
    pub fn navigate_to_folder(&mut self, folder: PathBuf) {
        self.current_folder = folder.clone();

        // Expand parent folders
        let mut current = folder.as_path();
        while let Some(parent) = current.parent() {
            self.folder_expanded.insert(parent.to_path_buf());
            current = parent;
        }
    }

    /// Focus on a specific asset
    pub fn focus_asset(&mut self, id: AssetId) {
        if let Some(metadata) = self.registry.get(id) {
            // Navigate to the asset's folder
            if let Some(folder) = metadata.path.parent() {
                self.navigate_to_folder(folder.to_path_buf());
            }

            // Select the asset
            self.selection.select(id);
            self.scrolls_to = Some(id);
        }
    }

    /// What the search, the filter or another folder hides is not selected any more: no
    /// key may open, rename or delete what nobody sees.
    pub(crate) fn forget_hidden(&mut self, shown: &[AssetId]) {
        if self.selection.keep(shown) && self.selection.is_empty() {
            self.events.push(AssetBrowserEvent::SelectionCleared);
        }
        if let Some(RenameTarget::Asset { id, .. }) = &self.renaming {
            if !shown.contains(id) {
                self.renaming = None;
            }
        }
    }

    /// The same, also if the search or the filter is for something else, or the panel is
    /// hidden.
    pub fn show_asset(&mut self, id: AssetId) {
        self.search_text.clear();
        self.type_filter.clear();
        self.focus_asset(id);
        self.wants_to_show = true;
    }

    /// Asks for the panel itself, for the user to select something in it. What was searched
    /// for before would only be in the way.
    pub fn show_panel(&mut self) {
        self.search_text.clear();
        self.wants_to_show = true;
    }

    /// Whether the panel is to come into view. Asked once.
    pub fn take_wants_to_show(&mut self) -> bool {
        std::mem::take(&mut self.wants_to_show)
    }

    /// Get drag payload for viewport drop
    pub fn get_drag_payload(&self) -> Option<AssetDragPayload> {
        self.selection.primary().and_then(|id| {
            self.registry.get(id).map(|metadata| AssetDragPayload {
                asset_id: id,
                asset_type: metadata.asset_type,
                path: metadata.path.clone(),
            })
        })
    }
}

impl Default for AssetBrowserPanel {
    fn default() -> Self {
        Self::new(PathBuf::from("assets"), None)
    }
}

/// Payload for drag-and-drop operations
#[derive(Debug, Clone)]
pub struct AssetDragPayload {
    pub asset_id: AssetId,
    pub asset_type: AssetType,
    pub path: PathBuf,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A created file is selected and in rename mode once the rescan runs.
    #[test]
    fn pending_select_rename_resolves_after_rescan() {
        let root = std::env::temp_dir().join(format!("ab_panel_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("sub")).expect("root");
        let mut panel = AssetBrowserPanel::new(root.clone(), None);
        let rel = PathBuf::from("sub").join("NewCurve.curve");
        std::fs::write(root.join(&rel), "(version: 1, tracks: [])").expect("write");

        panel.select_and_rename_after_rescan(rel.clone());
        assert!(panel.renaming.is_none(), "nothing until the rescan runs");
        panel.process_rescan();

        let id = panel.registry.get_by_path(&rel).expect("registered").id;
        assert_eq!(panel.selection.primary(), Some(id));
        assert!(
            matches!(&panel.renaming, Some(RenameTarget::Asset { id: r, current_name }) if *r == id && current_name == "NewCurve")
        );
        assert!(panel
            .events
            .drain()
            .any(|e| matches!(e, AssetBrowserEvent::AssetSelected { id: e } if e == id)));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Show in Assets finds a file that the search and the filter hide, and asks once for the
    /// panel, which may be hidden.
    #[test]
    fn an_asset_that_is_shown_is_selected_in_its_folder_and_asks_for_the_panel() {
        let root = std::env::temp_dir().join(format!("ab_shown_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let file = PathBuf::from("sub").join("hop.curve");
        std::fs::create_dir_all(root.join("sub")).expect("writable");
        std::fs::write(root.join(&file), "(version: 1, tracks: [])").expect("writable");
        let mut panel = AssetBrowserPanel::new(root.clone(), None);
        panel.process_rescan();
        assert!(!panel.take_wants_to_show());

        let id = panel.registry.get_by_path(&file).expect("registered").id;
        panel.search_text = "duck".into();
        panel.type_filter.extend(BrowserKind::all().next());
        panel.show_asset(id);

        assert!(panel.search_text.is_empty() && panel.type_filter.is_empty());
        assert_eq!(panel.selection.primary(), Some(id));
        assert_eq!(panel.current_folder, Path::new("sub"));
        assert!(panel.take_wants_to_show());
        assert!(!panel.take_wants_to_show(), "only once");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn filter_choices_match_the_types_shown_for_files() {
        let registry = AssetRegistry::new(PathBuf::new());
        let choices: Vec<_> = BrowserKind::all().collect();
        let unique: HashSet<_> = choices.iter().map(|kind| kind.name).collect();
        assert_eq!(unique.len(), choices.len());
        for (path, name) in [
            ("hero.fbx", "Mesh"),
            ("hero.mesh", "Mesh"),
            ("red.matinst", "Material Instance"),
            ("red.material", "Material"),
            ("go.graph", "Script Graph"),
            ("hit.wav", "Sound"),
        ] {
            let ty = AssetType::from_path(Path::new(path));
            let asset = AssetMetadata::new(path.into(), ty, "test".into(), 0);
            let kind = BrowserKind::of_file(&registry, &asset);
            assert_eq!(kind.name, name);
            assert!(choices.contains(&kind));
        }
    }

    #[test]
    fn what_is_hidden_is_not_selected_or_renamed() {
        let (a, b, c) = (AssetId(1), AssetId(2), AssetId(3));
        let mut panel = AssetBrowserPanel::new(PathBuf::from("no such folder"), None);
        panel.selection.select_multiple([a, b]);
        panel.selection.add(b);
        panel.renaming = Some(RenameTarget::Asset {
            id: b,
            current_name: "b".into(),
        });

        panel.forget_hidden(&[a, b, c]);
        assert_eq!(panel.selection.count(), 2);
        assert!(panel.renaming.is_some());

        panel.forget_hidden(&[a, c]);
        assert_eq!(panel.selection.primary(), Some(a));
        assert_eq!(panel.selection.count(), 1);
        assert!(panel.renaming.is_none());
        assert_eq!(panel.events.drain().count(), 0);

        panel.forget_hidden(&[c]);
        assert!(panel.selection.is_empty());
        let events: Vec<_> = panel.events.drain().collect();
        assert!(matches!(events[..], [AssetBrowserEvent::SelectionCleared]));
    }
}

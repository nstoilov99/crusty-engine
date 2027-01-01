//! Asset registry for persistent metadata storage
//!
//! The registry maintains an index of all known assets with their metadata,
//! providing fast lookup, filtering, and folder tree generation.

use super::uses::WITH_LINKS;
use crate::engine::assets::asset_source::with_slashes;
use crate::engine::assets::import::{clip_asset, Contents};
use crate::engine::assets::{AssetId, AssetMetadata, AssetType};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

/// Result of scanning a directory for assets
#[derive(Debug, Default)]
pub struct ScanResult {
    /// Number of new assets discovered
    pub added: usize,
    /// Number of assets that were updated (file changed)
    pub updated: usize,
    /// Number of assets that were removed (file deleted)
    pub removed: usize,
    /// Errors encountered during scanning
    pub errors: Vec<String>,
}

/// Filtering criteria for asset queries
#[derive(Debug, Clone, Default)]
pub struct AssetFilter {
    /// Text to search in name, filename, and tags
    pub search_text: Option<String>,
    /// Filter by asset types
    pub asset_types: Option<Vec<AssetType>>,
    /// Filter by tags (any match)
    pub tags: Option<Vec<String>>,
    /// Filter by folder path
    pub folder: Option<PathBuf>,
    /// Include assets from subfolders
    pub include_subfolders: bool,
    /// Sort criteria
    pub sort_by: SortCriteria,
    /// Sort direction
    pub sort_ascending: bool,
}

/// Sorting options for asset lists
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortCriteria {
    #[default]
    Name,
    Type,
    DateModified,
    Size,
}

/// Node in the folder tree structure
#[derive(Debug, Clone)]
pub struct FolderNode {
    /// Folder name (leaf component)
    pub name: String,
    /// Full path relative to assets root
    pub path: PathBuf,
    /// Last modified when this tree was read.
    pub modified: Option<std::time::SystemTime>,
    /// Child folders
    pub children: Vec<FolderNode>,
    /// Number of assets directly in this folder
    pub asset_count: usize,
    /// Files right in it that are no assets.
    pub other_count: usize,
    /// Number of assets including all subfolders
    pub total_asset_count: usize,
}

impl FolderNode {
    /// What stands behind its name, wherever that is: the files that can be found in it and
    /// below it. Nothing for none.
    pub fn count(&self) -> Option<usize> {
        Some(self.total_asset_count).filter(|count| *count > 0)
    }

    /// The folder at this path, which may be this one.
    pub fn find(&self, path: &Path) -> Option<&Self> {
        if self.path == path {
            return Some(self);
        }
        let way = |it: &&Self| path.starts_with(&it.path);
        self.children.iter().find(way)?.find(path)
    }

    fn new(name: String, path: PathBuf) -> Self {
        Self {
            name,
            path,
            modified: None,
            children: Vec::new(),
            asset_count: 0,
            other_count: 0,
            total_asset_count: 0,
        }
    }
}

/// Persistent registry of all known assets
///
/// Maintains multiple indices for fast lookup and filtering.
#[derive(Debug, Serialize, Deserialize)]
pub struct AssetRegistry {
    /// All assets indexed by ID
    assets: HashMap<AssetId, AssetMetadata>,

    /// Path -> AssetId lookup
    #[serde(skip)]
    path_index: HashMap<PathBuf, AssetId>,

    /// Type -> Vec<AssetId> for filtering
    #[serde(skip)]
    type_index: HashMap<AssetType, Vec<AssetId>>,

    /// Tag -> Vec<AssetId> for tag-based search
    #[serde(skip)]
    tag_index: HashMap<String, Vec<AssetId>>,

    /// Root asset directory
    root_path: PathBuf,

    /// What is in the sources that were imported.
    #[serde(skip)]
    imports: BTreeMap<String, Contents>,

    /// Dirty flag for persistence
    #[serde(skip)]
    dirty: bool,

    /// Counts the changes, for those who keep something made from the assets.
    #[serde(skip)]
    revision: u64,

    /// References can change on disk without any change to the list of assets.
    #[serde(skip)]
    pub(crate) references_revision: u64,

    /// Made when it is first asked for: the panel draws it in every frame, and the folders are
    /// read from the disk.
    #[serde(skip)]
    folder_tree: OnceLock<Arc<FolderNode>>,
}

impl AssetRegistry {
    /// Create a new registry for the given assets directory
    pub fn new(root_path: PathBuf) -> Self {
        Self {
            assets: HashMap::new(),
            path_index: HashMap::new(),
            type_index: HashMap::new(),
            tag_index: HashMap::new(),
            root_path,
            imports: BTreeMap::new(),
            dirty: false,
            revision: 0,
            references_revision: 0,
            folder_tree: OnceLock::new(),
        }
    }

    /// Goes up whenever an asset may have been added, removed or changed.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Invalidate cached "Used by" lists after these files changed, if one of them can have
    /// another one in it.
    pub fn files_changed<'a>(&mut self, mut files: impl Iterator<Item = &'a str>) {
        let has_links = |file| WITH_LINKS.contains(&AssetType::from_path(Path::new(file)));
        if files.any(has_links) {
            self.references_revision += 1;
        }
    }

    fn touch(&mut self) {
        self.references_revision += 1;
        self.dirty = true;
        self.revision += 1;
        self.folder_tree.take();
    }

    /// Get the root assets directory
    pub fn root_path(&self) -> &Path {
        &self.root_path
    }

    /// Rebuild indices from the assets map
    ///
    /// Called after loading from disk or when indices become stale.
    pub fn rebuild_indices(&mut self) {
        self.path_index.clear();
        self.type_index.clear();
        self.tag_index.clear();

        for (id, metadata) in &self.assets {
            // Path index
            self.path_index.insert(metadata.path.clone(), *id);

            // Type index
            self.type_index
                .entry(metadata.asset_type)
                .or_default()
                .push(*id);

            // Tag index
            for tag in &metadata.tags {
                self.tag_index.entry(tag.clone()).or_default().push(*id);
            }
        }
    }

    /// Scan the assets directory and update the registry
    pub fn scan_directory(&mut self) -> ScanResult {
        let mut result = ScanResult::default();
        let mut found_paths: HashSet<PathBuf> = HashSet::new();
        // A folder can be new without an asset in it.
        self.folder_tree.take();

        // Walk the directory tree
        if let Err(e) =
            self.scan_directory_recursive(&self.root_path.clone(), &mut found_paths, &mut result)
        {
            result
                .errors
                .push(format!("Failed to scan directory: {}", e));
        }

        // Remove assets whose files no longer exist
        let to_remove: Vec<AssetId> = self
            .assets
            .iter()
            .filter(|(_, meta)| !found_paths.contains(&meta.path))
            .map(|(id, _)| *id)
            .collect();

        for id in to_remove {
            self.unregister(id);
            result.removed += 1;
        }

        if result.added > 0 || result.updated > 0 || result.removed > 0 {
            self.touch();
        }

        result
    }

    fn scan_directory_recursive(
        &mut self,
        dir: &Path,
        found_paths: &mut HashSet<PathBuf>,
        result: &mut ScanResult,
    ) -> std::io::Result<()> {
        let entries = std::fs::read_dir(dir)?;

        for entry in entries.flatten() {
            let path = entry.path();
            // Known without asking the disk again, except for a link.
            let kind = entry.file_type().ok().filter(|kind| !kind.is_symlink());
            let is_dir = kind.map_or_else(|| path.is_dir(), |kind| kind.is_dir());

            if is_dir {
                // Recursively scan subdirectories
                self.scan_directory_recursive(&path, found_paths, result)?;
            } else if kind.is_some() || path.is_file() {
                // Get relative path
                let relative_path = path
                    .strip_prefix(&self.root_path)
                    .unwrap_or(&path)
                    .to_path_buf();

                // Check if this is a supported asset type
                let asset_type = AssetType::from_path(&relative_path);
                if asset_type == AssetType::Unknown {
                    continue;
                }

                found_paths.insert(relative_path.clone());

                // Check if asset already exists
                if let Some(&id) = self.path_index.get(&relative_path) {
                    // Check if file was modified
                    if let Some(metadata) = self.assets.get_mut(&id) {
                        if metadata.is_stale(&self.root_path) {
                            metadata.refresh(&self.root_path);
                            result.updated += 1;
                        }
                    }
                } else {
                    // New asset
                    if let Some(metadata) = AssetMetadata::from_path(relative_path, &self.root_path)
                    {
                        self.register(metadata);
                        result.added += 1;
                    }
                }
            }
        }

        Ok(())
    }

    /// Register a new asset
    pub fn register(&mut self, metadata: AssetMetadata) {
        let id = metadata.id;
        let path = metadata.path.clone();
        let asset_type = metadata.asset_type;
        let tags = metadata.tags.clone();

        // Update path index
        self.path_index.insert(path, id);

        // Update type index
        self.type_index.entry(asset_type).or_default().push(id);

        // Update tag index
        for tag in tags {
            self.tag_index.entry(tag).or_default().push(id);
        }

        // Store metadata
        self.assets.insert(id, metadata);
        self.touch();
    }

    /// Update an existing asset's metadata
    pub fn update(&mut self, id: AssetId, metadata: AssetMetadata) {
        if let Some(old) = self.assets.get(&id) {
            // Remove old tags from index
            for tag in &old.tags {
                if let Some(ids) = self.tag_index.get_mut(tag) {
                    ids.retain(|&i| i != id);
                }
            }
        }

        // Add new tags to index
        for tag in &metadata.tags {
            self.tag_index.entry(tag.clone()).or_default().push(id);
        }

        self.assets.insert(id, metadata);
        self.touch();
    }

    /// Remove an asset from the registry
    pub fn unregister(&mut self, id: AssetId) {
        if let Some(metadata) = self.assets.remove(&id) {
            // Remove from path index
            self.path_index.remove(&metadata.path);

            // Remove from type index
            if let Some(ids) = self.type_index.get_mut(&metadata.asset_type) {
                ids.retain(|&i| i != id);
            }

            // Remove from tag index
            for tag in &metadata.tags {
                if let Some(ids) = self.tag_index.get_mut(tag) {
                    ids.retain(|&i| i != id);
                }
            }

            self.touch();
        }
    }

    /// Get asset metadata by ID
    pub fn get(&self, id: AssetId) -> Option<&AssetMetadata> {
        self.assets.get(&id)
    }

    /// Get mutable asset metadata by ID
    pub fn get_mut(&mut self, id: AssetId) -> Option<&mut AssetMetadata> {
        self.touch();
        self.assets.get_mut(&id)
    }

    /// In no order.
    pub fn all(&self) -> impl Iterator<Item = &AssetMetadata> {
        self.assets.values()
    }

    /// Get asset by path
    pub fn get_by_path(&self, path: &Path) -> Option<&AssetMetadata> {
        self.path_index.get(path).and_then(|id| self.assets.get(id))
    }

    /// The paths of the assets of a type, sorted, with `/` on every system.
    pub fn paths(&self, asset_type: AssetType) -> Vec<String> {
        let ids = self.type_index.get(&asset_type).into_iter().flatten();
        let assets = ids.filter_map(|id| self.assets.get(id));
        let paths = assets.map(|asset| with_slashes(&asset.path));
        let mut paths: Vec<String> = paths.collect();
        paths.sort();
        paths
    }

    /// Takes note of what an import found in the sources.
    pub fn set_imports(&mut self, imports: BTreeMap<String, Contents>) {
        if self.imports != imports {
            self.imports = imports;
            self.touch();
        }
    }

    /// What the sources had in them when they were last looked at.
    pub fn imports(&self) -> &BTreeMap<String, Contents> {
        &self.imports
    }

    /// Whether clips were found in the source at this path.
    pub fn has_clips(&self, source: &Path) -> bool {
        let in_it = self.imports.get(&with_slashes(source));
        in_it.is_some_and(|in_it| !in_it.clips.is_empty())
    }

    /// Whether the source at this path has a mesh. `None` for one that was never
    /// imported.
    pub fn has_mesh(&self, source: &Path) -> Option<bool> {
        let in_it = self.imports.get(&with_slashes(source));
        in_it.map(|in_it| in_it.has_mesh)
    }

    /// Whether an asset can be picked where these types are asked for. A source is
    /// picked for its mesh, so only one that is known to have one, as in
    /// [`Self::mesh_names`].
    pub fn can_be_picked(&self, asset: &AssetMetadata, types: &[AssetType]) -> bool {
        let is_model = asset.asset_type == AssetType::Model;
        types.contains(&asset.asset_type) && (!is_model || self.has_mesh(&asset.path) == Some(true))
    }

    /// All that a mesh can be picked from: `.mesh` files and sources with one.
    pub fn mesh_names(&self) -> Vec<String> {
        let mut names = self.paths(AssetType::Mesh);
        let sources = self.imports.iter().filter(|(_, in_it)| in_it.has_mesh);
        names.extend(sources.map(|(source, _)| source.clone()));
        names.sort();
        names
    }

    /// All that a clip can be picked from: `.anim` files and clips in sources.
    pub fn clip_names(&self) -> Vec<String> {
        let mut names = self.paths(AssetType::Animation);
        for (source, in_it) in &self.imports {
            names.extend(in_it.clips.iter().map(|clip| clip_asset(source, clip)));
        }
        names.sort();
        names
    }

    /// Query assets with filters
    pub fn query(&self, filter: &AssetFilter) -> Vec<&AssetMetadata> {
        let mut results: Vec<&AssetMetadata> = self
            .assets
            .values()
            .filter(|meta| self.matches_filter(meta, filter))
            .collect();

        // Sort results
        results.sort_by(|a, b| {
            let cmp = match filter.sort_by {
                SortCriteria::Name => a.display_name.cmp(&b.display_name),
                SortCriteria::Type => a.asset_type.display_name().cmp(b.asset_type.display_name()),
                SortCriteria::DateModified => a.last_modified.cmp(&b.last_modified),
                SortCriteria::Size => a.file_size.cmp(&b.file_size),
            };
            let cmp = if filter.sort_ascending {
                cmp
            } else {
                cmp.reverse()
            };
            // `Defeated.anim`, `.fbx` and `.mesh` share a name, and so do
            // files of one type or size: without the path, they would come
            // out in the map's order, which differs from run to run.
            cmp.then_with(|| a.path.cmp(&b.path))
        });

        results
    }

    fn matches_filter(&self, metadata: &AssetMetadata, filter: &AssetFilter) -> bool {
        // Check folder filter
        if let Some(folder) = &filter.folder {
            if let Some(parent) = metadata.path.parent() {
                if filter.include_subfolders {
                    if !parent.starts_with(folder) && parent != folder.as_path() {
                        return false;
                    }
                } else if parent != folder.as_path() {
                    return false;
                }
            } else {
                return false;
            }
        }

        // Check type filter
        if let Some(types) = &filter.asset_types {
            if !types.contains(&metadata.asset_type) {
                return false;
            }
        }

        // Check tag filter
        if let Some(tags) = &filter.tags {
            if !tags.iter().any(|t| metadata.tags.contains(t)) {
                return false;
            }
        }

        // Check search text
        if let Some(search) = &filter.search_text {
            if !search.is_empty() && !metadata.matches_search(search) {
                return false;
            }
        }

        true
    }

    /// All folders in the asset directory, also empty ones, and how many files are right in
    /// each that are no assets. One that begins with a dot is nobody's business.
    fn other_files(&self) -> BTreeMap<PathBuf, usize> {
        // Known without asking the disk again, except for a link.
        fn is_folder(entry: &std::fs::DirEntry) -> bool {
            let kind = entry.file_type().ok().filter(|kind| !kind.is_symlink());
            kind.map_or_else(|| entry.path().is_dir(), |kind| kind.is_dir())
        }
        fn visit(root: &Path, path: &Path, folders: &mut BTreeMap<PathBuf, usize>) -> usize {
            let Ok(entries) = std::fs::read_dir(root.join(path)) else {
                return 0;
            };
            let mut count = 0;
            for entry in entries.flatten() {
                let name = entry.file_name();
                let child = path.join(&name);
                if is_folder(&entry) {
                    let others = visit(root, &child, folders);
                    folders.insert(child, others);
                } else if AssetType::from_path(&child) == AssetType::Unknown {
                    count += usize::from(!name.to_string_lossy().starts_with('.'));
                }
            }
            count
        }
        let mut folders = BTreeMap::new();
        visit(&self.root_path, Path::new(""), &mut folders);
        folders
    }

    /// The folders as of the last scan, with those that are empty.
    pub fn folder_tree(&self) -> Arc<FolderNode> {
        let tree = self
            .folder_tree
            .get_or_init(|| Arc::new(self.read_folder_tree()));
        tree.clone()
    }

    fn read_folder_tree(&self) -> FolderNode {
        let mut root = FolderNode::new("Content".to_string(), PathBuf::new());

        // Count assets per folder
        let mut folder_counts: HashMap<PathBuf, usize> = HashMap::new();
        for metadata in self.assets.values() {
            if let Some(parent) = metadata.path.parent() {
                *folder_counts.entry(parent.to_path_buf()).or_default() += 1;
            }
        }

        // Build tree structure
        for (folder, others) in self.other_files() {
            self.insert_folder_node(&mut root, &folder, &folder_counts, others);
        }

        // Calculate total counts
        self.calculate_total_counts(&mut root);

        root
    }

    fn insert_folder_node(
        &self,
        root: &mut FolderNode,
        folder: &Path,
        counts: &HashMap<PathBuf, usize>,
        others: usize,
    ) {
        let components: Vec<_> = folder.components().collect();
        let mut current = root;

        for (i, component) in components.iter().enumerate() {
            let name = component.as_os_str().to_string_lossy().to_string();
            let path: PathBuf = components[..=i].iter().collect();

            // Find or create child node
            let child_idx = current.children.iter().position(|c| c.name == name);

            if let Some(idx) = child_idx {
                current = &mut current.children[idx];
            } else {
                let mut node = FolderNode::new(name, path.clone());
                node.modified = self
                    .root_path
                    .join(&path)
                    .metadata()
                    .and_then(|it| it.modified())
                    .ok();
                node.asset_count = counts.get(&path).copied().unwrap_or(0);
                current.children.push(node);
                let idx = current.children.len() - 1;
                current = &mut current.children[idx];
            }
        }
        current.other_count = others;
    }

    #[allow(clippy::only_used_in_recursion)]
    fn calculate_total_counts(&self, node: &mut FolderNode) {
        let mut total = node.asset_count;
        for child in &mut node.children {
            self.calculate_total_counts(child);
            total += child.total_asset_count;
        }
        node.total_asset_count = total;
    }

    /// Get all unique tags in the registry
    pub fn get_all_tags(&self) -> Vec<String> {
        let mut tags: Vec<String> = self.tag_index.keys().cloned().collect();
        tags.sort();
        tags
    }

    /// Get number of assets with a specific tag
    pub fn tag_count(&self, tag: &str) -> usize {
        self.tag_index.get(tag).map(|ids| ids.len()).unwrap_or(0)
    }

    /// Get total number of registered assets
    pub fn len(&self) -> usize {
        self.assets.len()
    }

    /// Check if registry is empty
    pub fn is_empty(&self) -> bool {
        self.assets.is_empty()
    }

    /// Check if registry has unsaved changes
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Mark registry as clean (after saving)
    pub fn mark_clean(&mut self) {
        self.dirty = false;
    }

    /// Save registry to a file (RON format)
    pub fn save(&self, path: &Path) -> Result<(), Box<dyn std::error::Error>> {
        let contents =
            ron::ser::to_string_pretty(self, crate::engine::utils::project_ron::pretty())?;
        crate::engine::utils::atomic_file::atomic_write(path, contents)?;
        Ok(())
    }

    /// Load registry from a file
    pub fn load(path: &Path) -> Result<Self, Box<dyn std::error::Error>> {
        let contents = std::fs::read_to_string(path)?;
        let mut registry: Self = ron::from_str(&contents)?;
        registry.rebuild_indices();
        Ok(registry)
    }

    /// Load or create a new registry
    pub fn load_or_new(registry_path: &Path, assets_root: PathBuf) -> Self {
        match Self::load(registry_path) {
            Ok(mut registry) => {
                registry.root_path = assets_root;
                registry
            }
            Err(_) => Self::new(assets_root),
        }
    }
}

impl Default for AssetRegistry {
    fn default() -> Self {
        Self::new(PathBuf::from("assets"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_without_links_changes_no_list_of_users() {
        let mut registry = AssetRegistry::default();
        let before = registry.references_revision;
        registry.files_changed(["textures/a.png", "input/default.input"].into_iter());
        assert_eq!(registry.references_revision, before);
        registry.files_changed(["a.png", "materials/a.material"].into_iter());
        assert_ne!(registry.references_revision, before);
    }

    #[test]
    fn the_folders_are_read_once_for_each_scan() {
        let root = std::env::temp_dir().join(format!("crusty_folders_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("a/b")).expect("made");
        std::fs::write(root.join("a/one.scene"), "").expect("written");
        let mut registry = AssetRegistry::new(root.clone());
        let _ = registry.scan_directory();
        let tree = registry.folder_tree();
        let a = &tree.children[0];
        assert_eq!((&*a.name, a.total_asset_count), ("a", 1));
        assert_eq!(a.children[0].path, Path::new("a/b"));

        std::fs::create_dir(root.join("empty")).expect("made");
        assert!(Arc::ptr_eq(&tree, &registry.folder_tree()));
        let _ = registry.scan_directory();
        assert_eq!(registry.folder_tree().children.len(), 2);

        let two = PathBuf::from("a/two.scene");
        registry.register(AssetMetadata::new(two, AssetType::Scene, "two".into(), 1));
        assert_eq!(registry.folder_tree().total_asset_count, 2);
        std::fs::remove_dir_all(root).expect("removed");
    }

    #[test]
    fn a_folder_counts_what_its_opening_shows() {
        let root = std::env::temp_dir().join(format!("crusty_counts_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("baked/level")).expect("made");
        std::fs::create_dir_all(root.join("scenes/old")).expect("made");
        for file in [
            "baked/level/0.cell",
            "baked/level/1.cell",
            "baked/level/.keep",
            "scenes/one.scene",
            "scenes/old/two.scene",
        ] {
            std::fs::write(root.join(file), "").expect("written");
        }
        let mut registry = AssetRegistry::new(root.clone());
        let _ = registry.scan_directory();
        let tree = registry.folder_tree();
        let of = |path: &str| {
            let it = tree.find(Path::new(path)).expect("a folder");
            (it.count(), it.asset_count, it.other_count)
        };
        assert_eq!(of("scenes"), (Some(2), 1, 0));
        assert_eq!(of("scenes/old"), (Some(1), 1, 0));
        // No number that opens to nothing.
        assert_eq!(of("baked"), (None, 0, 0));
        assert_eq!(of("baked/level"), (None, 0, 2));
        assert_eq!(of(""), (Some(2), 0, 0));
        assert!(tree.find(Path::new("scenes/new")).is_none());
        std::fs::remove_dir_all(root).expect("removed");
    }

    /// Assets that tie on the sort key come out in path order, whatever
    /// order the map holds them in: a capture of the grid is the same in
    /// every run.
    #[test]
    fn a_query_orders_same_named_assets_by_path() {
        let mut registry = AssetRegistry::new(PathBuf::from("content"));
        for path in [
            "models/Duck.glb",
            "Duck.mesh",
            "Defeated.mesh",
            "Defeated.anim",
            "Defeated.fbx",
        ] {
            let path = PathBuf::from(path);
            let name = path.file_stem().unwrap().to_string_lossy().to_string();
            registry.register(AssetMetadata::new(path, AssetType::Unknown, name, 1));
        }
        let filter = AssetFilter {
            include_subfolders: true,
            sort_ascending: true,
            ..Default::default()
        };
        let paths = |filter: &AssetFilter| -> Vec<String> {
            let found = registry.query(filter);
            found.iter().map(|m| with_slashes(&m.path)).collect()
        };
        assert_eq!(
            paths(&filter),
            [
                "Defeated.anim",
                "Defeated.fbx",
                "Defeated.mesh",
                "Duck.mesh",
                "models/Duck.glb"
            ]
        );
        // Every asset here has one type and one size.
        for sort_by in [SortCriteria::Type, SortCriteria::Size] {
            let by = AssetFilter {
                sort_by,
                sort_ascending: false,
                ..filter.clone()
            };
            assert_eq!(paths(&by), paths(&filter));
        }
    }
}

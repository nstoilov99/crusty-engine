//! Profiler data model types
//!
//! Defines the structures for storing and representing profiling data
//! extracted from puffin.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use super::tracy::TracyState;
use crate::engine::rendering::{RenderCounters, ResourceCounters};

/// A single profiling scope within a frame
#[derive(Clone, Debug)]
pub struct ProfileScope {
    /// Unique identifier for this scope type
    pub id: String,
    /// Display name of the scope (Arc<str> for cheap cloning from cache)
    pub name: Arc<str>,
    /// The same in words, as the panel shows it
    pub title: Arc<str>,
    /// Source location (file:line) (Arc<str> for cheap cloning from cache)
    pub location: Arc<str>,
    /// Start time in nanoseconds relative to frame start
    pub start_ns: i64,
    /// Duration in nanoseconds
    pub duration_ns: i64,
    /// Nesting depth (0 = root)
    pub depth: usize,
    /// Child scopes
    pub children: Vec<ProfileScope>,
}

impl ProfileScope {
    /// Get duration in milliseconds
    pub fn duration_ms(&self) -> f64 {
        self.duration_ns as f64 / 1_000_000.0
    }

    /// Get start time in milliseconds
    pub fn start_ms(&self) -> f64 {
        self.start_ns as f64 / 1_000_000.0
    }

    /// Get end time in milliseconds
    pub fn end_ms(&self) -> f64 {
        (self.start_ns + self.duration_ns) as f64 / 1_000_000.0
    }

    /// Count total scopes including children recursively
    pub fn total_scope_count(&self) -> usize {
        1 + self
            .children
            .iter()
            .map(|c| c.total_scope_count())
            .sum::<usize>()
    }

    /// Check if this scope matches a filter string (case-insensitive)
    pub fn matches_filter(&self, filter_lower: &str) -> bool {
        filter_lower.is_empty()
            || self.name.as_ref().to_lowercase().contains(filter_lower)
            || self.title.as_ref().to_lowercase().contains(filter_lower)
            || self.location.as_ref().to_lowercase().contains(filter_lower)
    }

    /// Check if this scope or any of its children match the filter
    pub fn matches_filter_recursive(&self, filter_lower: &str) -> bool {
        if self.matches_filter(filter_lower) {
            return true;
        }
        self.children
            .iter()
            .any(|c| c.matches_filter_recursive(filter_lower))
    }
}

/// Thread profiling data for a single frame
#[derive(Clone, Debug)]
pub struct ProfileThread {
    /// Thread name
    pub name: String,
    /// Root scopes (depth 0)
    pub scopes: Vec<ProfileScope>,
    /// Maximum nesting depth
    pub max_depth: usize,
}

impl ProfileThread {
    /// Count total scopes in this thread
    pub fn scope_count(&self) -> usize {
        self.scopes.iter().map(|s| s.total_scope_count()).sum()
    }

    /// Get the time range covered by all scopes
    pub fn time_range_ns(&self) -> Option<(i64, i64)> {
        if self.scopes.is_empty() {
            return None;
        }
        let start = self.scopes.iter().map(|s| s.start_ns).min().unwrap_or(0);
        let end = self
            .scopes
            .iter()
            .map(|s| s.start_ns + s.duration_ns)
            .max()
            .unwrap_or(0);
        Some((start, end))
    }
}

/// A complete frame's profiling data
#[derive(Clone, Debug)]
pub struct ProfileFrame {
    /// Frame number
    pub frame_number: u64,
    /// Frame duration in nanoseconds
    pub duration_ns: i64,
    /// Threads with profiling data
    pub threads: Vec<ProfileThread>,
    /// Total scope count across all threads
    pub total_scopes: usize,
    /// Approximate memory size of this frame's data
    pub data_size_bytes: usize,
    /// What the runtime counted when the frame was recorded
    pub render_counters: Option<RenderCounters>,
    pub resource_counters: Option<ResourceCounters>,
}

impl ProfileFrame {
    /// Get frame duration in milliseconds
    pub fn duration_ms(&self) -> f64 {
        self.duration_ns as f64 / 1_000_000.0
    }

    /// Get thread count
    pub fn thread_count(&self) -> usize {
        self.threads.len()
    }
}

/// Which view is currently active
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ProfilerView {
    #[default]
    Flamegraph,
    Table,
    Budget,
}

/// Frame history display mode
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FrameHistoryMode {
    #[default]
    Live, // Chronological order, newest on right
    Slowest, // Sorted by duration, slowest first
}

/// Live preferences shared by the timeline and the frame history.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ProfilerSettings {
    /// Grid line spacing in milliseconds
    pub grid_spacing_ms: f32,
    /// A call that takes longer is marked as slow.
    pub warning_threshold_ms: f32,
    /// The budget of a frame: what is over it is red.
    pub slow_threshold_ms: f32,
    /// Number of sub-divisions between major grid lines (0 = no sub-grid)
    pub sub_grid_divisions: u8,
    /// Maximum frames to keep in history (default: 300)
    pub history_capacity: usize,
    /// Maximum bars to show in frame history chart, as far as they have room
    pub max_display_bars: usize,
}

impl Default for ProfilerSettings {
    fn default() -> Self {
        Self {
            grid_spacing_ms: 1.0,
            warning_threshold_ms: 5.0,
            slow_threshold_ms: super::budget::FRAME_BUDGET.total_budget_ms as f32, // 60 FPS budget
            sub_grid_divisions: 4, // 4 sub-divisions by default
            history_capacity: 300,
            max_display_bars: 300, // Show up to 300 bars at a time
        }
    }
}

impl ProfilerSettings {
    pub(in crate::engine::editor) fn valid(&self) -> bool {
        (100..=10_000).contains(&self.history_capacity)
            && (50..=500).contains(&self.max_display_bars)
            && [0.1, 0.5, 1.0, 2.0, 5.0, 10.0].contains(&self.grid_spacing_ms)
            && [0, 2, 4, 5, 10].contains(&self.sub_grid_divisions)
            && self.warning_threshold_ms >= 0.1
            && self.slow_threshold_ms >= self.warning_threshold_ms + 0.1
            && self.slow_threshold_ms <= 1000.0
    }
}

/// Breadcrumb item for navigation in the flamegraph
#[derive(Clone, Debug)]
pub struct BreadcrumbItem {
    /// Display name of the scope
    pub name: String,
    /// Start time in milliseconds
    pub start_ms: f64,
    /// Duration in milliseconds
    pub duration_ms: f64,
}

/// Aggregate statistics for frame timing (avg/min/max FPS and ms)
#[derive(Clone, Debug, Default)]
pub struct FrameStatistics {
    /// Average frame duration in milliseconds
    pub avg_duration_ms: f64,
    /// Average FPS (frames per second)
    pub avg_fps: f64,
    /// Minimum frame duration in milliseconds
    pub min_duration_ms: f64,
    /// Maximum frame duration in milliseconds
    pub max_duration_ms: f64,
    /// Number of frames in the sample
    pub frame_count: usize,
}

impl FrameStatistics {
    /// Calculate frame statistics from a collection of frames
    pub fn calculate(frames: &VecDeque<Arc<ProfileFrame>>) -> Self {
        if frames.is_empty() {
            return Self::default();
        }

        let mut sum = 0.0;
        let mut min = f64::MAX;
        let mut max = f64::MIN;

        for frame in frames.iter() {
            let ms = frame.duration_ms();
            sum += ms;
            min = min.min(ms);
            max = max.max(ms);
        }

        let count = frames.len();
        let avg = sum / count as f64;

        Self {
            avg_duration_ms: avg,
            avg_fps: 1000.0 / avg,
            min_duration_ms: min,
            max_duration_ms: max,
            frame_count: count,
        }
    }
}

/// Column for table sorting
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SortColumn {
    Location,
    Name,
    #[default]
    TotalTime,
    SelfTime,
    CallCount,
    MeanTime,
    MaxTime,
}

/// Sort direction
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SortDirection {
    #[default]
    Descending,
    Ascending,
}

/// Main profiler state
#[derive(Debug)]
pub struct ProfilerState {
    /// Whether profiling capture is paused
    pub is_paused: bool,
    /// Ring buffer of recent frames
    pub frame_history: VecDeque<Arc<ProfileFrame>>,
    /// Undo is available until the new recording fills the buffer.
    cleared: VecDeque<Arc<ProfileFrame>>,
    cleared_selection: Option<usize>,
    /// Currently selected frame index (into frame_history)
    pub selected_frame_index: Option<usize>,
    /// Current view mode
    pub current_view: ProfilerView,
    /// Scope filter text
    pub filter_text: String,
    /// Set of collapsed thread names
    pub collapsed_threads: HashSet<String>,
    /// Threads that show all their rows, also where there is no room for them
    pub unfolded_threads: HashSet<String>,
    /// The most rows that a thread had while frames are recorded: a call that is wide enough in
    /// every other frame would make the lanes jump
    pub rows_seen: HashMap<String, usize>,
    /// Calls of the table whose own calls are put away: paths of the call tree
    pub folded_calls: HashSet<String>,
    /// Profiler settings
    pub settings: ProfilerSettings,
    /// Flamegraph pan offset (in ms)
    pub flamegraph_pan_ms: f64,
    /// Flamegraph zoom level (pixels per ms)
    pub flamegraph_zoom: f64,
    /// Whether user has manually zoomed (disables auto-fit)
    pub user_zoomed: bool,
    /// Vertical scroll offset for flamegraph content
    pub scroll_offset_y: f32,
    /// Table sort column
    pub sort_column: SortColumn,
    /// Table sort direction
    pub sort_direction: SortDirection,
    /// Show settings popup
    pub show_settings: bool,
    /// Show info/help popup
    pub show_info: bool,
    /// Breadcrumb navigation path for zoom history
    pub breadcrumb_path: Vec<BreadcrumbItem>,
    /// Cached frame statistics (avg/min/max)
    cached_frame_stats: Option<FrameStatistics>,
    /// Frame number of newest frame when stats were last calculated
    frame_stats_last_frame_number: Option<u64>,
    /// Scroll offset for frame history (0 = show newest frames)
    pub frame_history_scroll: usize,
    /// The history has to bring the selected frame into view, once
    pub shows_selected_frame: bool,
    /// Frame history display mode (Live = chronological, Slowest = sorted by duration)
    pub frame_history_mode: FrameHistoryMode,
    /// Tracy profiler state
    pub tracy_state: TracyState,
    /// Show Tracy popup window
    pub show_tracy_popup: bool,
    /// Latest frame-level render counters supplied by the runtime.
    pub latest_render_counters: Option<RenderCounters>,
    /// Latest scene-level resource counters supplied by the runtime.
    pub latest_resource_counters: Option<ResourceCounters>,
}

impl Default for ProfilerState {
    fn default() -> Self {
        let settings = ProfilerSettings::default();
        Self {
            is_paused: false,
            frame_history: VecDeque::with_capacity(settings.history_capacity),
            cleared: VecDeque::new(),
            cleared_selection: None,
            selected_frame_index: None,
            current_view: ProfilerView::default(),
            filter_text: String::new(),
            collapsed_threads: HashSet::new(),
            unfolded_threads: HashSet::new(),
            rows_seen: HashMap::new(),
            folded_calls: HashSet::new(),
            settings,
            flamegraph_pan_ms: 0.0,
            flamegraph_zoom: 1.0,
            user_zoomed: false,
            scroll_offset_y: 0.0,
            sort_column: SortColumn::default(),
            sort_direction: SortDirection::default(),
            show_settings: false,
            show_info: false,
            breadcrumb_path: Vec::new(),
            cached_frame_stats: None,
            frame_stats_last_frame_number: None,
            frame_history_scroll: 0,
            shows_selected_frame: false,
            frame_history_mode: FrameHistoryMode::default(),
            tracy_state: TracyState::new(),
            show_tracy_popup: false,
            latest_render_counters: None,
            latest_resource_counters: None,
        }
    }
}

impl ProfilerState {
    /// Add a new frame to the history
    pub fn push_frame(&mut self, mut frame: Arc<ProfileFrame>) {
        if self.is_paused {
            return;
        }
        // Nobody else has a frame that is new.
        if let Some(frame) = Arc::get_mut(&mut frame) {
            frame.render_counters = self.latest_render_counters.clone();
            frame.resource_counters = self.latest_resource_counters.clone();
        }

        self.frame_history.push_back(frame);

        if self.frame_history.len() >= self.settings.history_capacity {
            self.cleared.clear();
        }

        // Trim to capacity
        while self.frame_history.len() > self.settings.history_capacity {
            self.frame_history.pop_front();
        }

        // Auto-select latest frame when not paused
        if self.selected_frame_index.is_none() {
            self.selected_frame_index = Some(self.frame_history.len().saturating_sub(1));
        } else if let Some(idx) = self.selected_frame_index {
            // Keep selection at the latest frame when running
            if idx == self.frame_history.len().saturating_sub(2) {
                self.selected_frame_index = Some(self.frame_history.len().saturating_sub(1));
            }
        }
    }

    /// Get the currently selected frame
    pub fn selected_frame(&self) -> Option<&Arc<ProfileFrame>> {
        self.selected_frame_index
            .and_then(|idx| self.frame_history.get(idx))
    }

    /// Clear all frame history
    pub fn clear(&mut self) {
        self.cleared = std::mem::take(&mut self.frame_history);
        self.cleared_selection = self.selected_frame_index;
        self.reset_flamegraph_view();
        self.frame_history_scroll = 0;
        self.selected_frame_index = None;
    }

    pub fn cleared_count(&self) -> usize {
        self.cleared.len()
    }

    pub fn undo_clear(&mut self) {
        if self.cleared.is_empty() {
            return;
        }
        let offset = self.cleared.len();
        self.cleared.append(&mut self.frame_history);
        self.frame_history = std::mem::take(&mut self.cleared);
        self.selected_frame_index = self
            .selected_frame_index
            .map(|i| i + offset)
            .or(self.cleared_selection);
        self.resize_history(self.settings.history_capacity);
    }

    /// Resize the history capacity
    /// Trims oldest frames if new capacity is smaller than current history size
    pub fn resize_history(&mut self, new_capacity: usize) {
        self.settings.history_capacity = new_capacity;
        let removed = self.frame_history.len().saturating_sub(new_capacity);
        while self.frame_history.len() > new_capacity {
            self.frame_history.pop_front();
        }
        // Invalidate stats cache since history changed
        self.cached_frame_stats = None;
        if let Some(index) = self.selected_frame_index {
            if index < removed {
                self.reset_flamegraph_view();
            }
            self.selected_frame_index =
                (!self.frame_history.is_empty()).then_some(index.saturating_sub(removed));
        }
    }

    /// Calculate aggregate frame statistics (avg/min/max ms and FPS)
    /// Uses caching to avoid recalculating on every frame
    pub fn frame_statistics(&mut self) -> FrameStatistics {
        // Get the newest frame number to detect when new frames are added
        let newest_frame_number = self.frame_history.back().map(|f| f.frame_number);

        // Recalculate if no cache OR if newest frame changed (even if len is same)
        if self.cached_frame_stats.is_none()
            || self.frame_stats_last_frame_number != newest_frame_number
        {
            self.cached_frame_stats = Some(FrameStatistics::calculate(&self.frame_history));
            self.frame_stats_last_frame_number = newest_frame_number;
        }
        self.cached_frame_stats.clone().unwrap_or_default()
    }

    /// Toggle pause state
    pub fn toggle_pause(&mut self) {
        self.is_paused = !self.is_paused;
        if !self.is_paused {
            self.reset_flamegraph_view();
            self.frame_history_mode = FrameHistoryMode::Live;
            self.selected_frame_index = self.frame_history.len().checked_sub(1);
            self.frame_history_scroll = 0;
        }
    }

    /// Reset flamegraph view to fit all content
    pub fn reset_flamegraph_view(&mut self) {
        self.flamegraph_pan_ms = 0.0;
        self.flamegraph_zoom = 1.0;
        self.user_zoomed = false;
        self.scroll_offset_y = 0.0;
        self.breadcrumb_path.clear();
    }

    /// Push a scope to the breadcrumb path when zooming
    pub fn push_breadcrumb(&mut self, name: String, start_ms: f64, duration_ms: f64) {
        self.breadcrumb_path.push(BreadcrumbItem {
            name,
            start_ms,
            duration_ms,
        });
    }

    /// Navigate to a breadcrumb by index, removing deeper items
    pub fn navigate_to_breadcrumb(&mut self, index: usize, content_width: f32) {
        if index < self.breadcrumb_path.len() {
            let item = self.breadcrumb_path[index].clone();
            let target_ratio = 0.6;
            let new_visible_range = item.duration_ms / target_ratio;
            // Max zoom allows viewing sub-microsecond scopes (10M px/ms)
            self.flamegraph_zoom =
                (content_width as f64 / new_visible_range).clamp(1.0, 10_000_000.0);
            self.flamegraph_pan_ms =
                item.start_ms + item.duration_ms / 2.0 - new_visible_range / 2.0;
            self.user_zoomed = true;
            // Truncate to keep only items up to and including this one
            self.breadcrumb_path.truncate(index + 1);
        }
    }

    pub fn set_runtime_counters(
        &mut self,
        render_counters: Option<RenderCounters>,
        resource_counters: ResourceCounters,
    ) {
        self.latest_render_counters = render_counters;
        self.latest_resource_counters = Some(resource_counters);
    }
}

//! Console log system with color-coded messages and filtering

use chrono::{DateTime, Local, Utc};
use crusty_gui::math::Color;
use std::collections::VecDeque;
use std::time::Instant;

pub const MAX_CONSOLE_MESSAGES: usize = 2000;

/// Log level for console messages
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Info,
    Warning,
    Error,
}

impl LogLevel {
    /// Get the color for this log level
    pub fn color(&self) -> Color {
        let status = super::theme::Palette::invariant_status();
        match self {
            Self::Info => status.info,
            Self::Warning => status.warning,
            Self::Error => status.error,
        }
    }

    /// Get a prefix string for this log level
    pub fn prefix(&self) -> &'static str {
        match self {
            LogLevel::Info => "[INFO]",
            LogLevel::Warning => "[WARN]",
            LogLevel::Error => "[ERROR]",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Origin {
    #[default]
    Log,
    Command,
    Answer,
}

/// A console log message with level and text
#[derive(Debug, Clone)]
pub struct LogMessage {
    pub level: LogLevel,
    pub text: String,
    pub(crate) source: Option<String>,
    timestamp: DateTime<Local>,
    pub(crate) origin: Origin,
}

impl LogMessage {
    pub fn with_source(mut self, source: impl Into<String>) -> Self {
        self.source = Some(source.into());
        self
    }

    pub(crate) fn time(&self) -> String {
        self.timestamp.format("%H:%M:%S").to_string()
    }

    pub(crate) fn utc_time(&self) -> String {
        self.timestamp
            .with_timezone(&Utc)
            .format("%H:%M:%S UTC")
            .to_string()
    }

    /// Keep the terminal spelling for copies, but split off graph/script origins in the panel.
    pub(crate) fn parts(&self) -> (&str, Option<&str>) {
        let tagged = self
            .text
            .strip_prefix("[graph ")
            .or_else(|| self.text.strip_prefix("[script "));
        if let Some((source, message)) = tagged.and_then(|s| s.split_once("] ")) {
            return (message, Some(source));
        }
        (&self.text, self.source.as_deref())
    }

    fn new(level: LogLevel, text: impl Into<String>) -> Self {
        Self {
            level,
            text: text.into(),
            source: None,
            origin: Origin::Log,
            timestamp: crate::engine::utils::clock::local_time(),
        }
    }

    pub fn info(text: impl Into<String>) -> Self {
        Self::new(LogLevel::Info, text)
    }

    pub fn warning(text: impl Into<String>) -> Self {
        Self::new(LogLevel::Warning, text)
    }

    pub fn error(text: impl Into<String>) -> Self {
        Self::new(LogLevel::Error, text)
    }
}

/// Capped console log with incrementally maintained per-level counts.
pub struct ConsoleLog {
    messages: VecDeque<LogMessage>,
    next_id: u64,
    max_messages: usize,
    info_count: usize,
    warn_count: usize,
    error_count: usize,
    /// What Clear Log took away, and until when it can come back.
    pub(crate) cleared: Option<(Instant, VecDeque<LogMessage>)>,
}

impl ConsoleLog {
    pub fn new() -> Self {
        Self {
            messages: VecDeque::with_capacity(MAX_CONSOLE_MESSAGES),
            next_id: 0,
            max_messages: MAX_CONSOLE_MESSAGES,
            info_count: 0,
            warn_count: 0,
            error_count: 0,
            cleared: None,
        }
    }

    /// Change the retention cap; evicts oldest messages if over it.
    pub fn set_max_messages(&mut self, max: usize) {
        self.max_messages = max.max(10);
        while self.messages.len() > self.max_messages {
            if let Some(evicted) = self.messages.pop_front() {
                self.decrement(&evicted);
            }
        }
    }

    pub fn push(&mut self, msg: LogMessage) {
        self.next_id += 1;
        self.increment(&msg);
        self.messages.push_back(msg);
        while self.messages.len() > self.max_messages {
            if let Some(evicted) = self.messages.pop_front() {
                self.decrement(&evicted);
            }
        }
    }

    pub fn extend(&mut self, msgs: impl IntoIterator<Item = LogMessage>) {
        for msg in msgs {
            self.push(msg);
        }
    }

    pub(crate) fn take_messages(&mut self) -> VecDeque<LogMessage> {
        let saved = std::mem::take(&mut self.messages);
        self.clear();
        saved
    }

    /// Keep messages received while the log was empty. Their IDs do not change.
    pub(crate) fn restore_messages(&mut self, mut saved: VecDeque<LogMessage>) {
        while self.messages.len() < self.max_messages {
            let Some(msg) = saved.pop_back() else {
                break;
            };
            self.increment(&msg);
            self.messages.push_front(msg);
        }
    }

    pub fn clear(&mut self) {
        self.messages.clear();
        self.info_count = 0;
        self.warn_count = 0;
        self.error_count = 0;
    }

    pub fn iter(&self) -> impl Iterator<Item = &LogMessage> {
        self.messages.iter()
    }

    /// Pre-computed counts — no per-frame scanning required.
    pub fn counts(&self) -> (usize, usize, usize) {
        (self.info_count, self.warn_count, self.error_count)
    }

    fn increment(&mut self, msg: &LogMessage) {
        match msg.level {
            LogLevel::Info => self.info_count += 1,
            LogLevel::Warning => self.warn_count += 1,
            LogLevel::Error => self.error_count += 1,
        }
    }

    fn decrement(&mut self, msg: &LogMessage) {
        match msg.level {
            LogLevel::Info => self.info_count = self.info_count.saturating_sub(1),
            LogLevel::Warning => self.warn_count = self.warn_count.saturating_sub(1),
            LogLevel::Error => self.error_count = self.error_count.saturating_sub(1),
        }
    }
}

impl Default for ConsoleLog {
    fn default() -> Self {
        Self::new()
    }
}

/// Filter settings for console log display
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogFilter {
    pub show_info: bool,
    pub show_warning: bool,
    pub show_error: bool,
}

impl Default for LogFilter {
    fn default() -> Self {
        Self {
            show_info: true,
            show_warning: true,
            show_error: true,
        }
    }
}

impl LogFilter {
    /// Only the messages of `level`.
    pub fn only(level: LogLevel) -> Self {
        Self {
            show_info: level == LogLevel::Info,
            show_warning: level == LogLevel::Warning,
            show_error: level == LogLevel::Error,
        }
    }

    /// Check if a message should be shown based on filter settings
    pub fn should_show(&self, message: &LogMessage) -> bool {
        match message.level {
            LogLevel::Info => self.show_info,
            LogLevel::Warning => self.show_warning,
            LogLevel::Error => self.show_error,
        }
    }
}

/// A run of adjacent equal messages. IDs survive eviction at the front of the log.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LogRun {
    pub first: u64,
    pub last: u64,
    /// Of the text of one of them.
    pub lines: usize,
}

#[derive(Default)]
pub(crate) struct LogIndex {
    filter: LogFilter,
    query: String,
    next: u64,
    pub runs: VecDeque<LogRun>,
}

impl ConsoleLog {
    fn first_id(&self) -> u64 {
        self.next_id - self.messages.len() as u64
    }

    pub(crate) fn message(&self, id: u64) -> &LogMessage {
        &self.messages[(id - self.first_id()) as usize]
    }
}

impl LogIndex {
    /// Only changed filters revisit old entries. A quiet log costs no scan or allocation.
    pub fn update(&mut self, log: &ConsoleLog, filter: &LogFilter, query: &str) -> bool {
        let first = log.first_id();
        let reset = self.filter != *filter || self.query != query;
        if reset {
            self.filter = filter.clone();
            self.query = query.to_string();
            self.runs.clear();
            self.next = first;
        }
        while self.runs.front().is_some_and(|run| run.last < first) {
            self.runs.pop_front();
        }
        if let Some(run) = self.runs.front_mut() {
            run.first = run.first.max(first);
        }
        if self.next < log.next_id {
            let needle = query.trim().to_lowercase();
            for id in self.next.max(first)..log.next_id {
                let message = log.message(id);
                if !filter.should_show(message) {
                    continue;
                }
                if !needle.is_empty()
                    && !message.text.to_lowercase().contains(&needle)
                    && !message
                        .source
                        .as_ref()
                        .is_some_and(|s| s.to_lowercase().contains(&needle))
                {
                    continue;
                }
                if let Some(prev) = self.runs.back_mut() {
                    let before = log.message(prev.last);
                    if prev.last + 1 == id
                        && before.origin == message.origin
                        && before.level == message.level
                        && before.source == message.source
                        && before.text == message.text
                    {
                        prev.last = id;
                        continue;
                    }
                }
                self.runs.push_back(LogRun {
                    first: id,
                    last: id,
                    lines: message.parts().0.split('\n').count(),
                });
            }
        }
        self.next = log.next_id;
        reset
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rows_use_local_time_and_tooltips_use_utc() {
        use chrono::TimeZone;
        let mut message = LogMessage::info("hello");
        message.timestamp = Local
            .with_ymd_and_hms(2024, 2, 29, 14, 5, 58)
            .single()
            .expect("leap day");
        assert_eq!(message.time(), "14:05:58");
        message.timestamp = DateTime::UNIX_EPOCH.with_timezone(&Local);
        assert_eq!(message.utc_time(), "00:00:00 UTC");
    }

    #[test]
    fn equal_command_and_output_do_not_collapse_together() {
        let mut log = ConsoleLog::new();
        for origin in [Origin::Command, Origin::Answer, Origin::Answer, Origin::Log] {
            let mut msg = LogMessage::info("hello");
            msg.origin = origin;
            log.push(msg);
        }
        let mut index = LogIndex::default();
        index.update(&log, &LogFilter::default(), "");
        assert_eq!(index.runs.len(), 3);
        assert_eq!(index.runs[1].last, 2);
        assert_eq!(log.counts(), (4, 0, 0));
        let saved = log.take_messages();
        assert_eq!(saved.len(), 4);
        log.restore_messages(saved);
        assert_eq!(log.counts(), (4, 0, 0));
    }

    #[test]
    fn sources_are_searchable_and_keep_distinct_rows() {
        let mut log = ConsoleLog::new();
        for path in ["a.scene", "b.scene"] {
            log.push(LogMessage::info("Loaded").with_source(path));
        }
        let mut index = LogIndex::default();
        index.update(&log, &LogFilter::default(), "");
        assert_eq!(index.runs.len(), 2);
        index.update(&log, &LogFilter::default(), "B.scene");
        assert_eq!(index.runs.len(), 1);
        assert_eq!(
            log.message(index.runs[0].first).parts(),
            ("Loaded", Some("b.scene"))
        );
    }

    #[test]
    fn undo_preserves_new_messages_and_counts() {
        let mut log = ConsoleLog::new();
        log.set_max_messages(10);
        log.extend((0..10).map(|i| LogMessage::info(i.to_string())));
        let old = log.take_messages();
        log.push(LogMessage::error("new"));
        log.restore_messages(old);
        assert_eq!(log.counts(), (9, 0, 1));
        assert_eq!(log.message(1).text, "1");
        assert_eq!(log.message(10).text, "new");
    }

    #[test]
    fn runs_survive_eviction_search_and_clear() {
        let mut log = ConsoleLog::new();
        log.set_max_messages(10_000);
        let mut index = LogIndex::default();
        let filter = LogFilter::default();
        log.extend((0..10_000).map(|i| LogMessage::info(format!("{i}"))));
        index.update(&log, &filter, "");
        assert_eq!(index.runs.len(), 10_000);
        log.extend((0..4).map(|_| LogMessage::info("9999")));
        index.update(&log, &filter, "");
        assert_eq!(index.runs.front().expect("survivor").first, 4);
        assert_eq!(index.runs.back().expect("tail").last, 10_003);
        log.push(LogMessage::error("9999"));
        index.update(&log, &filter, "9999");
        assert_eq!(index.runs.len(), 2);
        assert_eq!(log.counts(), (9999, 0, 1));
        log.set_max_messages(10);
        log.extend((0..7).map(|_| LogMessage::warning("other")));
        index.update(&log, &filter, "9999");
        assert_eq!(index.runs[0].first, 10_002);
        assert_eq!(log.counts(), (2, 7, 1));
        index.update(&log, &LogFilter::only(LogLevel::Error), "9999");
        assert_eq!(index.runs.len(), 1);
        assert_eq!(log.counts(), (2, 7, 1));
        index.update(&log, &filter, "not in the log");
        assert!(index.runs.is_empty());
        assert_eq!(log.counts(), (2, 7, 1));
        log.clear();
        index.update(&log, &filter, "9999");
        assert!(index.runs.is_empty());
        assert_eq!(log.counts(), (0, 0, 0));
    }

    #[test]
    fn separates_graph_sources_only() {
        let msg = LogMessage::info("[graph graphs/demo.graph on Duck] Ready");
        assert_eq!(msg.parts(), ("Ready", Some("graphs/demo.graph on Duck")));
        assert_eq!(
            LogMessage::info("[other] Ready").parts(),
            ("[other] Ready", None)
        );
    }
}

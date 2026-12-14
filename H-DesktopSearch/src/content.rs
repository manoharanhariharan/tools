//! Bounded, cancellable content search over a list of files.
//!
//! The name search runs over the index; content search has to read the files themselves, so it
//! runs on a small worker pool and reports files as they match. Everything is bounded: files
//! larger than [`ContentOptions::max_file_bytes`] are not read, at most
//! [`ContentOptions::max_files`] files are searched, and every file contributes at most
//! [`ContentOptions::max_matches`] snippets. A newer search cancels the one before it between
//! files, so typing in the content box never leaves a pile of readers behind.

use crate::preview::is_cloud_placeholder;
use crossbeam_channel::{Receiver, Sender, unbounded};
use regex::{Regex, RegexBuilder};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};

/// Bytes of the line before a match kept in a snippet.
const SNIPPET_BEFORE: usize = 80;
/// Bytes of the line after a match kept in a snippet.
const SNIPPET_AFTER: usize = 160;
/// How much of a file is checked for NUL bytes before it counts as binary.
const BINARY_CHECK_BYTES: usize = 8192;
/// Upper bound for a content search, whatever the caller asks for.
pub const FILE_LIMIT: usize = 25_000;

/// One matching line of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContentMatch {
    /// 1-based line number.
    pub line: usize,
    /// The line, trimmed and shortened around the match, with `…` where text was cut.
    pub snippet: String,
    /// Character offset of the match in `snippet`.
    pub start: usize,
    /// Match length in characters.
    pub len: usize,
}

/// A file with at least one match.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContentFile {
    pub path: PathBuf,
    /// In file order, at most [`ContentOptions::max_matches`].
    pub matches: Vec<ContentMatch>,
}

/// Bounds and matching rules of a content search.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContentOptions {
    pub match_case: bool,
    /// Treat the query as a regular expression instead of literal text.
    pub regex: bool,
    /// Files larger than this are not read.
    pub max_file_bytes: u64,
    /// Snippets reported per file.
    pub max_matches: usize,
    /// Files searched by one run.
    pub max_files: usize,
}

impl Default for ContentOptions {
    fn default() -> Self {
        Self {
            match_case: false,
            regex: false,
            max_file_bytes: 4 * 1024 * 1024,
            max_matches: 5,
            max_files: FILE_LIMIT,
        }
    }
}

impl ContentOptions {
    /// The options with every bound inside what the engine can actually do.
    pub fn clamped(self) -> Self {
        ContentOptions {
            max_file_bytes: self.max_file_bytes.clamp(1024, 64 * 1024 * 1024),
            max_matches: self.max_matches.clamp(1, 50),
            max_files: self.max_files.clamp(1, FILE_LIMIT),
            ..self
        }
    }
}

/// How far a running search has got.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Progress {
    pub scanned: usize,
    pub total: usize,
}

struct Job {
    generation: u64,
    paths: Vec<PathBuf>,
    re: Regex,
    options: ContentOptions,
    next: AtomicUsize,
    /// Set once a worker finds no paths left, so the pool stops picking the job up.
    finished: AtomicBool,
}

struct Shared {
    job: Mutex<Option<Arc<Job>>>,
    wake: Condvar,
    stop: AtomicBool,
    generation: AtomicU64,
    total: AtomicUsize,
    remaining: AtomicUsize,
    matched_files: AtomicUsize,
    matched_lines: AtomicUsize,
    notify: Arc<dyn Fn() + Send + Sync>,
}

/// Runs content searches off the UI thread; newer searches cancel older ones.
pub struct ContentSearcher {
    shared: Arc<Shared>,
    results: Receiver<(u64, ContentFile)>,
    workers: Vec<std::thread::JoinHandle<()>>,
    generation: u64,
    running: bool,
}

impl ContentSearcher {
    /// Starts the worker pool. `on_result` wakes the UI when a file matched or progress moved.
    pub fn new(on_result: impl Fn() + Send + Sync + 'static) -> Self {
        let threads = std::thread::available_parallelism()
            .map_or(4, |n| n.get())
            .clamp(1, 8);
        let (tx, results) = unbounded();
        let shared = Arc::new(Shared {
            job: Mutex::new(None),
            wake: Condvar::new(),
            stop: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            total: AtomicUsize::new(0),
            remaining: AtomicUsize::new(0),
            matched_files: AtomicUsize::new(0),
            matched_lines: AtomicUsize::new(0),
            notify: Arc::new(on_result),
        });
        let mut workers = Vec::with_capacity(threads);
        for n in 0..threads {
            let shared = Arc::clone(&shared);
            let tx = tx.clone();
            let handle = std::thread::Builder::new()
                .name(format!("content-{n}"))
                .spawn(move || worker(shared, tx))
                .expect("spawn content search thread");
            workers.push(handle);
        }
        Self {
            shared,
            results,
            workers,
            generation: 0,
            running: false,
        }
    }

    /// Searches `paths` for `query`. Returns `false` when there is nothing to search for.
    /// A bad regular expression is reported and the previous search is cancelled.
    pub fn start(
        &mut self,
        mut paths: Vec<PathBuf>,
        query: &str,
        options: ContentOptions,
    ) -> Result<bool, String> {
        let query = query.trim();
        if query.is_empty() {
            self.cancel();
            return Ok(false);
        }
        let options = options.clamped();
        let re = match compile(query, options) {
            Ok(re) => re,
            Err(e) => {
                self.cancel();
                return Err(e);
            }
        };
        paths.truncate(options.max_files);
        self.generation += 1;
        let generation = self.generation;
        let total = paths.len();
        self.shared.generation.store(generation, Ordering::Relaxed);
        self.shared.total.store(total, Ordering::Relaxed);
        self.shared.remaining.store(total, Ordering::Relaxed);
        self.shared.matched_files.store(0, Ordering::Relaxed);
        self.shared.matched_lines.store(0, Ordering::Relaxed);
        let job = Arc::new(Job {
            generation,
            paths,
            re,
            options,
            next: AtomicUsize::new(0),
            finished: AtomicBool::new(false),
        });
        {
            let mut slot = self.shared.job.lock().unwrap_or_else(|e| e.into_inner());
            *slot = Some(job);
        }
        self.shared.wake.notify_all();
        self.running = true;
        Ok(true)
    }

    /// Stops the running search. Files being read finish first; their results are discarded.
    pub fn cancel(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.shared
            .generation
            .store(self.generation, Ordering::Relaxed);
        {
            let mut slot = self.shared.job.lock().unwrap_or_else(|e| e.into_inner());
            *slot = None;
        }
        self.shared.wake.notify_all();
        self.running = false;
    }

    /// Files matched by the running search, in arrival order. A search that was replaced or
    /// cancelled reports nothing.
    pub fn poll(&self) -> Vec<ContentFile> {
        let mut found = Vec::new();
        while let Ok((generation, file)) = self.results.try_recv() {
            if generation == self.generation {
                found.push(file);
            }
        }
        if !found.is_empty() {
            self.shared.notify.as_ref()();
        }
        found
    }

    pub fn progress(&self) -> Progress {
        Progress {
            scanned: self
                .shared
                .total
                .load(Ordering::Relaxed)
                .saturating_sub(self.shared.remaining.load(Ordering::Relaxed)),
            total: self.shared.total.load(Ordering::Relaxed),
        }
    }

    /// Matched files and matching lines so far.
    pub fn matched(&self) -> (usize, usize) {
        (
            self.shared.matched_files.load(Ordering::Relaxed),
            self.shared.matched_lines.load(Ordering::Relaxed),
        )
    }

    /// Whether the current search still has files to read.
    pub fn is_running(&self) -> bool {
        if !self.running {
            return false;
        }
        if self.shared.remaining.load(Ordering::Relaxed) == 0 {
            return false;
        }
        let slot = self.shared.job.lock().unwrap_or_else(|e| e.into_inner());
        slot.as_ref()
            .is_some_and(|job| job.generation == self.generation)
    }
}

impl Drop for ContentSearcher {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        self.shared.generation.fetch_add(1, Ordering::Relaxed);
        {
            let mut slot = self.shared.job.lock().unwrap_or_else(|e| e.into_inner());
            *slot = None;
        }
        self.shared.wake.notify_all();
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

fn worker(shared: Arc<Shared>, results: Sender<(u64, ContentFile)>) {
    loop {
        let job = {
            let mut slot = shared.job.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if shared.stop.load(Ordering::Relaxed) {
                    return;
                }
                let current = shared.generation.load(Ordering::Relaxed);
                if let Some(job) = slot.as_ref()
                    && job.generation == current
                    && !job.finished.load(Ordering::Relaxed)
                {
                    break Arc::clone(job);
                }
                slot = shared.wake.wait(slot).unwrap_or_else(|e| e.into_inner());
            }
        };
        loop {
            if shared.stop.load(Ordering::Relaxed)
                || shared.generation.load(Ordering::Relaxed) != job.generation
                || slot_replaced(&shared, job.generation)
            {
                break;
            }
            let index = job.next.fetch_add(1, Ordering::Relaxed);
            let Some(path) = job.paths.get(index) else {
                job.finished.store(true, Ordering::Relaxed);
                break;
            };
            if let Some(file) = scan_file(path, &job.re, job.options) {
                shared.matched_files.fetch_add(1, Ordering::Relaxed);
                shared
                    .matched_lines
                    .fetch_add(file.matches.len(), Ordering::Relaxed);
                if results.send((job.generation, file)).is_err() {
                    return;
                }
            }
            shared.remaining.fetch_sub(1, Ordering::Relaxed);
            shared.notify.as_ref()();
        }
    }
}

/// Whether a search replaced this job after the worker took it. Without the check, a worker would
/// keep reading files of a cancelled search until the generation check caught up, which it does
/// between files anyway; this covers the moment the job was cleared.
fn slot_replaced(shared: &Shared, generation: u64) -> bool {
    let slot = shared.job.lock().unwrap_or_else(|e| e.into_inner());
    slot.as_ref().is_none_or(|job| job.generation != generation)
}

fn compile(query: &str, options: ContentOptions) -> Result<Regex, String> {
    let pattern = if options.regex {
        query.to_string()
    } else {
        regex::escape(query)
    };
    RegexBuilder::new(&pattern)
        .case_insensitive(!options.match_case)
        .build()
        .map_err(|e| {
            let text = e.to_string();
            text.lines().next().unwrap_or(&text).to_string()
        })
}

/// Searches one file. `None` means no match, or a file that is not text, too large, unavailable
/// in the cloud, or not readable.
fn scan_file(path: &Path, re: &Regex, options: ContentOptions) -> Option<ContentFile> {
    let file = File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > options.max_file_bytes {
        return None;
    }
    if is_cloud_placeholder(&meta) {
        return None;
    }
    let mut bytes = Vec::with_capacity(meta.len().min(options.max_file_bytes) as usize + 1);
    (&file)
        .take(options.max_file_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > options.max_file_bytes {
        bytes.truncate(options.max_file_bytes as usize);
    }
    let text = decode(&bytes)?;
    let ranges: Vec<(usize, usize)> = re
        .find_iter(&text)
        .filter(|m| m.start() != m.end())
        .take(options.max_matches)
        .map(|m| (m.start(), m.end()))
        .collect();
    if ranges.is_empty() {
        return None;
    }
    let matches = locate(&text, &ranges);
    (!matches.is_empty()).then(|| ContentFile {
        path: path.to_path_buf(),
        matches,
    })
}

/// Reads text from bytes: UTF-8 (with or without a BOM) or UTF-16 with a BOM. `None` for binary
/// files, which are recognised by a NUL byte in their first [`BINARY_CHECK_BYTES`].
fn decode(bytes: &[u8]) -> Option<String> {
    if let Some(rest) = bytes.strip_prefix(b"\xEF\xBB\xBF") {
        return Some(String::from_utf8_lossy(rest).into_owned());
    }
    if let Some(rest) = bytes.strip_prefix(b"\xFF\xFE") {
        return Some(utf16(rest, true));
    }
    if let Some(rest) = bytes.strip_prefix(b"\xFE\xFF") {
        return Some(utf16(rest, false));
    }
    if bytes.iter().take(BINARY_CHECK_BYTES).any(|&b| b == 0) {
        return None;
    }
    Some(String::from_utf8_lossy(bytes).into_owned())
}

fn utf16(bytes: &[u8], little_endian: bool) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            if little_endian {
                u16::from_le_bytes(*pair)
            } else {
                u16::from_be_bytes(*pair)
            }
        })
        .collect();
    String::from_utf16_lossy(&units)
}

/// Turns byte ranges in `text` into line numbers and snippets.
fn locate(text: &str, ranges: &[(usize, usize)]) -> Vec<ContentMatch> {
    let mut out = Vec::with_capacity(ranges.len());
    let mut next = 0;
    let mut line_number = 1;
    let mut line_start = 0;
    for segment in text.split_inclusive('\n') {
        let line_end = line_start + segment.len();
        while next < ranges.len() && ranges[next].0 < line_end {
            let (start, end) = ranges[next];
            next += 1;
            if start < line_start {
                // A match that spans lines is reported on the line it starts on.
                continue;
            }
            let line = segment.trim_end_matches('\n').trim_end_matches('\r');
            out.push(build_match(
                line,
                start - line_start,
                end.min(line_end) - line_start,
                line_number,
            ));
        }
        line_start = line_end;
        line_number += 1;
    }
    out
}

fn build_match(line: &str, start: usize, end: usize, line_number: usize) -> ContentMatch {
    // Leading indentation is not worth the width; the match itself stays where it was.
    let lead = line.len() - line.trim_start().len();
    let start = start.clamp(lead.min(line.len()), line.len());
    let end = end.clamp(start, line.len());
    let window_start = floor_boundary(line, start.saturating_sub(SNIPPET_BEFORE));
    let window_end = ceil_boundary(line, end.saturating_add(SNIPPET_AFTER).min(line.len()));

    let mut snippet = String::new();
    if window_start > 0 {
        snippet.push('…');
    }
    let start_chars = snippet.chars().count() + line[window_start..start].chars().count();
    snippet.push_str(&line[window_start..end]);
    let len = line[start..end].chars().count();
    snippet.push_str(&line[end..window_end]);
    if window_end < line.len() {
        snippet.push('…');
    }
    // Tabs and control characters would stretch a row or hide its text; replacing them one for
    // one keeps the offsets of the match valid.
    let snippet: String = snippet
        .chars()
        .map(|c| if c == '\t' || c.is_control() { ' ' } else { c })
        .collect();
    ContentMatch {
        line: line_number,
        snippet,
        start: start_chars,
        len,
    }
}

fn floor_boundary(text: &str, mut at: usize) -> usize {
    at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn ceil_boundary(text: &str, mut at: usize) -> usize {
    at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at += 1;
    }
    at
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{Duration, Instant};

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("h-desktop-search-content-{name}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn scan(path: &Path, query: &str, options: ContentOptions) -> Option<ContentFile> {
        let re = compile(query, options).unwrap();
        scan_file(path, &re, options)
    }

    /// `this` is what the UI highlights: slicing the snippet by char offsets must give the match.
    fn highlighted(m: &ContentMatch) -> String {
        m.snippet.chars().skip(m.start).take(m.len).collect()
    }

    #[test]
    fn plain_text_matches_with_offsets() {
        let dir = temp_dir("plain");
        let file = dir.join("a.txt");
        fs::write(&file, "first line\nsecond NEEDLE here\nthird\n").unwrap();
        let found = scan(&file, "needle", ContentOptions::default()).unwrap();
        assert_eq!(found.matches.len(), 1);
        let m = &found.matches[0];
        assert_eq!(m.line, 2);
        assert_eq!(highlighted(m), "NEEDLE");
        assert_eq!(m.snippet, "second NEEDLE here");
        assert_eq!((m.start, m.len), (7, 6));
    }

    #[test]
    fn case_sensitivity_is_honoured() {
        let dir = temp_dir("case");
        let file = dir.join("a.txt");
        fs::write(&file, "Needle needle\n").unwrap();
        let sensitive = ContentOptions {
            match_case: true,
            ..ContentOptions::default()
        };
        assert_eq!(scan(&file, "Needle", sensitive).unwrap().matches.len(), 1);
        assert_eq!(scan(&file, "needle", sensitive).unwrap().matches.len(), 1);
        assert_eq!(scan(&file, "NEEDLE", sensitive), None);
        assert_eq!(
            scan(&file, "NEEDLE", ContentOptions::default())
                .unwrap()
                .matches
                .len(),
            2
        );
    }

    #[test]
    fn regex_matches_and_reports_the_pattern() {
        let dir = temp_dir("regex");
        let file = dir.join("a.log");
        fs::write(&file, "id=42\nid=abc\nid=7\n").unwrap();
        let options = ContentOptions {
            regex: true,
            ..ContentOptions::default()
        };
        let found = scan(&file, r"id=\d+", options).unwrap();
        assert_eq!(found.matches.len(), 2);
        assert_eq!(highlighted(&found.matches[0]), "id=42");
        assert_eq!(highlighted(&found.matches[1]), "id=7");
        assert_eq!(found.matches[1].line, 3);
    }

    #[test]
    fn a_bad_pattern_is_explained() {
        let options = ContentOptions {
            regex: true,
            ..ContentOptions::default()
        };
        let error = compile("(unclosed", options).unwrap_err();
        assert!(!error.is_empty());
        assert!(!error.contains('\n'));
    }

    #[test]
    fn binary_large_and_empty_files_are_skipped() {
        let dir = temp_dir("skip");
        let binary = dir.join("bin.dat");
        fs::write(&binary, b"needle\x00needle").unwrap();
        assert_eq!(scan(&binary, "needle", ContentOptions::default()), None);

        let empty = dir.join("empty.txt");
        fs::write(&empty, b"").unwrap();
        assert_eq!(scan(&empty, "needle", ContentOptions::default()), None);

        let large = dir.join("large.txt");
        fs::write(&large, vec![b'n'; 4096]).unwrap();
        let small_budget = ContentOptions {
            max_file_bytes: 1024,
            ..ContentOptions::default()
        };
        assert_eq!(scan(&large, "n", small_budget), None);
    }

    #[test]
    fn utf16_files_are_searched() {
        let dir = temp_dir("utf16");
        let file = dir.join("wide.txt");
        let mut bytes = vec![0xFF, 0xFE];
        for unit in "alpha needle omega".encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        fs::write(&file, bytes).unwrap();
        let found = scan(&file, "needle", ContentOptions::default()).unwrap();
        assert_eq!(highlighted(&found.matches[0]), "needle");
        assert_eq!(found.matches[0].line, 1);
    }

    #[test]
    fn long_lines_keep_the_match_visible() {
        let dir = temp_dir("longline");
        let file = dir.join("a.txt");
        let text = format!("{} needle {}\n", "x".repeat(400), "y".repeat(400));
        fs::write(&file, text).unwrap();
        let found = scan(&file, "needle", ContentOptions::default()).unwrap();
        let m = &found.matches[0];
        assert_eq!(highlighted(m), "needle");
        assert!(m.snippet.starts_with('…'));
        assert!(m.snippet.ends_with('…'));
        assert!(m.snippet.chars().count() < 300);
    }

    #[test]
    fn multibyte_text_keeps_offsets() {
        let dir = temp_dir("unicode");
        let file = dir.join("a.txt");
        fs::write(&file, "αβγıİ needle ünïcode\n").unwrap();
        let found = scan(&file, "needle", ContentOptions::default()).unwrap();
        let m = &found.matches[0];
        assert_eq!(highlighted(m), "needle");
        assert_eq!(m.line, 1);
    }

    #[test]
    fn matches_are_capped_per_file() {
        let dir = temp_dir("cap");
        let file = dir.join("a.txt");
        fs::write(&file, "x\nx\nx\nx\nx\n").unwrap();
        let options = ContentOptions {
            max_matches: 2,
            ..ContentOptions::default()
        };
        let found = scan(&file, "x", options).unwrap();
        assert_eq!(found.matches.len(), 2);
        assert_eq!(found.matches[0].line, 1);
        assert_eq!(found.matches[1].line, 2);
    }

    fn wait(searcher: &ContentSearcher, limit: Duration) -> Vec<ContentFile> {
        let start = Instant::now();
        let mut files = Vec::new();
        while start.elapsed() < limit {
            files.extend(searcher.poll());
            if !searcher.is_running() {
                files.extend(searcher.poll());
                return files;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("content search did not finish in {limit:?}");
    }

    #[test]
    fn a_search_reports_matches_and_progress() {
        let dir = temp_dir("search");
        let hit = dir.join("hit.txt");
        let miss = dir.join("miss.txt");
        fs::write(&hit, "one\nfind me\n").unwrap();
        fs::write(&miss, "nothing here\n").unwrap();
        let mut searcher = ContentSearcher::new(|| {});
        assert!(
            searcher
                .start(
                    vec![miss.clone(), hit.clone()],
                    "find",
                    ContentOptions::default()
                )
                .unwrap()
        );
        let files = wait(&searcher, Duration::from_secs(5));
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, hit);
        assert_eq!(
            searcher.progress(),
            Progress {
                scanned: 2,
                total: 2
            }
        );
        assert_eq!(searcher.matched(), (1, 1));
        assert!(!searcher.is_running());
    }

    #[test]
    fn an_empty_query_cancels() {
        let mut searcher = ContentSearcher::new(|| {});
        assert!(
            !searcher
                .start(vec![PathBuf::from("x")], "  ", ContentOptions::default())
                .unwrap()
        );
        assert!(!searcher.is_running());
        assert_eq!(searcher.progress(), Progress::default());
    }

    #[test]
    fn a_new_search_replaces_the_old_one() {
        let dir = temp_dir("replace");
        let mut paths = Vec::new();
        for n in 0..40 {
            let path = dir.join(format!("file-{n}.txt"));
            fs::write(&path, format!("needle {n}\n")).unwrap();
            paths.push(path);
        }
        let mut searcher = ContentSearcher::new(|| {});
        searcher
            .start(paths.clone(), "needle", ContentOptions::default())
            .unwrap();
        searcher
            .start(paths, "0", ContentOptions::default())
            .unwrap();
        let files = wait(&searcher, Duration::from_secs(5));
        assert!(
            files
                .iter()
                .all(|file| file.matches.iter().all(|m| m.snippet.contains('0')))
        );
        assert!(!searcher.is_running());
    }

    #[test]
    fn the_file_count_is_bounded() {
        let dir = temp_dir("limit");
        let mut paths = Vec::new();
        for n in 0..10 {
            let path = dir.join(format!("file-{n}.txt"));
            fs::write(&path, "needle\n").unwrap();
            paths.push(path);
        }
        let options = ContentOptions {
            max_files: 3,
            ..ContentOptions::default()
        };
        let mut searcher = ContentSearcher::new(|| {});
        searcher.start(paths, "needle", options).unwrap();
        let files = wait(&searcher, Duration::from_secs(5));
        assert_eq!(files.len(), 3);
        assert_eq!(
            searcher.progress(),
            Progress {
                scanned: 3,
                total: 3
            }
        );
    }

    #[test]
    fn the_pool_can_run_another_search_after_one_finishes() {
        let dir = temp_dir("reuse");
        let first = dir.join("first.txt");
        let second = dir.join("second.txt");
        fs::write(&first, "alpha\n").unwrap();
        fs::write(&second, "beta\n").unwrap();
        let mut searcher = ContentSearcher::new(|| {});
        searcher
            .start(vec![first.clone()], "alpha", ContentOptions::default())
            .unwrap();
        assert_eq!(wait(&searcher, Duration::from_secs(5))[0].path, first);
        // After a finished job the workers must wait, not spin, and must pick up the next one.
        searcher
            .start(vec![second.clone()], "beta", ContentOptions::default())
            .unwrap();
        assert_eq!(wait(&searcher, Duration::from_secs(5))[0].path, second);
        assert_eq!(
            searcher.progress(),
            Progress {
                scanned: 1,
                total: 1
            }
        );
    }

    #[test]
    fn dropping_stops_the_workers() {
        let dir = temp_dir("drop");
        let path = dir.join("a.txt");
        fs::write(&path, "needle\n").unwrap();
        {
            let mut searcher = ContentSearcher::new(|| {});
            searcher
                .start(vec![path], "needle", ContentOptions::default())
                .unwrap();
        }
    }

    #[test]
    fn options_are_bounded() {
        let clamped = ContentOptions {
            max_file_bytes: 0,
            max_matches: 0,
            max_files: usize::MAX,
            ..ContentOptions::default()
        }
        .clamped();
        assert!(clamped.max_file_bytes >= 1024);
        assert_eq!(clamped.max_matches, 1);
        assert_eq!(clamped.max_files, FILE_LIMIT);
    }
}

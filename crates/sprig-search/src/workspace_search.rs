//! Workspace search (S-1, S-2, P-6, TDD §8.4).
//!
//! [`search`] finds text in the files of one workspace and gives the
//! results one file at a time, in the order of the file list.
//!
//! - The file list is the [`FileIndex`](sprig_workspace::FileIndex) of the
//!   window: the "shown" files only (TDD §8.1), the same files as Quick
//!   Open. Include and exclude globs filter it ([`SearchQuery`]).
//! - Each file is decoded with [`sprig_document::decode`] and searched with
//!   [`sprig_document::find::Matcher`]: the same text as the editor (BOM
//!   removed, `"\r\n"` as `"\n"`, UTF-16 and F-10 encodings decoded) and the
//!   same matches as the find bar (C-9). Owner decision on #105.
//! - An open tab with unsaved changes is searched from its snapshot
//!   ([`SearchRequest::open_texts`]), not from the disk (#105 Q1).
//! - Worker threads search the files in parallel. One more thread gives the
//!   results out in list order, so the list does not jump (#105 Q3).
//! - Nothing is written: files are only read (F-11).

use std::{
    collections::{BTreeMap, HashMap},
    fs::{self, File},
    io::{self, Read},
    ops::Range,
    panic::{self, AssertUnwindSafe},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
};

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use sprig_document::{
    decode,
    find::{BadPattern, FindQuery, Matcher},
    is_binary,
};

/// Most matches of one search, in all files. Then the search stops and
/// [`SearchSummary::limit_reached`] is set: the panel says that the list is
/// not complete (#105 Q2).
pub const MAX_SEARCH_MATCHES: usize = 20_000;

/// Largest file that is searched, in bytes (20 MB). Larger files are
/// skipped and counted (#105 Q2).
pub const MAX_SEARCH_FILE_BYTES: u64 = 20 * 1024 * 1024;

/// Most characters of the preview text of one line. A longer line is still
/// searched; its preview is cut around its first match (#105 Q2).
pub const MAX_PREVIEW_LINE_CHARS: usize = 300;

/// Characters before the first match that a cut preview keeps, so the user
/// sees some text before the match.
pub const PREVIEW_CHARS_BEFORE_MATCH: usize = 40;

/// Most worker threads of one search. Reading files is mostly I/O, so more
/// threads do not help much, and cores stay free for the UI.
pub const MAX_SEARCH_THREADS: usize = 8;

/// Fewest worker threads: a search with no files or no thread count from
/// the system still needs one worker to end.
const MIN_SEARCH_THREADS: usize = 1;

/// How many files a worker can be ahead of the next file to give out. Keeps
/// the results that wait for a slow file (a large one) small. The matches
/// that wait are limited too (to [`MAX_SEARCH_MATCHES`], `Progress::must_wait`).
const MAX_FILES_AHEAD: usize = 1024;

/// Separates the globs in the include and exclude fields.
const GLOB_SEPARATOR: char = ',';

/// What to find and where (S-2).
///
/// Glob rules of [`SearchQuery::include`] and [`SearchQuery::exclude`] (as
/// VS Code): globs are separated by commas; a comma inside `{}` or `[]`
/// does not separate (`*.{md,txt}`). Paths are relative to the workspace
/// root. A glob with no `/` matches at all depths (`*.md`, `notes`). A glob
/// with a `/` is relative to the root (`docs/*.md`; a leading `/` or `./`
/// is the same). A glob that matches a folder matches all files in it. A
/// glob that ends with `/` matches folders only. `*` does not match `/`;
/// `**` matches any number of folders.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchQuery {
    /// The text and the options. The same rules as the find bar (C-9).
    pub find: FindQuery,
    /// Globs of the files to search. Empty: all files.
    pub include: String,
    /// Globs of the files not to search. Empty: none.
    pub exclude: String,
}

/// A query that cannot run.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SearchError {
    /// The regular expression does not compile.
    #[error(transparent)]
    Pattern(#[from] BadPattern),
    /// A glob of the include or exclude field is not valid.
    #[error("{glob}: {message}")]
    Glob {
        /// The glob as the user typed it.
        glob: String,
        /// Why it is not valid.
        message: String,
    },
}

/// One search: the files and the query.
#[derive(Debug, Clone, Default)]
pub struct SearchRequest {
    /// The workspace root.
    pub root: PathBuf,
    /// The files to search, relative to `root`, in the order of the results:
    /// the [`FileIndex`](sprig_workspace::FileIndex) of the window.
    pub files: Arc<Vec<PathBuf>>,
    /// The text of open tabs with unsaved changes, by path relative to
    /// `root`. Such a file is searched from this text, not from the disk.
    /// The text has `"\n"` line endings (a document snapshot, TDD §5.1).
    pub open_texts: HashMap<PathBuf, Arc<str>>,
    /// What to find.
    pub query: SearchQuery,
}

/// The matches in one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileMatches {
    /// The path relative to the workspace root.
    pub path: PathBuf,
    /// The lines with a match, in order. Never empty.
    pub lines: Vec<LineMatch>,
}

impl FileMatches {
    /// The number of matches in the file.
    pub fn match_count(&self) -> usize {
        self.lines.iter().map(|line| line.ranges.len()).sum()
    }
}

/// A line with one or more matches.
///
/// Positions are UTF-8 byte offsets in the document text, the text that the
/// editor shows: no BOM, `"\n"` line endings (TDD §5.3). They are not file
/// offsets. To select a match, open at a match (M2-03) adds the offset of
/// the line start to a range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineMatch {
    /// The line number, from 1.
    pub number: usize,
    /// The preview text: the line without its line ending, cut to
    /// [`MAX_PREVIEW_LINE_CHARS`] around the first match if it is longer.
    pub text: String,
    /// Byte offset of `text` in the line. Not 0: the start of the line is
    /// cut.
    pub text_start: usize,
    /// The end of the line is cut.
    pub cut_end: bool,
    /// The matches, as byte offsets from the line start. A match that goes
    /// on to the next lines (a regex with `\n`) is in the line where it
    /// starts, and its end is after the line end.
    pub ranges: Vec<Range<usize>>,
}

impl LineMatch {
    /// The parts of the matches that are in [`LineMatch::text`], as byte
    /// offsets in `text`: for the highlight in the panel.
    pub fn text_ranges(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        let end = self.text_start + self.text.len();
        self.ranges.iter().filter_map(move |range| {
            let start = range.start.clamp(self.text_start, end);
            let stop = range.end.clamp(self.text_start, end);
            (start < stop).then(|| start - self.text_start..stop - self.text_start)
        })
    }
}

/// The counts at the end of a search.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SearchSummary {
    /// Files after the globs, skipped and unreadable files included.
    pub files_searched: usize,
    /// Files with a match.
    pub files_with_matches: usize,
    /// Matches in all files.
    pub matches: usize,
    /// Files skipped as binary (a NUL byte, F-3).
    pub skipped_binary: usize,
    /// Files skipped as larger than [`MAX_SEARCH_FILE_BYTES`].
    pub skipped_large: usize,
    /// Files that could not be read (for example removed after the index
    /// was made).
    pub unreadable: usize,
    /// The search stopped at [`MAX_SEARCH_MATCHES`]: the list is not
    /// complete.
    pub limit_reached: bool,
}

/// Why a file was not searched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SkipReason {
    /// Binary (a NUL byte, F-3).
    Binary,
    /// Larger than [`MAX_SEARCH_FILE_BYTES`].
    TooLarge,
    /// Not readable (for example removed after the index was made).
    Unreadable,
}

/// What a search gives out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchEvent {
    /// The matches of one file. Files come in the order of
    /// [`SearchRequest::files`].
    File(FileMatches),
    /// A file that was not searched, in the same order as `File`. Its
    /// count is also in the [`SearchSummary`]. The Search panel keeps the
    /// counts per file, so an update of changed files can correct them.
    Skipped {
        /// The path relative to the workspace root.
        path: PathBuf,
        /// Why the file was not searched.
        reason: SkipReason,
    },
    /// The search is at its end (also at the match limit). The last event.
    /// Not sent after [`SearchHandle::stop`].
    Done(SearchSummary),
}

/// Start a search. `sink` gets the results on a search thread, one call at
/// a time, as [`SearchEvent`]s. A bad regex or glob gives an error, and no
/// search starts. An empty query finds nothing (`Done` at once).
///
/// The search stops when the handle is dropped: keep it for as long as the
/// results are wanted.
pub fn search<F>(request: SearchRequest, sink: F) -> Result<SearchHandle, SearchError>
where
    F: FnMut(SearchEvent) + Send + 'static,
{
    let SearchRequest {
        root,
        files,
        open_texts,
        query,
    } = request;
    let filter = PathFilter::new(&query.include, &query.exclude)?;
    let matcher = Matcher::new(&query.find)?;
    let files = if matcher.is_some() {
        files
    } else {
        Arc::default()
    };
    let control = Arc::new(Control {
        cancelled: AtomicBool::new(false),
        stop: AtomicBool::new(false),
        progress: Mutex::new(Progress::default()),
        progress_changed: Condvar::new(),
        sink: Mutex::new(Box::new(sink)),
    });
    let work = Arc::new(Work {
        root,
        files,
        open_texts,
        matcher,
        filter,
        next: AtomicUsize::new(0),
    });
    let workers = thread::available_parallelism()
        .map_or(MIN_SEARCH_THREADS, |count| count.get())
        .min(MAX_SEARCH_THREADS)
        .min(work.files.len())
        .max(MIN_SEARCH_THREADS);
    let (sender, receiver) = mpsc::channel();
    let mut threads = Vec::with_capacity(workers + 1);
    for _ in 0..workers {
        let (work, control, sender) = (work.clone(), control.clone(), sender.clone());
        threads.push(thread::spawn(move || worker(&work, &control, &sender)));
    }
    drop(sender);
    let emitter_control = control.clone();
    let files = work.files.clone();
    threads.push(thread::spawn(move || {
        emitter(&emitter_control, &files, &receiver);
    }));
    Ok(SearchHandle { control, threads })
}

/// A running search. Dropping it stops the search.
pub struct SearchHandle {
    control: Arc<Control>,
    threads: Vec<JoinHandle<()>>,
}

impl SearchHandle {
    /// Stop the search. When this returns, the sink is not called again,
    /// and the threads end soon. Do not call it from inside the sink: it
    /// waits for the sink call to end.
    pub fn stop(&self) {
        self.control.cancelled.store(true, Ordering::SeqCst);
        self.control.halt();
        // Wait for a sink call that runs now.
        drop(lock(&self.control.sink));
    }

    /// Wait for all threads of the search to end.
    pub fn wait(mut self) {
        for thread in self.threads.drain(..) {
            // A panic in a search thread is a bug; the search just ends.
            let _ = thread.join();
        }
    }
}

impl Drop for SearchHandle {
    fn drop(&mut self) {
        if !self.threads.is_empty() {
            self.stop();
        }
    }
}

impl std::fmt::Debug for SearchHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SearchHandle").finish_non_exhaustive()
    }
}

type Sink = Box<dyn FnMut(SearchEvent) + Send>;

/// State that the handle, the workers and the emitter share.
struct Control {
    /// The user stopped the search: give out nothing more.
    cancelled: AtomicBool,
    /// The workers must stop (cancelled, or the match limit).
    stop: AtomicBool,
    progress: Mutex<Progress>,
    progress_changed: Condvar,
    sink: Mutex<Sink>,
}

/// How far the emitter is. Workers wait on it, so the results that wait in
/// the emitter stay small.
#[derive(Debug, Default)]
struct Progress {
    /// The files that the emitter has taken (the index of the next one).
    files: usize,
    /// The matches that the emitter has given out.
    matches: usize,
    /// The matches of the files that wait in the emitter.
    waiting_matches: usize,
}

impl Progress {
    /// A worker must wait before it searches the file at `index`. The next
    /// file of the emitter never waits, so the search always goes on.
    fn must_wait(&self, index: usize) -> bool {
        index >= self.files + MAX_FILES_AHEAD
            || (index > self.files && self.waiting_matches >= MAX_SEARCH_MATCHES)
    }
}

impl Control {
    fn halt(&self) {
        self.stop.store(true, Ordering::SeqCst);
        let _progress = lock(&self.progress);
        self.progress_changed.notify_all();
    }

    /// Give `event` to the sink, if the search is not cancelled.
    fn emit(&self, event: SearchEvent) {
        let mut sink = lock(&self.sink);
        if !self.cancelled.load(Ordering::SeqCst) {
            sink(event);
        }
    }
}

/// A poisoned lock still holds valid data here (counters, the sink).
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The search input that the workers share.
struct Work {
    root: PathBuf,
    files: Arc<Vec<PathBuf>>,
    open_texts: HashMap<PathBuf, Arc<str>>,
    matcher: Option<Matcher>,
    filter: PathFilter,
    /// The next file to take.
    next: AtomicUsize,
}

/// What a worker found in one file.
enum Outcome {
    /// Left out by the globs.
    Filtered,
    NoMatch,
    Found(FileMatches),
    Binary,
    TooLarge,
    Unreadable,
}

fn worker(work: &Work, control: &Control, sender: &mpsc::Sender<(usize, Outcome)>) {
    while !control.stop.load(Ordering::SeqCst) {
        let index = work.next.fetch_add(1, Ordering::SeqCst);
        let Some(path) = work.files.get(index) else {
            return;
        };
        // The matches that this file can add before the limit, plus one, so
        // the emitter can tell "exactly at the limit" from "over the limit".
        // All matches given out are in files before this one.
        let room = {
            let mut progress = lock(&control.progress);
            while progress.must_wait(index) && !control.stop.load(Ordering::SeqCst) {
                progress = control
                    .progress_changed
                    .wait(progress)
                    .unwrap_or_else(PoisonError::into_inner);
            }
            MAX_SEARCH_MATCHES + 1 - progress.matches
        };
        if control.stop.load(Ordering::SeqCst) {
            return;
        }
        // A panic (a bug) must not leave a gap in the order: then all later
        // files would be lost. The file counts as unreadable.
        let outcome = panic::catch_unwind(AssertUnwindSafe(|| search_file(work, path, room)))
            .unwrap_or(Outcome::Unreadable);
        if let Outcome::Found(found) = &outcome {
            lock(&control.progress).waiting_matches += found.match_count();
        }
        if sender.send((index, outcome)).is_err() {
            return;
        }
    }
}

/// Give out the outcomes in list order, count them, and stop at the match
/// limit.
fn emitter(control: &Control, files: &[PathBuf], receiver: &mpsc::Receiver<(usize, Outcome)>) {
    let mut waiting = BTreeMap::new();
    let mut next = 0;
    let mut summary = SearchSummary::default();
    'receive: for (index, outcome) in receiver {
        waiting.insert(index, outcome);
        while let Some(outcome) = waiting.remove(&next) {
            let index = next;
            next += 1;
            if control.cancelled.load(Ordering::SeqCst) {
                return;
            }
            let waited = match &outcome {
                Outcome::Found(found) => found.match_count(),
                _ => 0,
            };
            if !matches!(outcome, Outcome::Filtered) {
                summary.files_searched += 1;
            }
            match outcome {
                Outcome::Filtered | Outcome::NoMatch => {}
                Outcome::Found(mut found) => {
                    let room = MAX_SEARCH_MATCHES - summary.matches;
                    if found.match_count() > room {
                        truncate(&mut found, room);
                        summary.limit_reached = true;
                    }
                    if !found.lines.is_empty() {
                        summary.files_with_matches += 1;
                        summary.matches += found.match_count();
                        control.emit(SearchEvent::File(found));
                    }
                }
                Outcome::Binary | Outcome::TooLarge | Outcome::Unreadable => {
                    let reason = match outcome {
                        Outcome::Binary => {
                            summary.skipped_binary += 1;
                            SkipReason::Binary
                        }
                        Outcome::TooLarge => {
                            summary.skipped_large += 1;
                            SkipReason::TooLarge
                        }
                        _ => {
                            summary.unreadable += 1;
                            SkipReason::Unreadable
                        }
                    };
                    control.emit(SearchEvent::Skipped {
                        path: files[index].clone(),
                        reason,
                    });
                }
            }
            {
                let mut progress = lock(&control.progress);
                progress.files = next;
                progress.matches = summary.matches;
                progress.waiting_matches -= waited;
                control.progress_changed.notify_all();
            }
            if summary.limit_reached {
                control.halt();
                break 'receive;
            }
        }
    }
    control.emit(SearchEvent::Done(summary));
}

/// Keep the first `count` matches of `found`.
fn truncate(found: &mut FileMatches, mut count: usize) {
    found.lines.retain_mut(|line| {
        line.ranges.truncate(count);
        count -= line.ranges.len();
        !line.ranges.is_empty()
    });
}

/// Search one file for at most `max_matches` matches.
fn search_file(work: &Work, path: &Path, max_matches: usize) -> Outcome {
    if !work.filter.allows(path) {
        return Outcome::Filtered;
    }
    let Some(matcher) = &work.matcher else {
        return Outcome::NoMatch;
    };
    let decoded;
    let text: &str = match work.open_texts.get(path) {
        Some(text) if text.len() as u64 > MAX_SEARCH_FILE_BYTES => return Outcome::TooLarge,
        Some(text) => text,
        None => {
            let full = work.root.join(path);
            // `stat` first, so a large file is not read at all.
            match fs::metadata(&full) {
                Ok(meta) if meta.len() > MAX_SEARCH_FILE_BYTES => return Outcome::TooLarge,
                Ok(_) => {}
                Err(_) => return Outcome::Unreadable,
            }
            // The file can grow after the `stat`.
            let bytes = match read_at_most(&full, MAX_SEARCH_FILE_BYTES) {
                Ok(Some(bytes)) => bytes,
                Ok(None) => return Outcome::TooLarge,
                Err(_) => return Outcome::Unreadable,
            };
            if is_binary(&bytes) {
                return Outcome::Binary;
            }
            decoded = decode(&bytes).text;
            &decoded
        }
    };
    let lines = line_matches(text, matcher.find_iter(text).take(max_matches));
    if lines.is_empty() {
        Outcome::NoMatch
    } else {
        Outcome::Found(FileMatches {
            path: path.to_path_buf(),
            lines,
        })
    }
}

/// The bytes of the file at `path`, or `None` if it has more than `limit`
/// bytes.
fn read_at_most(path: &Path, limit: u64) -> io::Result<Option<Vec<u8>>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)?;
    Ok((bytes.len() as u64 <= limit).then_some(bytes))
}

/// Group `matches` (byte ranges in `text`, in order) by line.
fn line_matches(text: &str, matches: impl Iterator<Item = Range<usize>>) -> Vec<LineMatch> {
    let mut lines: Vec<LineMatch> = Vec::new();
    let mut number = 1;
    let mut line_start = 0;
    // The text up to here is counted in `number`.
    let mut counted = 0;
    for range in matches {
        for (at, _) in text[counted..range.start].match_indices('\n') {
            number += 1;
            line_start = counted + at + 1;
        }
        counted = range.start;
        let relative = range.start - line_start..range.end - line_start;
        match lines.last_mut() {
            Some(line) if line.number == number => line.ranges.push(relative),
            _ => {
                let line_end = text[line_start..]
                    .find('\n')
                    .map_or(text.len(), |at| line_start + at);
                lines.push(preview(number, &text[line_start..line_end], relative));
            }
        }
    }
    lines
}

/// The [`LineMatch`] of `line` with its first match `first`.
fn preview(number: usize, line: &str, first: Range<usize>) -> LineMatch {
    let (text_start, text_end) =
        if line.len() <= MAX_PREVIEW_LINE_CHARS || line.chars().count() <= MAX_PREVIEW_LINE_CHARS {
            (0, line.len())
        } else {
            let match_start = first.start.min(line.len());
            let start = line[..match_start]
                .char_indices()
                .rev()
                .take(PREVIEW_CHARS_BEFORE_MATCH)
                .last()
                .map_or(match_start, |(at, _)| at);
            let end = line[start..]
                .char_indices()
                .nth(MAX_PREVIEW_LINE_CHARS)
                .map_or(line.len(), |(at, _)| start + at);
            (start, end)
        };
    LineMatch {
        number,
        text: line[text_start..text_end].to_string(),
        text_start,
        cut_end: text_end < line.len(),
        ranges: vec![first],
    }
}

/// The include and exclude globs.
#[derive(Debug, Default)]
struct PathFilter {
    include: Option<GlobSet>,
    exclude: Option<GlobSet>,
}

impl PathFilter {
    fn new(include: &str, exclude: &str) -> Result<Self, SearchError> {
        Ok(Self {
            include: glob_set(include)?,
            exclude: glob_set(exclude)?,
        })
    }

    fn allows(&self, path: &Path) -> bool {
        self.include.as_ref().is_none_or(|set| set.is_match(path))
            && !self.exclude.as_ref().is_some_and(|set| set.is_match(path))
    }
}

/// The globs of one field, or `None` for an empty field.
fn glob_set(field: &str) -> Result<Option<GlobSet>, SearchError> {
    let mut builder = GlobSetBuilder::new();
    let mut any = false;
    for glob in split_globs(field).into_iter().map(str::trim) {
        for pattern in patterns(glob) {
            let built = GlobBuilder::new(&pattern)
                .literal_separator(true)
                .build()
                .map_err(|error| SearchError::Glob {
                    glob: glob.to_string(),
                    message: error.kind().to_string(),
                })?;
            builder.add(built);
            any = true;
        }
    }
    if !any {
        return Ok(None);
    }
    builder
        .build()
        .map(Some)
        .map_err(|error| SearchError::Glob {
            glob: field.trim().to_string(),
            message: error.kind().to_string(),
        })
}

/// The globs of one field: split at each [`GLOB_SEPARATOR`] that is not
/// inside `{}` or `[]` and not escaped with a backslash.
fn split_globs(field: &str) -> Vec<&str> {
    let mut globs = Vec::new();
    let mut start = 0;
    let mut braces = 0usize;
    let mut in_class = false;
    let mut escaped = false;
    for (at, c) in field.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' => escaped = true,
            '[' if !in_class => in_class = true,
            ']' if in_class => in_class = false,
            '{' if !in_class => braces += 1,
            '}' if !in_class => braces = braces.saturating_sub(1),
            GLOB_SEPARATOR if !in_class && braces == 0 => {
                globs.push(&field[start..at]);
                start = at + c.len_utf8();
            }
            _ => {}
        }
    }
    globs.push(&field[start..]);
    globs
}

/// The `globset` patterns of one glob of the user (rules on
/// [`SearchQuery::include`]).
fn patterns(glob: &str) -> Vec<String> {
    let glob = glob.strip_prefix("./").unwrap_or(glob);
    let folder_only = glob.ends_with('/');
    let glob = glob.trim_end_matches('/');
    let (anchored, glob) = match glob.strip_prefix('/') {
        Some(rest) => (true, rest),
        None => (glob.contains('/'), glob),
    };
    if glob.is_empty() {
        return Vec::new();
    }
    let base = if anchored {
        glob.to_string()
    } else {
        format!("**/{glob}")
    };
    let contents = format!("{base}/**");
    if folder_only {
        vec![contents]
    } else {
        vec![base, contents]
    }
}

#[cfg(test)]
mod tests;

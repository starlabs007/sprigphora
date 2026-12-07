//! Images of the preview (M-5, TDD §9.1, issue #59).
//!
//! [`ImageStore`] loads local and remote images on the gpui background
//! executor, with the limits of `sprig-images`: read or fetch, then decode.
//!
//! - At most [`MAX_CONCURRENT_LOADS`] loads run at the same time; the
//!   others wait in a queue. A network wait blocks one background thread,
//!   so this also keeps threads free for the parse and the code colors.
//! - One load per image: a view that asks for an image that is loading
//!   waits for the same load.
//! - Decoded images stay in a memory cache with a byte limit; the image
//!   used least recently goes first. There is no disk cache (#59 Q3).
//! - A failed load is not tried again until a view [`forget`]s it, which
//!   the preview does when it gets its document again from disk.
//! - A preview [`release`]s the images that it showed when it gets a new
//!   document or closes; a GPU texture is freed when no view and not the
//!   cache holds its image.
//! - While `preview.block_remote_images` is on, a remote load in the queue
//!   does not start ([`set_remote_blocked`]). Up to
//!   [`MAX_CONCURRENT_LOADS`] loads that run already can still end.
//!
//! The store never writes to disk (F-11).

use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
    sync::Arc,
};

use gpui::{App, Global, RenderImage, WeakEntity};
use sprig_images::{DecodeLimits, FetchConfig, Fetcher};

use crate::{PreviewView, settings::SettingsStore, strings};

/// Most image loads at the same time (#59). A document with very many
/// images does not open very many connections.
pub const MAX_CONCURRENT_LOADS: usize = 4;

/// Most bytes of decoded images in the memory cache: 100 MB (#59 Q2).
/// An image that a preview shows stays in memory while it shows, also
/// when the cache lets it go.
pub const MAX_CACHE_BYTES: u64 = 100 * 1024 * 1024;

/// Most failed loads that the store remembers. When it has more, it
/// forgets them all; then each one is tried once more.
pub const MAX_FAILED_ENTRIES: usize = 4096;

/// An image that the preview shows.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ImageKey {
    /// A local file.
    Local(PathBuf),
    /// An `http` or `https` URL.
    Remote(String),
}

/// What the store has for an image.
#[derive(Clone)]
pub enum ImageState {
    /// The load is not done yet.
    Loading,
    /// The decoded image.
    Ready(Arc<RenderImage>),
    /// The load failed; the preview shows the placeholder.
    Failed,
}

/// The view and its list item to update when an image is ready.
pub type Waiter = (WeakEntity<PreviewView>, usize);

struct Entry {
    state: ImageState,
    /// Decoded bytes (0 until ready).
    bytes: u64,
    /// When the image was last asked for (a counter).
    last_used: u64,
    waiters: Vec<Waiter>,
}

/// The images of all previews (a gpui global).
pub struct ImageStore {
    entries: HashMap<ImageKey, Entry>,
    /// Decoded bytes of the ready entries.
    total_bytes: u64,
    failed: usize,
    clock: u64,
    fetcher: Fetcher,
    /// Loads that wait for a free place.
    queue: VecDeque<ImageKey>,
    /// Loads that run now.
    running: usize,
    /// `preview.block_remote_images`: remote loads do not start.
    remote_blocked: bool,
    /// GPU textures freed so far (for tests and logs).
    dropped_textures: u64,
}

impl Global for ImageStore {}

impl Default for ImageStore {
    fn default() -> Self {
        Self::new(FetchConfig::new(user_agent()))
    }
}

impl ImageStore {
    /// A store whose remote loads use `config`.
    pub fn new(config: FetchConfig) -> Self {
        Self {
            entries: HashMap::new(),
            total_bytes: 0,
            failed: 0,
            clock: 0,
            fetcher: Fetcher::new(config),
            queue: VecDeque::new(),
            running: 0,
            remote_blocked: false,
            dropped_textures: 0,
        }
    }

    /// Decoded bytes in the memory cache.
    pub fn cached_bytes(&self) -> u64 {
        self.total_bytes
    }

    /// GPU textures that the store freed so far.
    pub fn dropped_textures(&self) -> u64 {
        self.dropped_textures
    }
}

/// The store, made on first use with the block setting of the settings.
fn store(cx: &mut App) -> &mut ImageStore {
    if !cx.has_global::<ImageStore>() {
        let blocked = cx
            .try_global::<SettingsStore>()
            .is_some_and(|settings| settings.settings().preview.block_remote_images);
        cx.set_global(ImageStore {
            remote_blocked: blocked,
            ..ImageStore::default()
        });
    }
    cx.global_mut::<ImageStore>()
}

/// Turn the block of remote loads on or off (`preview.block_remote_images`;
/// the settings call it when they change). On: the remote loads in the
/// queue are dropped, so they make no request. A view asks for them again
/// when the block is off.
pub fn set_remote_blocked(blocked: bool, cx: &mut App) {
    let store = store(cx);
    store.remote_blocked = blocked;
    if !blocked {
        return;
    }
    let dropped: Vec<ImageKey> = store
        .queue
        .iter()
        .filter(|key| matches!(key, ImageKey::Remote(_)))
        .cloned()
        .collect();
    store
        .queue
        .retain(|key| !matches!(key, ImageKey::Remote(_)));
    for key in dropped {
        store.entries.remove(&key);
    }
}

/// The `User-Agent` of remote loads: the app name and version only (#59).
pub fn user_agent() -> String {
    format!("{}/{}", strings::APP_NAME, env!("CARGO_PKG_VERSION"))
}

/// The state of `key`. If the store does not have it yet, the load starts,
/// and `waiter` is told when it is done.
pub fn image(key: &ImageKey, waiter: Waiter, cx: &mut App) -> ImageState {
    let store = store(cx);
    store.clock += 1;
    let now = store.clock;
    if let Some(entry) = store.entries.get_mut(key) {
        entry.last_used = now;
        if matches!(entry.state, ImageState::Loading)
            && !entry
                .waiters
                .iter()
                .any(|(view, ix)| *ix == waiter.1 && view == &waiter.0)
        {
            entry.waiters.push(waiter);
        }
        return entry.state.clone();
    }
    store.entries.insert(
        key.clone(),
        Entry {
            state: ImageState::Loading,
            bytes: 0,
            last_used: now,
            waiters: vec![waiter],
        },
    );
    store.queue.push_back(key.clone());
    start_loads(cx);
    ImageState::Loading
}

/// Start loads from the queue while fewer than [`MAX_CONCURRENT_LOADS`]
/// run.
fn start_loads(cx: &mut App) {
    loop {
        let store = cx.global_mut::<ImageStore>();
        if store.running >= MAX_CONCURRENT_LOADS {
            return;
        }
        let Some(key) = store.queue.pop_front() else {
            return;
        };
        if store.remote_blocked && matches!(key, ImageKey::Remote(_)) {
            store.entries.remove(&key);
            continue;
        }
        store.running += 1;
        let fetcher = store.fetcher.clone();
        let work = cx.background_executor().spawn({
            let key = key.clone();
            async move { load(&key, &fetcher) }
        });
        cx.spawn(async move |cx| {
            let result = work.await;
            cx.update(|cx| {
                cx.global_mut::<ImageStore>().running -= 1;
                finish(key, result, cx);
                start_loads(cx);
            });
        })
        .detach();
    }
}

/// The view that showed `images` does not show them any more: free the
/// GPU texture of each one that no other view and not the cache holds.
pub fn release(images: impl IntoIterator<Item = Arc<RenderImage>>, cx: &mut App) {
    let images: Vec<_> = images.into_iter().collect();
    if !images.is_empty() {
        drop_unused_textures(images, cx);
    }
}

/// Forget the failed loads of `keys`, and their local images (the file can
/// be new on disk), so they load again. Loads that run and remote images
/// that are ready stay.
pub fn forget<'a>(keys: impl IntoIterator<Item = &'a ImageKey>, cx: &mut App) {
    let Some(store) = cx.try_global::<ImageStore>() else {
        return;
    };
    let gone: Vec<ImageKey> = keys
        .into_iter()
        .filter(|key| {
            store
                .entries
                .get(*key)
                .is_some_and(|entry| match entry.state {
                    ImageState::Failed => true,
                    ImageState::Ready(_) => matches!(key, ImageKey::Local(_)),
                    ImageState::Loading => false,
                })
        })
        .cloned()
        .collect();
    let store = cx.global_mut::<ImageStore>();
    let mut removed = Vec::new();
    for key in gone {
        if let Some(entry) = store.entries.remove(&key) {
            store.total_bytes -= entry.bytes;
            match entry.state {
                ImageState::Failed => store.failed -= 1,
                ImageState::Ready(image) => removed.push(image),
                ImageState::Loading => {}
            }
        }
    }
    drop_unused_textures(removed, cx);
}

/// Free the GPU texture of each of `images` that nothing else holds: the
/// `Arc` given here is the last one.
fn drop_unused_textures(images: Vec<Arc<RenderImage>>, cx: &mut App) {
    for image in images {
        if Arc::strong_count(&image) == 1 {
            cx.drop_image(image, None);
            store(cx).dropped_textures += 1;
        }
    }
}

fn finish(key: ImageKey, result: Result<Arc<RenderImage>, String>, cx: &mut App) {
    let store = cx.global_mut::<ImageStore>();
    // `forget` keeps loading entries, so the entry is still there.
    let Some(entry) = store.entries.get_mut(&key) else {
        return;
    };
    match result {
        Ok(image) => {
            entry.bytes = image_bytes(&image);
            entry.state = ImageState::Ready(image);
            store.total_bytes += entry.bytes;
        }
        Err(err) => {
            tracing::info!("image not loaded: {key:?}: {err}");
            entry.state = ImageState::Failed;
            store.failed += 1;
        }
    }
    let waiters = std::mem::take(&mut entry.waiters);
    let evicted = evict(store, &key);
    if store.failed > MAX_FAILED_ENTRIES {
        store
            .entries
            .retain(|_, entry| !matches!(entry.state, ImageState::Failed));
        store.failed = 0;
    }
    drop_unused_textures(evicted, cx);
    for (view, ix) in waiters {
        view.update(cx, |view, cx| view.image_ready(ix, cx)).ok();
    }
}

/// Remove the ready images used least recently until the cache is in its
/// byte limit. `keep` (the image just loaded) stays, also if it alone is
/// larger than the limit.
fn evict(store: &mut ImageStore, keep: &ImageKey) -> Vec<Arc<RenderImage>> {
    let mut evicted = Vec::new();
    while store.total_bytes > MAX_CACHE_BYTES {
        let oldest = store
            .entries
            .iter()
            .filter(|(key, entry)| *key != keep && matches!(entry.state, ImageState::Ready(_)))
            .min_by_key(|(_, entry)| entry.last_used)
            .map(|(key, _)| key.clone());
        let Some(oldest) = oldest else {
            break;
        };
        if let Some(entry) = store.entries.remove(&oldest) {
            store.total_bytes -= entry.bytes;
            if let ImageState::Ready(image) = entry.state {
                evicted.push(image);
            }
        }
    }
    evicted
}

/// Decoded bytes of all frames of `image`.
fn image_bytes(image: &RenderImage) -> u64 {
    (0..image.frame_count())
        .filter_map(|ix| image.as_bytes(ix))
        .map(|bytes| bytes.len() as u64)
        .sum()
}

/// Read or fetch, then decode. Blocks: runs on the background executor.
fn load(key: &ImageKey, fetcher: &Fetcher) -> Result<Arc<RenderImage>, String> {
    let max_bytes = fetcher.config().max_bytes;
    let bytes = match key {
        ImageKey::Local(path) => sprig_images::read_local(path, max_bytes),
        ImageKey::Remote(url) => fetcher.fetch(url),
    }
    .map_err(|err| err.to_string())?;
    let limits = match key {
        ImageKey::Local(_) => DecodeLimits {
            formats: sprig_images::LOCAL_FORMATS,
            ..DecodeLimits::default()
        },
        ImageKey::Remote(_) => DecodeLimits::default(),
    };
    let frames = sprig_images::decode(&bytes, &limits).map_err(|err| err.to_string())?;
    Ok(Arc::new(RenderImage::new(frames)))
}

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use anyhow::{Result, anyhow};
use sevenz_rust2::{BlockDecoder, Password};

use super::cache::PageCache;
use crate::settings::{ARCHIVE_CACHE_BYTES, MAX_PAGE_BYTES, PAGE_PREALLOC_BYTES, PRELOAD_FORWARD};

/// Largest read asked of the decoder at once, which bounds how long stopping it takes.
const READ_CHUNK_BYTES: usize = 64 * 1024;

/// The pages of a solid 7z archive. A block can only be decompressed from its start, so a
/// background thread works through it and hands over each page as soon as it is ready. It
/// reads ahead while the cache has room, then pauses where it is until a later page is asked for.
pub(super) struct SolidPages {
    archive: Arc<sevenz_rust2::Archive>,
    /// Page for each archive file index, for image entries only.
    pages: Arc<HashMap<usize, usize>>,
    source: File,
    shared: Arc<Shared>,
    /// The latest decoding thread, which may have finished its block.
    stream: Option<Stream>,
}

impl SolidPages {
    pub(super) fn new(
        archive: sevenz_rust2::Archive,
        pages: HashMap<usize, usize>,
        source: File,
    ) -> Self {
        let shared = Shared {
            state: Mutex::new(State {
                cache: PageCache::new(ARCHIVE_CACHE_BYTES),
                wanted: None,
                next_file: 0,
                running: false,
                error: None,
            }),
            changed: Condvar::new(),
            stop: AtomicBool::new(false),
        };

        Self {
            archive: Arc::new(archive),
            pages: Arc::new(pages),
            source,
            shared: Arc::new(shared),
            stream: None,
        }
    }

    /// Returns page `index`, stored at `file_index`, waiting for it to be decompressed.
    pub(super) fn page_bytes(&mut self, index: usize, file_index: usize) -> Result<Arc<Vec<u8>>> {
        let shared = Arc::clone(&self.shared);
        let mut state = shared.lock();

        if let Some(bytes) = state.cache.get(index) {
            return Ok(bytes);
        }

        let block = self.archive.stream_map.file_block_index[file_index]
            .ok_or_else(|| anyhow!("Page {index} has no associated data block"))?;
        state.wanted = Some(index);

        // A stream only moves forward, so a page it has passed needs a new one.
        let reachable = self
            .stream
            .as_ref()
            .is_some_and(|stream| stream.block == block)
            && state.running
            && state.next_file <= file_index;

        if reachable {
            shared.changed.notify_all();
        } else {
            drop(state);
            self.start(block)?;
            state = shared.lock();
        }

        while state.running && !state.cache.contains(index) {
            state = shared.wait(state);
        }

        state.cache.get(index).ok_or_else(|| match &state.error {
            Some(error) => anyhow!("{error}"),
            None => anyhow!("Page {index} not found in archive"),
        })
    }

    /// Replaces the stream with one at the start of `block`.
    fn start(&mut self, block: usize) -> Result<()> {
        self.stop();

        let source = BufReader::new(self.source.try_clone()?);

        {
            let mut state = self.shared.lock();
            state.next_file = self.archive.stream_map.block_first_file_index[block];
            state.running = true;
            state.error = None;
        }

        self.shared.stop.store(false, Ordering::Relaxed);

        let shared = Arc::clone(&self.shared);
        let archive = Arc::clone(&self.archive);
        let pages = Arc::clone(&self.pages);
        let thread = std::thread::spawn(move || {
            let _running = Running(&shared);

            if let Err(error) = decode_block(&shared, &archive, &pages, block, source) {
                shared.lock().error = Some(format!("Failed to decompress 7z block: {error}"));
            }
        });

        self.stream = Some(Stream { block, thread });

        Ok(())
    }

    /// Ends the decoding thread and waits for it, so its file handle is closed.
    fn stop(&mut self) {
        let Some(stream) = self.stream.take() else {
            return;
        };

        {
            // Set under the lock, so the thread cannot miss it on its way to waiting.
            let _state = self.shared.lock();
            self.shared.stop.store(true, Ordering::Relaxed);
        }

        self.shared.changed.notify_all();

        // A panic has already been recorded as the stream's error.
        let _ = stream.thread.join();
    }
}

impl Drop for SolidPages {
    fn drop(&mut self) {
        self.stop();
    }
}

struct Stream {
    block: usize,
    thread: JoinHandle<()>,
}

struct Shared {
    state: Mutex<State>,
    /// Signalled when a page is asked for, an entry is finished or the thread ends.
    changed: Condvar,
    stop: AtomicBool,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        self.changed
            .wait(state)
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Decides what to do with the next entry, pausing while no page is being waited for and
    /// the cache has no room for more.
    fn next_step(&self, page: Option<usize>, size: u64) -> Step {
        let mut state = self.lock();

        loop {
            if self.stop.load(Ordering::Relaxed) {
                return Step::Stop;
            }

            let waiting = state
                .wanted
                .is_some_and(|wanted| !state.cache.contains(wanted));
            let has_room = state.cache.has_room(size);

            if !waiting && !has_room {
                state = self.wait(state);

                continue;
            }

            // Pages close to the wanted one are likely to be asked for next, so they are
            // kept even if that pushes out others.
            let keep = page.filter(|&page| {
                !state.cache.contains(page)
                    && size <= MAX_PAGE_BYTES
                    && (has_room || state.is_near_wanted(page))
            });

            return keep.map_or(Step::Drain, Step::Keep);
        }
    }

    fn finish_entry(&self, next_file: usize, kept: Option<(usize, Vec<u8>)>) {
        let mut state = self.lock();

        if let Some((page, data)) = kept {
            let near = state.is_near_wanted(page);
            state.cache.insert(page, Arc::new(data), near);
        }

        state.next_file = next_file;
        drop(state);
        self.changed.notify_all();
    }
}

struct State {
    /// Decompressed bytes of recently used pages, kept under a size budget.
    cache: PageCache,
    /// The page most recently asked for that was not cached.
    wanted: Option<usize>,
    /// Archive file index of the first entry the thread has not finished with.
    next_file: usize,
    running: bool,
    /// Why the thread ended early.
    error: Option<String>,
}

impl State {
    fn is_near_wanted(&self, page: usize) -> bool {
        self.wanted
            .is_some_and(|wanted| page.abs_diff(wanted) <= PRELOAD_FORWARD)
    }
}

enum Step {
    Keep(usize),
    /// The entry is not wanted, but still has to be decompressed to get past it.
    Drain,
    Stop,
}

/// Marks the stream as over however the thread ends, so nothing waits for it forever.
struct Running<'a>(&'a Shared);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        let mut state = self.0.lock();
        state.running = false;

        if std::thread::panicking() {
            state.error = Some("The 7z decoder stopped unexpectedly".to_owned());
        }

        drop(state);
        self.0.changed.notify_all();
    }
}

/// Keeps each read short and fails it once the thread is told to stop.
struct Interruptible<'a> {
    inner: &'a mut dyn Read,
    stop: &'a AtomicBool,
}

impl Read for Interruptible<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if self.stop.load(Ordering::Relaxed) {
            return Err(std::io::Error::other("decoding was stopped"));
        }

        let length = buffer.len().min(READ_CHUNK_BYTES);

        self.inner.read(&mut buffer[..length])
    }
}

/// Works through one block, filling the cache. Runs on its own thread.
fn decode_block(
    shared: &Shared,
    archive: &sevenz_rust2::Archive,
    pages: &HashMap<usize, usize>,
    block: usize,
    mut source: BufReader<File>,
) -> Result<(), sevenz_rust2::Error> {
    let mut file_index = archive.stream_map.block_first_file_index[block];

    BlockDecoder::new(1, block, archive, &Password::empty(), &mut source).for_each_entries(
        &mut |entry, reader: &mut dyn Read| {
            let step = shared.next_step(pages.get(&file_index).copied(), entry.size());
            let mut reader = Interruptible {
                inner: reader,
                stop: &shared.stop,
            };

            let kept = match step {
                Step::Keep(page) => {
                    let capacity = entry.size().min(PAGE_PREALLOC_BYTES) as usize;
                    let mut data = Vec::with_capacity(capacity);
                    reader.read_to_end(&mut data)?;

                    Some((page, data))
                }
                Step::Drain => {
                    std::io::copy(&mut reader, &mut std::io::sink())?;

                    None
                }
                Step::Stop => return Ok(false),
            };

            file_index += 1;
            shared.finish_entry(file_index, kept);

            Ok(true)
        },
    )?;

    Ok(())
}

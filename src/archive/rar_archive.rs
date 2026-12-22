use anyhow::{Result, anyhow, bail};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::cache::PageCache;
use super::{Archive, bare_name, is_image};
use crate::settings::{ARCHIVE_CACHE_BYTES, MAX_PAGE_BYTES, PRELOAD_FORWARD};
use crate::shell;

type RarStream = unrar::OpenArchive<unrar::Process, unrar::CursorBeforeHeader>;

pub(super) struct RarArchive {
    /// Path used to reopen the read stream.
    path: PathBuf,
    /// In-archive paths of image entries.
    pages: Vec<String>,
    /// Sorted page index for each in-archive path in `pages`.
    page_by_name: HashMap<String, usize>,
    /// Bare names of entries that were not recognised as images.
    skipped: Vec<String>,
    /// Decompressed bytes of recently used pages, kept under a size budget.
    cache: PageCache,
    /// Pages that could not be decompressed, with the reason; they are skipped when scanning.
    failed: HashMap<usize, String>,
    /// Sequential read stream; Option only to allow take/put-back across the typestate API.
    /// None whenever the stream was lost or ran off the end, and reopened on the next read.
    stream: Option<RarStream>,
}

impl RarArchive {
    pub(super) fn open(path: &Path) -> Result<Self> {
        let listing = unrar::Archive::new(path)
            .open_for_listing()
            .map_err(|e| anyhow!("Failed to open RAR: {e}"))?;

        let mut pages: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let mut skipped: Vec<String> = Vec::new();

        for entry in listing {
            let entry = entry.map_err(|e| anyhow!("Failed to read RAR entry: {e}"))?;
            if entry.is_file() {
                let full = entry.filename.to_string_lossy().into_owned();
                let filename = bare_name(&full).to_owned();
                if is_image(&filename) {
                    // A repeated path is the same file when extracted, so it is one page.
                    if seen.insert(full.clone()) {
                        pages.push(full);
                    }
                } else {
                    skipped.push(filename);
                }
            }
        }

        pages.sort_by(|a, b| shell::compare(a, b));
        skipped.sort_by(|a, b| shell::compare(a, b));

        let page_by_name = pages
            .iter()
            .enumerate()
            .map(|(index, name)| (name.clone(), index))
            .collect();
        let page_count = pages.len();
        let mut archive = Self {
            path: path.to_path_buf(),
            pages,
            page_by_name,
            skipped,
            cache: PageCache::new(ARCHIVE_CACHE_BYTES),
            failed: HashMap::new(),
            stream: None,
        };

        if page_count > 0 {
            archive.stream = Some(archive.open_stream()?);
        }

        Ok(archive)
    }

    fn open_stream(&self) -> Result<RarStream> {
        unrar::Archive::new(&self.path)
            .open_for_processing()
            .map_err(|e| anyhow!("Failed to open RAR for reading: {e}"))
    }

    /// Reads forward from `stream` until page `index` is found. In a solid archive, pages passed
    /// on the way are kept while the cache has room. Returns `None` when the caller should retry
    /// on a fresh stream: either an entry other than `index` failed to decompress (and is now
    /// recorded in `failed`), or the stream ended without the page because it started past it.
    fn read_forward(
        &mut self,
        mut stream: RarStream,
        index: usize,
        from_start: bool,
    ) -> Result<Option<Arc<Vec<u8>>>> {
        let solid = stream.is_solid();

        loop {
            let header = match stream.read_header() {
                Err(e) => bail!("Failed to read RAR header: {e}"),
                Ok(None) if from_start => bail!("Page {index} not found in archive"),
                Ok(None) => return Ok(None),
                Ok(Some(header)) => header,
            };

            let (page, size) = {
                let entry = header.entry();
                let page = if entry.is_file() {
                    self.page_by_name
                        .get(&*entry.filename.to_string_lossy())
                        .copied()
                } else {
                    None
                };

                (page, entry.unpacked_size)
            };

            let wanted =
                page.filter(|&page| !self.cache.contains(page) && !self.failed.contains_key(&page));

            let Some(page) = wanted else {
                stream = header
                    .skip()
                    .map_err(|e| anyhow!("Failed to skip RAR entry: {e}"))?;

                continue;
            };

            if size > MAX_PAGE_BYTES {
                let message = format!(
                    "{} is too large to open (over {} MiB)",
                    self.pages[page],
                    MAX_PAGE_BYTES >> 20
                );
                self.failed.insert(page, message.clone());

                let next = header
                    .skip()
                    .map_err(|e| anyhow!("Failed to skip RAR entry: {e}"))?;

                if page == index {
                    self.stream = Some(next);

                    bail!(message);
                }

                stream = next;

                continue;
            }

            // A solid archive has to decompress a page to get past it, so the page is worth
            // keeping if that will not push out pages that were asked for. Pages close to the
            // requested one are the exception: they are likely to be asked for too, by a load
            // running alongside this one or right after it, and going back for them means
            // reading the archive again from the start. Other archives skip past a page at
            // little cost, so only the requested one is decompressed.
            let nearby = page.abs_diff(index) <= PRELOAD_FORWARD;
            let keep = page == index || (solid && (nearby || self.cache.has_room(size)));

            if !keep {
                stream = header
                    .skip()
                    .map_err(|e| anyhow!("Failed to skip RAR entry: {e}"))?;

                continue;
            }

            match header.read() {
                Ok((bytes, next)) => {
                    let bytes = Arc::new(bytes);
                    self.cache.insert(page, Arc::clone(&bytes), nearby);

                    if page == index {
                        self.stream = Some(next);

                        return Ok(Some(bytes));
                    }

                    stream = next;
                }
                Err(e) => {
                    let message = format!("Failed to decompress RAR entry: {e}");
                    self.failed.insert(page, message.clone());

                    if page == index {
                        bail!(message);
                    }

                    return Ok(None);
                }
            }
        }
    }
}

// SAFETY: OpenArchive holds a raw C pointer accessed only via &mut self, so
// transferring ownership across threads is safe when access remains sequential.
unsafe impl Send for RarArchive {}

impl Archive for RarArchive {
    fn page_count(&self) -> usize {
        self.pages.len()
    }

    fn page_bytes(&mut self, index: usize) -> Result<Arc<Vec<u8>>> {
        if let Some(bytes) = self.cache.get(index) {
            return Ok(bytes);
        }

        if let Some(message) = self.failed.get(&index) {
            bail!("{message}");
        }

        loop {
            // A lost or exhausted stream is replaced, so one bad read never strands later pages.
            let (stream, from_start) = match self.stream.take() {
                Some(stream) => (stream, false),
                None => (self.open_stream()?, true),
            };

            if let Some(bytes) = self.read_forward(stream, index, from_start)? {
                return Ok(bytes);
            }
        }
    }

    fn page_name(&self, index: usize) -> &str {
        bare_name(&self.pages[index])
    }

    fn skipped_files(&self) -> &[String] {
        &self.skipped
    }
}

use anyhow::{Result, anyhow, bail};
use std::io::{BufReader, Read as _};
use std::path::Path;
use std::sync::Arc;
use zip::ZipArchive as RawZip;

use super::{Archive, bare_name, is_image};
use crate::settings::{MAX_PAGE_BYTES, PAGE_PREALLOC_BYTES};
use crate::shell;

pub(super) struct ZipArchive {
    /// Sorted list of image entry names inside the archive.
    pages: Vec<String>,
    /// Entry index in the archive for each sorted page, so duplicate names stay distinct.
    page_entry: Vec<usize>,
    /// Bare names of entries that were not recognised as images.
    skipped: Vec<String>,
    /// Keep the archive open so the central directory is only parsed once.
    inner: RawZip<BufReader<std::fs::File>>,
}

impl ZipArchive {
    pub(super) fn open(path: &Path) -> Result<Self> {
        let file = BufReader::new(std::fs::File::open(path)?);
        let mut raw = RawZip::new(file)?;

        let mut pages: Vec<(String, usize)> = Vec::new();
        let mut skipped: Vec<String> = Vec::new();
        for i in 0..raw.len() {
            // The raw entry skips decryption, so encrypted images are still listed as pages
            // and report why they cannot be read.
            let Ok(entry) = raw.by_index_raw(i) else {
                skipped.push(format!("<unreadable entry {i}>"));

                continue;
            };

            if entry.is_dir() {
                continue;
            }

            let Ok(entry_name) = entry.name() else {
                skipped.push(format!("<entry {i} with an unreadable name>"));

                continue;
            };
            let entry_name = entry_name.into_owned();
            if is_image(&entry_name) {
                pages.push((entry_name, i));
            } else {
                skipped.push(bare_name(&entry_name).to_owned());
            }
        }

        pages.sort_by(|a, b| shell::compare(&a.0, &b.0));
        skipped.sort_by(|a, b| shell::compare(a, b));

        let (pages, page_entry) = pages.into_iter().unzip();

        Ok(Self {
            pages,
            page_entry,
            skipped,
            inner: raw,
        })
    }
}

impl Archive for ZipArchive {
    fn page_count(&self) -> usize {
        self.pages.len()
    }

    fn page_bytes(&mut self, index: usize) -> Result<Arc<Vec<u8>>> {
        let entry_name = &self.pages[index];
        let entry = self
            .inner
            .by_index(self.page_entry[index])
            .map_err(|e| anyhow!("{entry_name}: {e}"))?;
        let capacity = entry.size().min(PAGE_PREALLOC_BYTES);
        let mut bytes = Vec::with_capacity(capacity as usize);

        // One byte past the limit tells an oversized entry from one that is exactly at it.
        entry.take(MAX_PAGE_BYTES + 1).read_to_end(&mut bytes)?;

        if bytes.len() as u64 > MAX_PAGE_BYTES {
            bail!(
                "{entry_name} is too large to open (over {} MiB)",
                MAX_PAGE_BYTES >> 20
            );
        }

        Ok(Arc::new(bytes))
    }

    fn page_name(&self, index: usize) -> &str {
        bare_name(&self.pages[index])
    }

    fn skipped_files(&self) -> &[String] {
        &self.skipped
    }
}

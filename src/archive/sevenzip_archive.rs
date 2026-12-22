use std::io::BufReader;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Result, anyhow, bail};
use sevenz_rust2::{ArchiveReader, Password};

use super::solid_stream::SolidPages;
use super::{Archive, bare_name, is_image};
use crate::settings::MAX_PAGE_BYTES;
use crate::shell;

pub(super) struct SevenZipArchive {
    /// Sorted list of image entry names inside the archive.
    pages: Vec<String>,
    /// Archive file index for each sorted page.
    page_file_index: Vec<usize>,
    /// Bare names of entries that were not recognised as images.
    skipped: Vec<String>,
    /// Reads the pages when any compression block groups more than one entry together.
    solid: Option<SolidPages>,
    /// Keep the archive open so the central directory is only parsed once.
    inner: ArchiveReader<BufReader<std::fs::File>>,
}

impl SevenZipArchive {
    pub(super) fn open(path: &Path) -> Result<Self> {
        let file = BufReader::new(std::fs::File::open(path)?);
        let inner = ArchiveReader::new(file, Password::empty())
            .map_err(|e| anyhow!("Failed to open 7z: {e}"))?;

        let mut pages: Vec<(String, usize)> = Vec::new();
        let mut skipped: Vec<String> = Vec::new();
        for (file_index, entry) in inner.archive().files.iter().enumerate() {
            if entry.is_directory() || !entry.has_stream() {
                continue;
            }

            let entry_name = entry.name().to_owned();
            if is_image(&entry_name) {
                pages.push((entry_name, file_index));
            } else {
                skipped.push(bare_name(&entry_name).to_owned());
            }
        }

        pages.sort_by(|a, b| shell::compare(&a.0, &b.0));
        skipped.sort_by(|a, b| shell::compare(a, b));

        let (pages, page_file_index): (Vec<String>, Vec<usize>) = pages.into_iter().unzip();

        let solid = if inner.archive().is_solid {
            let file_index_to_page = page_file_index
                .iter()
                .enumerate()
                .map(|(page_idx, &file_idx)| (file_idx, page_idx))
                .collect();

            Some(SolidPages::new(
                inner.archive().clone(),
                file_index_to_page,
                std::fs::File::open(path)?,
            ))
        } else {
            None
        };

        Ok(Self {
            pages,
            page_file_index,
            skipped,
            solid,
            inner,
        })
    }

    fn check_size(&self, index: usize) -> Result<()> {
        let size = self.inner.archive().files[self.page_file_index[index]].size();

        if size > MAX_PAGE_BYTES {
            bail!(
                "{} is too large to open (over {} MiB)",
                self.pages[index],
                MAX_PAGE_BYTES >> 20
            );
        }

        Ok(())
    }
}

impl Archive for SevenZipArchive {
    fn page_count(&self) -> usize {
        self.pages.len()
    }

    fn page_bytes(&mut self, index: usize) -> Result<Arc<Vec<u8>>> {
        self.check_size(index)?;

        if let Some(solid) = &mut self.solid {
            return solid.page_bytes(index, self.page_file_index[index]);
        }

        let entry_name = self.pages[index].clone();
        let bytes = self
            .inner
            .read_file(&entry_name)
            .map_err(|e| anyhow!("Failed to decompress 7z entry: {e}"))?;

        Ok(Arc::new(bytes))
    }

    fn page_name(&self, index: usize) -> &str {
        bare_name(&self.pages[index])
    }

    fn skipped_files(&self) -> &[String] {
        &self.skipped
    }
}

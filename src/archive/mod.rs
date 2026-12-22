use anyhow::{Result, bail};
use std::io::Read as _;
use std::path::Path;
use std::sync::Arc;

mod cache;
mod rar_archive;
mod sevenzip_archive;
mod solid_stream;
mod zip_archive;

use rar_archive::RarArchive;
use sevenzip_archive::SevenZipArchive;
use zip_archive::ZipArchive;

use crate::settings::IMAGE_EXTENSIONS;

/// Abstraction over a ZIP, RAR or 7z archive containing image pages.
pub(super) trait Archive: Send {
    /// Returns the number of pages in the archive.
    fn page_count(&self) -> usize;
    /// Returns the decompressed bytes of page `index`, shared with the archive's own cache.
    fn page_bytes(&mut self, index: usize) -> Result<Arc<Vec<u8>>>;
    /// Returns the bare filename of the page at `index` (no directory components).
    fn page_name(&self, index: usize) -> &str;
    /// Returns bare filenames of entries that were not recognised as images.
    fn skipped_files(&self) -> &[String];
}

/// Open an archive and return an appropriate Archive implementation.
/// The format is detected from the file's content, not its extension.
pub(super) fn open_archive(path: &Path) -> Result<Box<dyn Archive>> {
    match detect_kind(path)? {
        FileKind::Zip => Ok(Box::new(ZipArchive::open(path)?)),
        FileKind::Rar => Ok(Box::new(RarArchive::open(path)?)),
        FileKind::SevenZip => Ok(Box::new(SevenZipArchive::open(path)?)),
    }
}

enum FileKind {
    Zip,
    Rar,
    SevenZip,
}

/// Detect archive type by reading magic bytes from the file header.
fn detect_kind(path: &Path) -> Result<FileKind> {
    // Local file header, or the end of central directory record of an empty archive.
    const ZIP_MAGICS: [&[u8]; 2] = [b"PK\x03\x04", b"PK\x05\x06"];

    let mut buf = [0u8; 7];
    let n = std::fs::File::open(path)?.read(&mut buf)?;
    let magic = &buf[..n];

    if ZIP_MAGICS
        .iter()
        .any(|zip_magic| magic.starts_with(zip_magic))
    {
        return Ok(FileKind::Zip);
    }

    if magic.starts_with(&[0x52, 0x61, 0x72, 0x21, 0x1A, 0x07]) {
        return Ok(FileKind::Rar);
    }

    if magic.starts_with(&[0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C]) {
        return Ok(FileKind::SevenZip);
    }

    bail!("Unrecognised file format (not a ZIP, RAR or 7z archive)");
}

/// Returns true if the given file name looks like an image.
fn is_image(name: &str) -> bool {
    let lower = name.to_lowercase();

    Path::new(&lower)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| IMAGE_EXTENSIONS.contains(&ext))
}

/// Returns the last path component of an in-archive path, which may use either separator.
fn bare_name(path: &str) -> &str {
    Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(path)
}

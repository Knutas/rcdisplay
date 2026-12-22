use std::time::Duration;

/// File extensions recognized as archives.
pub(crate) const ARCHIVE_EXTENSIONS: &[&str] = &["zip", "cbz", "rar", "cbr", "7z", "cb7"];
/// File extensions recognized as images.
pub(crate) const IMAGE_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "png", "gif", "bmp", "webp", "tiff", "tif", "avif",
];

const MIB: usize = 1024 * 1024;

/// Most decompressed page data an open archive keeps in memory (RAR and solid 7z only).
pub(crate) const ARCHIVE_CACHE_BYTES: usize = 1024 * MIB;
/// Most decoded pixel data kept for one animated page. Frames past it are dropped,
/// so the animation loops over the frames that fit.
pub(crate) const MAX_ANIMATION_BYTES: usize = 128 * MIB;
/// Largest decompressed size accepted for a single page; guards against zip bombs.
pub(crate) const MAX_PAGE_BYTES: u64 = 256 * MIB as u64;
/// Most memory reserved up front for a page, since the declared size is untrusted.
pub(crate) const PAGE_PREALLOC_BYTES: u64 = 64 * MIB as u64;

/// Pages ahead of current to keep ready.
pub(crate) const PRELOAD_FORWARD: usize = 6;
/// Pages behind current to keep ready.
pub(crate) const PRELOAD_BACK: usize = 2;
/// Already-decoded pages kept further behind for back-navigation.
pub(crate) const BACK_CACHE: usize = 16;
/// Most memory the cached pages may use, counting GPU textures and decoded pixels awaiting
/// upload. Pages behind the current one are dropped to stay under it, and reading ahead is
/// held back while pages ahead alone exceed it. In-flight decodes are not counted.
pub(crate) const TEXTURE_CACHE_BYTES: usize = 512 * MIB;
/// Maximum simultaneous background decode threads. The current page may use one more.
pub(crate) const MAX_CONCURRENT: usize = 4;

/// How long before an idle pointer triggers cursor hide.
pub(crate) const CURSOR_HIDE_AFTER: Duration = Duration::from_secs(3);
/// Minimum interval between repeated navigation key events.
pub(crate) const NAV_THROTTLE: Duration = Duration::from_millis(200);
/// How long the page-number and sort-order overlays stay visible.
pub(crate) const OVERLAY_DURATION: Duration = Duration::from_secs(1);

/// Smallest panel side, in physical pixels, that is trusted as a decode target.
/// Smaller panels (such as a minimized window) keep the last usable size.
pub(crate) const MIN_VIEWPORT_SIDE: u32 = 64;

/// Fraction of the viewport height kept as overlap for scroll.
pub(crate) const FIT_WIDTH_SCROLL_OVERLAP: f32 = 0.20;

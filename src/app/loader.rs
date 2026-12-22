use std::mem::size_of_val;
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::Duration;

use eframe::egui;
use eframe::egui::ColorImage;
use image::AnimationDecoder as _;
use image::codecs::gif::GifDecoder;

use crate::archive::Archive;
use crate::settings::MAX_ANIMATION_BYTES;

use super::archive::DeleteOutcome;
use super::runtime::App;

/// Decoded pixel data for one page, awaiting GPU upload.
pub(super) enum PageImage {
    Static(ColorImage),
    Animated {
        frames: Vec<ColorImage>,
        delays: Vec<Duration>,
    },
}

impl PageImage {
    /// Memory used by the decoded pixels, which the textures made from them will also use.
    pub(super) fn byte_size(&self) -> usize {
        match self {
            PageImage::Static(image) => color_image_bytes(image),
            PageImage::Animated { frames, .. } => frames.iter().map(color_image_bytes).sum(),
        }
    }
}

pub(super) enum BgResult {
    Archive {
        open_id: u64,
        result: Result<Box<dyn Archive>, String>,
    },
    Page {
        cache_generation: u64,
        index: usize,
        result: Result<(PageImage, [u32; 2]), String>,
    },
    ArchiveSearch(Option<std::path::PathBuf>),
    Sibling {
        forward: bool,
        outcome: SiblingOutcome,
    },
    Deleted(DeleteOutcome),
}

#[derive(Clone)]
pub(super) struct BgTasks {
    tx: mpsc::SyncSender<BgResult>,
    ctx: egui::Context,
}

impl BgTasks {
    pub(super) fn new(tx: mpsc::SyncSender<BgResult>, ctx: egui::Context) -> Self {
        Self { tx, ctx }
    }

    /// Set loading state before spawning so it is visible on the requested frame.
    /// A panic in `work` is turned into a result by `on_panic`, so the UI never waits
    /// forever for a task that died.
    pub(super) fn spawn(
        &self,
        work: impl FnOnce() -> BgResult + Send + 'static,
        on_panic: impl FnOnce(String) -> BgResult + Send + 'static,
    ) {
        self.ctx.request_repaint();

        let tasks = self.clone();
        std::thread::spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
                .unwrap_or_else(|payload| on_panic(panic_message(payload.as_ref())));

            tasks.send(result);
        });
    }

    fn send(&self, result: BgResult) {
        if self.tx.send(result).is_err() {
            eprintln!("Failed to send background result: receiver disconnected");
            return;
        }

        self.ctx.request_repaint();
    }
}

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    let detail = payload
        .downcast_ref::<&str>()
        .map(|message| (*message).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown error".to_owned());

    format!("Internal error: {detail}")
}

pub(super) enum SiblingOutcome {
    Found(std::path::PathBuf),
    /// No sibling in the current folder; carries the current archive path.
    Exhausted(std::path::PathBuf),
    Cancelled,
}

/// Decode one page from the archive. Runs on a background thread.
/// Returns `(image, [native_w, native_h])`.
pub(super) fn load_page(
    archive: &Arc<Mutex<Box<dyn Archive>>>,
    index: usize,
    max_size: [u32; 2],
) -> Result<(PageImage, [u32; 2]), String> {
    // A poisoned lock only means another page load panicked; the archive reports its own errors.
    let bytes = archive
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .page_bytes(index)
        .map_err(|e| e.to_string())?;

    // WIC's GIF codec only ever yields the first frame, so skip it entirely for GIFs.
    if is_gif(&bytes) {
        return decode_gif(&bytes, max_size);
    }

    let wic_error = match super::wic::decode(&bytes, max_size) {
        Ok((img, size)) => return Ok((PageImage::Static(img), size)),
        Err(error) => error,
    };

    // WIC's message can carry install hints (such as for AVIF), so it leads when both fail.
    decode_with_image_crate(&bytes, max_size)
        .map(|(img, size)| (PageImage::Static(img), size))
        .map_err(|fallback_error| format!("{wic_error}\nFallback decoder: {fallback_error}"))
}

impl App {
    pub(super) fn process_background_messages(&mut self) {
        while let Ok(msg) = self.background.rx.try_recv() {
            match msg {
                BgResult::Archive { open_id, .. } if open_id != self.background.archive_open_id => {
                }
                BgResult::Archive {
                    result: Ok(archive),
                    ..
                } => {
                    self.archive.page_count = archive.page_count();
                    self.archive.page_names = (0..self.archive.page_count)
                        .map(|i| archive.page_name(i).to_owned())
                        .collect();
                    self.archive.skipped_files = archive.skipped_files().to_vec();
                    self.archive.handle = Some(Arc::new(Mutex::new(archive)));
                    self.background.archive_loading = false;
                    let start = self
                        .page
                        .pending_page
                        .take()
                        .unwrap_or(0)
                        .min(self.archive.page_count.saturating_sub(1));
                    self.page.current_index = start;
                }
                BgResult::Archive { result: Err(e), .. } => {
                    self.error = Some(format!("Failed to open archive: {e}"));
                    self.background.archive_loading = false;
                    self.page.pending_page = None;
                }
                BgResult::Page {
                    cache_generation,
                    index,
                    result,
                } => {
                    self.background
                        .pages_loading
                        .remove(&(cache_generation, index));

                    if cache_generation != self.background.cache_generation {
                        continue;
                    }

                    match result {
                        Ok((color_image, native_size)) => {
                            self.background.native_sizes.insert(index, native_size);
                            self.background.preload_cache.insert(index, color_image);
                        }
                        Err(e) => {
                            let name = self
                                .archive
                                .page_names
                                .get(index)
                                .map_or("page", String::as_str);
                            self.background
                                .page_errors
                                .insert(index, format!("Failed to load {name}:\n{e}"));
                        }
                    }
                }
                BgResult::Deleted(outcome) => self.finish_delete(outcome),
                BgResult::Sibling { forward, outcome } => {
                    self.background.archive_search_active = false;
                    self.background.search_cancel = None;
                    match outcome {
                        SiblingOutcome::Found(path) => self.open_path(path),
                        SiblingOutcome::Exhausted(path) => self.confirm_search_dir(forward, path),
                        SiblingOutcome::Cancelled => {}
                    }
                }
                BgResult::ArchiveSearch(path) => {
                    self.background.archive_search_active = false;
                    self.background.search_cancel = None;
                    if let Some(path) = path {
                        self.open_path(path);
                    }
                }
            }
        }
    }
}

/// Returns true if the byte slice looks like a GIF file.
fn is_gif(bytes: &[u8]) -> bool {
    bytes.len() >= 6 && (&bytes[0..6] == b"GIF87a" || &bytes[0..6] == b"GIF89a")
}

fn color_image_from_rgba(size: [u32; 2], pixels: &[u8]) -> ColorImage {
    ColorImage::from_rgba_unmultiplied([size[0] as usize, size[1] as usize], pixels)
}

/// Shrinks `buffer` to fit within `max_size`, preserving the aspect ratio.
/// Returns it unchanged if it already fits.
fn downscale_to_fit(buffer: image::RgbaImage, max_size: [u32; 2]) -> image::RgbaImage {
    let (width, height) = buffer.dimensions();
    let (target_w, target_h) = super::wic::fit_in(width, height, max_size[0], max_size[1]);

    if (target_w, target_h) == (width, height) {
        return buffer;
    }

    image::imageops::resize(
        &buffer,
        target_w,
        target_h,
        image::imageops::FilterType::Triangle,
    )
}

fn decode_with_image_crate(
    bytes: &[u8],
    max_size: [u32; 2],
) -> Result<(ColorImage, [u32; 2]), String> {
    let img = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
    let native_size = [img.width(), img.height()];
    let rgba = downscale_to_fit(img.into_rgba8(), max_size);
    Ok((
        color_image_from_rgba(rgba.dimensions().into(), rgba.as_raw()),
        native_size,
    ))
}

/// Converts one decoded GIF frame into a `ColorImage` fitted to `max_size` plus its display delay.
/// A zero delay is clamped so playback is not too fast.
fn frame_to_color_image(frame: image::Frame, max_size: [u32; 2]) -> (ColorImage, Duration) {
    let (numer, denom) = frame.delay().numer_denom_ms();
    let ms = numer.checked_div(denom).unwrap_or(0);
    let delay = Duration::from_millis(u64::from(ms)).max(Duration::from_millis(20));

    let buffer = downscale_to_fit(frame.into_buffer(), max_size);
    let color_image = color_image_from_rgba(buffer.dimensions().into(), buffer.as_raw());

    (color_image, delay)
}

/// Decodes a GIF, routing single-frame GIFs through WIC like any other static image
/// and only using the (slower, pure-Rust) `image` crate decoder for actual animations.
fn decode_gif(bytes: &[u8], max_size: [u32; 2]) -> Result<(PageImage, [u32; 2]), String> {
    // Counting frames in the file structure avoids decoding a still GIF twice.
    if has_multiple_frames(bytes) == Some(false) {
        return super::wic::decode(bytes, max_size)
            .map(|(img, size)| (PageImage::Static(img), size))
            .map_err(|e| e.to_string());
    }

    let decoder = GifDecoder::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let mut frames_iter = decoder.into_frames();

    let first = frames_iter
        .next()
        .transpose()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "GIF has no frames".to_owned())?;
    let second = frames_iter.next().transpose().map_err(|e| e.to_string())?;
    let native_size = [first.buffer().width(), first.buffer().height()];
    let (first_image, first_delay) = frame_to_color_image(first, max_size);

    // Only reached for a still GIF whose structure could not be read above.
    let Some(second) = second else {
        return Ok((PageImage::Static(first_image), native_size));
    };

    let frame_bytes = color_image_bytes(&first_image);
    let mut total_bytes = frame_bytes;
    let mut frames = vec![first_image];
    let mut delays = vec![first_delay];

    // Every frame is the same size, so the budget is checked before a frame is decoded.
    // Frames past it are dropped, and the animation loops over the ones that fit.
    let mut pending = Some(second);
    while total_bytes + frame_bytes <= MAX_ANIMATION_BYTES {
        let Some(frame) = pending.take().map(Ok).or_else(|| frames_iter.next()) else {
            break;
        };

        let (image, delay) = frame_to_color_image(frame.map_err(|e| e.to_string())?, max_size);
        total_bytes += color_image_bytes(&image);
        frames.push(image);
        delays.push(delay);
    }

    if let [_] = frames.as_slice() {
        return Ok((PageImage::Static(frames.remove(0)), native_size));
    }

    Ok((PageImage::Animated { frames, delays }, native_size))
}

fn color_image_bytes(image: &ColorImage) -> usize {
    size_of_val(image.pixels())
}

/// Tells whether a GIF holds more than one frame by walking its block structure,
/// without decoding any pixels. Returns `None` if the structure cannot be followed.
fn has_multiple_frames(bytes: &[u8]) -> Option<bool> {
    // The 6-byte header and 7-byte logical screen descriptor come first; the descriptor's
    // packed flags (byte 10) say whether a global color table follows.
    let mut position = 13 + gif_color_table_len(*bytes.get(10)?);
    let mut images = 0;

    loop {
        match *bytes.get(position)? {
            // Extension: introducer, label, then data sub-blocks.
            0x21 => position = skip_gif_sub_blocks(bytes, position + 2)?,
            // Image: 10-byte descriptor, optional local color table, LZW code size, sub-blocks.
            0x2C => {
                images += 1;

                if images == 2 {
                    return Some(true);
                }

                let local_table = gif_color_table_len(*bytes.get(position + 9)?);
                position = skip_gif_sub_blocks(bytes, position + 10 + local_table + 1)?;
            }
            // Trailer.
            0x3B => return Some(false),
            _ => return None,
        }
    }
}

/// Size in bytes of the color table described by a packed flags byte.
fn gif_color_table_len(packed_flags: u8) -> usize {
    if packed_flags & 0x80 == 0 {
        return 0;
    }

    3 << ((packed_flags & 0x07) + 1)
}

/// Returns the position after a run of data sub-blocks, which ends with an empty block.
fn skip_gif_sub_blocks(bytes: &[u8], mut position: usize) -> Option<usize> {
    loop {
        let length = usize::from(*bytes.get(position)?);
        position += 1 + length;

        if length == 0 {
            return Some(position);
        }
    }
}

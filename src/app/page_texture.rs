use std::time::Duration;

use eframe::egui::{TextureHandle, Vec2};

/// What a page position shows: its texture, or the reason it could not be loaded.
#[derive(Clone)]
pub(super) enum PageSlot {
    Texture(PageTexture),
    Error(String),
}

impl PageSlot {
    pub(super) fn texture(&self) -> Option<&PageTexture> {
        match self {
            PageSlot::Texture(texture) => Some(texture),
            PageSlot::Error(_) => None,
        }
    }
}

/// A page's GPU-resident texture(s).
#[derive(Clone)]
pub(super) enum PageTexture {
    Static(TextureHandle),
    Animated {
        frames: Vec<TextureHandle>,
        delays: Vec<Duration>,
        total: Duration,
    },
}

impl PageTexture {
    pub(super) fn new_animated(frames: Vec<TextureHandle>, delays: Vec<Duration>) -> Self {
        let total = delays.iter().sum();
        Self::Animated {
            frames,
            delays,
            total,
        }
    }

    pub(super) fn size_vec2(&self) -> Vec2 {
        match self {
            PageTexture::Static(tex) => tex.resolution_vec2(),
            PageTexture::Animated { frames, .. } => frames[0].resolution_vec2(),
        }
    }

    /// GPU memory used by all of the page's textures.
    pub(super) fn byte_size(&self) -> usize {
        match self {
            PageTexture::Static(tex) => tex.byte_size(),
            PageTexture::Animated { frames, .. } => {
                frames.iter().map(TextureHandle::byte_size).sum()
            }
        }
    }

    /// Returns the texture to display at `elapsed`, and how long until the next
    /// frame change (used to schedule a repaint) — `None` for static images,
    /// which never change.
    pub(super) fn current_frame(&self, elapsed: Duration) -> (&TextureHandle, Option<Duration>) {
        match self {
            PageTexture::Static(tex) => (tex, None),
            PageTexture::Animated {
                frames,
                delays,
                total,
            } => {
                if total.is_zero() {
                    return (&frames[0], None);
                }

                let mut pos = Duration::from_nanos((elapsed.as_nanos() % total.as_nanos()) as u64);

                for (frame, delay) in frames.iter().zip(delays) {
                    if pos < *delay {
                        return (frame, Some(delay.saturating_sub(pos)));
                    }

                    pos -= *delay;
                }

                // Unreachable while `delays` matches `frames`, since `pos` is below their total.
                (&frames[0], None)
            }
        }
    }
}

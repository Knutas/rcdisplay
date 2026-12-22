use eframe::egui;
use egui::TextureOptions;

use super::loader::PageImage;
use super::page_texture::PageTexture;
use super::runtime::App;
use crate::settings::{
    BACK_CACHE, MAX_CONCURRENT, PRELOAD_BACK, PRELOAD_FORWARD, TEXTURE_CACHE_BYTES,
};

impl App {
    pub(super) fn manage_preload(&mut self, ctx: &egui::Context) {
        if self.archive.handle.is_none() || self.archive.page_count == 0 || self.error.is_some() {
            return;
        }

        let current = self.page.current_index;
        let current_ready = self.page_resolved(self.page.current_index)
            && (self.page.current_index + 1 >= self.archive.page_count
                || self.page_resolved(self.page.current_index + 1));

        let window_end =
            (self.page.current_index + PRELOAD_FORWARD).min(self.archive.page_count - 1);
        let hi = if current_ready {
            window_end
        } else {
            (self.page.current_index + 1).min(self.archive.page_count - 1)
        };

        let forward_complete = (current..=hi).all(|idx| {
            self.background.texture_cache.contains_key(&idx)
                || self.background.page_errors.contains_key(&idx)
                || self.background.preload_cache.contains_key(&idx)
                || self
                    .background
                    .pages_loading
                    .contains(&(self.background.cache_generation, idx))
        });
        // Only load behind current page once the forward window is fully in-flight.
        let lo = if forward_complete {
            self.page.current_index.saturating_sub(PRELOAD_BACK)
        } else {
            current
        };

        // Upload any decoded pages to GPU and move them to texture_cache.
        for idx in lo..=hi {
            if let Some(page_image) = self.background.preload_cache.remove(&idx) {
                let tex = match page_image {
                    PageImage::Static(color_image) => PageTexture::Static(ctx.load_texture(
                        "page",
                        color_image,
                        TextureOptions::LINEAR,
                    )),
                    PageImage::Animated { frames, delays } => {
                        let frames = frames
                            .into_iter()
                            .map(|f| ctx.load_texture("page_frame", f, TextureOptions::LINEAR))
                            .collect();
                        PageTexture::new_animated(frames, delays)
                    }
                };
                self.background.texture_cache.insert(idx, tex);
            }
        }

        // Evict pages outside the window, but keep already-loaded pages behind it. The window
        // reaches `window_end` even while loading stops at `hi`, so pages already decoded
        // ahead are not thrown away only to be decoded again.
        let mut back_cached: Vec<usize> = self
            .background
            .texture_cache
            .keys()
            .chain(self.background.preload_cache.keys())
            .copied()
            .filter(|&idx| idx < lo)
            .collect();
        back_cached.sort_unstable_by(|a, b| b.cmp(a)); // nearest to current_page first
        back_cached.truncate(BACK_CACHE);

        self.background
            .preload_cache
            .retain(|&idx, _| (idx >= lo && idx <= window_end) || back_cached.contains(&idx));
        self.background
            .texture_cache
            .retain(|&idx, _| (idx >= lo && idx <= window_end) || back_cached.contains(&idx));

        // Over the memory budget, drop pages behind the current one, farthest first.
        let mut cached_bytes = self.cached_bytes();
        while cached_bytes > TEXTURE_CACHE_BYTES {
            let Some(farthest) = back_cached.pop() else {
                break;
            };

            cached_bytes -= self.page_cached_bytes(farthest);
            self.background.preload_cache.remove(&farthest);
            self.background.texture_cache.remove(&farthest);
        }

        // Still over budget means the pages ahead are what is large. Only the current page and
        // its pair partner are loaded then, instead of reading further in either direction.
        let (load_from, load_to) = if cached_bytes > TEXTURE_CACHE_BYTES {
            (current, (current + 1).min(hi))
        } else {
            (lo, hi)
        };

        // Build a list of pages that still need loading, sorted so the
        // current page comes first, then nearest neighbours.
        // This ensures rapid navigation never starves the current page.
        let mut needed: Vec<usize> = (load_from..=load_to)
            .filter(|&idx| {
                !self.background.texture_cache.contains_key(&idx)
                    && !self.background.page_errors.contains_key(&idx)
                    && !self.background.preload_cache.contains_key(&idx)
                    && !self
                        .background
                        .pages_loading
                        .contains(&(self.background.cache_generation, idx))
            })
            .collect();
        needed.sort_by_key(|&idx| idx.abs_diff(self.page.current_index));

        // Cap total concurrent loads so holding a key cannot spawn hundreds of threads.
        // The current page may use one slot more, so it can start even when every other slot
        // is taken by loads left over from where the user was before.
        for idx in needed {
            if self.background.pages_loading.len() >= MAX_CONCURRENT + usize::from(idx == current) {
                break;
            }

            self.spawn_page_load(ctx, idx);
        }
    }

    /// Memory held by cached pages: textures on the GPU and decoded pixels waiting for upload.
    fn cached_bytes(&self) -> usize {
        let textures: usize = self
            .background
            .texture_cache
            .values()
            .map(PageTexture::byte_size)
            .sum();
        let decoded: usize = self
            .background
            .preload_cache
            .values()
            .map(PageImage::byte_size)
            .sum();

        textures + decoded
    }

    fn page_cached_bytes(&self, index: usize) -> usize {
        let texture = self
            .background
            .texture_cache
            .get(&index)
            .map_or(0, PageTexture::byte_size);
        let decoded = self
            .background
            .preload_cache
            .get(&index)
            .map_or(0, PageImage::byte_size);

        texture + decoded
    }
}

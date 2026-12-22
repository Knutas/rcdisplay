use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, mpsc};

use eframe::egui;

use super::bookmarks::{BookmarkEntry, BookmarkMode};
use super::input::Action;
use super::loader::{BgResult, BgTasks, PageImage, load_page};
use super::page_texture::{PageSlot, PageTexture};
use super::saved_state::load_saved_state;
use crate::archive::Archive;
use crate::settings::{MAX_CONCURRENT, NAV_THROTTLE};

#[derive(Clone, Copy, PartialEq, Default)]
pub(super) enum ArchiveSortOrder {
    #[default]
    Name,
    ModifiedOldest,
    SizeLargest,
}

#[derive(Clone, Copy, PartialEq, Default)]
pub(super) enum ImageFit {
    /// The whole image (or two-page pair) fits within the window.
    #[default]
    TwoPages,
    /// One page fits within the window.
    SinglePage,
    /// The image width fills the window; the page scrolls vertically.
    Width,
}

pub(crate) struct App {
    pub(super) archive: ArchiveState,
    pub(super) page: PageState,
    pub(super) background: BackgroundState,
    pub(super) bookmark: BookmarkState,

    /// Fullscreen state
    pub(super) is_fullscreen: bool,
    /// Error message to display, if any.
    pub(super) error: Option<String>,
    /// Whether the help modal is visible.
    pub(super) help_open: bool,
    /// When true, the info overlay is shown.
    pub(super) show_info: bool,
    /// When set, the center overlay is shown until this instant.
    pub(super) center_overlay_until: Option<std::time::Instant>,
    /// Text shown by the transient centered overlay.
    pub(super) center_overlay_text: String,
    /// Tracks the last time pointer activity was detected, used for cursor auto-hide.
    pub(super) last_pointer_activity: Option<std::time::Instant>,
    /// Input captured in the logic phase for the following UI pass.
    pub(super) input_action: Option<Action>,
    /// Confirmation awaiting a response. Kept private so confirmation state
    /// changes go through its handling methods.
    pending_confirmation: Option<Confirmation>,
}

impl App {
    pub(crate) fn new(ctx: egui::Context) -> Self {
        ctx.all_styles_mut(|style| {
            style.animation_time = 0.0;
        });

        let saved = load_saved_state();
        let background = BackgroundState::new(ctx);
        // Far enough back that the first key press is not throttled. A process started
        // within the throttle time of the system clock's origin has no such instant.
        let now = std::time::Instant::now();
        let navigation_ready = now.checked_sub(NAV_THROTTLE).unwrap_or(now);

        Self {
            archive: ArchiveState::default(),
            page: PageState::new(saved.reverse, navigation_ready),
            background,
            bookmark: BookmarkState::default(),

            is_fullscreen: false,
            error: None,
            help_open: false,
            show_info: false,
            center_overlay_until: None,
            center_overlay_text: String::new(),
            last_pointer_activity: None,
            input_action: None,
            pending_confirmation: None,
        }
    }

    pub(super) fn pending_confirmation(&mut self) -> Option<&mut Confirmation> {
        self.pending_confirmation.as_mut()
    }

    pub(super) fn cancel_confirmation(&mut self) {
        self.pending_confirmation = None;
    }

    pub(super) fn request_confirmation(
        &mut self,
        title: impl Into<String>,
        message: impl Into<String>,
        action: impl FnOnce(&mut App) + 'static,
    ) {
        self.pending_confirmation = Some(Confirmation {
            title: title.into(),
            message: message.into(),
            initial_focus: true,
            action: Box::new(action),
        });
    }

    pub(super) fn accept_confirmation(&mut self) {
        let Some(action) = self
            .pending_confirmation
            .take()
            .map(|confirmation| confirmation.action)
        else {
            return;
        };

        action(self);
    }

    /// Clears the image cache, forcing all pages to be reloaded.
    pub(super) fn clear_image_cache(&mut self) {
        self.background.cache_generation = self.background.cache_generation.wrapping_add(1);
        self.background.preload_cache.clear();
        self.background.texture_cache.clear();
        self.background.native_sizes.clear();
        self.background.page_errors.clear();
        self.background.fallback_left = None;
        self.background.fallback_right = None;
    }

    /// The texture or load error for a page, if it has finished loading either way.
    pub(super) fn page_slot(&self, index: usize) -> Option<PageSlot> {
        if let Some(texture) = self.background.texture_cache.get(&index) {
            return Some(PageSlot::Texture(texture.clone()));
        }

        self.background
            .page_errors
            .get(&index)
            .map(|message| PageSlot::Error(message.clone()))
    }

    /// True once a page has either a texture or a load error.
    pub(super) fn page_resolved(&self, index: usize) -> bool {
        self.background.texture_cache.contains_key(&index)
            || self.background.page_errors.contains_key(&index)
    }

    /// Whether a page is narrow enough to share the view with another one, as the two-page
    /// layout requires: scaled to the full view height, it must fit in half the view width.
    /// `None` while its size is not known. A page that failed to load takes half the view
    /// like any other.
    pub(super) fn fits_in_pair(&self, index: usize) -> Option<bool> {
        if self.background.page_errors.contains_key(&index) {
            return Some(true);
        }

        let [width, height] = *self.background.native_sizes.get(&index)?;
        let [view_width, view_height] = self.page.viewport_size;

        // Only the aspect ratio matters, so the pixel sizes can be compared directly.
        Some(
            u64::from(width) * 2 * u64::from(view_height)
                <= u64::from(view_width) * u64::from(height),
        )
    }

    pub(super) fn spawn_page_load(&mut self, ctx: &egui::Context, index: usize) {
        let Some(archive) = self.archive.handle.clone() else {
            return;
        };

        let max_size = self.decode_size(ctx);
        let cache_generation = self.background.cache_generation;
        self.background
            .pages_loading
            .insert((cache_generation, index));

        self.background.background_tasks.spawn(
            move || {
                let result = load_page(&archive, index, max_size);
                BgResult::Page {
                    cache_generation,
                    index,
                    result,
                }
            },
            move |message| BgResult::Page {
                cache_generation,
                index,
                result: Err(message),
            },
        );
    }

    /// The largest size, in pixels, a page should be decoded at for the current view.
    fn decode_size(&self, ctx: &egui::Context) -> [u32; 2] {
        // Textures larger than the GPU limit make the painter panic, so never decode past it.
        let max_texture_side =
            u32::try_from(ctx.input(|input| input.max_texture_side)).unwrap_or(u32::MAX);
        let mut size = self
            .page
            .viewport_size
            .map(|side| side.min(max_texture_side));

        // Fit-width pages scroll, so only the width is bounded by the view.
        if self.page.image_fit == ImageFit::Width {
            size[1] = max_texture_side;
        }

        size
    }
}

#[derive(Default)]
pub(super) struct ArchiveState {
    // Archive is shared with background threads via Arc<Mutex<>>.
    pub(super) handle: Option<Arc<Mutex<Box<dyn Archive>>>>,
    /// Full path of the currently open archive, persisted on exit.
    pub(super) path: Option<std::path::PathBuf>,
    // Cached metadata so the UI never needs to lock the archive.
    pub(super) page_count: usize,
    /// Bare filenames for every page, populated when an archive loads.
    pub(super) page_names: Vec<String>,
    /// Bare filenames of non-image entries in the current archive.
    pub(super) skipped_files: Vec<String>,
    /// Current archive sort order.
    pub(super) sort_order: ArchiveSortOrder,
}

pub(super) struct PageState {
    /// Current page by index.
    pub(super) current_index: usize,
    /// Page to start at for the archive currently being opened (Resume or a bookmark).
    /// Set per open request and applied once the archive loads, clamped to the last page.
    pub(super) pending_page: Option<usize>,
    /// Set when the user navigates past the last page.
    pub(super) end_reached: bool,
    /// When true, pages in a two-page pair are drawn in reverse order.
    pub(super) reverse_order: bool,
    /// Whether the last successful frame rendered two pages side by side.
    /// Used to determine the forward navigation step for the current frame.
    pub(super) showing_pair: bool,
    /// Page that `Previous` stepped back to by one. It is shown alone, because the page beside
    /// it was on screen already. Dropped as soon as the current page is a different one.
    pub(super) single_page_override: Option<usize>,
    /// Time when the last navigation occurred; used to control timing for animated pages.
    pub(super) last_navigation: std::time::Instant,
    /// Throttle timestamp for forward navigation.
    pub(super) last_next_at: std::time::Instant,
    /// Throttle timestamp for backward navigation.
    pub(super) last_prev_at: std::time::Instant,
    /// Current image scaling mode.
    pub(super) image_fit: ImageFit,
    /// Current vertical scroll offset (in display pixels).
    pub(super) fit_scroll: f32,
    /// Maximum valid `fit_scroll` for the current page.
    pub(super) fit_max_scroll: f32,
    /// When set, the next render jumps to the bottom of the page (used when navigating back a page).
    pub(super) fit_scroll_to_bottom: bool,
    /// Size of the central panel in physical pixels, from the last frame it was usable;
    /// passed to decoders to enable display-res loading.
    pub(super) viewport_size: [u32; 2],
    /// Height of the central panel in points.
    pub(super) viewport_height: f32,
    /// When set, the page-number overlay is shown in the central panel until this instant.
    pub(super) page_number_overlay_until: Option<std::time::Instant>,
    /// Set by navigation actions; render clears it and fires the overlay once the texture is ready.
    pub(super) pending_page_number_overlay: bool,
}

impl PageState {
    fn new(reverse_order: bool, navigation_ready: std::time::Instant) -> Self {
        Self {
            current_index: 0,
            pending_page: None,
            end_reached: false,
            reverse_order,
            showing_pair: false,
            single_page_override: None,
            last_navigation: std::time::Instant::now(),
            last_next_at: navigation_ready,
            last_prev_at: navigation_ready,
            image_fit: ImageFit::default(),
            fit_scroll: 0.0,
            fit_max_scroll: 0.0,
            fit_scroll_to_bottom: false,
            viewport_size: [1920, 1080],
            viewport_height: 1080.0,
            page_number_overlay_until: None,
            pending_page_number_overlay: false,
        }
    }
}

pub(super) struct BackgroundState {
    /// True while a background thread is searching neighboring folders for a sibling archive.
    pub(super) archive_search_active: bool,
    /// Flag to cancel the background sibling-archive search.
    pub(super) search_cancel: Option<Arc<AtomicBool>>,
    /// True while an archive is being opened in the background.
    pub(super) archive_loading: bool,
    /// Identifies the latest archive open request; results from older ones are ignored.
    pub(super) archive_open_id: u64,
    /// Identifies the current cache generation.
    pub(super) cache_generation: u64,
    /// Pages currently being decoded in the background.
    pub(super) pages_loading: HashSet<(u64, usize)>,
    /// Decoded pixel data waiting to be uploaded to GPU (done on the UI thread).
    pub(super) preload_cache: HashMap<usize, PageImage>,
    /// Uploaded GPU textures for every page in the active window.
    pub(super) texture_cache: HashMap<usize, PageTexture>,
    /// Native (pre-scale) pixel dimensions for each loaded page.
    pub(super) native_sizes: HashMap<usize, [u32; 2]>,
    /// Pages that failed to load, with the reason; retried only after clearing the cache.
    pub(super) page_errors: HashMap<usize, String>,
    /// The most recently displayed textures shown as a placeholder while the
    /// next page(s) are loading so the screen never goes blank mid-navigation.
    pub(super) fallback_left: Option<PageTexture>,
    pub(super) fallback_right: Option<PageTexture>,
    /// Spawns background work and delivers results to the UI thread.
    pub(super) background_tasks: BgTasks,
    /// Receiving end of a channel to get results from background threads.
    pub(super) rx: mpsc::Receiver<BgResult>,
}

impl BackgroundState {
    fn new(ctx: egui::Context) -> Self {
        // +1 for the current page's extra slot and +1 for archive load
        let (tx, rx) = mpsc::sync_channel(MAX_CONCURRENT + 2);

        Self {
            archive_search_active: false,
            search_cancel: None,
            archive_loading: false,
            archive_open_id: 0,
            cache_generation: 0,
            pages_loading: HashSet::new(),
            preload_cache: HashMap::new(),
            texture_cache: HashMap::new(),
            native_sizes: HashMap::new(),
            page_errors: HashMap::new(),
            fallback_left: None,
            fallback_right: None,
            background_tasks: BgTasks::new(tx, ctx),
            rx,
        }
    }
}

pub(super) struct BookmarkState {
    /// List of all bookmarks.
    pub(super) bookmarks: Vec<BookmarkEntry>,
    /// Whether the bookmark modal is visible.
    pub(super) dialog_open: bool,
    /// Index of the folder being browsed, or None at the root.
    pub(super) folder: Option<usize>,
    /// Active bookmark mode shown in the modal.
    pub(super) mode: BookmarkMode,
    /// Text entered for a new or renamed bookmark folder.
    pub(super) folder_name: String,
    /// Requests focus for the folder-name field on its next render.
    pub(super) focus_name: bool,
    /// Load, save, or validation error displayed in the bookmark modal.
    pub(super) error: Option<String>,
    /// Persists the highlighted row across open/close cycles.
    pub(super) selected: usize,
    /// Highlighted option in the add-bookmark dialog.
    pub(super) add_selected: usize,
    /// Set by keyboard navigation; render scrolls the selected row into view and clears it.
    pub(super) scroll_to_selected: bool,
    /// Set by the bookmark panel action; consumed when opening the archive.
    pub(super) to_open: Option<(std::path::PathBuf, usize)>,
}

impl Default for BookmarkState {
    fn default() -> Self {
        Self {
            bookmarks: Vec::new(),
            dialog_open: false,
            folder: None,
            mode: BookmarkMode::Browse,
            folder_name: String::new(),
            focus_name: false,
            error: None,
            selected: 0,
            add_selected: 0,
            scroll_to_selected: false,
            to_open: None,
        }
    }
}

pub(super) struct Confirmation {
    title: String,
    message: String,
    initial_focus: bool,
    action: Box<dyn FnOnce(&mut App)>,
}

impl Confirmation {
    pub(super) fn take_initial_focus(&mut self) -> bool {
        std::mem::take(&mut self.initial_focus)
    }

    pub(super) fn title(&self) -> &str {
        &self.title
    }

    pub(super) fn message(&self) -> &str {
        &self.message
    }
}

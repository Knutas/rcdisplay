use super::runtime::{App, ImageFit};
use crate::settings::{FIT_WIDTH_SCROLL_OVERLAP, OVERLAY_DURATION};

impl App {
    pub(crate) fn trigger_page_number_overlay(&mut self) {
        self.page.page_number_overlay_until = Some(std::time::Instant::now() + OVERLAY_DURATION);
    }

    pub(crate) fn next_page(&mut self) {
        if self.archive.page_count == 0 {
            return;
        }

        let step = if self.page.showing_pair { 2 } else { 1 };
        let next = self.page.current_index + step;
        if next < self.archive.page_count {
            self.page.current_index = next;
            self.error = None;
            self.page.end_reached = false;
            self.page.pending_page_number_overlay = true;
            self.page.page_number_overlay_until = None;
            self.page.fit_scroll = 0.0;
            self.page.fit_scroll_to_bottom = false;
        } else {
            self.page.end_reached = true;
        }
    }

    /// Advance by one page regardless of two-page layout.
    pub(crate) fn next_page_single(&mut self) {
        if self.archive.page_count == 0 {
            return;
        }

        let mut next = self.page.current_index + 1;

        // If next page is wide skip showing current page alone and move to wide directly.
        if self.page.showing_pair && self.fits_in_pair(next + 1) == Some(false) {
            next += 1;
        }

        if next < self.archive.page_count {
            self.page.current_index = next;
            self.error = None;
            self.page.end_reached = false;
            self.page.pending_page_number_overlay = true;
            self.page.page_number_overlay_until = None;
            self.page.fit_scroll = 0.0;
            self.page.fit_scroll_to_bottom = false;
        } else {
            self.page.end_reached = true;
        }
    }

    pub(super) fn prev_page(&mut self) {
        if self.page.end_reached {
            self.page.end_reached = false;
            // Texture for the current page is already cached — trigger immediately.
            self.trigger_page_number_overlay();
            return;
        }
        if self.page.current_index > 0 {
            let step = self.previous_page_step();
            self.page.current_index -= step;

            // The page beside the new one was on screen already, so only the new one is shown.
            self.page.single_page_override = (step == 1
                && self.page.image_fit == ImageFit::TwoPages)
                .then_some(self.page.current_index);
            self.error = None;
            self.page.pending_page_number_overlay = true;
            self.page.page_number_overlay_until = None;
            self.page.fit_scroll = 0.0;
            self.page.fit_scroll_to_bottom = false;
        }
    }

    pub(crate) fn prev_page_to_bottom(&mut self) {
        let before = self.page.current_index;
        self.prev_page();
        if self.page.current_index != before {
            self.page.fit_scroll_to_bottom = true;
        }
    }

    /// Scrolls the current page down with overlap.
    /// Returns true if the scroll was consumed; false if already at the bottom.
    pub(crate) fn fit_scroll_down(&mut self) -> bool {
        if self.page.fit_max_scroll <= 0.0 || self.page.fit_scroll >= self.page.fit_max_scroll - 0.5
        {
            return false;
        }

        let step = self.page.viewport_height * (1.0 - FIT_WIDTH_SCROLL_OVERLAP);
        self.page.fit_scroll = (self.page.fit_scroll + step).min(self.page.fit_max_scroll);

        true
    }

    /// Scrolls the current page up with overlap.
    /// Returns true if the scroll was consumed; false if already at the top.
    pub(crate) fn fit_scroll_up(&mut self) -> bool {
        if self.page.fit_scroll <= 0.0 {
            return false;
        }

        let step = self.page.viewport_height * (1.0 - FIT_WIDTH_SCROLL_OVERLAP);
        self.page.fit_scroll = (self.page.fit_scroll - step).max(0.0);

        true
    }

    /// How many pages `Previous` moves back: two when the two pages before the current one
    /// would be shown as a pair, otherwise one. That makes it undo what `Next` did, which
    /// moves by two over a pair and by one over a page shown alone.
    fn previous_page_step(&self) -> usize {
        if self.page.current_index < 2 || self.page.image_fit != ImageFit::TwoPages {
            return 1;
        }

        match (
            self.fits_in_pair(self.page.current_index - 2),
            self.fits_in_pair(self.page.current_index - 1),
        ) {
            (Some(false), _) | (_, Some(false)) => 1,
            (Some(true), Some(true)) => 2,
            // A page whose size is not known yet: assume the layout being left behind.
            _ if self.page.showing_pair => 2,
            _ => 1,
        }
    }
}

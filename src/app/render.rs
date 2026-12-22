mod dialogs;
mod overlays;
mod pages;

use eframe::egui;
use egui::Vec2;

use super::page_texture::PageSlot;
use super::runtime::{App, ImageFit};
use crate::settings::MIN_VIEWPORT_SIDE;

const ERROR_COLOR: egui::Color32 = egui::Color32::from_rgb(220, 60, 60);

impl App {
    pub(super) fn show_main_view(&mut self, ui: &mut egui::Ui) {
        let available: Vec2 = ui.available_size();
        let pixels_per_point = ui.ctx().pixels_per_point();
        let physical_size = [
            (available.x * pixels_per_point).round() as u32,
            (available.y * pixels_per_point).round() as u32,
        ];

        self.page.viewport_height = available.y;

        // The override only applies while its page is the current one.
        if self.page.single_page_override != Some(self.page.current_index) {
            self.page.single_page_override = None;
        }

        // A collapsed panel (such as a minimized window) gives an unusably small viewport, so ignore it.
        if physical_size.iter().all(|&side| side >= MIN_VIEWPORT_SIDE) {
            self.page.viewport_size = physical_size;
        }

        if let Some(err) = &self.error {
            ui.centered_and_justified(|ui| {
                ui.label(egui::RichText::new(err).color(ERROR_COLOR));
            });

            self.show_info(ui, available);
            self.show_center_overlay(ui);

            return;
        }

        if self.page.end_reached {
            self.show_message_with_skipped(ui, "End of archive");
            self.show_info(ui, available);
            self.show_center_overlay(ui);

            return;
        }

        // Two-page layout requires each image to fit independently within half
        // the available width (scaled to the full available height).
        let right_idx = self.page.current_index + 1;
        let two_page = self.page.image_fit == ImageFit::TwoPages
            && self.archive.page_count > 1
            && self.page.single_page_override != Some(self.page.current_index)
            && match self.fits_in_pair(self.page.current_index) {
                // A page still loading counts as fitting, since its slot is half the view.
                Some(left_fits) => left_fits && self.fits_in_pair(right_idx).unwrap_or(true),
                // Left not loaded yet — keep the previous layout.
                None => self.page.showing_pair || self.background.fallback_left.is_none(),
            };

        // In two-page mode wait for the right page before showing
        // anything new — prevents the single-page flash while the
        // second image is still loading.
        let waiting =
            two_page && right_idx < self.archive.page_count && !self.page_resolved(right_idx);
        let ready_left = self.page_slot(self.page.current_index).filter(|_| !waiting);
        let ready = ready_left.is_some();

        if let Some(left) = ready_left {
            let right = if two_page && right_idx < self.archive.page_count {
                self.page_slot(right_idx)
            } else {
                None
            };
            self.background.fallback_left = left.texture().cloned();
            self.background.fallback_right = right.as_ref().and_then(PageSlot::texture).cloned();
            self.page.showing_pair = right.is_some();

            if self.page.pending_page_number_overlay {
                self.trigger_page_number_overlay();
                self.page.pending_page_number_overlay = false;
            }

            self.draw_fitted_pages(ui, &left, right.as_ref(), available);
        } else if let Some(left) = self.background.fallback_left.clone() {
            // Current page(s) not ready — keep showing whatever was last displayed.
            let right = if two_page {
                self.background
                    .fallback_right
                    .clone()
                    .map(PageSlot::Texture)
            } else {
                None
            };

            self.draw_fitted_pages(ui, &PageSlot::Texture(left), right.as_ref(), available);
        } else if self.background.archive_loading
            || self
                .background
                .pages_loading
                .contains(&(self.background.cache_generation, self.page.current_index))
            || (!self.page_resolved(self.page.current_index)
                && self.archive.handle.is_some()
                && self.archive.page_count > 0)
            || (two_page
                && right_idx < self.archive.page_count
                && self.page_resolved(self.page.current_index)
                && !self.page_resolved(right_idx))
        {
            ui.centered_and_justified(|ui| {
                ui.label("Loading…");
            });
        } else if self.archive.page_count == 0 && self.archive.handle.is_some() {
            self.show_message_with_skipped(ui, "No images found in this archive.");
        }

        self.show_info(ui, available);

        if (!ready && self.archive.handle.is_some() && self.archive.page_count != 0)
            || self.background.archive_search_active
        {
            Self::show_loading_spinner(ui);
        }

        self.show_page_number_overlay_on_change(ui);
        self.show_center_overlay(ui);
    }
}

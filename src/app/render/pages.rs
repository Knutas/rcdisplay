use std::time::Duration;

use eframe::egui;
use egui::Vec2;

use super::ERROR_COLOR;
use crate::app::{App, page_texture::PageSlot, runtime::ImageFit};

/// Compute display sizes for one or two pages within `available`.
/// The scale preserves aspect ratios and fits within the viewport.
pub(super) fn page_display_sizes(
    left: Vec2,
    right: Option<Vec2>,
    available: Vec2,
) -> (Vec2, Option<Vec2>) {
    if let Some(r) = right {
        let l_w = left.x * available.y / left.y;
        let r_w = r.x * available.y / r.y;
        let total_w = l_w + r_w;
        let scale = if total_w > available.x {
            available.x / total_w
        } else {
            1.0
        };

        (
            Vec2::new(l_w * scale, available.y * scale),
            Some(Vec2::new(r_w * scale, available.y * scale)),
        )
    } else {
        let scale = (available.x / left.x).min(available.y / left.y);

        (left * scale, None)
    }
}

impl App {
    pub(super) fn draw_fitted_pages(
        &mut self,
        ui: &mut egui::Ui,
        left: &PageSlot,
        right: Option<&PageSlot>,
        available: Vec2,
    ) {
        let elapsed = self.page.last_navigation.elapsed();
        match self.page.image_fit {
            ImageFit::TwoPages => {
                draw_pages(ui, left, right, available, self.page.reverse_order, elapsed);
            }
            ImageFit::SinglePage => {
                draw_pages(ui, left, None, available, self.page.reverse_order, elapsed);
            }
            ImageFit::Width => self.draw_fit_width_page(ui, left, available, elapsed),
        }
    }

    fn draw_fit_width_page(
        &mut self,
        ui: &mut egui::Ui,
        slot: &PageSlot,
        available: Vec2,
        elapsed: Duration,
    ) {
        let page = match slot {
            PageSlot::Texture(page) => page,
            PageSlot::Error(message) => {
                self.page.fit_max_scroll = 0.0;
                self.page.fit_scroll = 0.0;
                self.page.fit_scroll_to_bottom = false;
                draw_error(ui, ui.max_rect(), message);

                return;
            }
        };

        let (tex, next) = page.current_frame(elapsed);
        if let Some(next) = next {
            ui.ctx().request_repaint_after(next);
        }

        let tex_size = tex.resolution_vec2();
        let scale = available.x / tex_size.x;
        let display_h = tex_size.y * scale;
        self.page.fit_max_scroll = (display_h - available.y).max(0.0);

        if self.page.fit_scroll_to_bottom {
            self.page.fit_scroll = self.page.fit_max_scroll;
            self.page.fit_scroll_to_bottom = false;
        } else {
            self.page.fit_scroll = self.page.fit_scroll.clamp(0.0, self.page.fit_max_scroll);
        }

        let rect = ui.max_rect();
        let y_offset = if display_h <= available.y {
            (available.y - display_h) / 2.0
        } else {
            -self.page.fit_scroll
        };
        let image_rect = egui::Rect::from_min_size(
            rect.left_top() + egui::vec2(0.0, y_offset),
            egui::vec2(available.x, display_h),
        );

        ui.painter_at(rect).image(
            tex.id(),
            image_rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
    }
}

/// Draw one or two pages centred in the available area.
/// A page that failed to load is drawn as its error message in a box of the size the
/// page would otherwise reserve: half the width beside another page, the whole area alone.
fn draw_pages(
    ui: &mut egui::Ui,
    left: &PageSlot,
    right: Option<&PageSlot>,
    available: Vec2,
    reverse: bool,
    elapsed: Duration,
) {
    // In reverse mode swap the two pages so right-to-left reading order is preserved.
    let (left, right) = if reverse {
        match right {
            Some(r) => (r, Some(left)),
            None => (left, None),
        }
    } else {
        (left, right)
    };

    let slot_size = |slot: &PageSlot| match slot {
        PageSlot::Texture(page) => page.size_vec2(),
        PageSlot::Error(_) if right.is_some() => Vec2::new(available.x / 2.0, available.y),
        PageSlot::Error(_) => available,
    };
    let (left_size, right_size) =
        page_display_sizes(slot_size(left), right.map(slot_size), available);
    let pad_y = ((available.y - left_size.y) / 2.0).max(0.0);
    // Two pages sit against the centre line; a single page is centred.
    let pad_x = if right.is_some() {
        (available.x / 2.0 - left_size.x).max(0.0)
    } else {
        ((available.x - left_size.x) / 2.0).max(0.0)
    };

    let mut next_frames = [None; 2];
    ui.add_space(pad_y);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(pad_x);
        next_frames[0] = add_slot(ui, left, left_size, elapsed);

        if let (Some(right), Some(right_size)) = (right, right_size) {
            next_frames[1] = add_slot(ui, right, right_size, elapsed);
        }
    });

    // Schedule the next repaint for whichever animated page changes frame first.
    if let Some(next) = next_frames.into_iter().flatten().min() {
        ui.ctx().request_repaint_after(next);
    }
}

/// Add one page at `size`. Returns how long until an animated page changes frame.
fn add_slot(ui: &mut egui::Ui, slot: &PageSlot, size: Vec2, elapsed: Duration) -> Option<Duration> {
    match slot {
        PageSlot::Texture(page) => {
            let (texture, next) = page.current_frame(elapsed);
            ui.add(egui::Image::new(egui::load::SizedTexture::new(
                texture.id(),
                size,
            )));

            next
        }
        PageSlot::Error(message) => {
            let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
            draw_error(ui, rect, message);

            None
        }
    }
}

fn draw_error(ui: &mut egui::Ui, rect: egui::Rect, message: &str) {
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));

    child.centered_and_justified(|ui| {
        ui.label(egui::RichText::new(message).color(ERROR_COLOR));
    });
}

use eframe::egui;
use egui::Vec2;

use crate::app::page_texture::PageTexture;
use crate::app::{App, runtime::ImageFit};

impl App {
    pub(super) fn show_info(&self, ui: &egui::Ui, available: Vec2) {
        if self.show_info {
            self.show_page_info_overlay(ui, available);
            self.show_archive_info_overlay(ui);
            self.show_page_number_overlay(ui);
        }
    }

    pub(super) fn show_message_with_skipped(&self, ui: &egui::Ui, message: &str) {
        egui::Area::new(egui::Id::unique("centered_message"))
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ui.ctx(), |ui| {
                ui.vertical_centered(|ui| {
                    ui.label(message);

                    if !self.archive.skipped_files.is_empty() {
                        ui.add_space(8.0);
                        ui.label("Non-image files:");
                        ui.add_space(4.0);

                        egui::ScrollArea::vertical()
                            .max_height(500.0)
                            .show(ui, |ui| {
                                for name in &self.archive.skipped_files {
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(name)
                                                .font(egui::FontId::monospace(12.0))
                                                .color(egui::Color32::from_gray(200)),
                                        )
                                        .wrap_mode(egui::TextWrapMode::Extend),
                                    );
                                }
                            });
                    }
                });
            });
    }

    pub(super) fn show_loading_spinner(ui: &egui::Ui) {
        egui::Area::new(egui::Id::unique("loading_spinner"))
            .anchor(egui::Align2::RIGHT_BOTTOM, Vec2::ZERO)
            .show(ui.ctx(), |ui| {
                ui.spinner();
            });

        ui.ctx().request_repaint();
    }

    pub(super) fn show_page_number_overlay_on_change(&mut self, ui: &egui::Ui) {
        if let Some(until) = self.page.page_number_overlay_until {
            let now = std::time::Instant::now();
            if until > now && !self.show_info {
                self.show_page_number_overlay(ui);

                ui.ctx().request_repaint_after(until - now);
            } else {
                self.page.page_number_overlay_until = None;
            }
        }
    }

    pub(super) fn show_center_overlay(&mut self, ui: &egui::Ui) {
        if let Some(until) = self.center_overlay_until {
            let now = std::time::Instant::now();
            if until > now {
                egui::Area::new(egui::Id::unique("center_overlay"))
                    .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                    .show(ui.ctx(), |ui| {
                        egui::Frame::new()
                            .fill(egui::Color32::from_black_alpha(180))
                            .corner_radius(5)
                            .inner_margin(egui::Margin::same(10))
                            .show(ui, |ui| {
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(&self.center_overlay_text)
                                            .font(egui::FontId::proportional(18.0))
                                            .color(egui::Color32::WHITE),
                                    )
                                    .wrap_mode(egui::TextWrapMode::Extend),
                                );
                            });
                    });

                ui.ctx().request_repaint_after(until - now);
            } else {
                self.center_overlay_until = None;
            }
        }
    }

    fn show_page_info_overlay(&self, ui: &egui::Ui, available: Vec2) {
        let left_texture = self
            .background
            .texture_cache
            .get(&self.page.current_index)
            .cloned();
        let right_index = self.page.current_index + 1;
        let right_texture = if self.page.showing_pair && right_index < self.archive.page_count {
            self.background.texture_cache.get(&right_index).cloned()
        } else {
            None
        };

        if let Some(ref left_texture) = left_texture {
            let left_texture_size = left_texture.size_vec2();
            let right_texture_size = right_texture.as_ref().map(PageTexture::size_vec2);

            let (left_display_size, right_display_size) = match self.page.image_fit {
                ImageFit::TwoPages => super::pages::page_display_sizes(
                    left_texture_size,
                    right_texture_size,
                    available,
                ),
                ImageFit::SinglePage => {
                    super::pages::page_display_sizes(left_texture_size, None, available)
                }
                ImageFit::Width => {
                    let scale = available.x / left_texture_size.x;
                    (Vec2::new(available.x, left_texture_size.y * scale), None)
                }
            };

            // Sizes are laid out in points, while the native size is in image pixels.
            let pixels_per_point = ui.ctx().pixels_per_point();
            let get_page_details = |idx: usize, disp: Vec2| -> Vec<String> {
                let disp = disp * pixels_per_point;
                let native = self
                    .background
                    .native_sizes
                    .get(&idx)
                    .map_or(disp, |&[w, h]| Vec2::new(w as f32, h as f32));

                vec![
                    self.archive
                        .page_names
                        .get(idx)
                        .cloned()
                        .unwrap_or_else(|| "?".to_owned()),
                    format!(
                        "{} × {} @ {:.0} %",
                        native.x as u32,
                        native.y as u32,
                        disp.x / native.x * 100.0
                    ),
                ]
            };

            let mut lines = get_page_details(self.page.current_index, left_display_size);

            if let Some(right_display_size) = right_display_size {
                lines.push(String::new());
                lines.extend(get_page_details(right_index, right_display_size));
            }

            Self::show_info_overlay(
                ui,
                "info_bottom_left",
                egui::Align2::LEFT_BOTTOM,
                0.2,
                &lines.join("\n"),
            );
        }
    }

    fn show_archive_info_overlay(&self, ui: &egui::Ui) {
        let archive_info = self.archive.path.as_deref().map_or_else(
            || ["?".to_owned(), "?".to_owned()],
            |path| {
                [
                    path.file_name()
                        .map_or_else(|| "?".into(), |name| name.to_string_lossy().into_owned()),
                    path.parent()
                        .map_or_else(|| "?".into(), |dir| dir.to_string_lossy().into_owned()),
                ]
            },
        );

        Self::show_info_overlay(
            ui,
            "info_bottom_center",
            egui::Align2::CENTER_BOTTOM,
            0.6,
            &archive_info.join("\n"),
        );
    }

    fn show_info_overlay(
        ui: &egui::Ui,
        id: &str,
        anchor: egui::Align2,
        width_fraction: f32,
        text: &str,
    ) {
        let ctx = ui.ctx();
        let screen = ctx.content_rect();
        let max_width = screen.width() * width_fraction;
        let margin = egui::Margin::same((max_width / 2.0).floor().min(8.0) as i8);
        let padding = f32::from(margin.left + margin.right);
        let font = egui::FontId::monospace(12.0);
        let text_color = egui::Color32::WHITE;
        let text_width = ctx.fonts_mut(|fonts| {
            fonts
                .layout_no_wrap(text.to_owned(), font.clone(), text_color)
                .size()
                .x
                .min((max_width - padding).max(0.0))
        });
        let clip_rect =
            anchor.align_size_within_rect(egui::vec2(max_width, screen.height()), screen);

        egui::Area::new(egui::Id::unique(id))
            .anchor(anchor, Vec2::ZERO)
            .default_width(text_width + padding)
            .show(ctx, |ui| {
                ui.set_clip_rect(ui.clip_rect().intersect(clip_rect));

                egui::Frame::new()
                    .fill(egui::Color32::from_black_alpha(180))
                    .inner_margin(margin)
                    .show(ui, |ui| {
                        ui.set_width(text_width);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(text).font(font).color(text_color),
                            )
                            .wrap()
                            .halign(anchor.x()),
                        );
                    });
            });
    }

    fn show_page_number_overlay(&self, ui: &egui::Ui) {
        if self.archive.page_count > 0 {
            let text = if self.page.showing_pair
                && self.page.current_index + 1 < self.archive.page_count
            {
                format!(
                    "{}-{} / {}",
                    self.page.current_index + 1,
                    self.page.current_index + 2,
                    self.archive.page_count
                )
            } else {
                format!(
                    "{} / {}",
                    self.page.current_index + 1,
                    self.archive.page_count
                )
            };

            egui::Area::new(egui::Id::unique("page_number_overlay"))
                .anchor(egui::Align2::RIGHT_BOTTOM, Vec2::ZERO)
                .show(ui.ctx(), |ui| {
                    egui::Frame::new()
                        .fill(egui::Color32::from_black_alpha(180))
                        .inner_margin(egui::Margin {
                            left: 2,
                            right: 0,
                            top: 2,
                            bottom: 0,
                        })
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(text)
                                        .font(egui::FontId::proportional(13.0))
                                        .color(egui::Color32::from_gray(160)),
                                )
                                .wrap_mode(egui::TextWrapMode::Extend),
                            );
                        });
                });
        }
    }
}

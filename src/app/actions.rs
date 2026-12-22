use eframe::egui;

use super::input::{Action, Input};
use super::runtime::{App, ArchiveSortOrder, ImageFit};
use super::saved_state::load_saved_state;
use crate::settings::{NAV_THROTTLE, OVERLAY_DURATION};

impl App {
    pub(super) fn handle_action(
        &mut self,
        ctx: &egui::Context,
        frame: &eframe::Frame,
        input: Input,
    ) {
        use Action::*;

        let action = match input.action {
            RightPage if self.page.reverse_order => PreviousPage,
            RightPage => NextPage,
            LeftPage if self.page.reverse_order => NextPage,
            LeftPage => PreviousPage,
            action => action,
        };

        if matches!(
            action,
            Next | NextSingle | NextPage | Previous | PreviousPage | FirstPage | LastPage
        ) {
            self.last_pointer_activity = None;
            self.show_info = false;
            self.page.last_navigation = std::time::Instant::now();
        }

        match action {
            Next | NextSingle | NextPage
                if self.page_resolved(self.page.current_index)
                    && (!input.repeat || self.page.last_next_at.elapsed() >= NAV_THROTTLE) =>
            {
                self.page.last_next_at = std::time::Instant::now();
                let scrolled = action != NextPage
                    && self.page.image_fit == ImageFit::Width
                    && self.fit_scroll_down();

                if !scrolled {
                    if action == NextSingle {
                        self.next_page_single();
                    } else {
                        self.next_page();
                    }
                }
            }
            Previous | PreviousPage
                if self.page_resolved(self.page.current_index)
                    && (!input.repeat || self.page.last_prev_at.elapsed() >= NAV_THROTTLE) =>
            {
                self.page.last_prev_at = std::time::Instant::now();
                let scrolled = action != PreviousPage
                    && self.page.image_fit == ImageFit::Width
                    && self.fit_scroll_up();

                if !scrolled {
                    self.prev_page_to_bottom();
                }
            }
            FirstPage => {
                self.page.current_index = 0;
                self.error = None;
                self.page.fit_scroll = 0.0;
                self.page.fit_scroll_to_bottom = false;

                if self.page.end_reached {
                    self.background.fallback_left = None;
                    self.background.fallback_right = None;
                }

                self.page.end_reached = false;
                self.page.pending_page_number_overlay = true;
                self.page.page_number_overlay_until = None;
            }
            LastPage if self.archive.page_count > 0 => {
                self.page.current_index = self.archive.page_count - 1;
                self.error = None;
                self.page.fit_scroll = 0.0;
                self.page.fit_scroll_to_bottom = false;
                self.page.end_reached = false;
                self.page.pending_page_number_overlay = true;
                self.page.page_number_overlay_until = None;
            }
            NextArchive => self.open_sibling_archive(true),
            PreviousArchive => self.open_sibling_archive(false),
            FirstArchive => self.open_boundary_archive(true),
            LastArchive => self.open_boundary_archive(false),
            CancelArchiveSearch => self.cancel_archive_search(),
            Close => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Minimize => ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
            Fullscreen => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!self.is_fullscreen));
            }
            OpenArchive => self.select_and_open_file(frame),
            Resume => {
                let saved = load_saved_state();

                if let Some(path) = saved.archive {
                    self.open_path_at(path, Some(saved.page));
                }
            }
            ShowInExplorer => {
                if let Some(path) = self.archive.path.as_ref() {
                    if path.exists() {
                        let _ = std::process::Command::new("explorer")
                            .arg("/select,")
                            .arg(path)
                            .spawn();
                    } else if let Some(dir) = path.ancestors().skip(1).find(|p| p.exists()) {
                        let _ = std::process::Command::new("explorer").arg(dir).spawn();
                    }
                }
            }
            Reverse => self.page.reverse_order = !self.page.reverse_order,
            ToggleInfo => self.show_info = !self.show_info,
            CycleSort => {
                self.archive.sort_order = match self.archive.sort_order {
                    ArchiveSortOrder::Name => ArchiveSortOrder::ModifiedOldest,
                    ArchiveSortOrder::ModifiedOldest => ArchiveSortOrder::SizeLargest,
                    ArchiveSortOrder::SizeLargest => ArchiveSortOrder::Name,
                };
                let sort_order = match self.archive.sort_order {
                    ArchiveSortOrder::Name => "name (natural order)",
                    ArchiveSortOrder::ModifiedOldest => "date (oldest first)",
                    ArchiveSortOrder::SizeLargest => "size (largest first)",
                };
                self.center_overlay_text = format!("Sorting archives by {sort_order}");
                self.center_overlay_until = Some(std::time::Instant::now() + OVERLAY_DURATION);
            }
            CycleFit => {
                self.page.image_fit = match self.page.image_fit {
                    ImageFit::TwoPages => ImageFit::SinglePage,
                    ImageFit::SinglePage => ImageFit::Width,
                    ImageFit::Width => ImageFit::TwoPages,
                };
                self.page.fit_scroll = 0.0;
                self.page.fit_scroll_to_bottom = false;
                let fit_name = match self.page.image_fit {
                    ImageFit::TwoPages => "two pages",
                    ImageFit::SinglePage => "single page",
                    ImageFit::Width => "width",
                };
                self.center_overlay_text = format!("Fit {fit_name}");
                self.center_overlay_until = Some(std::time::Instant::now() + OVERLAY_DURATION);
            }
            ReloadImages if !input.repeat && self.archive.handle.is_some() => {
                self.clear_image_cache();
                self.error = None;
                self.page.end_reached = false;
                ctx.request_repaint();
            }
            DeleteArchive if self.archive.path.is_some() => self.delete_current_archive(),
            HelpOpen => self.help_open = true,
            BookmarkOpen | BookmarkAdd => self.bookmark_handle_action(action),
            _ => {}
        }
    }
}

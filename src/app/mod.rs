mod actions;
mod archive;
mod bookmarks;
mod input;
mod loader;
mod navigation;
mod page_texture;
mod preload;
mod render;
mod runtime;
mod saved_state;
mod storage;
mod wic;

use eframe::egui;

use self::saved_state::write_saved_state;

pub(crate) use self::runtime::App;
pub(crate) use self::saved_state::load_saved_state;

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.process_background_messages();

        self.manage_preload(ctx);

        self.is_fullscreen = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));

        let pointer_active = ctx.input(|i| {
            i.pointer.delta() != egui::Vec2::ZERO
                || i.pointer.any_pressed()
                || i.pointer.any_released()
        });

        if pointer_active {
            self.last_pointer_activity = Some(std::time::Instant::now());
        }

        if let Some((path, page)) = self.bookmark.to_open.take() {
            self.open_path_at(path, Some(page));
            self.bookmark.dialog_open = false;
        }

        self.input_action = None;
        if self.pending_confirmation().is_none() && !self.help_open {
            let context = if self.bookmark.dialog_open {
                input::Context::Bookmarks
            } else {
                input::Context::Viewer
            };

            if context == input::Context::Viewer {
                let mut dropped = ctx.input(|i| {
                    i.raw
                        .dropped_files
                        .iter()
                        .map(|file| file.path().to_path_buf())
                        .collect::<Vec<_>>()
                        .into_iter()
                });

                if let Some(path) = dropped.next() {
                    self.open_path(path);
                    crate::open_in_new_instances(dropped);
                }
            }

            if let Some(input) = input::read(ctx, context) {
                self.input_action = Some(input.action);

                if context == input::Context::Viewer {
                    self.handle_action(ctx, frame, input);
                } else {
                    self.bookmark_handle_action(input.action);
                }
            }
        }

        if let Some(last_activity) = self.last_pointer_activity {
            let idle = last_activity.elapsed();

            if let Some(remaining) = crate::settings::CURSOR_HIDE_AFTER.checked_sub(idle) {
                ctx.request_repaint_after(remaining);
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        self.show_main_view(ui);

        self.show_bookmark_panel(&ctx);
        self.show_help(&ctx);
        self.show_confirmation_dialog(&ctx);

        // Applied last so it overrides all.
        if let Some(last_activity) = self.last_pointer_activity {
            let hide_cursor = last_activity.elapsed() >= crate::settings::CURSOR_HIDE_AFTER;
            if hide_cursor {
                ctx.set_cursor_icon(egui::CursorIcon::None);
            } else {
                ctx.set_cursor_icon(egui::CursorIcon::Default);
            }
        } else {
            ctx.set_cursor_icon(egui::CursorIcon::None);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        let saved = self.archive.handle.is_none().then(load_saved_state);
        let (archive, page) = if let Some(saved) = &saved {
            (saved.archive.as_deref(), saved.page)
        } else {
            (self.archive.path.as_deref(), self.page.current_index)
        };

        write_saved_state(archive, page, self.is_fullscreen, self.page.reverse_order);
    }
}

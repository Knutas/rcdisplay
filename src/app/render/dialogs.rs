use eframe::egui;

use crate::app::{
    bookmarks::BookmarkMode,
    input::{self, Action, Context},
    runtime::App,
};

impl App {
    pub(crate) fn show_bookmark_panel(&mut self, ctx: &egui::Context) {
        if !self.bookmark.dialog_open {
            return;
        }

        let modal =
            egui::Modal::new(egui::Id::unique("bookmarks")).show(ctx, |ui| {
                egui::Frame::new()
                    .inner_margin(egui::Margin::same(4))
                    .show(ui, |ui| {
                        ui.set_min_width(200.0);

                        if let Some(error) = &self.bookmark.error {
                            ui.colored_label(egui::Color32::LIGHT_RED, error);
                        }

                        match self.bookmark.mode {
                            BookmarkMode::NewFolder | BookmarkMode::RenameFolder => {
                                ui.spacing_mut().item_spacing = egui::vec2(8.0, 12.0);

                                let renaming = self.bookmark.mode == BookmarkMode::RenameFolder;
                                ui.heading("Folder name");

                                let text_edit =
                                    egui::TextEdit::singleline(&mut self.bookmark.folder_name)
                                        .id(egui::Id::unique("bookmark_folder_name"))
                                        .show(ui);
                                let response = text_edit.response.response;

                                if self.bookmark.focus_name {
                                    response.request_focus();

                                    let mut state = text_edit.state;
                                    state.cursor.set_char_range(Some(
                                        egui::text::CCursorRange::one(egui::text::CCursor::new(
                                            self.bookmark.folder_name.chars().count(),
                                        )),
                                    ));
                                    state.store(ui.ctx(), response.id);

                                    self.bookmark.focus_name = false;
                                }

                                if response.lost_focus()
                                    && self.input_action == Some(Action::BookmarkConfirm)
                                {
                                    if renaming {
                                        self.bookmark_rename_folder();
                                    } else {
                                        self.bookmark_create_folder();
                                    }

                                    if self.bookmark.dialog_open
                                        && matches!(
                                            self.bookmark.mode,
                                            BookmarkMode::NewFolder | BookmarkMode::RenameFolder
                                        )
                                    {
                                        response.request_focus();
                                    }
                                }

                                ui.horizontal(|ui| {
                                    if ui
                                        .button(if renaming { "Rename" } else { "Create" })
                                        .clicked()
                                    {
                                        if renaming {
                                            self.bookmark_rename_folder();
                                        } else {
                                            self.bookmark_create_folder();
                                        }
                                    }

                                    if ui.button("Cancel").clicked() {
                                        if renaming {
                                            self.bookmark.error = None;
                                            self.bookmark.mode = BookmarkMode::Browse;
                                        } else {
                                            self.bookmark.dialog_open = false;
                                        }
                                    }
                                });
                            }
                            mode => {
                                if mode == BookmarkMode::Add {
                                    ui.heading("Add bookmark");
                                }

                                let options = if mode == BookmarkMode::Add {
                                    self.bookmark_add_options()
                                } else {
                                    Vec::new()
                                };
                                let rows = if mode == BookmarkMode::Add {
                                    options
                                        .iter()
                                        .map(|option| option.label.clone())
                                        .collect::<Vec<_>>()
                                } else {
                                    self.bookmark_rows()
                                };

                                if rows.is_empty() && self.bookmark.error.is_none() {
                                    ui.label("No bookmarks.");
                                }

                                let rect = ctx.content_rect();
                                let desired_size = egui::vec2(
                                    (rect.width().min(1000.0) - 16.0).max(0.0),
                                    (rect.height() * 0.8 - 16.0).max(0.0),
                                );

                                ui.allocate_ui(desired_size, |ui| {
                                    egui::ScrollArea::vertical().auto_shrink([true, true]).show(
                                        ui,
                                        |ui| {
                                            ui.spacing_mut().button_padding.x = 2.0;

                                            for (index, label) in rows.iter().enumerate() {
                                                let selected = index
                                                    == if mode == BookmarkMode::Add {
                                                        self.bookmark.add_selected
                                                    } else {
                                                        self.bookmark.selected
                                                    };

                                                let response = ui.add_enabled(
                                                    self.bookmark.error.is_none(),
                                                    egui::Button::selectable(selected, label)
                                                        .corner_radius(egui::CornerRadius::same(2)),
                                                );

                                                if selected && self.bookmark.scroll_to_selected {
                                                    response.scroll_to_me(None);
                                                    self.bookmark.scroll_to_selected = false;
                                                }

                                                if response.clicked() {
                                                    if mode == BookmarkMode::Add {
                                                        self.bookmark.add_selected = index;
                                                        self.bookmark_apply_action(
                                                            options[index].action,
                                                        );
                                                    } else {
                                                        self.bookmark.selected = index;
                                                        self.bookmark_activate_row(index);
                                                    }
                                                }
                                            }
                                        },
                                    );
                                });
                            }
                        }
                    });
            });

        if modal.should_close() {
            self.bookmark.dialog_open = false;
        }
    }

    pub(crate) fn show_confirmation_dialog(&mut self, ctx: &egui::Context) {
        let Some(confirmation) = self.pending_confirmation() else {
            return;
        };
        let initial_focus = confirmation.take_initial_focus();

        let mut confirmed = false;
        let mut cancelled = false;
        let modal = egui::Modal::new(egui::Id::unique("confirmation")).show(ctx, |ui| {
            egui::Frame::new()
                .inner_margin(egui::Margin::same(4))
                .show(ui, |ui| {
                    ui.set_min_width(280.0);
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 12.0);

                    ui.heading(confirmation.title());
                    ui.label(confirmation.message());

                    ui.horizontal(|ui| {
                        let yes = ui.button("Yes");
                        if initial_focus {
                            yes.request_focus();
                        }

                        if yes.clicked() {
                            confirmed = true;
                        }

                        let no = ui.button("No");
                        if no.clicked() {
                            cancelled = true;
                        }
                    });
                });
        });

        if cancelled || modal.should_close() {
            self.cancel_confirmation();
        } else if confirmed {
            self.accept_confirmation();
        }
    }

    pub(crate) fn show_help(&mut self, ctx: &egui::Context) {
        if !self.help_open {
            return;
        }

        let modal = egui::Modal::new(egui::Id::unique("help")).show(ctx, |ui| {
            egui::Frame::new()
                .inner_margin(egui::Margin::same(4))
                .show(ui, |ui| {
                    let rect = ctx.content_rect();
                    let list_size = egui::vec2(rect.width() * 0.9, rect.height() * 0.75);

                    ui.allocate_ui(list_size, |ui| {
                        egui::ScrollArea::both().show(ui, |ui| {
                            ui.horizontal_top(|ui| {
                                for (context, heading) in [
                                    (Context::Viewer, "Viewer"),
                                    (Context::Bookmarks, "Bookmarks"),
                                ] {
                                    ui.vertical(|ui| {
                                        ui.heading(heading);
                                        egui::Grid::new(heading).striped(true).show(ui, |ui| {
                                            for binding in input::display_bindings(context) {
                                                ui.add(
                                                    egui::Label::new(binding.label(ctx)).extend(),
                                                );
                                                ui.add(
                                                    egui::Label::new(
                                                        binding
                                                            .description(self.page.reverse_order),
                                                    )
                                                    .extend(),
                                                );
                                                ui.end_row();
                                            }
                                        });
                                    });
                                }
                            });
                        });
                    });
                });
        });

        if modal.should_close() {
            self.help_open = false;
        }
    }
}

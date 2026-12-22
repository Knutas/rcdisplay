use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::input::Action;
use super::runtime::App;
use super::storage::write_atomic;

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Bookmark {
    pub archive: PathBuf,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub page: usize,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub(super) enum BookmarkEntry {
    Folder {
        folder: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        bookmarks: Vec<Bookmark>,
    },
    Bookmark(Bookmark),
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum BookmarkMode {
    Browse,
    Add,
    NewFolder,
    RenameFolder,
}

#[derive(Clone, Copy)]
pub(super) enum BookmarkAddAction {
    Update { index: usize, folder: Option<usize> },
    Root,
    Folder { index: usize },
    NewFolder,
}

#[derive(Clone)]
pub(super) struct BookmarkOption {
    pub(super) label: String,
    pub(super) action: BookmarkAddAction,
}

impl App {
    pub(super) fn bookmark_rows(&self) -> Vec<String> {
        if let Some(index) = self.bookmark.folder
            && let Some(BookmarkEntry::Folder { bookmarks, .. }) =
                self.bookmark.bookmarks.get(index)
        {
            return std::iter::once("..".to_owned())
                .chain(bookmarks.iter().map(bookmark_label))
                .collect();
        }

        self.bookmark
            .bookmarks
            .iter()
            .map(|entry| match entry {
                BookmarkEntry::Folder { folder, .. } => format!("[{folder}]"),
                BookmarkEntry::Bookmark(bookmark) => bookmark_label(bookmark),
            })
            .collect()
    }

    pub(super) fn bookmark_add_options(&self) -> Vec<BookmarkOption> {
        let Some(archive) = self.archive.path.as_deref() else {
            return Vec::new();
        };

        let mut options = vec![BookmarkOption {
            label: "Add to root".to_owned(),
            action: BookmarkAddAction::Root,
        }];

        for (index, entry) in self.bookmark.bookmarks.iter().enumerate() {
            match entry {
                BookmarkEntry::Bookmark(bookmark)
                    if same_file_or_folder(&bookmark.archive, archive) =>
                {
                    options.push(BookmarkOption {
                        label: format!("Update {}", bookmark_label(bookmark)),
                        action: BookmarkAddAction::Update {
                            index,
                            folder: None,
                        },
                    });
                }
                BookmarkEntry::Folder { folder, bookmarks } => {
                    for (child, bookmark) in bookmarks.iter().enumerate() {
                        if same_file_or_folder(&bookmark.archive, archive) {
                            options.push(BookmarkOption {
                                label: format!("Update [{folder}]: {}", bookmark_label(bookmark)),
                                action: BookmarkAddAction::Update {
                                    index: child,
                                    folder: Some(index),
                                },
                            });
                        }
                    }
                }
                _ => {}
            }
        }

        for (index, entry) in self.bookmark.bookmarks.iter().enumerate() {
            if let BookmarkEntry::Folder { folder, .. } = entry {
                options.push(BookmarkOption {
                    label: format!("Add to [{folder}]"),
                    action: BookmarkAddAction::Folder { index },
                });
            }
        }

        options.push(BookmarkOption {
            label: "Create new folder...".to_owned(),
            action: BookmarkAddAction::NewFolder,
        });

        options
    }

    pub(super) fn bookmark_apply_action(&mut self, action: BookmarkAddAction) {
        let Some(archive) = self.archive.path.clone() else {
            return;
        };

        let bookmark = Bookmark {
            archive,
            page: self.page.current_index,
        };

        let previous = self.bookmark.bookmarks.clone();

        match action {
            BookmarkAddAction::Update {
                index,
                folder: None,
            } => {
                let Some(BookmarkEntry::Bookmark(existing)) =
                    self.bookmark.bookmarks.get_mut(index)
                else {
                    return;
                };

                *existing = bookmark;
            }
            BookmarkAddAction::Update {
                index,
                folder: Some(folder),
            } => {
                let Some(BookmarkEntry::Folder { bookmarks, .. }) =
                    self.bookmark.bookmarks.get_mut(folder)
                else {
                    return;
                };

                let Some(existing) = bookmarks.get_mut(index) else {
                    return;
                };

                *existing = bookmark;
            }
            BookmarkAddAction::Root => self
                .bookmark
                .bookmarks
                .push(BookmarkEntry::Bookmark(bookmark)),
            BookmarkAddAction::Folder { index } => {
                let Some(BookmarkEntry::Folder { bookmarks, .. }) =
                    self.bookmark.bookmarks.get_mut(index)
                else {
                    return;
                };

                bookmarks.push(bookmark);
            }
            BookmarkAddAction::NewFolder => {
                self.bookmark.folder_name.clear();
                self.bookmark.focus_name = true;
                self.bookmark.mode = BookmarkMode::NewFolder;

                return;
            }
        }

        if self.persist_or_revert(previous) {
            self.bookmark.dialog_open = false;
        }
    }

    pub(super) fn bookmark_create_folder(&mut self) {
        let Some(name) = self.valid_bookmark_folder_name(None) else {
            return;
        };

        let Some(archive) = self.archive.path.clone() else {
            return;
        };

        let previous = self.bookmark.bookmarks.clone();
        self.bookmark.bookmarks.push(BookmarkEntry::Folder {
            folder: name,
            bookmarks: vec![Bookmark {
                archive,
                page: self.page.current_index,
            }],
        });

        if self.persist_or_revert(previous) {
            self.bookmark.dialog_open = false;
        }
    }

    pub(super) fn bookmark_rename_folder(&mut self) {
        let index = self.bookmark.selected;
        let Some(name) = self.valid_bookmark_folder_name(Some(index)) else {
            return;
        };

        let previous = self.bookmark.bookmarks.clone();
        let Some(BookmarkEntry::Folder { folder, .. }) = self.bookmark.bookmarks.get_mut(index)
        else {
            return;
        };

        *folder = name;

        if self.persist_or_revert(previous) {
            self.bookmark.mode = BookmarkMode::Browse;
            self.bookmark.scroll_to_selected = true;
        }
    }

    pub(super) fn bookmark_activate_row(&mut self, index: usize) {
        if let Some(folder) = self.bookmark.folder {
            if index == 0 {
                // ".." was selected, move to root
                self.bookmark.folder = None;
                self.bookmark.selected = folder;
            } else if let Some(BookmarkEntry::Folder { bookmarks, .. }) =
                self.bookmark.bookmarks.get(folder)
                && let Some(bookmark) = bookmarks.get(index - 1)
            {
                self.bookmark.to_open = Some((bookmark.archive.clone(), bookmark.page));
            }
        } else if let Some(entry) = self.bookmark.bookmarks.get(index) {
            match entry {
                BookmarkEntry::Folder { .. } => {
                    self.bookmark.folder = Some(index);
                    self.bookmark.selected = 0;
                }
                BookmarkEntry::Bookmark(bookmark) => {
                    self.bookmark.to_open = Some((bookmark.archive.clone(), bookmark.page));
                }
            }
        }

        self.bookmark.scroll_to_selected = true;
    }

    pub(super) fn bookmark_delete_folder(&mut self, index: usize) {
        if matches!(
            self.bookmark.bookmarks.get(index),
            Some(BookmarkEntry::Folder { .. })
        ) {
            let previous = self.bookmark.bookmarks.clone();
            self.bookmark.bookmarks.remove(index);

            if self.persist_or_revert(previous) {
                self.bookmark.selected = self
                    .bookmark
                    .selected
                    .min(self.bookmark.bookmarks.len().saturating_sub(1));
            }
        }
    }

    pub(super) fn bookmark_handle_action(&mut self, action: Action) {
        if action == Action::BookmarkOpen && !self.bookmark.dialog_open {
            self.bookmark.mode = BookmarkMode::Browse;
            self.reload_bookmarks();
            self.bookmark.scroll_to_selected = true;
            self.bookmark.dialog_open = true;

            return;
        }

        if action == Action::BookmarkAdd && self.archive.path.is_some() {
            if !self.bookmark.dialog_open {
                self.init_add_dialog();

                return;
            }

            if self.bookmark.dialog_open && self.bookmark.mode == BookmarkMode::Browse {
                self.update_selected_bookmark();

                return;
            }
        }

        if !self.bookmark.dialog_open {
            return;
        }

        if matches!(
            self.bookmark.mode,
            BookmarkMode::NewFolder | BookmarkMode::RenameFolder
        ) || self.bookmark.error.is_some()
        {
            return;
        }

        let rows = if self.bookmark.mode == BookmarkMode::Add {
            self.bookmark_add_options()
                .into_iter()
                .map(|option| option.label)
                .collect()
        } else {
            self.bookmark_rows()
        };

        let count = rows.len();
        if count == 0 {
            return;
        }

        self.update_selection(action, count);

        if self.bookmark.mode == BookmarkMode::Browse {
            match action {
                Action::BookmarkRename if self.bookmark.folder.is_none() => {
                    if let Some(BookmarkEntry::Folder { folder, .. }) =
                        self.bookmark.bookmarks.get(self.bookmark.selected)
                    {
                        self.bookmark.folder_name = folder.clone();
                        self.bookmark.focus_name = true;
                        self.bookmark.mode = BookmarkMode::RenameFolder;
                    }
                }
                Action::BookmarkMoveUp => self.move_bookmark_row(false),
                Action::BookmarkMoveDown => self.move_bookmark_row(true),
                Action::BookmarkMoveTop => self.move_bookmark_row_to_edge(true),
                Action::BookmarkMoveBottom => self.move_bookmark_row_to_edge(false),
                Action::BookmarkDelete => self.delete_bookmark_row(),
                _ => {}
            }
        }

        if action == Action::BookmarkConfirm {
            if self.bookmark.mode == BookmarkMode::Add {
                if let Some(option) = self
                    .bookmark_add_options()
                    .get(self.bookmark.add_selected)
                    .cloned()
                {
                    self.bookmark_apply_action(option.action);
                }
            } else {
                self.bookmark_activate_row(self.bookmark.selected);
            }
        }

        if let Action::BookmarkJump(ch) = action {
            self.jump_to_bookmark_char(ch, &rows);
        }
    }

    /// Saves the bookmarks. If that fails, `previous` is restored so the list in memory
    /// never differs from what is on disk; the error is left in `bookmark_error`.
    fn persist_or_revert(&mut self, previous: Vec<BookmarkEntry>) -> bool {
        if self.persist_bookmarks() {
            return true;
        }

        self.bookmark.bookmarks = previous;

        false
    }

    fn persist_bookmarks(&mut self) -> bool {
        match save_bookmarks(&self.bookmark.bookmarks) {
            Ok(()) => {
                self.bookmark.error = None;
                true
            }
            Err(error) => {
                self.bookmark.error = Some(error);
                false
            }
        }
    }

    fn reload_bookmarks(&mut self) -> bool {
        match load_bookmarks() {
            Ok(bookmarks) => {
                self.bookmark.bookmarks = bookmarks;
                self.bookmark.error = None;

                if let Some(folder) = self.bookmark.folder
                    && !matches!(
                        self.bookmark.bookmarks.get(folder),
                        Some(BookmarkEntry::Folder { .. })
                    )
                {
                    self.bookmark.folder = None;
                    self.bookmark.selected = folder;
                }

                self.bookmark.selected = self
                    .bookmark
                    .selected
                    .min(self.bookmark_rows().len().saturating_sub(1));

                true
            }
            Err(error) => {
                self.bookmark.error = Some(error);
                false
            }
        }
    }

    fn valid_bookmark_folder_name(&mut self, except: Option<usize>) -> Option<String> {
        let name = self.bookmark.folder_name.trim();
        if name.is_empty() {
            self.bookmark.error = Some("Enter a folder name.".to_owned());
            return None;
        }

        if self.bookmark.bookmarks.iter().enumerate().any(|(other, entry)| {
            Some(other) != except
                && matches!(entry, BookmarkEntry::Folder { folder, .. } if folder.eq_ignore_ascii_case(name))
        }) {
            self.bookmark.error = Some("A folder with that name already exists.".to_owned());
            return None;
        }

        Some(name.to_owned())
    }

    fn move_bookmark_row(&mut self, down: bool) {
        let index = self.bookmark.selected;
        let count = self.bookmark_rows().len();
        let first = usize::from(self.bookmark.folder.is_some());

        if index < first || index >= count {
            return;
        }

        let target = if down {
            if index + 1 < count { index + 1 } else { first }
        } else if index > first {
            index - 1
        } else {
            count - 1
        };

        self.move_bookmark_row_to(index, target);
    }

    fn move_bookmark_row_to_edge(&mut self, top: bool) {
        let count = self.bookmark_rows().len();
        let first = usize::from(self.bookmark.folder.is_some());
        let target = if top { first } else { count.saturating_sub(1) };

        self.move_bookmark_row_to(self.bookmark.selected, target);
    }

    fn move_bookmark_row_to(&mut self, source: usize, target: usize) {
        let count = self.bookmark_rows().len();
        let first = usize::from(self.bookmark.folder.is_some());
        if source < first
            || source >= count
            || target < first
            || target >= count
            || source == target
        {
            return;
        }

        let previous = self.bookmark.bookmarks.clone();

        if let Some(folder) = self.bookmark.folder {
            let Some(BookmarkEntry::Folder { bookmarks, .. }) =
                self.bookmark.bookmarks.get_mut(folder)
            else {
                return;
            };
            let bookmark = bookmarks.remove(source - first);
            bookmarks.insert(target - first, bookmark);
        } else {
            let entry = self.bookmark.bookmarks.remove(source);
            self.bookmark.bookmarks.insert(target, entry);
        }

        if self.persist_or_revert(previous) {
            self.bookmark.selected = target;
            self.bookmark.scroll_to_selected = true;
        }
    }

    fn delete_bookmark_row(&mut self) {
        let index = self.bookmark.selected;
        if let Some(folder) = self.bookmark.folder {
            if index == 0 {
                return;
            }

            let previous = self.bookmark.bookmarks.clone();

            if let Some(BookmarkEntry::Folder { bookmarks, .. }) =
                self.bookmark.bookmarks.get_mut(folder)
                && index <= bookmarks.len()
            {
                bookmarks.remove(index - 1);
                let selected = index.min(bookmarks.len());

                if self.persist_or_revert(previous) {
                    self.bookmark.selected = selected;
                }
            }
        } else if let Some(BookmarkEntry::Folder { folder, bookmarks }) =
            self.bookmark.bookmarks.get(index)
        {
            let message = format!("Delete [{folder}] and its {} bookmark(s)?", bookmarks.len());
            self.request_confirmation("Delete bookmark folder", message, move |app| {
                app.bookmark_delete_folder(index);
            });
        } else if index < self.bookmark.bookmarks.len() {
            let previous = self.bookmark.bookmarks.clone();
            self.bookmark.bookmarks.remove(index);

            if self.persist_or_revert(previous) {
                self.bookmark.selected = index.min(self.bookmark.bookmarks.len().saturating_sub(1));
            }
        }
    }

    fn init_add_dialog(&mut self) {
        self.reload_bookmarks();
        self.bookmark.mode = BookmarkMode::Add;
        self.bookmark.add_selected = self
            .archive
            .path
            .as_deref()
            .and_then(|archive| {
                self.bookmark_add_options()
                    .iter()
                    .position(|option| match &option.action {
                        BookmarkAddAction::Update { index, folder } => self
                            .bookmark_at(*folder, *index)
                            .is_some_and(|bookmark| same_path(&bookmark.archive, archive)),
                        _ => false,
                    })
            })
            .unwrap_or(0);
        self.bookmark.scroll_to_selected = true;
        self.bookmark.dialog_open = true;
    }

    fn update_selected_bookmark(&mut self) {
        if self.bookmark.error.is_none() {
            let index = self
                .bookmark
                .selected
                .checked_sub(usize::from(self.bookmark.folder.is_some()));
            if let Some(index) =
                index.filter(|&index| self.bookmark_at(self.bookmark.folder, index).is_some())
            {
                self.bookmark_apply_action(BookmarkAddAction::Update {
                    index,
                    folder: self.bookmark.folder,
                });
            }
        }
    }

    fn bookmark_at(&self, folder: Option<usize>, index: usize) -> Option<&Bookmark> {
        match folder {
            None => match self.bookmark.bookmarks.get(index)? {
                BookmarkEntry::Bookmark(bookmark) => Some(bookmark),
                BookmarkEntry::Folder { .. } => None,
            },
            Some(folder) => match self.bookmark.bookmarks.get(folder)? {
                BookmarkEntry::Folder { bookmarks, .. } => bookmarks.get(index),
                BookmarkEntry::Bookmark(_) => None,
            },
        }
    }

    fn update_selection(&mut self, action: Action, count: usize) {
        let selected = if self.bookmark.mode == BookmarkMode::Add {
            &mut self.bookmark.add_selected
        } else {
            &mut self.bookmark.selected
        };

        *selected = (*selected).min(count - 1);

        match action {
            Action::BookmarkUp => *selected = (*selected + count - 1) % count,
            Action::BookmarkDown => *selected = (*selected + 1) % count,
            Action::BookmarkTop => *selected = 0,
            Action::BookmarkBottom => *selected = count - 1,
            _ => return,
        }

        self.bookmark.scroll_to_selected = true;
    }

    fn jump_to_bookmark_char(&mut self, ch: char, rows: &[String]) {
        let count = rows.len();
        if count == 0 {
            return;
        }

        let ch = ch.to_lowercase().to_string();
        let selected = if self.bookmark.mode == BookmarkMode::Add {
            &mut self.bookmark.add_selected
        } else {
            &mut self.bookmark.selected
        };

        if let Some(index) = (1..=count)
            .map(|offset| (*selected + offset) % count)
            .find(|index| {
                rows[*index]
                    .trim_start_matches('[')
                    .to_lowercase()
                    .starts_with(&ch)
            })
        {
            *selected = index;
            self.bookmark.scroll_to_selected = true;
        }
    }
}

fn is_zero(value: &usize) -> bool {
    *value == 0
}

fn bookmark_label(bm: &Bookmark) -> String {
    let name = bm
        .archive
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("?");
    let folder = bm
        .archive
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .unwrap_or("?");
    format!("{folder}/{name} - {}", bm.page + 1)
}

fn bookmarks_path() -> Result<PathBuf, String> {
    std::env::var_os("APPDATA")
        .map(|path| PathBuf::from(path).join("RCDisplay").join("bookmarks.yaml"))
        .ok_or_else(|| "APPDATA is not set".to_owned())
}

fn load_bookmarks() -> Result<Vec<BookmarkEntry>, String> {
    let path = bookmarks_path()?;
    let content = match std::fs::read_to_string(&path) {
        Ok(content) => content,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("Cannot read bookmarks: {error}")),
    };

    yaml_serde::from_str(&content).map_err(|error| format!("Cannot read bookmarks: {error}"))
}

fn save_bookmarks(bookmarks: &[BookmarkEntry]) -> Result<(), String> {
    let path = bookmarks_path()?;
    let content = yaml_serde::to_string(bookmarks)
        .map_err(|error| format!("Cannot save bookmarks: {error}"))?;

    write_atomic(&path, &content).map_err(|error| format!("Cannot save bookmarks: {error}"))
}

fn same_path(left: &Path, right: &Path) -> bool {
    left == right
        || left
            .to_string_lossy()
            .eq_ignore_ascii_case(&right.to_string_lossy())
}

fn same_file_or_folder(left: &Path, right: &Path) -> bool {
    same_path(left, right)
        || match (left.parent(), right.parent()) {
            (Some(left), Some(right))
                if !left.as_os_str().is_empty() && !right.as_os_str().is_empty() =>
            {
                same_path(left, right)
            }
            _ => false,
        }
}

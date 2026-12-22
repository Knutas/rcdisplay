use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use super::runtime::{App, ArchiveSortOrder};
use crate::app::loader::{BgResult, SiblingOutcome};
use crate::archive::open_archive;
use crate::settings::ARCHIVE_EXTENSIONS;
use crate::shell;

pub(crate) enum DeleteOutcome {
    Failed {
        message: String,
    },
    Next {
        path: std::path::PathBuf,
    },
    NoNext {
        directory: Option<std::path::PathBuf>,
    },
}

impl App {
    pub(crate) fn open_path(&mut self, path: std::path::PathBuf) {
        self.open_path_at(path, None);
    }

    /// Opens an archive, starting at `page` once it has loaded.
    /// The page only applies to this request, so a failed or superseded open never leaks it.
    pub(crate) fn open_path_at(&mut self, path: std::path::PathBuf, page: Option<usize>) {
        self.page.pending_page = page;
        self.archive.path = Some(path.clone());
        self.archive.handle = None;
        self.archive.page_count = 0;
        self.page.current_index = 0;
        self.error = None;
        self.clear_image_cache();
        self.page.showing_pair = false;
        self.page.last_navigation = std::time::Instant::now();
        self.background.archive_loading = true;
        self.page.end_reached = false;
        self.page.pending_page_number_overlay = true;
        self.show_info = false;
        self.archive.page_names.clear();
        self.archive.skipped_files.clear();
        self.page.fit_scroll = 0.0;
        self.page.fit_scroll_to_bottom = false;
        self.background.archive_open_id = self.background.archive_open_id.wrapping_add(1);

        let open_id = self.background.archive_open_id;

        self.background.background_tasks.spawn(
            move || {
                let result = open_archive(&path).map_err(|error| error.to_string());
                BgResult::Archive { open_id, result }
            },
            move |message| BgResult::Archive {
                open_id,
                result: Err(message),
            },
        );
    }

    pub(crate) fn select_and_open_file(&mut self, frame: &eframe::Frame) {
        let mut dialog = rfd::FileDialog::new().set_parent(frame);

        if let Some(dir) = self
            .archive
            .path
            .as_deref()
            .and_then(|path| path.parent())
            .and_then(|dir| dir.ancestors().find(|path| path.is_dir()))
        {
            dialog = dialog.set_directory(dir);
        }

        if let Some(path) = dialog.pick_file() {
            self.open_path(path);
        }
    }

    pub(crate) fn delete_current_archive(&mut self) {
        if self.background.archive_search_active {
            return;
        }

        let Some(current_path) = self.archive.path.clone() else {
            return;
        };

        let name = current_path
            .file_name()
            .map_or_default(|name| name.to_string_lossy().into_owned());
        self.request_confirmation(
            "Delete archive",
            format!("Delete \"{name}\"?"),
            move |app| app.delete_archive(current_path),
        );
    }

    pub(crate) fn finish_delete(&mut self, outcome: DeleteOutcome) {
        self.background.archive_search_active = false;

        match outcome {
            DeleteOutcome::Failed { message } => self.error = Some(message),
            DeleteOutcome::Next { path } => self.open_path(path),
            DeleteOutcome::NoNext { directory } => {
                self.archive.path = None;
                self.archive.page_count = 0;
                self.page.current_index = 0;
                self.archive.page_names.clear();
                self.archive.skipped_files.clear();
                self.page.end_reached = false;
                self.error = None;

                if let Some(dir) = directory {
                    self.confirm_search_dir(true, dir);
                }
            }
        }
    }

    pub(crate) fn open_boundary_archive(&mut self, first: bool) {
        let Some(current_path) = self.archive.path.clone() else {
            return;
        };

        if self.background.archive_search_active {
            return;
        }

        let sort_order = self.archive.sort_order;
        let cancel = Arc::new(AtomicBool::new(false));
        self.background.search_cancel = Some(Arc::clone(&cancel));
        self.background.archive_search_active = true;

        self.background.background_tasks.spawn(
            move || {
                let found = current_path
                    .parent()
                    .and_then(|dir| find_archive(dir, first, sort_order, &cancel))
                    .filter(|archive| *archive != current_path);

                BgResult::ArchiveSearch(found)
            },
            |_| BgResult::ArchiveSearch(None),
        );
    }

    pub(crate) fn open_sibling_archive(&mut self, forward: bool) {
        let Some(current_path) = self.archive.path.clone() else {
            return;
        };

        if self.background.archive_search_active {
            return;
        }

        let sort_order = self.archive.sort_order;
        let cancel = Arc::new(AtomicBool::new(false));
        self.background.search_cancel = Some(Arc::clone(&cancel));
        self.background.archive_search_active = true;

        self.background.background_tasks.spawn(
            move || {
                let path = find_sibling(&current_path, forward, sort_order);
                let outcome = if cancel.load(Ordering::Relaxed) {
                    SiblingOutcome::Cancelled
                } else {
                    match path {
                        Some(path) => SiblingOutcome::Found(path),
                        None => SiblingOutcome::Exhausted(current_path),
                    }
                };

                BgResult::Sibling { forward, outcome }
            },
            move |_| BgResult::Sibling {
                forward,
                outcome: SiblingOutcome::Cancelled,
            },
        );
    }

    pub(crate) fn confirm_search_dir(&mut self, forward: bool, path: std::path::PathBuf) {
        self.request_confirmation(
            "Open folder",
            "No more archives in this folder.\nCheck next folder?",
            move |app| app.start_archive_search(forward, path),
        );
    }

    pub(crate) fn cancel_archive_search(&self) {
        if let Some(cancel) = &self.background.search_cancel {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    fn close_current_archive(&mut self) -> Option<Arc<Mutex<Box<dyn crate::archive::Archive>>>> {
        self.background.archive_loading = false;
        self.background.archive_open_id = self.background.archive_open_id.wrapping_add(1);
        self.clear_image_cache();

        self.archive.handle.take()
    }

    fn delete_archive(&mut self, current_path: std::path::PathBuf) {
        if self.background.archive_search_active {
            return;
        }

        let name = current_path
            .file_name()
            .map_or_default(|name| name.to_string_lossy().into_owned());
        let sort_order = self.archive.sort_order;
        let archive = self.close_current_archive();
        self.background.archive_search_active = true;

        self.background.background_tasks.spawn(
            move || {
                let next_path = find_sibling(&current_path, true, sort_order);

                // Wait for exclusive ownership before dropping the archive
                if let Some(archive) = archive {
                    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
                    while Arc::strong_count(&archive) > 1 && std::time::Instant::now() < deadline {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                }

                let outcome = if let Err(error) = trash::delete(&current_path) {
                    DeleteOutcome::Failed {
                        message: format!("Failed to delete: {error}"),
                    }
                } else {
                    // Wait for the file to actually be deleted
                    let deadline =
                        std::time::Instant::now() + std::time::Duration::from_millis(500);
                    while current_path.exists() && std::time::Instant::now() < deadline {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }

                    if current_path.exists() {
                        DeleteOutcome::Failed {
                            message: format!("Failed to delete: {name} is still present"),
                        }
                    } else if let Some(next) = next_path {
                        DeleteOutcome::Next { path: next }
                    } else {
                        DeleteOutcome::NoNext {
                            directory: current_path.parent().map(std::path::Path::to_path_buf),
                        }
                    }
                };

                BgResult::Deleted(outcome)
            },
            |message| BgResult::Deleted(DeleteOutcome::Failed { message }),
        );
    }

    fn start_archive_search(&mut self, forward: bool, dir: std::path::PathBuf) {
        let sort_order = self.archive.sort_order;
        let cancel = Arc::new(AtomicBool::new(false));
        self.background.search_cancel = Some(Arc::clone(&cancel));
        self.background.archive_search_active = true;

        self.background.background_tasks.spawn(
            move || {
                let outcome = search_upward(dir, forward, sort_order, &cancel);
                BgResult::ArchiveSearch(outcome)
            },
            |_| BgResult::ArchiveSearch(None),
        );
    }
}

fn find_sibling(
    current_path: &std::path::Path,
    forward: bool,
    sort_order: ArchiveSortOrder,
) -> Option<std::path::PathBuf> {
    let dir = current_path.parent()?;
    let siblings = list_directory(dir, sort_order)?.archives;

    let pos = siblings.iter().position(|path| path == current_path)?;
    let next_pos = if forward {
        pos + 1
    } else {
        pos.wrapping_sub(1)
    };

    siblings.get(next_pos).cloned()
}

/// The contents of a directory that matter when looking for archives, each list sorted.
struct Listing {
    dirs: Vec<std::path::PathBuf>,
    archives: Vec<std::path::PathBuf>,
}

fn list_directory(dir: &std::path::Path, sort_order: ArchiveSortOrder) -> Option<Listing> {
    let mut dirs = Vec::new();
    let mut archives = Vec::new();

    for entry in std::fs::read_dir(dir).ok()?.filter_map(Result::ok) {
        let path = entry.path();

        // On Windows the listing already holds each entry's metadata, so nothing has to be
        // opened to read it. Links are followed explicitly so a linked folder or archive is
        // treated like the real thing.
        let metadata = match entry.metadata() {
            Ok(metadata) if !metadata.is_symlink() => Ok(metadata),
            _ => path.metadata(),
        };

        let Ok(metadata) = metadata else {
            continue;
        };

        if metadata.is_dir() {
            dirs.push(path);
        } else if metadata.is_file() && has_archive_extension(&path) {
            archives.push((path, metadata));
        }
    }

    dirs.sort_by(|a, b| shell::compare(a, b));
    sort_archives(&mut archives, sort_order);

    let archives = archives.into_iter().map(|(path, _)| path).collect();

    Some(Listing { dirs, archives })
}

fn has_archive_extension(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            let extension = extension.to_ascii_lowercase();

            ARCHIVE_EXTENSIONS.contains(&extension.as_str())
        })
}

fn sort_archives(
    archives: &mut [(std::path::PathBuf, std::fs::Metadata)],
    order: ArchiveSortOrder,
) {
    match order {
        ArchiveSortOrder::Name => archives.sort_by(|(a, _), (b, _)| shell::compare(a, b)),
        ArchiveSortOrder::ModifiedOldest => archives.sort_by_key(|(_, metadata)| {
            metadata
                .modified()
                .unwrap_or(std::time::SystemTime::UNIX_EPOCH)
        }),
        ArchiveSortOrder::SizeLargest => {
            archives.sort_by_key(|(_, metadata)| std::cmp::Reverse(metadata.len()));
        }
    }
}

/// Recursively search for the first/last archive in a directory tree, depth-first.
/// If forward is true, the first archive is returned; otherwise the last archive is returned.
/// The search order is: subdirectories first (deepest), then the current directory.
fn find_archive(
    dir: &std::path::Path,
    forward: bool,
    sort_order: ArchiveSortOrder,
    cancel: &AtomicBool,
) -> Option<std::path::PathBuf> {
    if cancel.load(Ordering::Relaxed) {
        return None;
    }

    let Listing { dirs, archives } = list_directory(dir, sort_order)?;

    if forward {
        for dir_entry in &dirs {
            if let Some(found) = find_archive(dir_entry, forward, sort_order, cancel) {
                return Some(found);
            }

            if cancel.load(Ordering::Relaxed) {
                return None;
            }
        }

        archives.into_iter().next()
    } else {
        if let Some(last) = archives.into_iter().next_back() {
            return Some(last);
        }

        for dir_entry in dirs.iter().rev() {
            if let Some(found) = find_archive(dir_entry, forward, sort_order, cancel) {
                return Some(found);
            }

            if cancel.load(Ordering::Relaxed) {
                return None;
            }
        }
        None
    }
}

/// Climbs the directory tree looking for the next/prev archive, starting from `current_dir`'s
/// parent, and keeps climbing silently past folders with no more siblings until one is found
/// or the root is reached. Intended to run on a background thread since the scan can be slow.
fn search_upward(
    mut current_dir: std::path::PathBuf,
    forward: bool,
    sort_order: ArchiveSortOrder,
    cancel: &AtomicBool,
) -> Option<std::path::PathBuf> {
    loop {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }

        let parent = current_dir.parent()?.to_path_buf();
        let Listing { dirs, archives } = list_directory(&parent, sort_order)?;
        let dir_count = dirs.len();
        let entries = [dirs, archives].concat();

        let pos = entries.iter().position(|path| path == &current_dir)?;

        // Archives follow the folders in `entries`, so the position tells them apart.
        let find_in_entry = |(index, entry): (usize, &std::path::PathBuf)| {
            if index >= dir_count {
                Some(entry.clone())
            } else {
                find_archive(entry, forward, sort_order, cancel)
            }
        };

        let next = if forward {
            entries
                .iter()
                .enumerate()
                .skip(pos + 1)
                .find_map(find_in_entry)
        } else {
            entries
                .iter()
                .enumerate()
                .take(pos)
                .rev()
                .find_map(find_in_entry)
        };

        if let Some(found) = next {
            return Some(found);
        }

        current_dir = parent;
    }
}

use eframe::egui::{self, Key, KeyboardShortcut, Modifiers};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Action {
    Close,
    Minimize,
    Fullscreen,

    OpenArchive,
    Resume,
    Next,
    NextSingle,
    NextPage,
    Previous,
    PreviousPage,
    RightPage,
    LeftPage,
    FirstPage,
    LastPage,

    NextArchive,
    PreviousArchive,
    FirstArchive,
    LastArchive,
    DeleteArchive,
    CancelArchiveSearch,
    ShowInExplorer,

    Reverse,
    ToggleInfo,
    CycleSort,
    CycleFit,
    ReloadImages,

    HelpOpen,

    BookmarkOpen,
    BookmarkAdd,
    BookmarkUp,
    BookmarkDown,
    BookmarkTop,
    BookmarkBottom,
    BookmarkMoveUp,
    BookmarkMoveDown,
    BookmarkMoveTop,
    BookmarkMoveBottom,
    BookmarkRename,
    BookmarkDelete,
    BookmarkConfirm,
    BookmarkJump(char),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Context {
    Viewer,
    Bookmarks,
}

enum Trigger {
    Key(KeyboardShortcut, Action, Option<Modifiers>),
    Text(fn(char) -> Action),
}

pub(super) struct Binding {
    context: Context,
    description: &'static str,
    trigger: Trigger,
}

impl Binding {
    const fn key(
        context: Context,
        action: Action,
        description: &'static str,
        modifiers: Option<Modifiers>,
        key: Key,
    ) -> Self {
        let shortcut_modifiers = match modifiers {
            Some(modifiers) => modifiers,
            None => Modifiers::NONE,
        };

        Self {
            context,
            description,
            trigger: Trigger::Key(
                KeyboardShortcut::new(shortcut_modifiers, key),
                action,
                modifiers,
            ),
        }
    }

    fn match_key(&self, modifiers: Modifiers, key: Key) -> Option<Action> {
        let Trigger::Key(shortcut, action, modifier_match) = self.trigger else {
            return None;
        };

        let modifiers_match = match modifier_match {
            None => modifiers.is_none(),
            Some(pattern) => modifiers.matches_logically(pattern),
        };

        (shortcut.logical_key == key && modifiers_match).then_some(action)
    }

    pub(super) fn description(&self, reverse_pages: bool) -> &str {
        match self.trigger {
            Trigger::Key(_, Action::RightPage, _) if reverse_pages => "Previous page",
            Trigger::Key(_, Action::LeftPage, _) if reverse_pages => "Next page",
            _ => self.description,
        }
    }

    pub(super) fn label(&self, ctx: &egui::Context) -> String {
        match self.trigger {
            Trigger::Key(shortcut, _, _) => ctx.format_shortcut(&shortcut),
            Trigger::Text(_) => "Type a character".to_owned(),
        }
    }
}

macro_rules! binding {
    ($context:ident, $action:ident, $description:expr, $modifiers:expr, $key:ident) => {
        Binding::key(
            Context::$context,
            Action::$action,
            $description,
            $modifiers,
            Key::$key,
        )
    };
}

const NONE: Option<Modifiers> = None;
const CTRL: Option<Modifiers> = Some(Modifiers::CTRL);
const SHIFT: Option<Modifiers> = Some(Modifiers::SHIFT);
const ALT: Option<Modifiers> = Some(Modifiers::ALT);
const CTRL_SHIFT: Option<Modifiers> = Some(Modifiers::CTRL.plus(Modifiers::SHIFT));

#[rustfmt::skip]
const BINDINGS: &[Binding] = &[
    binding!(Viewer, Close, "Close application", NONE, X),
    binding!(Viewer, Minimize, "Minimize application", NONE, M),
    binding!(Viewer, Fullscreen, "Toggle fullscreen", NONE, F11),
    binding!(Viewer, OpenArchive, "Open an archive", NONE, O),
    binding!(Viewer, Resume, "Resume archive", NONE, R),
    binding!(Viewer, Next, "Next page / scroll down", NONE, Space),
    binding!(Viewer, Next, "Next page / scroll down", NONE, ArrowDown),
    binding!(Viewer, NextSingle, "Next single page / scroll down", ALT, Space),
    binding!(Viewer, NextPage, "Next page", NONE, PageDown),
    binding!(Viewer, Previous, "Previous page / scroll up", SHIFT, Space),
    binding!(Viewer, Previous, "Previous page / scroll up", NONE, ArrowUp),
    binding!(Viewer, PreviousPage, "Previous page", NONE, PageUp),
    binding!(Viewer, RightPage, "Next page", NONE, ArrowRight),
    binding!(Viewer, LeftPage, "Previous page", NONE, ArrowLeft),
    binding!(Viewer, FirstPage, "Jump to first page", NONE, Home),
    binding!(Viewer, LastPage, "Jump to last page", NONE, End),
    // Ctrl+Shift+Space must be matched before Ctrl+Space.
    binding!(Viewer, PreviousArchive, "Previous archive", CTRL_SHIFT, Space),
    binding!(Viewer, NextArchive, "Next archive", CTRL, Space),
    binding!(Viewer, NextArchive, "Next archive", CTRL, PageDown),
    binding!(Viewer, PreviousArchive, "Previous archive", CTRL, PageUp),
    binding!(Viewer, FirstArchive, "First archive in folder", CTRL, Home),
    binding!(Viewer, LastArchive, "Last archive in folder", CTRL, End),
    binding!(Viewer, DeleteArchive, "Delete current archive (move to trash)", NONE, Delete),
    binding!(Viewer, CancelArchiveSearch, "Cancel archive search", NONE, Escape),
    binding!(Viewer, ShowInExplorer, "Show a archive in Explorer", NONE, E),
    binding!(Viewer, Reverse, "Reverse page order", NONE, J),
    binding!(Viewer, ToggleInfo, "Toggle information", NONE, I),
    binding!(Viewer, CycleSort, "Cycle archive sort order", NONE, S),
    binding!(Viewer, CycleFit, "Cycle page fit", NONE, F),
    binding!(Viewer, ReloadImages, "Clear image cache and reload", NONE, F5),
    binding!(Viewer, HelpOpen, "Show help", NONE, F1),
    binding!(Viewer, BookmarkOpen, "Open bookmarks", NONE, B),
    binding!(Viewer, BookmarkAdd, "Add bookmark", CTRL, D),
    binding!(Bookmarks, BookmarkAdd, "Overwrite selected bookmark", CTRL, D),
    binding!(Bookmarks, BookmarkUp, "Select previous", NONE, ArrowUp),
    binding!(Bookmarks, BookmarkDown, "Select next", NONE, ArrowDown),
    binding!(Bookmarks, BookmarkTop, "Select first", NONE, Home),
    binding!(Bookmarks, BookmarkBottom, "Select last", NONE, End),
    binding!(Bookmarks, BookmarkMoveUp, "Move up", CTRL, ArrowUp),
    binding!(Bookmarks, BookmarkMoveDown, "Move down", CTRL, ArrowDown),
    binding!(Bookmarks, BookmarkMoveTop, "Move to top", CTRL, Home),
    binding!(Bookmarks, BookmarkMoveBottom, "Move to bottom", CTRL, End),
    binding!(Bookmarks, BookmarkRename, "Rename folder", NONE, F2),
    binding!(Bookmarks, BookmarkDelete, "Delete selected", NONE, Delete),
    binding!(Bookmarks, BookmarkConfirm, "Open or confirm selection", NONE, Enter),
    Binding {context: Context::Bookmarks, description: "Jump to matching bookmark", trigger: Trigger::Text(Action::BookmarkJump)},
];

pub(super) fn bindings(context: Context) -> impl Iterator<Item = &'static Binding> {
    BINDINGS
        .iter()
        .filter(move |binding| binding.context == context)
}

pub(super) fn display_bindings(context: Context) -> Vec<&'static Binding> {
    let mut bindings: Vec<_> = bindings(context).collect();
    bindings.sort_by_key(|binding| match binding.trigger {
        Trigger::Key(_, action, _) => action,
        Trigger::Text(action) => action('\0'),
    });

    bindings
}

#[derive(Clone, Copy)]
pub(super) struct Input {
    pub action: Action,
    pub repeat: bool,
}

pub(super) fn read(ctx: &egui::Context, context: Context) -> Option<Input> {
    ctx.input(|i| {
        i.events.iter().find_map(|event| match event {
            egui::Event::Key {
                key,
                modifiers,
                pressed: true,
                repeat,
                ..
            } => bindings(context)
                .find_map(|binding| binding.match_key(*modifiers, *key))
                .map(|action| Input {
                    action,
                    repeat: *repeat,
                }),
            egui::Event::Text(text) => bindings(context)
                .find_map(|binding| match binding.trigger {
                    Trigger::Text(action) => text.chars().next().map(action),
                    Trigger::Key(..) => None,
                })
                .map(|action| Input {
                    action,
                    repeat: false,
                }),
            _ => None,
        })
    })
}

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::storage::write_atomic;

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct SavedState {
    pub fullscreen: bool,
    pub reverse: bool,
    pub archive: Option<PathBuf>,
    pub page: usize,
}

pub(crate) fn load_saved_state() -> SavedState {
    let Some(path) = state_path() else {
        return SavedState::default();
    };

    let content = match std::fs::read_to_string(&path) {
        Ok(content) => content,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return SavedState::default();
        }
        Err(e) => {
            eprintln!("Failed to read saved state {}: {e}", path.display());
            return SavedState::default();
        }
    };

    match yaml_serde::from_str(&content) {
        Ok(state) => state,
        Err(e) => {
            eprintln!("Failed to deserialize saved state: {e}");
            SavedState::default()
        }
    }
}

pub(super) fn write_saved_state(
    archive: Option<&Path>,
    page: usize,
    fullscreen: bool,
    reverse: bool,
) {
    let Some(path) = state_path() else {
        return;
    };

    let state = SavedState {
        fullscreen,
        reverse,
        archive: archive.map(Path::to_path_buf),
        page,
    };

    match yaml_serde::to_string(&state) {
        Ok(content) => {
            if let Err(e) = write_atomic(&path, &content) {
                eprintln!("Failed to write saved state {}: {e}", path.display());
            }
        }
        Err(e) => eprintln!("Failed to serialize saved state: {e}"),
    }
}

fn state_path() -> Option<PathBuf> {
    std::env::var("APPDATA")
        .ok()
        .map(|appdata| PathBuf::from(appdata).join("RCDisplay").join("state.yaml"))
}

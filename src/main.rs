// Hide the console window in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod archive;
mod settings;
mod shell;

fn main() -> eframe::Result {
    let saved = app::load_saved_state();
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_title("RCDisplay")
        .with_fullscreen(saved.fullscreen);

    if saved.fullscreen {
        viewport = viewport.with_position([0.0, 0.0]);
    } else {
        viewport = viewport.with_inner_size([900.0, 700.0]);
    }

    let bytes = include_bytes!("../assets/icon.ico");
    if let Ok(img) = image::load_from_memory(bytes) {
        let rgba = img.to_rgba8();
        viewport = viewport.with_icon(std::sync::Arc::new(eframe::egui::IconData {
            rgba: rgba.to_vec(),
            width: rgba.width(),
            height: rgba.height(),
        }));
    }

    let options = eframe::NativeOptions {
        viewport,
        centered: !saved.fullscreen,
        ..Default::default()
    };

    let mut startup_paths = std::env::args_os()
        .skip(1)
        .map(std::path::PathBuf::from)
        .map(|path| std::path::absolute(&path).unwrap_or(path));
    let startup_path = startup_paths.next();
    open_in_new_instances(startup_paths);

    if let Ok(exe) = std::env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        let _ = std::env::set_current_dir(exe_dir);
    }

    eframe::run_native(
        "RCDisplay",
        options,
        Box::new(|cc| {
            install_cjk_fallback(&cc.egui_ctx);

            let mut app = app::App::new(cc.egui_ctx.clone());

            if let Some(path) = startup_path {
                app.open_path(path);
            }

            Ok(Box::new(app))
        }),
    )
}

fn open_in_new_instances(paths: impl IntoIterator<Item = std::path::PathBuf>) {
    let mut paths = paths.into_iter().peekable();

    if paths.peek().is_none() {
        return;
    }

    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(error) => {
            let message = format!("Failed to locate RCDisplay: {error}");
            eprintln!("{message}");
            rfd::MessageDialog::new()
                .set_title("Failed to open archives")
                .set_description(&message)
                .set_level(rfd::MessageLevel::Error)
                .show();

            return;
        }
    };
    let mut errors = Vec::new();

    for path in paths {
        if let Err(error) = std::process::Command::new(&exe).arg(&path).spawn() {
            errors.push(format!("{}: {error}", path.display()));
        }
    }

    if !errors.is_empty() {
        let message = format!("Failed to open archives:\n{}", errors.join("\n"));
        eprintln!("{message}");
        rfd::MessageDialog::new()
            .set_title("Failed to open archives")
            .set_description(&message)
            .set_level(rfd::MessageLevel::Error)
            .show();
    }
}

/// Add a Windows system font with CJK coverage as a fallback, read only once a character shows
/// up that the bundled fonts can't draw.
fn install_cjk_fallback(ctx: &eframe::egui::Context) {
    use eframe::egui::{FallbackRequest, FontData, FontInsert, FontPriority, InsertFontFamily};
    use std::sync::{Arc, Mutex};

    const FILES: [&str; 3] = ["msgothic.ttc", "YuGothR.ttc", "meiryo.ttc"];

    let loaded: Mutex<Option<FontData>> = Mutex::new(None);

    ctx.add_font_provider(Arc::new(move |request: &FallbackRequest<'_>| {
        if !request.cluster.chars().next().is_some_and(is_cjk) {
            return None;
        }

        let mut loaded = loaded.lock().ok()?;

        // Each family asks for its own fallback, so the data is read once and shared (cloning a
        // `FontData` does not copy the file).
        let data = if let Some(data) = loaded.as_ref() {
            data.clone()
        } else {
            let data = FontData::from_owned(read_system_font(&FILES)?);
            *loaded = Some(data.clone());

            data
        };

        let family = InsertFontFamily {
            family: request.family.clone(),
            priority: FontPriority::Lowest,
        };

        Some(FontInsert::new("cjk", data, vec![family]))
    }));
}

/// CJK symbols and punctuation, kana, ideographs, compatibility ideographs and fullwidth forms.
fn is_cjk(character: char) -> bool {
    matches!(u32::from(character), 0x2E80..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF)
}

fn read_system_font(files: &[&str]) -> Option<Vec<u8>> {
    files
        .iter()
        .find_map(|file| std::fs::read(std::path::Path::new(r"C:\Windows\Fonts").join(file)).ok())
}

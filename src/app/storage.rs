use std::io::Write as _;
use std::path::Path;

/// Writes `contents` to `path` so that a crash or full disk never leaves a half-written file.
/// The data goes to a temporary file next to the target first, and replaces the target only
/// once it is completely on disk. Missing parent directories are created.
pub(super) fn write_atomic(path: &Path, contents: &str) -> std::io::Result<()> {
    if let Some(directory) = path.parent() {
        std::fs::create_dir_all(directory)?;
    }

    let mut temporary_name = path.as_os_str().to_owned();
    temporary_name.push(".tmp");
    let temporary = Path::new(&temporary_name);

    let result =
        write_and_sync(temporary, contents).and_then(|()| std::fs::rename(temporary, path));

    if result.is_err() {
        let _ = std::fs::remove_file(temporary);
    }

    result
}

fn write_and_sync(path: &Path, contents: &str) -> std::io::Result<()> {
    let mut file = std::fs::File::create(path)?;
    file.write_all(contents.as_bytes())?;

    file.sync_all()
}

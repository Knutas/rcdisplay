fn main() {
    // Only rerun this build script if these specific files change.
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=assets/icon.ico");

    // Embed the icon and version info into the Windows executable.
    if std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() == "windows" {
        let icon = "assets/icon.ico";
        if std::path::Path::new(icon).exists() {
            let mut res = winresource::WindowsResource::new();
            res.set_icon(icon);
            res.set("FileDescription", "RCDisplay");
            res.set("ProductName", "RCDisplay");
            res.set("LegalCopyright", "Copyright Stefan Knutas");
            if let Err(error) = res.compile() {
                println!("cargo::error=Failed to compile Windows resources: {error}");
            }
        }
    }
}

//! Build script: the Tauri context and the Windows application manifest.

fn main() {
    println!("cargo:rerun-if-changed=windows-app-manifest.xml");
    // `generate_context!` makes the compiler track each file it embeds, but not
    // one added to the directory since.
    println!("cargo:rerun-if-changed=../dist");
    // The manifest replaces Tauri's default one, so it carries that one's
    // contents as well as the DPI awareness.
    let windows = tauri_build::WindowsAttributes::new()
        .app_manifest(include_str!("windows-app-manifest.xml"));
    let attributes = tauri_build::Attributes::new().windows_attributes(windows);
    if let Err(error) = tauri_build::try_build(attributes) {
        eprintln!("{error:#}");
        std::process::exit(1);
    }
}

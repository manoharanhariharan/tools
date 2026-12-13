// Embeds the app icon and version metadata in the Windows executable, so Explorer, the taskbar
// and the file properties dialog show the product name rather than the crate name.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/logos/icon.ico");
    embed_windows_resources();
}

#[cfg(windows)]
fn embed_windows_resources() {
    let parts: Vec<u64> = env!("CARGO_PKG_VERSION")
        .split('.')
        .filter_map(|part| part.parse().ok())
        .collect();
    let version = ((parts.first().copied().unwrap_or(0) & 0xffff) << 16)
        | ((parts.get(1).copied().unwrap_or(0) & 0xff) << 8)
        | (parts.get(2).copied().unwrap_or(0) & 0xff);

    let mut resource = winresource::WindowsResource::new();
    resource.set_icon("assets/logos/icon.ico");
    resource.set_version_info(winresource::VersionInfo::FILEVERSION, version);
    resource.set_version_info(winresource::VersionInfo::PRODUCTVERSION, version);
    resource.set("ProductName", "H-DesktopSearch");
    resource.set("FileDescription", "H-DesktopSearch desktop file search");
    resource.set("OriginalFilename", "H-DesktopSearch.exe");
    resource.set("InternalName", "H-DesktopSearch");
    resource.set("LegalCopyright", "Copyright (c) 2026");
    resource
        .compile()
        .expect("failed to embed the app icon and version resources");
}

#[cfg(not(windows))]
fn embed_windows_resources() {}

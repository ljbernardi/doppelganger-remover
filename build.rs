//! Puts the icon, version and manifest inside the .exe. Only does something for
//! Windows.

fn main() {
    println!("cargo:rerun-if-changed=resources");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let author = std::env::var("CARGO_PKG_AUTHORS").unwrap_or_default();
    let mut resources = winresource::WindowsResource::new();
    resources
        .set_icon("resources/icon.ico")
        .set("ProductName", "Doppelganger Remover")
        .set("FileDescription", "Doppelganger Remover")
        .set("CompanyName", &author)
        .set("LegalCopyright", &format!("Copyright (c) 2026 {author} - MIT License"))
        .set_manifest_file("resources/doppel-remover.manifest");
    if let Err(error) = resources.compile() {
        // Without the resource compiler the program still works, just without an icon.
        println!("cargo:warning=.exe without icon or manifest: {error}");
    }
}

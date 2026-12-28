//! Coloca ícone, versão e manifesto dentro do .exe. Só faz algo para Windows.

fn main() {
    println!("cargo:rerun-if-changed=recursos");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let autor = std::env::var("CARGO_PKG_AUTHORS").unwrap_or_default();
    let mut recursos = winresource::WindowsResource::new();
    recursos
        .set_icon("recursos/icone.ico")
        .set("ProductName", "Doppelganger Remover")
        .set("FileDescription", "Doppelganger Remover")
        .set("CompanyName", &autor)
        .set("LegalCopyright", &format!("Copyright (c) 2026 {autor} - MIT License"))
        .set_manifest_file("recursos/doppel-remover.manifest");
    if let Err(erro) = recursos.compile() {
        // Sem o compilador de recursos o programa ainda funciona, só sem ícone.
        println!("cargo:warning=.exe without icon or manifest: {erro}");
    }
}

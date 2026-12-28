//! Coloca ícone, versão e manifesto dentro do .exe. Só faz algo para Windows.

fn main() {
    println!("cargo:rerun-if-changed=recursos");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut recursos = winresource::WindowsResource::new();
    recursos
        .set_icon("recursos/icone.ico")
        .set("ProductName", "Doppelganger Remover")
        .set("FileDescription", "Doppelganger Remover")
        .set_manifest_file("recursos/doppel-remover.manifest");
    if let Err(erro) = recursos.compile() {
        // Sem o compilador de recursos o programa ainda funciona, só sem ícone.
        println!("cargo:warning=.exe sem ícone nem manifesto: {erro}");
    }
}

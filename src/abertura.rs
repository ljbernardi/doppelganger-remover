//! Abre um arquivo no programa padrão do sistema.
//!
//! "Abrir" um programa ou script é o mesmo que executá-lo, e os arquivos vêm de
//! uma pasta qualquer. Por isso só os tipos conhecidos como documento ou mídia
//! abrem direto; todo o resto pede confirmação antes. É uma lista do que é
//! permitido, e não do que é perigoso, porque a segunda sempre esquece algum.

use std::path::Path;

use crate::idioma::{t, tf};

const ABREM_DIRETO: &[&str] = &[
    // imagens
    "jpg", "jpeg", "jfif", "png", "gif", "webp", "bmp", "tif", "tiff", "ico", "heic", "heif",
    "avif", "svg", "psd", "raw", "cr2", "cr3", "nef", "arw", "dng", "orf", "rw2",
    // áudio e vídeo
    "mp3", "wav", "flac", "ogg", "opus", "m4a", "aac", "wma", "mp4", "mkv", "avi", "mov", "wmv",
    "webm", "m4v", "mpg", "mpeg", "3gp", "srt",
    // documentos (os formatos do Office com macro, como docm, ficam de fora)
    "pdf", "txt", "md", "log", "csv", "tsv", "json", "xml", "rtf", "doc", "docx", "xls", "xlsx",
    "ppt", "pptx", "odt", "ods", "odp", "epub", "mobi",
    // compactados
    "zip", "rar", "7z", "gz", "tgz", "bz2", "xz", "tar",
];

/// Abrir este arquivo pode executar alguma coisa?
pub fn pode_executar(caminho: &Path) -> bool {
    let extensao = caminho.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    !ABREM_DIRETO.contains(&extensao.as_str())
}

pub fn abrir(caminho: &Path) -> Result<(), String> {
    open::that_detached(caminho).map_err(|erro| tf!("Could not open: {erro}", "Não foi possível abrir: {erro}"))
}

/// Mostra uma pasta no gerenciador de arquivos.
pub fn abrir_pasta(caminho: &Path) -> Result<(), String> {
    // A barra no final impede o Windows de confundir a pasta "jogo" com um
    // "jogo.exe" ao lado dela, que seria executado.
    abrir(&caminho.join(""))
}

/// Texto da confirmação. Mostra a extensão à parte porque o nome pode enganar,
/// como em "foto.jpg.exe".
pub fn pergunta(caminho: &Path) -> String {
    let nome = caminho.file_name().unwrap_or_default().to_string_lossy();
    // Caracteres invisíveis podem inverter a ordem do texto e esconder o final.
    let nome: String = nome
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .collect();
    let tipo = match caminho.extension() {
        Some(extensao) => {
            let extensao = extensao.to_string_lossy();
            tf!("is a .{extensao} file", "é um arquivo do tipo .{extensao}")
        }
        None => t("is a file with no extension", "é um arquivo sem extensão").into(),
    };
    tf!(
        "\"{nome}\" {tipo} and may be a program. If so, opening it will RUN IT.\n\nOnly continue \
         if you trust this file. Open it anyway?",
        "\"{nome}\" {tipo} e pode ser um programa. Nesse caso, abrir vai \
         EXECUTÁ-LO.\n\nSó continue se você confia neste arquivo. Quer abrir mesmo assim?"
    )
}

//! Opens a file in the system's default program.
//!
//! "Opening" a program or script means running it, and the files come from an
//! arbitrary folder. So only types known to be documents or media open
//! directly; everything else asks for confirmation first. The list says what is
//! allowed rather than what is dangerous, because a list of dangerous types
//! always misses some.

use std::path::Path;

use crate::language::{t, tf};

const OPENS_DIRECTLY: &[&str] = &[
    // images
    "jpg", "jpeg", "jfif", "png", "gif", "webp", "bmp", "tif", "tiff", "ico", "heic", "heif", "avif", "svg", "psd",
    "raw", "cr2", "cr3", "nef", "arw", "dng", "orf", "rw2", // audio and video
    "mp3", "wav", "flac", "ogg", "opus", "m4a", "aac", "wma", "mp4", "mkv", "avi", "mov", "wmv", "webm", "m4v", "mpg",
    "mpeg", "3gp", "srt", // documents (Office formats with macros, such as docm, are left out)
    "pdf", "txt", "md", "log", "csv", "tsv", "json", "xml", "rtf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt",
    "ods", "odp", "epub", "mobi", // archives
    "zip", "rar", "7z", "gz", "tgz", "bz2", "xz", "tar",
];

/// Could opening this file run something?
pub fn may_execute(path: &Path) -> bool {
    let extension = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    !OPENS_DIRECTLY.contains(&extension.as_str())
}

pub fn open(path: &Path) -> Result<(), String> {
    open::that_detached(path).map_err(|error| tf!("Could not open: {error}", "Não foi possível abrir: {error}"))
}

/// Shows a folder in the file manager.
pub fn open_folder(path: &Path) -> Result<(), String> {
    // The trailing slash keeps Windows from confusing the folder "game" with a
    // "game.exe" next to it, which would be run.
    open(&path.join(""))
}

/// Confirmation text. It shows the extension separately because the name can be
/// misleading, as in "photo.jpg.exe".
pub fn question(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    // Invisible characters can reverse the text order and hide the ending.
    let name: String = name
        .chars()
        .filter(|c| {
            !c.is_control() && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .collect();
    let kind = match path.extension() {
        Some(extension) => {
            let extension = extension.to_string_lossy();
            tf!("is a .{extension} file", "é um arquivo do tipo .{extension}")
        }
        None => t("is a file with no extension", "é um arquivo sem extensão").into(),
    };
    tf!(
        "\"{name}\" {kind} and may be a program. If so, opening it will RUN IT.\n\nOnly continue \
         if you trust this file. Open it anyway?",
        "\"{name}\" {kind} e pode ser um programa. Nesse caso, abrir vai \
         EXECUTÁ-LO.\n\nSó continue se você confia neste arquivo. Quer abrir mesmo assim?"
    )
}

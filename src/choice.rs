//! Decides which file of each group of identical files should stay.
//!
//! The criteria, in order:
//! 1. name without a copy mark, such as "(1)" or "- Copy";
//! 2. oldest modification date;
//! 3. oldest creation date;
//! 4. alphabetical order, only so the result is always the same.
//!
//! There is also the "by date only" rule, in [`oldest`], used when the user
//! asks to select everything except the oldest.

use std::collections::HashSet;
use std::sync::LazyLock;
use std::time::Duration;

use regex::Regex;
use unicode_normalization::UnicodeNormalization;

use crate::engine::FileEntry;
use crate::language::t;

/// Why a file was suggested to stay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reason {
    OriginalName,
    ClosestName,
    Oldest,
    CreatedFirst,
    NameOrder,
}

impl Reason {
    pub fn text(self) -> &'static str {
        match self {
            Reason::OriginalName => t("original name", "nome original"),
            Reason::ClosestName => t("closest to original", "nome mais próximo do original"),
            Reason::Oldest => t("oldest", "mais antigo"),
            Reason::CreatedFirst => t("oldest (created)", "mais antigo (criação)"),
            Reason::NameOrder => t("same date; 1st by name", "mesma data; 1º pelo nome"),
        }
    }
}

/// FAT and exFAT (USB drives) store the modification time with a precision of 2
/// seconds. Smaller differences may be just rounding.
const TOLERANCE: Duration = Duration::from_secs(2);

/// Patterns that indicate a copy on their own. `base` is the name without the
/// mark. The words are in English and Portuguese, as both systems write them.
static COPY_MARKS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    let copy = "(?:c[óo]pia|copy|copie)";
    [
        // foto - Copia | foto - Cópia (2) | foto_copy | foto copy 2
        format!(r"(?i)^(?P<base>.+?)(?:\s+-\s*|[\s_.-]){copy}(?:[\s_-]*\(?\d{{1,3}}\)?)?$"),
        // foto (cópia) | foto (outra cópia) | foto (3rd copy) | foto (3ª cópia)
        format!(r"(?i)^(?P<base>.+?)\s*\((?:[^()]{{1,12}}\s)?{copy}(?:\s*\d{{1,3}})?\)$"),
        // Copy of foto | Cópia de foto | Copy (2) of foto
        format!(r"(?i)^{copy}(?:\s*\(\d{{1,3}}\))?\s+(?:of|de)\s+(?P<base>.+)$"),
        // foto (1). Comes last, and only up to 3 digits so it is not confused with a year:
        // Movie (1999)
        r"^(?P<base>.+?)\s*\(\d{1,3}\)$".to_string(),
    ]
    .iter()
    .map(|pattern| Regex::new(pattern).expect("fixed, valid pattern"))
    .collect()
});

/// foto_1, foto-2, foto 3. Indicates a copy only if "foto" is also in the
/// group, because many legitimate names end in a number.
static NUMERIC_ENDING: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?P<base>.+?)[\s_-]\d{1,3}$").expect("fixed, valid pattern"));

/// Splits "foto.JPG" into ("foto", ".jpg"). Treats ".tar.gz" as a single
/// extension and does not mistake ".bashrc" for an extension.
fn split_name(name: &str) -> (String, String) {
    // NFC joins a letter and its accent into a single character. Without this,
    // an "ó" coming from a Mac would look different from the "ó" on Windows.
    let name: String = name.nfc().collect();
    let cut = match name.rfind('.') {
        Some(i) if name[..i].chars().any(|c| c != '.') => i,
        _ => return (name, String::new()),
    };
    let (mut base, mut extension) = (name[..cut].to_string(), name[cut..].to_lowercase());
    if base.to_ascii_lowercase().ends_with(".tar") {
        base.truncate(base.len() - 4);
        extension.insert_str(0, ".tar");
    }
    (base, extension)
}

/// How many copy marks the name has. Zero means an original name.
pub fn copy_marks(name: &str, group_names: &[String]) -> usize {
    let (mut base, extension) = split_name(name);
    let others: HashSet<(String, String)> =
        group_names.iter().map(|n| split_name(n)).map(|(b, e)| (b.to_lowercase(), e)).collect();

    let mut total = 0;
    loop {
        // Removes one mark per pass: "foto - Copia (1) (2)" has more than one.
        let mut cleaned =
            COPY_MARKS.iter().find_map(|pattern| pattern.captures(&base)).map(|found| found["base"].trim().to_string());
        if cleaned.is_none() {
            cleaned = NUMERIC_ENDING
                .captures(&base)
                .map(|found| found["base"].trim().to_string())
                .filter(|b| others.contains(&(b.to_lowercase(), extension.clone())));
        }
        match cleaned {
            Some(b) if !b.is_empty() => {
                base = b;
                total += 1;
            }
            _ => return total,
        }
    }
}

/// Piece of a name, to sort "foto 2" before "foto 10".
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Piece {
    /// Number of digits (without leading zeros) and the digits themselves.
    /// Comparing in this order is the same as comparing the numbers, whatever
    /// their size.
    Number(usize, String),
    Text(String),
}

fn natural_order(text: &str) -> Vec<Piece> {
    let text = text.to_lowercase();
    let mut pieces = Vec::new();
    let mut rest = text.as_str();
    while let Some(first) = rest.chars().next() {
        let number = first.is_ascii_digit();
        let end = rest.find(|c: char| c.is_ascii_digit() != number).unwrap_or(rest.len());
        let (piece, after) = rest.split_at(end);
        pieces.push(if number {
            let digits = piece.trim_start_matches('0');
            Piece::Number(digits.len(), digits.to_string())
        } else {
            Piece::Text(piece.to_string())
        });
        rest = after;
    }
    pieces
}

/// Returns the position of the file suggested to stay and the reason, for
/// display.
pub fn choose(files: &[FileEntry]) -> (usize, Reason) {
    let marks = count_marks(files);
    let lowest = *marks.iter().min().expect("non-empty group");
    let mut remaining: Vec<usize> = (0..files.len()).filter(|&i| marks[i] == lowest).collect();
    if remaining.len() == 1 {
        let reason = if lowest == 0 { Reason::OriginalName } else { Reason::ClosestName };
        return (remaining[0], reason);
    }
    if let Some(reason) = filter_by_date(files, &mut remaining) {
        return (remaining[0], reason);
    }
    (first_by_name(files, remaining), Reason::NameOrder)
}

/// Returns the position of the oldest file. Here the date decides alone; the
/// name only counts in a tie, and then the original is preferred over the copy.
pub fn oldest(files: &[FileEntry]) -> usize {
    let mut remaining: Vec<usize> = (0..files.len()).collect();
    if filter_by_date(files, &mut remaining).is_none() {
        let marks = count_marks(files);
        let lowest = remaining.iter().map(|&i| marks[i]).min().expect("non-empty group");
        remaining.retain(|&i| marks[i] == lowest);
    }
    first_by_name(files, remaining)
}

fn count_marks(files: &[FileEntry]) -> Vec<usize> {
    let names: Vec<String> = files.iter().map(FileEntry::name).collect();
    names.iter().map(|n| copy_marks(n, &names)).collect()
}

/// Leaves only the oldest ones in `remaining`. Returns the reason if a single
/// one remains, or None if the date does not break the tie.
fn filter_by_date(files: &[FileEntry], remaining: &mut Vec<usize>) -> Option<Reason> {
    // Modification comes before creation: copying a file preserves the former
    // (or makes it newer) and, on Windows, always renews the latter.
    let earliest = remaining.iter().map(|&i| files[i].modified).min()?;
    remaining.retain(|&i| files[i].modified.duration_since(earliest).unwrap_or_default() <= TOLERANCE);
    if remaining.len() == 1 {
        return Some(Reason::Oldest);
    }

    // Not every file system reports the creation date. It only counts if all
    // files have it.
    if remaining.iter().all(|&i| files[i].created.is_some()) {
        let earliest = remaining.iter().map(|&i| files[i].created).min()?;
        remaining.retain(|&i| files[i].created == earliest);
        if remaining.len() == 1 {
            return Some(Reason::CreatedFirst);
        }
    }

    // Now without the tolerance: even a one-second difference breaks the tie.
    let earliest = remaining.iter().map(|&i| files[i].modified).min()?;
    remaining.retain(|&i| files[i].modified == earliest);
    (remaining.len() == 1).then_some(Reason::Oldest)
}

fn first_by_name(files: &[FileEntry], remaining: Vec<usize>) -> usize {
    remaining
        .into_iter()
        .min_by_key(|&i| {
            let path = &files[i].path;
            (
                natural_order(&files[i].name()),
                path.components().count(),
                natural_order(&path.to_string_lossy()),
                path.clone(),
            )
        })
        .expect("non-empty group")
}

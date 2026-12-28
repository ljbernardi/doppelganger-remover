//! Numbers, sizes and dates in the format of each language.

use std::time::SystemTime;

use chrono::{DateTime, Local};

use crate::language::{current, Language};

/// 1.5 -> "1.5" in English and "1,5" in Portuguese.
pub fn decimal(value: f64) -> String {
    let text = format!("{value:.1}");
    match current() {
        Language::English => text,
        Language::Portuguese => text.replace('.', ","),
    }
}

pub fn size(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = "";
    for u in ["KB", "MB", "GB", "TB"] {
        value /= 1024.0;
        unit = u;
        if value < 1024.0 {
            break;
        }
    }
    format!("{} {unit}", decimal(value))
}

pub fn date(when: Option<SystemTime>) -> String {
    // In English, year first: 03/04 would be read differently in each country.
    let format = match current() {
        Language::English => "%Y-%m-%d %H:%M:%S",
        Language::Portuguese => "%d/%m/%Y %H:%M:%S",
    };
    match when {
        Some(q) => DateTime::<Local>::from(q).format(format).to_string(),
        None => "—".into(),
    }
}

/// 12345 -> "12,345" in English and "12.345" in Portuguese.
pub fn thousands(n: u64) -> String {
    let separator = if current() == Language::English { ',' } else { '.' };
    let digits = n.to_string();
    let mut output = String::new();
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            output.push(separator);
        }
        output.push(d);
    }
    output
}

/// count_of(1, "file", "files") -> "1 file"
pub fn count_of(n: usize, singular: &str, plural: &str) -> String {
    format!("{} {}", thousands(n as u64), if n == 1 { singular } else { plural })
}

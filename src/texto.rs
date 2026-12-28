//! Números, tamanhos e datas no formato brasileiro.

use std::time::SystemTime;

use chrono::{DateTime, Local};

pub fn tamanho(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut valor = bytes as f64;
    let mut unidade = "";
    for u in ["KB", "MB", "GB", "TB"] {
        valor /= 1024.0;
        unidade = u;
        if valor < 1024.0 {
            break;
        }
    }
    format!("{valor:.1} {unidade}").replace('.', ",")
}

pub fn data(quando: Option<SystemTime>) -> String {
    match quando {
        Some(q) => DateTime::<Local>::from(q).format("%d/%m/%Y %H:%M:%S").to_string(),
        None => "—".into(),
    }
}

/// 12345 -> "12.345"
pub fn milhar(n: u64) -> String {
    let digitos = n.to_string();
    let mut saida = String::new();
    for (i, d) in digitos.chars().enumerate() {
        if i > 0 && (digitos.len() - i) % 3 == 0 {
            saida.push('.');
        }
        saida.push(d);
    }
    saida
}

/// contar(1, "arquivo", "arquivos") -> "1 arquivo"
pub fn contar(n: usize, singular: &str, plural: &str) -> String {
    format!("{} {}", milhar(n as u64), if n == 1 { singular } else { plural })
}

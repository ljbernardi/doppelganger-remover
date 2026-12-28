//! Números, tamanhos e datas no formato de cada idioma.

use std::time::SystemTime;

use chrono::{DateTime, Local};

use crate::idioma::{atual, Idioma};

/// 1.5 -> "1.5" em inglês e "1,5" em português.
pub fn decimal(valor: f64) -> String {
    let texto = format!("{valor:.1}");
    match atual() {
        Idioma::Ingles => texto,
        Idioma::Portugues => texto.replace('.', ","),
    }
}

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
    format!("{} {unidade}", decimal(valor))
}

pub fn data(quando: Option<SystemTime>) -> String {
    // Em inglês, ano primeiro: 03/04 seria lido de um jeito em cada país.
    let formato = match atual() {
        Idioma::Ingles => "%Y-%m-%d %H:%M:%S",
        Idioma::Portugues => "%d/%m/%Y %H:%M:%S",
    };
    match quando {
        Some(q) => DateTime::<Local>::from(q).format(formato).to_string(),
        None => "—".into(),
    }
}

/// 12345 -> "12,345" em inglês e "12.345" em português.
pub fn milhar(n: u64) -> String {
    let separador = if atual() == Idioma::Ingles { ',' } else { '.' };
    let digitos = n.to_string();
    let mut saida = String::new();
    for (i, d) in digitos.chars().enumerate() {
        if i > 0 && (digitos.len() - i) % 3 == 0 {
            saida.push(separador);
        }
        saida.push(d);
    }
    saida
}

/// contar(1, "file", "files") -> "1 file"
pub fn contar(n: usize, singular: &str, plural: &str) -> String {
    format!("{} {}", milhar(n as u64), if n == 1 { singular } else { plural })
}

//! Decide qual arquivo de cada grupo de iguais deve ficar.
//!
//! A ordem dos critérios é:
//! 1. nome sem marca de cópia, como "(1)" ou "- Copia";
//! 2. data de modificação mais antiga;
//! 3. data de criação mais antiga;
//! 4. ordem alfabética, só para o resultado ser sempre o mesmo.
//!
//! Há também a regra "só pela data", em [`mais_antigo`], usada quando a pessoa
//! pede para selecionar todos menos o mais antigo.

use std::collections::HashSet;
use std::sync::LazyLock;
use std::time::Duration;

use regex::Regex;
use unicode_normalization::UnicodeNormalization;

use crate::idioma::t;
use crate::motor::Arquivo;

/// Por que um arquivo foi sugerido para ficar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Motivo {
    NomeOriginal,
    NomeMaisProximo,
    MaisAntigo,
    CriadoAntes,
    OrdemDoNome,
}

impl Motivo {
    pub fn texto(self) -> &'static str {
        match self {
            Motivo::NomeOriginal => t("original name", "nome original"),
            Motivo::NomeMaisProximo => t("closest to original", "nome mais próximo do original"),
            Motivo::MaisAntigo => t("oldest", "mais antigo"),
            Motivo::CriadoAntes => t("oldest (created)", "mais antigo (criação)"),
            Motivo::OrdemDoNome => t("same date; 1st by name", "mesma data; 1º pelo nome"),
        }
    }
}

/// FAT e exFAT (pendrives) guardam a modificação com precisão de 2 segundos.
/// Diferenças menores que isso podem ser só arredondamento.
const TOLERANCIA: Duration = Duration::from_secs(2);

/// Padrões que, sozinhos, já indicam uma cópia. `base` é o nome sem a marca.
static MARCAS_DE_COPIA: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    let copia = "(?:c[óo]pia|copy|copie)";
    [
        // foto - Copia | foto - Cópia (2) | foto_copy | foto copy 2
        format!(r"(?i)^(?P<base>.+?)(?:\s+-\s*|[\s_.-]){copia}(?:[\s_-]*\(?\d{{1,3}}\)?)?$"),
        // foto (cópia) | foto (outra cópia) | foto (3rd copy) | foto (3ª cópia)
        format!(r"(?i)^(?P<base>.+?)\s*\((?:[^()]{{1,12}}\s)?{copia}(?:\s*\d{{1,3}})?\)$"),
        // Copy of foto | Cópia de foto | Copy (2) of foto
        format!(r"(?i)^{copia}(?:\s*\(\d{{1,3}}\))?\s+(?:of|de)\s+(?P<base>.+)$"),
        // foto (1). Fica por último, e só até 3 dígitos para não confundir
        // com ano: Filme (1999)
        r"^(?P<base>.+?)\s*\(\d{1,3}\)$".to_string(),
    ]
    .iter()
    .map(|padrao| Regex::new(padrao).expect("padrão fixo e válido"))
    .collect()
});

/// foto_1, foto-2, foto 3. Só indica cópia se "foto" também estiver no grupo,
/// porque muitos nomes legítimos terminam em número.
static FINAL_NUMERICO: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?P<base>.+?)[\s_-]\d{1,3}$").expect("padrão fixo e válido"));

/// Separa "foto.JPG" em ("foto", ".jpg"). Trata ".tar.gz" como uma extensão só
/// e não confunde ".bashrc" com uma extensão.
fn separar(nome: &str) -> (String, String) {
    // NFC junta letra e acento em um caractere só. Sem isso, "ó" vindo de um
    // Mac pareceria diferente do "ó" do Windows.
    let nome: String = nome.nfc().collect();
    let corte = match nome.rfind('.') {
        Some(i) if nome[..i].chars().any(|c| c != '.') => i,
        _ => return (nome, String::new()),
    };
    let (mut base, mut extensao) = (nome[..corte].to_string(), nome[corte..].to_lowercase());
    if base.to_ascii_lowercase().ends_with(".tar") {
        base.truncate(base.len() - 4);
        extensao.insert_str(0, ".tar");
    }
    (base, extensao)
}

/// Quantas marcas de cópia o nome tem. Zero significa nome original.
pub fn marcas_de_copia(nome: &str, nomes_do_grupo: &[String]) -> usize {
    let (mut base, extensao) = separar(nome);
    let outros: HashSet<(String, String)> = nomes_do_grupo
        .iter()
        .map(|n| separar(n))
        .map(|(b, e)| (b.to_lowercase(), e))
        .collect();

    let mut total = 0;
    loop {
        // Tira uma marca por volta: "foto - Copia (1) (2)" tem mais de uma.
        let mut limpo = MARCAS_DE_COPIA
            .iter()
            .find_map(|padrao| padrao.captures(&base))
            .map(|achado| achado["base"].trim().to_string());
        if limpo.is_none() {
            limpo = FINAL_NUMERICO
                .captures(&base)
                .map(|achado| achado["base"].trim().to_string())
                .filter(|b| outros.contains(&(b.to_lowercase(), extensao.clone())));
        }
        match limpo {
            Some(b) if !b.is_empty() => {
                base = b;
                total += 1;
            }
            _ => return total,
        }
    }
}

/// Pedaço de um nome, para ordenar "foto 2" antes de "foto 10".
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Pedaco {
    /// Quantidade de dígitos (sem zeros à esquerda) e os próprios dígitos.
    /// Comparar nessa ordem equivale a comparar os números, de qualquer tamanho.
    Numero(usize, String),
    Texto(String),
}

fn ordem_natural(texto: &str) -> Vec<Pedaco> {
    let texto = texto.to_lowercase();
    let mut pedacos = Vec::new();
    let mut resto = texto.as_str();
    while let Some(primeiro) = resto.chars().next() {
        let numero = primeiro.is_ascii_digit();
        let fim = resto.find(|c: char| c.is_ascii_digit() != numero).unwrap_or(resto.len());
        let (pedaco, depois) = resto.split_at(fim);
        pedacos.push(if numero {
            let digitos = pedaco.trim_start_matches('0');
            Pedaco::Numero(digitos.len(), digitos.to_string())
        } else {
            Pedaco::Texto(pedaco.to_string())
        });
        resto = depois;
    }
    pedacos
}

/// Devolve a posição do arquivo sugerido para ficar e o motivo, para a tela.
pub fn escolher(arquivos: &[Arquivo]) -> (usize, Motivo) {
    let marcas = contar_marcas(arquivos);
    let menor = *marcas.iter().min().expect("grupo não vazio");
    let mut restam: Vec<usize> = (0..arquivos.len()).filter(|&i| marcas[i] == menor).collect();
    if restam.len() == 1 {
        let motivo = if menor == 0 { Motivo::NomeOriginal } else { Motivo::NomeMaisProximo };
        return (restam[0], motivo);
    }
    if let Some(motivo) = filtrar_por_data(arquivos, &mut restam) {
        return (restam[0], motivo);
    }
    (primeiro_pelo_nome(arquivos, restam), Motivo::OrdemDoNome)
}

/// Devolve a posição do arquivo mais antigo. Aqui a data decide sozinha; o nome
/// só entra se houver empate, e aí o original tem preferência sobre a cópia.
pub fn mais_antigo(arquivos: &[Arquivo]) -> usize {
    let mut restam: Vec<usize> = (0..arquivos.len()).collect();
    if filtrar_por_data(arquivos, &mut restam).is_none() {
        let marcas = contar_marcas(arquivos);
        let menor = restam.iter().map(|&i| marcas[i]).min().expect("grupo não vazio");
        restam.retain(|&i| marcas[i] == menor);
    }
    primeiro_pelo_nome(arquivos, restam)
}

fn contar_marcas(arquivos: &[Arquivo]) -> Vec<usize> {
    let nomes: Vec<String> = arquivos.iter().map(Arquivo::nome).collect();
    nomes.iter().map(|n| marcas_de_copia(n, &nomes)).collect()
}

/// Deixa em `restam` só os mais antigos. Devolve o motivo se sobrar um só, ou
/// None se a data não resolver o empate.
fn filtrar_por_data(arquivos: &[Arquivo], restam: &mut Vec<usize>) -> Option<Motivo> {
    // A modificação vem antes da criação: copiar um arquivo preserva a primeira
    // (ou a deixa mais nova) e, no Windows, sempre renova a segunda.
    let primeira = restam.iter().map(|&i| arquivos[i].modificado).min()?;
    restam.retain(|&i| {
        arquivos[i].modificado.duration_since(primeira).unwrap_or_default() <= TOLERANCIA
    });
    if restam.len() == 1 {
        return Some(Motivo::MaisAntigo);
    }

    // Nem todo sistema de arquivos informa a criação. Só vale se todos têm.
    if restam.iter().all(|&i| arquivos[i].criado.is_some()) {
        let primeira = restam.iter().map(|&i| arquivos[i].criado).min()?;
        restam.retain(|&i| arquivos[i].criado == primeira);
        if restam.len() == 1 {
            return Some(Motivo::CriadoAntes);
        }
    }

    // Agora sem a tolerância: até um segundo de diferença desempata.
    let primeira = restam.iter().map(|&i| arquivos[i].modificado).min()?;
    restam.retain(|&i| arquivos[i].modificado == primeira);
    (restam.len() == 1).then_some(Motivo::MaisAntigo)
}

fn primeiro_pelo_nome(arquivos: &[Arquivo], restam: Vec<usize>) -> usize {
    restam
        .into_iter()
        .min_by_key(|&i| {
            let caminho = &arquivos[i].caminho;
            (
                ordem_natural(&arquivos[i].nome()),
                caminho.components().count(),
                ordem_natural(&caminho.to_string_lossy()),
                caminho.clone(),
            )
        })
        .expect("grupo não vazio")
}

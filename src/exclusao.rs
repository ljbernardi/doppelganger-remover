//! Exclusão segura. A regra é: na dúvida, não apaga.
//!
//! Entre a busca e a exclusão podem se passar horas, e os arquivos podem mudar.
//! Por isso cada arquivo só é apagado depois de provado, naquele momento, que
//! uma cópia idêntica vai continuar no lugar.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::idioma::{t, tf, BIN};
use crate::motor::{Arquivo, Erro, PastaVazia, BLOCO};

fn recusa(texto: &str) -> Erro {
    Erro::Falha(tf!("{texto}; not deleted", "{texto}; não foi apagado"))
}

/// Compara dois arquivos byte a byte, do começo ao fim.
pub fn iguais(a: &Path, b: &Path, cancelar: &AtomicBool) -> Result<bool, Erro> {
    let (mut a, mut b) = (File::open(a)?, File::open(b)?);
    let (mut bloco_a, mut bloco_b) = (Vec::with_capacity(BLOCO), Vec::with_capacity(BLOCO));
    loop {
        if cancelar.load(Ordering::Relaxed) {
            return Err(Erro::Cancelado);
        }
        ler_bloco(&mut a, &mut bloco_a)?;
        ler_bloco(&mut b, &mut bloco_b)?;
        if bloco_a != bloco_b {
            return Ok(false);
        }
        if bloco_a.is_empty() {
            return Ok(true); // os dois acabaram juntos
        }
    }
}

/// Enche o bloco. Só vem menor que BLOCO no fim do arquivo.
fn ler_bloco(arquivo: &mut File, bloco: &mut Vec<u8>) -> io::Result<()> {
    bloco.clear();
    arquivo.take(BLOCO as u64).read_to_end(bloco)?;
    Ok(())
}

/// Apaga `alvo` depois de provar que um dos `que_ficam` é idêntico.
///
/// `remover` faz a exclusão em si (Lixeira ou definitiva). Se qualquer prova
/// falhar, ela não é chamada e o arquivo continua onde estava.
pub fn apagar(
    alvo: &Arquivo,
    que_ficam: &[Arquivo],
    cancelar: &AtomicBool,
    remover: impl Fn(&Path) -> Result<(), Erro>,
) -> Result<(), Erro> {
    // 1. O alvo ainda é o arquivo que a pessoa viu na lista?
    if !alvo.sem_mudanca()? {
        return Err(recusa(t("changed after the scan", "mudou depois da verificação")));
    }

    // 2. Existe outro arquivo, de verdade, com o mesmo conteúdo agora?
    let mut provado = false;
    for outro in que_ficam {
        let Ok(Some(agora)) = Arquivo::ler(&outro.caminho) else { continue };
        if agora.id == alvo.id {
            continue; // virou hardlink do alvo: não é outra cópia
        }
        match iguais(&alvo.caminho, &outro.caminho, cancelar) {
            Ok(true) => {
                provado = true;
                break;
            }
            Err(Erro::Cancelado) => return Err(Erro::Cancelado),
            Ok(false) | Err(_) => continue,
        }
    }
    if !provado {
        return Err(recusa(t(
            "no identical copy was found to keep",
            "nenhuma cópia idêntica foi encontrada para ficar",
        )));
    }

    // 3. A comparação pode demorar em arquivos grandes; confere de novo.
    if !alvo.sem_mudanca()? {
        return Err(recusa(t("changed during the check", "mudou durante a conferência")));
    }

    remover(&alvo.caminho)?;
    if fs::symlink_metadata(&alvo.caminho).is_ok() {
        return Err(Erro::Falha(t("the system did not remove the file", "o sistema não removeu o arquivo").into()));
    }
    Ok(())
}

/// Lista as pastas de dentro de `raiz`, as mais fundas por último. Devolve None
/// se houver qualquer coisa que não seja pasta.
fn so_pastas(raiz: &Path) -> io::Result<Option<Vec<PathBuf>>> {
    let mut pastas = vec![raiz.to_path_buf()];
    let mut lidas = 0;
    while lidas < pastas.len() {
        for item in fs::read_dir(&pastas[lidas])? {
            let item = item?;
            // Link para pasta não conta como pasta.
            if !item.file_type()?.is_dir() {
                return Ok(None);
            }
            pastas.push(item.path());
        }
        lidas += 1;
    }
    Ok(Some(pastas))
}

/// Remove uma pasta vazia, depois de conferir de novo que ela está vazia.
pub fn apagar_pasta(alvo: &PastaVazia, lixeira: bool) -> Result<(), Erro> {
    let mesma = PastaVazia::ler(&alvo.caminho, 0)?.is_some_and(|agora| agora.id == alvo.id);
    if !mesma {
        return Err(recusa(t("was replaced after the scan", "foi trocada depois da verificação")));
    }
    let Some(pastas) = so_pastas(&alvo.caminho)? else {
        return Err(recusa(t("is no longer empty", "não está mais vazia")));
    };
    if lixeira {
        para_lixeira(&alvo.caminho)?;
    } else {
        // Uma por vez, de dentro para fora. O próprio sistema recusa se alguém
        // tiver colocado um arquivo ali neste meio-tempo.
        for pasta in pastas.iter().rev() {
            remover_pasta(pasta)?;
        }
    }
    if fs::symlink_metadata(&alvo.caminho).is_ok() {
        return Err(Erro::Falha(t("the system did not remove the folder", "o sistema não removeu a pasta").into()));
    }
    Ok(())
}

#[cfg(not(windows))]
fn remover_pasta(pasta: &Path) -> io::Result<()> {
    fs::remove_dir(pasta)
}

/// O Windows não remove pastas com o atributo "somente leitura", que ele mesmo
/// coloca em pastas personalizadas.
#[cfg(windows)]
fn remover_pasta(pasta: &Path) -> io::Result<()> {
    let Err(erro) = fs::remove_dir(pasta) else { return Ok(()) };
    let antes = fs::symlink_metadata(pasta)?.permissions();
    if erro.kind() != io::ErrorKind::PermissionDenied || !antes.readonly() {
        return Err(erro);
    }
    let mut liberada = antes.clone();
    #[allow(clippy::permissions_set_readonly_false)] // o alerta é sobre o Unix
    liberada.set_readonly(false);
    fs::set_permissions(pasta, liberada)?;
    fs::remove_dir(pasta).inspect_err(|_| {
        let _ = fs::set_permissions(pasta, antes);
    })
}

/// Manda para a Lixeira do sistema. Se o volume não tiver Lixeira, a biblioteca
/// devolve erro em vez de apagar de vez.
pub fn para_lixeira(caminho: &Path) -> Result<(), Erro> {
    trash::delete(caminho).map_err(|erro| {
        let motivo = match erro {
            trash::Error::Os { description, .. } => description,
            outro => outro.to_string(),
        };
        Erro::Falha(tf!(
            "not moved to the {BIN} ({motivo}); not deleted",
            "não foi para a Lixeira ({motivo}); não foi apagado"
        ))
    })
}

/// Apaga de vez.
pub fn definitivo(caminho: &Path) -> Result<(), Erro> {
    Ok(fs::remove_file(caminho)?)
}

/// O caminho está em uma pasta do OneDrive? A pasta pode ter sido movida e o
/// nome varia ("OneDrive - Empresa"), então vale qualquer parte do caminho que
/// comece assim.
pub fn sincronizado(caminho: &Path) -> bool {
    caminho
        .components()
        .any(|parte| parte.as_os_str().to_string_lossy().to_lowercase().starts_with("onedrive"))
}

/// No Windows, pendrives e pastas de rede costumam não ter Lixeira.
#[cfg(windows)]
pub fn sem_lixeira(caminho: &Path) -> bool {
    use std::path::{Component, Prefix};
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    const UNIDADE_FIXA: u32 = 3;

    let Some(Component::Prefix(prefixo)) = caminho.components().next() else { return false };
    match prefixo.kind() {
        Prefix::UNC(..) | Prefix::VerbatimUNC(..) => true,
        Prefix::Disk(letra) | Prefix::VerbatimDisk(letra) => {
            let raiz = [u16::from(letra), u16::from(b':'), u16::from(b'\\'), 0];
            // SAFETY: texto terminado em zero, como a função exige.
            unsafe { GetDriveTypeW(raiz.as_ptr()) != UNIDADE_FIXA }
        }
        _ => false,
    }
}

#[cfg(not(windows))]
pub fn sem_lixeira(_caminho: &Path) -> bool {
    false
}

/// A pasta contém arquivos do sistema ou de programas instalados? Ali é comum
/// haver cópias necessárias, então a tela pede confirmação antes da busca.
pub fn pasta_de_sistema(pasta: &Path) -> bool {
    let normalizar = |p: &Path| {
        let p = fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        if cfg!(windows) { p.to_string_lossy().to_lowercase().into() } else { p }
    };
    #[cfg(windows)]
    let sensiveis: Vec<std::path::PathBuf> =
        ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramData"]
            .iter()
            .filter_map(std::env::var_os)
            .map(Into::into)
            .collect();
    #[cfg(not(windows))]
    let sensiveis: Vec<std::path::PathBuf> =
        ["/usr", "/etc", "/bin", "/sbin", "/lib", "/lib64", "/boot", "/opt", "/var"]
            .iter()
            .map(Into::into)
            .collect();

    let pasta = normalizar(pasta);
    // Dentro de uma pasta sensível, ou acima dela (como C:\ ou /).
    sensiveis.iter().map(|s| normalizar(s)).any(|s| pasta.starts_with(&s) || s.starts_with(&pasta))
}

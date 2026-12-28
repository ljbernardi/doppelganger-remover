//! Busca de arquivos duplicados.
//!
//! Dois arquivos só são duplicados quando o conteúdo inteiro é igual, conferido
//! pelo SHA-256 do arquivo completo. A busca tem três passos:
//!
//! 1. listar a pasta e agrupar os arquivos pelo tamanho;
//! 2. entre os de mesmo tamanho, descartar os que já começam diferentes;
//! 3. ler por completo os que sobraram.
//!
//! Os passos 1 e 2 só descartam. Quem afirma que dois arquivos são iguais é
//! sempre a leitura completa.
//!
//! Como a listagem já passa por todas as pastas, ela também anota as vazias.

use std::collections::HashMap;
use std::fmt;
use std::fs::{self, File};
use std::hash::Hash;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::SystemTime;

use sha2::{Digest, Sha256};

use crate::escolha::{escolher, mais_antigo, Motivo};
use crate::idioma::{t, tf};
use crate::miniatura::eh_imagem;

/// Quanto se lê do começo de cada arquivo no passo 2.
pub const AMOSTRA: u64 = 64 * 1024;
/// Tamanho de cada leitura. Blocos grandes evitam que o disco fique pulando
/// entre arquivos quando vários são lidos ao mesmo tempo.
pub const BLOCO: usize = 4 * 1024 * 1024;

// ---------------------------------------------------------------------------
// Erros
// ---------------------------------------------------------------------------

#[derive(Debug)]
pub enum Erro {
    /// A pessoa pediu para parar.
    Cancelado,
    /// Algo deu errado; o texto vai para a tela.
    Falha(String),
}

impl fmt::Display for Erro {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Erro::Cancelado => f.write_str(t("cancelled", "cancelado")),
            Erro::Falha(texto) => write!(f, "{texto}"),
        }
    }
}

impl From<io::Error> for Erro {
    fn from(erro: io::Error) -> Self {
        Erro::Falha(match erro.kind() {
            io::ErrorKind::NotFound => t("not found", "não encontrado").into(),
            io::ErrorKind::PermissionDenied => t("permission denied", "sem permissão de acesso").into(),
            _ => erro.to_string(),
        })
    }
}

fn mudou() -> Erro {
    Erro::Falha(t("the file changed while being read", "o arquivo mudou durante a leitura").into())
}

// ---------------------------------------------------------------------------
// Metadados de um arquivo
// ---------------------------------------------------------------------------

/// Identidade de um arquivo no disco: volume e número interno. Dois caminhos
/// com a mesma identidade são o mesmo arquivo (hardlinks), não cópias.
pub type Identidade = (u64, u64);

#[derive(Clone, Debug, PartialEq)]
pub struct Arquivo {
    pub caminho: PathBuf,
    pub tamanho: u64,
    pub modificado: SystemTime,
    /// Nem todo sistema de arquivos informa.
    pub criado: Option<SystemTime>,
    pub id: Identidade,
    /// Quantos nomes (hardlinks) este arquivo tem no disco.
    pub links: u64,
}

impl Arquivo {
    /// Lê os metadados. Devolve None se o caminho não for um arquivo comum
    /// (links simbólicos não são seguidos).
    pub fn ler(caminho: &Path) -> io::Result<Option<Arquivo>> {
        let (dados, id, links) = sistema::metadados(caminho)?;
        if !dados.is_file() {
            return Ok(None);
        }
        Ok(Some(Arquivo {
            caminho: caminho.to_path_buf(),
            tamanho: dados.len(),
            modificado: dados.modified()?,
            criado: dados.created().ok(),
            id,
            links,
        }))
    }

    /// Nome do arquivo em texto. Bytes inválidos viram "�"; use `caminho` para
    /// qualquer operação no disco.
    pub fn nome(&self) -> String {
        self.caminho.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }

    pub fn pasta(&self) -> String {
        self.caminho.parent().unwrap_or(Path::new("")).to_string_lossy().into_owned()
    }

    /// O arquivo no disco ainda é o mesmo que foi verificado?
    pub fn sem_mudanca(&self) -> io::Result<bool> {
        Ok(Arquivo::ler(&self.caminho)?.is_some_and(|agora| {
            agora.id == self.id
                && agora.tamanho == self.tamanho
                && agora.modificado == self.modificado
        }))
    }
}

/// O que muda entre Linux e Windows na leitura de metadados.
#[cfg(unix)]
mod sistema {
    use super::*;
    use std::os::unix::fs::MetadataExt;

    pub fn metadados(caminho: &Path) -> io::Result<(fs::Metadata, Identidade, u64)> {
        let dados = fs::symlink_metadata(caminho)?;
        let (id, links) = ((dados.dev(), dados.ino()), dados.nlink());
        Ok((dados, id, links))
    }

    pub fn oculto(nome: &str, _dados: &fs::Metadata) -> bool {
        nome.starts_with('.')
    }

    pub fn so_na_nuvem(_dados: &fs::Metadata) -> bool {
        false
    }

    /// Pastas que não guardam arquivos de verdade.
    pub fn virtual_(caminho: &Path) -> bool {
        ["/proc", "/sys", "/dev", "/run"].iter().any(|p| caminho == Path::new(p))
    }
}

#[cfg(windows)]
mod sistema {
    use super::*;
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::*;

    pub fn metadados(caminho: &Path) -> io::Result<(fs::Metadata, Identidade, u64)> {
        // Abre só para consultar atributos, sem ler o conteúdo e sem seguir
        // links. Funciona até com o arquivo em uso por outro programa.
        let arquivo = fs::OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
            .open(caminho)?;
        // SAFETY: a estrutura só tem números, e zeros são valores válidos.
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: o identificador vem de um arquivo aberto e `info` é gravável.
        if unsafe { GetFileInformationByHandle(arquivo.as_raw_handle() as _, &mut info) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let numero = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
        let id = (u64::from(info.dwVolumeSerialNumber), numero);
        Ok((arquivo.metadata()?, id, u64::from(info.nNumberOfLinks)))
    }

    pub fn oculto(nome: &str, dados: &fs::Metadata) -> bool {
        nome.starts_with('.')
            || dados.file_attributes() & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) != 0
    }

    /// Arquivo do OneDrive (ou similar) que não está neste computador. Abrir
    /// um deles faria o Windows baixá-lo.
    pub fn so_na_nuvem(dados: &fs::Metadata) -> bool {
        let marcas = FILE_ATTRIBUTE_OFFLINE
            | FILE_ATTRIBUTE_RECALL_ON_OPEN
            | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;
        dados.file_attributes() & marcas != 0
    }

    pub fn virtual_(_caminho: &Path) -> bool {
        false
    }
}

/// Lixeiras ficam de fora: o que está nelas já foi apagado.
fn eh_lixeira(caminho: &Path, nome: &str) -> bool {
    let nome = nome.to_lowercase();
    if ["$recycle.bin", "recycler", "system volume information", ".trash"].contains(&nome.as_str())
        || nome.starts_with(".trash-")
    {
        return true;
    }
    let dados = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|casa| casa.join(".local/share")));
    nome == "trash" && dados.is_some_and(|d| caminho == d.join("Trash"))
}

// ---------------------------------------------------------------------------
// Grupo de arquivos iguais
// ---------------------------------------------------------------------------

/// Qual arquivo de cada grupo fica desmarcado ao selecionar todos.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fica {
    /// O de nome original; se o nome não decidir, o mais antigo.
    Original,
    /// O mais antigo, seja qual for o nome.
    MaisAntigo,
}

/// Arquivos de conteúdo idêntico e quais deles estão marcados para apagar.
#[derive(Debug)]
pub struct Grupo {
    /// O primeiro é sempre o que o programa sugere manter.
    pub arquivos: Vec<Arquivo>,
    /// Uma marca por arquivo, na mesma ordem.
    pub marcados: Vec<bool>,
    /// Por que o primeiro foi escolhido.
    pub motivo: Motivo,
    /// Posição do mais antigo, que pode não ser o sugerido.
    pub mais_antigo: usize,
    /// Tem miniatura para mostrar? Basta um dos nomes indicar imagem, já que o
    /// conteúdo de todos é o mesmo.
    pub imagem: bool,
    /// Na tela: mostra os arquivos ou só a linha do grupo?
    pub aberto: bool,
}

impl Grupo {
    pub fn novo(mut arquivos: Vec<Arquivo>) -> Grupo {
        let (qual, motivo) = escolher(&arquivos);
        let manter = arquivos.remove(qual);
        arquivos.sort_by(|a, b| (a.modificado, &a.caminho).cmp(&(b.modificado, &b.caminho)));
        arquivos.insert(0, manter);
        Grupo {
            marcados: vec![false; arquivos.len()],
            mais_antigo: mais_antigo(&arquivos),
            imagem: arquivos.iter().any(|a| eh_imagem(&a.caminho)),
            arquivos,
            motivo,
            aberto: true,
        }
    }

    pub fn tamanho(&self) -> u64 {
        self.arquivos[0].tamanho
    }

    /// Espaço liberado se só um arquivo ficar.
    pub fn desperdicio(&self) -> u64 {
        self.tamanho() * (self.arquivos.len() as u64 - 1)
    }

    pub fn total_marcados(&self) -> usize {
        self.marcados.iter().filter(|&&m| m).count()
    }

    /// Marca todos, menos o que vai ficar.
    pub fn marcar_todos(&mut self, fica: Fica) {
        self.marcados.fill(true);
        self.marcados[match fica {
            Fica::Original => 0,
            Fica::MaisAntigo => self.mais_antigo,
        }] = false;
    }

    pub fn desmarcar_todos(&mut self) {
        self.marcados.fill(false);
    }

    /// Inverte uma marca. Devolve false, sem mudar nada, se isso deixaria o
    /// grupo sem nenhum arquivo.
    #[must_use]
    pub fn alternar(&mut self, qual: usize) -> bool {
        if !self.marcados[qual] && self.total_marcados() + 1 >= self.arquivos.len() {
            return false;
        }
        self.marcados[qual] = !self.marcados[qual];
        true
    }

    /// Tira da lista os arquivos que foram apagados. As marcas que sobraram
    /// (de arquivos que não puderam ser apagados) são mantidas.
    pub fn retirar(&mut self, apagados: &[usize]) {
        let mut sobra: Vec<(Arquivo, bool)> = std::mem::take(&mut self.arquivos)
            .into_iter()
            .zip(std::mem::take(&mut self.marcados))
            .enumerate()
            .filter(|(i, _)| !apagados.contains(i))
            .map(|(_, par)| par)
            .collect();
        if sobra.len() > 1 && apagados.contains(&0) {
            // O sugerido se foi (escolha da pessoa); elege outro.
            let arquivos: Vec<Arquivo> = sobra.iter().map(|(a, _)| a.clone()).collect();
            let (qual, motivo) = escolher(&arquivos);
            let manter = sobra.remove(qual);
            sobra.insert(0, manter);
            self.motivo = motivo;
        }
        (self.arquivos, self.marcados) = sobra.into_iter().unzip();
        if !self.arquivos.is_empty() {
            self.mais_antigo = mais_antigo(&self.arquivos);
        }
    }
}

// ---------------------------------------------------------------------------
// Pastas vazias
// ---------------------------------------------------------------------------

/// Pasta sem nenhum arquivo, nem nas subpastas. Quando uma pasta só tem dentro
/// outras pastas vazias, ela aparece uma vez, no nível mais alto, porque remover
/// a de cima leva junto as de dentro.
#[derive(Clone, Debug)]
pub struct PastaVazia {
    pub caminho: PathBuf,
    pub id: Identidade,
    pub modificado: SystemTime,
    pub criado: Option<SystemTime>,
    /// Quantas pastas, também vazias, existem dentro dela.
    pub subpastas: usize,
    pub marcada: bool,
}

impl PastaVazia {
    pub fn ler(caminho: &Path, subpastas: usize) -> io::Result<Option<PastaVazia>> {
        let (dados, id, _) = sistema::metadados(caminho)?;
        if !dados.is_dir() {
            return Ok(None);
        }
        Ok(Some(PastaVazia {
            caminho: caminho.to_path_buf(),
            id,
            modificado: dados.modified()?,
            criado: dados.created().ok(),
            subpastas,
            marcada: false,
        }))
    }

    pub fn nome(&self) -> String {
        self.caminho.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }

    pub fn pasta(&self) -> String {
        self.caminho.parent().unwrap_or(Path::new("")).to_string_lossy().into_owned()
    }
}

/// Pasta percorrida na busca.
struct Percorrida {
    caminho: PathBuf,
    /// Posição da pasta onde esta fica. A raiz aponta para si mesma.
    acima: usize,
    /// Tem algo além de pastas? Conta tudo o que a busca deixa de fora: ocultos,
    /// links, itens sem permissão ou que estão só na nuvem.
    ocupada: bool,
    /// A própria pasta está só na nuvem, então a lista dela pode não ser completa.
    so_na_nuvem: bool,
}

/// Tira das pastas percorridas as que estão vazias. A raiz nunca entra.
fn vazias(mut percorridas: Vec<Percorrida>, avisos: &mut Vec<(PathBuf, String)>) -> Vec<PastaVazia> {
    let mut subpastas = vec![0; percorridas.len()];
    // Uma pasta sempre vem depois da que a contém, então de trás para a frente
    // o conteúdo já foi decidido quando chega a vez dela.
    for i in (1..percorridas.len()).rev() {
        let acima = percorridas[i].acima;
        if !percorridas[i].ocupada && percorridas[i].so_na_nuvem {
            percorridas[i].ocupada = true;
            let motivo = t(
                "looks empty, but is only in the cloud; not listed",
                "parece vazia, mas está só na nuvem; não foi listada",
            );
            avisos.push((percorridas[i].caminho.clone(), motivo.into()));
        }
        if percorridas[i].ocupada {
            percorridas[acima].ocupada = true;
        } else {
            subpastas[acima] += subpastas[i] + 1;
        }
    }
    let mut lista = Vec::new();
    for (i, pasta) in percorridas.iter().enumerate().skip(1) {
        let dentro_de_outra = pasta.acima != 0 && !percorridas[pasta.acima].ocupada;
        if pasta.ocupada || dentro_de_outra {
            continue;
        }
        match PastaVazia::ler(&pasta.caminho, subpastas[i]) {
            Ok(vazia) => lista.extend(vazia),
            Err(erro) => avisos.push((pasta.caminho.clone(), Erro::from(erro).to_string())),
        }
    }
    lista.sort_by(|a, b| a.caminho.cmp(&b.caminho));
    lista
}

// ---------------------------------------------------------------------------
// Busca
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default)]
pub struct Opcoes {
    pub ocultos: bool,
    pub vazios: bool,
    pub pastas_vazias: bool,
}

/// Em que ponto o trabalho está, para a barra de progresso.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Progresso {
    #[default]
    Comecando,
    Listando { arquivos: u64 },
    Separando { feito: u64, total: u64 },
    /// Em bytes.
    Lendo { feito: u64, total: u64 },
    Apagando { feito: u64, total: u64 },
}

#[derive(Debug, Default)]
pub struct Resultado {
    pub grupos: Vec<Grupo>,
    /// Itens que não puderam ser verificados, e por quê.
    pub avisos: Vec<(PathBuf, String)>,
    pub total: u64,
    pub ocultos_ignorados: u64,
    /// Arquivos do OneDrive (ou similar) que não estão neste computador.
    pub so_na_nuvem: usize,
    /// Só preenchido se a opção estiver ligada.
    pub pastas_vazias: Vec<PastaVazia>,
}

/// Procura duplicados em `raiz` e nas subpastas.
pub fn procurar(
    raiz: &Path,
    opcoes: Opcoes,
    cancelar: &AtomicBool,
    progresso: &(dyn Fn(Progresso) + Sync),
) -> Result<Resultado, Erro> {
    let mut resultado = Resultado::default();
    let raiz = std::path::absolute(raiz)?;

    // Passo 1: listar. A chave é a identidade no disco, então hardlinks do
    // mesmo arquivo entram uma vez só.
    let mut fisicos: HashMap<Identidade, Vec<Arquivo>> = HashMap::new();
    for arquivo in listar(&raiz, opcoes, cancelar, progresso, &mut resultado)? {
        if arquivo.tamanho > 0 || opcoes.vazios {
            fisicos.entry(arquivo.id).or_default().push(arquivo);
        }
    }
    let unicos = fisicos.into_values().map(|mut nomes| {
        let (qual, _) = escolher(&nomes);
        nomes.swap_remove(qual)
    });
    let mut candidatos = repetidos(unicos, |a| a.tamanho);
    // Ler na ordem dos caminhos tende a seguir a ordem no disco.
    candidatos.sort_by(|a, b| a.caminho.cmp(&b.caminho));

    let avisos = Mutex::new(std::mem::take(&mut resultado.avisos));
    // Calcula o SHA-256 de cada arquivo; erros viram avisos e o arquivo sai.
    let resumir = |arquivos: Vec<Arquivo>, limite: u64, ao_ler: &(dyn Fn(u64) + Sync)| {
        let resumos = em_paralelo(&arquivos, |a| sha256(a, limite, cancelar, ao_ler));
        let mut bons = Vec::new();
        for (arquivo, resumo) in arquivos.into_iter().zip(resumos) {
            match resumo {
                Ok(resumo) => bons.push((arquivo, resumo)),
                Err(Erro::Cancelado) => return Err(Erro::Cancelado),
                Err(erro) => {
                    avisos.lock().unwrap().push((arquivo.caminho, erro.to_string()));
                }
            }
        }
        Ok(bons)
    };

    // Passo 2: descartar pelo começo do arquivo.
    let total = candidatos.len() as u64;
    let separados = AtomicU64::new(0);
    let contar_arquivo = |_| {
        let feito = separados.fetch_add(1, Ordering::Relaxed) + 1;
        progresso(Progresso::Separando { feito, total });
    };
    let com_amostra = resumir(candidatos, AMOSTRA, &contar_arquivo)?;
    let candidatos = repetidos(com_amostra, |(a, amostra)| (a.tamanho, *amostra));

    // Passo 3: leitura completa. Quem cabe na amostra já foi lido por inteiro.
    let (pequenos, grandes): (Vec<_>, Vec<_>) =
        candidatos.into_iter().partition(|(a, _)| a.tamanho <= AMOSTRA);
    let grandes: Vec<Arquivo> = grandes.into_iter().map(|(a, _)| a).collect();
    let total = grandes.iter().map(|a| a.tamanho).sum();
    let lidos = AtomicU64::new(0);
    let contar_bytes = |bytes| {
        let feito = lidos.fetch_add(bytes, Ordering::Relaxed) + bytes;
        progresso(Progresso::Lendo { feito, total });
    };
    let mut completos = resumir(grandes, u64::MAX, &contar_bytes)?;
    completos.extend(pequenos);

    let mut por_conteudo: HashMap<(u64, [u8; 32]), Vec<Arquivo>> = HashMap::new();
    for (arquivo, resumo) in completos {
        por_conteudo.entry((arquivo.tamanho, resumo)).or_default().push(arquivo);
    }
    resultado.grupos =
        por_conteudo.into_values().filter(|g| g.len() > 1).map(Grupo::novo).collect();
    // Primeiro os grupos que liberam mais espaço.
    resultado.grupos.sort_by(|a, b| {
        b.desperdicio()
            .cmp(&a.desperdicio())
            .then_with(|| a.arquivos[0].caminho.cmp(&b.arquivos[0].caminho))
    });
    resultado.avisos = avisos.into_inner().unwrap();
    Ok(resultado)
}

/// Percorre a pasta e as subpastas. Não usa recursão, então a profundidade das
/// pastas não importa.
fn listar(
    raiz: &Path,
    opcoes: Opcoes,
    cancelar: &AtomicBool,
    progresso: &(dyn Fn(Progresso) + Sync),
    resultado: &mut Resultado,
) -> Result<Vec<Arquivo>, Erro> {
    let mut arquivos = Vec::new();
    // Erro na própria raiz interrompe; em uma subpasta, vira aviso.
    let mut da_raiz = Some(fs::read_dir(raiz)?);
    let mut percorridas = vec![Percorrida {
        caminho: raiz.to_path_buf(),
        acima: 0,
        ocupada: false,
        so_na_nuvem: false,
    }];
    let mut a_percorrer = vec![0];
    while let Some(atual) = a_percorrer.pop() {
        let pasta = percorridas[atual].caminho.clone();
        let itens = match da_raiz.take().map_or_else(|| fs::read_dir(&pasta), Ok) {
            Ok(itens) => itens,
            Err(erro) => {
                percorridas[atual].ocupada = true; // não dá para saber
                let erro = Erro::from(erro);
                let motivo = tf!("folder not read: {erro}", "pasta não lida: {erro}");
                resultado.avisos.push((pasta, motivo));
                continue;
            }
        };
        for item in itens {
            if cancelar.load(Ordering::Relaxed) {
                return Err(Erro::Cancelado);
            }
            // Qualquer item ocupa a pasta, menos uma subpasta que será percorrida.
            let ocupada_antes = std::mem::replace(&mut percorridas[atual].ocupada, true);
            let item = match item {
                Ok(item) => item,
                Err(erro) => {
                    let erro = Erro::from(erro);
                    let motivo = tf!("incomplete listing: {erro}", "lista incompleta: {erro}");
                    resultado.avisos.push((pasta.clone(), motivo));
                    continue;
                }
            };
            let caminho = item.path();
            // Não segue links, então nunca sai da pasta escolhida.
            let dados = match item.metadata() {
                Ok(dados) => dados,
                Err(erro) => {
                    resultado.avisos.push((caminho, Erro::from(erro).to_string()));
                    continue;
                }
            };
            // Link simbólico (e "junction" do Windows) não é cópia.
            if dados.file_type().is_symlink() {
                continue;
            }
            let nome = item.file_name().to_string_lossy().into_owned();
            if dados.is_dir() && (sistema::virtual_(&caminho) || eh_lixeira(&caminho, &nome)) {
                continue;
            }
            if !opcoes.ocultos && sistema::oculto(&nome, &dados) {
                resultado.ocultos_ignorados += 1;
                continue;
            }
            if dados.is_dir() {
                percorridas[atual].ocupada = ocupada_antes;
                a_percorrer.push(percorridas.len());
                percorridas.push(Percorrida {
                    caminho,
                    acima: atual,
                    ocupada: false,
                    so_na_nuvem: sistema::so_na_nuvem(&dados),
                });
                continue;
            }
            if !dados.is_file() {
                continue; // soquetes, dispositivos etc.
            }
            if sistema::so_na_nuvem(&dados) {
                let motivo = t(
                    "is only in the cloud; not downloaded or compared",
                    "está só na nuvem; não foi baixado nem comparado",
                );
                resultado.avisos.push((caminho, motivo.into()));
                resultado.so_na_nuvem += 1;
                continue;
            }
            match Arquivo::ler(&caminho) {
                Ok(Some(arquivo)) => arquivos.push(arquivo),
                Ok(None) => continue,
                Err(erro) => {
                    resultado.avisos.push((caminho, Erro::from(erro).to_string()));
                    continue;
                }
            }
            resultado.total += 1;
            if resultado.total % 200 == 0 {
                progresso(Progresso::Listando { arquivos: resultado.total });
            }
        }
    }
    if opcoes.pastas_vazias {
        resultado.pastas_vazias = vazias(percorridas, &mut resultado.avisos);
    }
    Ok(arquivos)
}

/// Fica só com os itens cuja chave aparece mais de uma vez.
fn repetidos<T, C: Hash + Eq>(itens: impl IntoIterator<Item = T>, chave: impl Fn(&T) -> C) -> Vec<T> {
    let mut grupos: HashMap<C, Vec<T>> = HashMap::new();
    for item in itens {
        grupos.entry(chave(&item)).or_default().push(item);
    }
    grupos.into_values().filter(|g| g.len() > 1).flatten().collect()
}

/// Aplica `funcao` a cada item com até 4 threads e devolve na mesma ordem.
fn em_paralelo<T: Sync, R: Send>(itens: &[T], funcao: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(4);
    let proximo = AtomicUsize::new(0);
    let prontos = Mutex::new(Vec::with_capacity(itens.len()));
    std::thread::scope(|escopo| {
        for _ in 0..threads {
            escopo.spawn(|| loop {
                let i = proximo.fetch_add(1, Ordering::Relaxed);
                let Some(item) = itens.get(i) else { break };
                let r = funcao(item);
                prontos.lock().unwrap().push((i, r));
            });
        }
    });
    let mut prontos = prontos.into_inner().unwrap();
    prontos.sort_by_key(|(i, _)| *i);
    prontos.into_iter().map(|(_, r)| r).collect()
}

/// SHA-256 do arquivo, inteiro ou até `limite` bytes. `ao_ler` recebe quantos
/// bytes acabaram de ser lidos.
fn sha256(
    arquivo: &Arquivo,
    limite: u64,
    cancelar: &AtomicBool,
    ao_ler: &(dyn Fn(u64) + Sync),
) -> Result<[u8; 32], Erro> {
    let mut falta = arquivo.tamanho.min(limite);
    let mut memoria = vec![0; falta.min(BLOCO as u64) as usize];
    let mut aberto = File::open(&arquivo.caminho)?;
    let mut resumo = Sha256::new();
    while falta > 0 {
        if cancelar.load(Ordering::Relaxed) {
            return Err(Erro::Cancelado);
        }
        let quanto = falta.min(memoria.len() as u64) as usize;
        let lidos = match aberto.read(&mut memoria[..quanto]) {
            Ok(0) => return Err(mudou()), // acabou antes da hora
            Ok(n) => n,
            Err(erro) if erro.kind() == io::ErrorKind::Interrupted => continue,
            Err(erro) => return Err(erro.into()),
        };
        resumo.update(&memoria[..lidos]);
        falta -= lidos as u64;
        ao_ler(lidos as u64);
    }
    // Se alguém gravou no arquivo enquanto ele era lido, o resumo não vale.
    if !arquivo.sem_mudanca()? {
        return Err(mudou());
    }
    Ok(resumo.finalize().into())
}

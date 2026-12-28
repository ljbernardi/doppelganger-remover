//! Miniaturas de imagens, lidas em outras threads para a tela não travar.
//!
//! Funciona em rodadas. A cada desenho, a tela chama [`Miniaturas::obter`] para
//! as imagens visíveis. As que faltam formam a lista de pedidos, trocada por
//! inteiro na rodada seguinte: ao rolar uma pasta com milhares de fotos, o que
//! já saiu da tela deixa de ser lido.

use std::collections::HashMap;
use std::io::{self, BufReader, Seek, SeekFrom};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Condvar, Mutex};

use crate::falha::THREAD_DE_MINIATURA;

use image::{DynamicImage, ImageDecoder, ImageReader, Limits};

/// Maior lado da miniatura guardada, em pixels. A lista mostra menor; este
/// tamanho é o da prévia ampliada.
pub const LADO: u32 = 320;
/// Quantas miniaturas ficam na memória (no máximo uns 400 KB cada).
const GUARDADAS: usize = 200;

const EXTENSOES: [&str; 10] =
    ["jpg", "jpeg", "jfif", "png", "gif", "webp", "bmp", "tif", "tiff", "ico"];

/// O nome indica um formato de imagem que sabemos ler?
pub fn eh_imagem(caminho: &Path) -> bool {
    let extensao = caminho.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    EXTENSOES.contains(&extensao.as_str())
}

/// Imagem já reduzida: 4 bytes por pixel (vermelho, verde, azul, opacidade).
pub struct Imagem {
    pub largura: usize,
    pub altura: usize,
    pub rgba: Vec<u8>,
}

/// O que há para mostrar de uma imagem. `T` é o formato que cada tela usa.
pub enum Previa<'a, T> {
    Pronta(&'a T),
    Carregando,
    /// Arquivo corrompido, grande demais ou de formato desconhecido.
    Falhou,
}

struct Guardada<T> {
    /// None: não foi possível ler.
    previa: Option<T>,
    ultima_rodada: u64,
}

#[derive(Default)]
struct Pedidos {
    /// O último é o próximo a ser lido.
    lista: Vec<PathBuf>,
    encerrar: bool,
}

pub struct Miniaturas<T> {
    guardadas: HashMap<PathBuf, Guardada<T>>,
    /// O que a tela pediu nesta rodada e ainda não chegou.
    faltam: Vec<PathBuf>,
    rodada: u64,
    pedidos: Arc<(Mutex<Pedidos>, Condvar)>,
    chegada: Receiver<(PathBuf, Option<Imagem>)>,
}

impl<T> Miniaturas<T> {
    /// `avisar` é chamada quando uma miniatura fica pronta.
    pub fn novas(avisar: impl Fn() + Clone + Send + 'static) -> Miniaturas<T> {
        let pedidos = Arc::new((Mutex::new(Pedidos::default()), Condvar::new()));
        let (envio, chegada) = channel();
        for _ in 0..2 {
            let (pedidos, envio, avisar) = (pedidos.clone(), envio.clone(), avisar.clone());
            let thread = std::thread::Builder::new().name(THREAD_DE_MINIATURA.into());
            // Sem memória para a thread, a lista só fica sem miniaturas.
            let _ = thread.spawn(move || {
                while let Some(caminho) = proximo(&pedidos) {
                    let imagem = carregar(&caminho);
                    if envio.send((caminho, imagem)).is_err() {
                        break;
                    }
                    avisar();
                }
            });
        }
        Miniaturas { guardadas: HashMap::new(), faltam: Vec::new(), rodada: 0, pedidos, chegada }
    }

    /// Começa uma rodada: recolhe o que ficou pronto, publica os pedidos da
    /// rodada anterior e descarta as miniaturas menos usadas.
    pub fn virar_rodada(&mut self, converter: impl Fn(Imagem) -> T) {
        while let Ok((caminho, imagem)) = self.chegada.try_recv() {
            let previa = imagem.map(&converter);
            self.guardadas.insert(caminho, Guardada { previa, ultima_rodada: self.rodada });
        }
        let mut faltam = std::mem::take(&mut self.faltam);
        faltam.retain(|caminho| !self.guardadas.contains_key(caminho));
        faltam.reverse(); // a de cima da tela sai primeiro
        let (pedidos, sino) = &*self.pedidos;
        pedidos.lock().unwrap().lista = faltam;
        sino.notify_all();

        if self.guardadas.len() > GUARDADAS {
            let mut rodadas: Vec<u64> = self.guardadas.values().map(|g| g.ultima_rodada).collect();
            rodadas.sort_unstable_by(|a, b| b.cmp(a));
            // Metade sai de uma vez, para não repetir isto a cada desenho. As
            // da rodada atual sempre ficam.
            let corte = rodadas[GUARDADAS / 2].min(self.rodada);
            self.guardadas.retain(|_, g| g.ultima_rodada >= corte);
        }
        self.rodada += 1;
    }

    pub fn obter(&mut self, caminho: &Path) -> Previa<'_, T> {
        match self.guardadas.get_mut(caminho) {
            Some(guardada) => {
                guardada.ultima_rodada = self.rodada;
                guardada.previa.as_ref().map_or(Previa::Falhou, Previa::Pronta)
            }
            None => {
                if !self.faltam.iter().any(|f| f == caminho) {
                    self.faltam.push(caminho.to_path_buf());
                }
                Previa::Carregando
            }
        }
    }

    /// Ainda há imagem pedida nesta rodada que não chegou?
    pub fn carregando(&self) -> bool {
        !self.faltam.is_empty()
    }
}

impl<T> Drop for Miniaturas<T> {
    fn drop(&mut self) {
        self.pedidos.0.lock().unwrap().encerrar = true;
        self.pedidos.1.notify_all();
    }
}

/// Espera o próximo pedido. None: hora de encerrar.
fn proximo(pedidos: &(Mutex<Pedidos>, Condvar)) -> Option<PathBuf> {
    let mut atual = pedidos.0.lock().unwrap();
    loop {
        if atual.encerrar {
            return None;
        }
        if let Some(caminho) = atual.lista.pop() {
            return Some(caminho);
        }
        atual = pedidos.1.wait(atual).unwrap();
    }
}

/// Lê e reduz uma imagem. Qualquer problema vira None.
pub fn carregar(caminho: &Path) -> Option<Imagem> {
    // Um arquivo malformado pode provocar um pânico dentro do decodificador.
    // Aqui ele para nesta imagem em vez de derrubar a thread.
    catch_unwind(AssertUnwindSafe(|| ler(caminho).ok())).ok().flatten()
}

fn ler(caminho: &Path) -> image::ImageResult<Imagem> {
    let mut arquivo = std::fs::File::open(caminho)?;
    if !arquivo.metadata()?.is_file() {
        return Err(io::Error::other("não é um arquivo comum").into());
    }
    arquivo.seek(SeekFrom::Start(0))?;
    // O formato vem do conteúdo, porque a extensão pode estar errada.
    let mut leitor = ImageReader::new(BufReader::new(arquivo)).with_guessed_format()?;
    // Um arquivo pequeno pode declarar uma imagem gigantesca para esgotar a
    // memória. Acima destes limites, fica sem miniatura.
    let mut limites = Limits::default();
    limites.max_image_width = Some(30_000);
    limites.max_image_height = Some(30_000);
    limites.max_alloc = Some(512 * 1024 * 1024);
    leitor.limits(limites);

    let mut decodificador = leitor.into_decoder()?;
    // Fotos de celular vêm "deitadas", com a rotação certa anotada no EXIF.
    let rotacao = decodificador.orientation();
    let mut imagem = DynamicImage::from_decoder(decodificador)?;
    if imagem.width() > LADO || imagem.height() > LADO {
        imagem = imagem.thumbnail(LADO, LADO);
    }
    if let Ok(rotacao) = rotacao {
        imagem.apply_orientation(rotacao);
    }
    let rgba = imagem.into_rgba8();
    Ok(Imagem {
        largura: rgba.width() as usize,
        altura: rgba.height() as usize,
        rgba: rgba.into_raw(),
    })
}

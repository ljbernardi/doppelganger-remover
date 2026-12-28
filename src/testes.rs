//! Testes do motor. Rode com `cargo test`.
//!
//! Usam só pastas temporárias e nunca tocam nos seus arquivos.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, SystemTime};

use tempfile::TempDir;

use crate::escolha::{escolher, mais_antigo, marcas_de_copia};
use crate::exclusao::{apagar, apagar_pasta, definitivo};
use crate::idioma::{self, Idioma};
use crate::motor::*;
use crate::{abertura, miniatura, texto};

static NAO: AtomicBool = AtomicBool::new(false);

struct Pasta(TempDir);

impl Pasta {
    fn nova() -> Pasta {
        // Prefixo sem ponto: a pasta não pode parecer oculta.
        Pasta(tempfile::Builder::new().prefix("dup").tempdir().unwrap())
    }

    fn criar(&self, nome: &str, conteudo: &[u8], segundos: u64) -> PathBuf {
        let caminho = self.0.path().join(nome);
        fs::create_dir_all(caminho.parent().unwrap()).unwrap();
        fs::write(&caminho, conteudo).unwrap();
        let quando = SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000 + segundos);
        fs::File::options().write(true).open(&caminho).unwrap().set_modified(quando).unwrap();
        caminho
    }

    fn procurar(&self, opcoes: Opcoes) -> Resultado {
        procurar(self.0.path(), opcoes, &NAO, &|_| {}).unwrap()
    }

    fn grupos(&self) -> Vec<Grupo> {
        self.procurar(Opcoes::default()).grupos
    }
}

fn nomes(grupo: &Grupo) -> Vec<String> {
    let mut nomes: Vec<String> = grupo.arquivos.iter().map(Arquivo::nome).collect();
    nomes.sort();
    nomes
}

// ------------------------------------------------------------------- busca

#[test]
fn acha_iguais_em_subpastas_com_nomes_diferentes() {
    let p = Pasta::nova();
    p.criar("a.txt", b"igual", 0);
    p.criar("sub/b.dat", b"igual", 0);
    p.criar("c.txt", b"outro", 0);
    let grupos = p.grupos();
    assert_eq!(grupos.len(), 1);
    assert_eq!(nomes(&grupos[0]), ["a.txt", "b.dat"]);
}

#[test]
fn diferenca_no_ultimo_byte_de_arquivo_grande() {
    let p = Pasta::nova();
    let mut dados: Vec<u8> = (0..9 * 1024 * 1024u32).map(|i| (i % 251) as u8).collect();
    p.criar("a.bin", &dados, 0);
    p.criar("c.bin", &dados, 0);
    *dados.last_mut().unwrap() ^= 1;
    p.criar("b.bin", &dados, 0);
    let grupos = p.grupos();
    assert_eq!(grupos.len(), 1);
    assert_eq!(nomes(&grupos[0]), ["a.bin", "c.bin"]);
}

#[test]
fn tamanhos_ao_redor_da_amostra() {
    let p = Pasta::nova();
    for n in [1, AMOSTRA - 1, AMOSTRA, AMOSTRA + 1] {
        p.criar(&format!("{n}/x"), &vec![b'z'; n as usize], 0);
        p.criar(&format!("{n}/y"), &vec![b'z'; n as usize], 0);
    }
    assert_eq!(p.grupos().len(), 4);
}

#[test]
fn metadado_embutido_diferente_nao_e_duplicado() {
    let p = Pasta::nova();
    p.criar("a.mp3", b"ID3 titulo A....som", 0);
    p.criar("b.mp3", b"ID3 titulo B....som", 0);
    assert!(p.grupos().is_empty());
}

#[test]
fn vazios_e_ocultos_so_quando_pedido() {
    let p = Pasta::nova();
    p.criar("v1", b"", 0);
    p.criar("v2", b"", 0);
    p.criar(".git/x", b"igual", 0);
    p.criar(".git/y", b"igual", 0);
    let padrao = p.procurar(Opcoes::default());
    assert_eq!((padrao.grupos.len(), padrao.ocultos_ignorados), (0, 1));
    assert_eq!(p.procurar(Opcoes { ocultos: true, vazios: true, ..Default::default() }).grupos.len(), 2);
}

#[test]
fn hardlink_nao_e_copia() {
    let p = Pasta::nova();
    let a = p.criar("a.txt", b"igual", 0);
    fs::hard_link(&a, p.0.path().join("b.txt")).unwrap();
    assert!(p.grupos().is_empty());
    p.criar("c.txt", b"igual", 0);
    assert_eq!(p.grupos()[0].arquivos.len(), 2);
}

#[cfg(unix)]
#[test]
fn link_simbolico_e_ignorado() {
    let p = Pasta::nova();
    let a = p.criar("p/a.txt", b"igual", 0);
    std::os::unix::fs::symlink(&a, p.0.path().join("b.txt")).unwrap();
    std::os::unix::fs::symlink(p.0.path(), p.0.path().join("p/volta")).unwrap();
    assert!(p.grupos().is_empty());
}

#[cfg(target_os = "linux")]
#[test]
fn nome_com_bytes_invalidos() {
    use std::os::unix::ffi::OsStrExt;
    let p = Pasta::nova();
    for nome in [&b"ma\xe7a"[..], b"ma\xe7a (1)"] {
        fs::write(p.0.path().join(std::ffi::OsStr::from_bytes(nome)), b"igual").unwrap();
    }
    let grupos = p.grupos();
    let [fica, sai] = &grupos[0].arquivos[..] else { panic!() };
    assert_eq!(fica.nome(), "ma\u{fffd}a");
    apagar(sai, std::slice::from_ref(fica), &NAO, definitivo).unwrap();
    assert!(!sai.caminho.exists() && fica.caminho.exists());
}

#[test]
fn cancelar_interrompe() {
    let p = Pasta::nova();
    p.criar("a", b"igual", 0);
    let r = procurar(p.0.path(), Opcoes::default(), &AtomicBool::new(true), &|_| {});
    assert!(matches!(r, Err(Erro::Cancelado)));
}

// ----------------------------------------------------------------- escolha

/// Arquivo só na memória, com a data em milissegundos.
fn ficha(caminho: &str, modificado: u64, criado: Option<u64>) -> Arquivo {
    let quando = |ms| SystemTime::UNIX_EPOCH + Duration::from_millis(ms);
    Arquivo {
        caminho: caminho.into(),
        tamanho: 1,
        modificado: quando(modificado),
        criado: criado.map(quando),
        id: (0, 0),
        links: 1,
    }
}

/// Nomes que ficam pelas duas regras: (original, mais antigo).
fn ficam(arquivos: &[Arquivo]) -> (String, String) {
    (arquivos[escolher(arquivos).0].nome(), arquivos[mais_antigo(arquivos)].nome())
}

fn par(a: &str, b: &str) -> (String, String) {
    (a.into(), b.into())
}

#[test]
fn reconhece_marcas_de_copia() {
    for nome in [
        "foto (1).jpg", "foto - Copia.jpg", "foto - Cópia (2).jpg", "foto - Copy.jpg",
        "foto_copy.jpg", "foto copy 2.jpg", "foto (cópia).jpg", "foto (outra cópia).jpg",
        "foto (3rd copy).jpg", "Cópia de foto.jpg", "Copy of foto.jpg", "foto - Co\u{301}pia.jpg",
        "pacote (1).tar.gz", "foto-copia.jpg", "FOTO - CÓPIA.JPG",
    ] {
        assert_eq!(marcas_de_copia(nome, &[]), 1, "{nome}");
    }
    assert_eq!(marcas_de_copia("foto - Copia (1) (2).jpg", &[]), 2);
}

#[test]
fn respeita_nomes_legitimos() {
    for nome in [
        "Filme (1999).mkv", "IMG_001.jpg", "capitulo 2.docx", "copia.txt", "copy.txt",
        "fotocopia.pdf", "photocopy.pdf", "(1).txt", ".bashrc", "relatorio-2024.pdf", "", ".",
    ] {
        assert_eq!(marcas_de_copia(nome, &[]), 0, "{nome}");
    }
}

#[test]
fn final_numerico_so_vale_com_o_original_no_grupo() {
    let grupo = |nomes: &[&str]| nomes.iter().map(|n| n.to_string()).collect::<Vec<_>>();
    assert_eq!(marcas_de_copia("foto_1.jpg", &grupo(&["foto_1.jpg", "foto_2.jpg"])), 0);
    assert_eq!(marcas_de_copia("foto_1.jpg", &grupo(&["Foto.JPG", "foto_1.jpg"])), 1);
    assert_eq!(marcas_de_copia("foto_1.jpg", &grupo(&["foto.png", "foto_1.jpg"])), 0);
}

#[test]
fn as_duas_regras_divergem_quando_a_copia_e_mais_antiga() {
    let grupo = [ficha("foto (1).jpg", 0, None), ficha("foto.jpg", 9_000_000, None)];
    assert_eq!(ficam(&grupo), par("foto.jpg", "foto (1).jpg"));
}

#[test]
fn data_decide_quando_o_nome_nao_decide() {
    let grupo = [ficha("a.jpg", 500_000, None), ficha("z.jpg", 0, None)];
    assert_eq!(ficam(&grupo), par("z.jpg", "z.jpg"));
    let copias = [ficha("f (1).jpg", 500_000, None), ficha("f (2).jpg", 0, None)];
    assert_eq!(ficam(&copias), par("f (2).jpg", "f (2).jpg"));
}

#[test]
fn criacao_desempata_modificacao_igual() {
    let grupo = [ficha("a.jpg", 0, Some(900)), ficha("z.jpg", 1500, Some(100))];
    assert_eq!(ficam(&grupo), par("z.jpg", "z.jpg"));
    // Sem a criação em todos, vale a modificação exata.
    let grupo = [ficha("a.jpg", 1000, None), ficha("z.jpg", 0, Some(100))];
    assert_eq!(ficam(&grupo), par("z.jpg", "z.jpg"));
}

#[test]
fn empate_de_data_e_decidido_pelo_nome() {
    let grupo = [ficha("f (10).jpg", 0, None), ficha("f (2).jpg", 0, None)];
    assert_eq!(ficam(&grupo), par("f (2).jpg", "f (2).jpg"));
    // Na regra do mais antigo, o empate favorece o nome original.
    let grupo = [ficha("a (1).jpg", 0, None), ficha("b.jpg", 0, None)];
    assert_eq!(ficam(&grupo), par("b.jpg", "b.jpg"));
}

// --------------------------------------------------------------- marcação

fn grupo_de_tres() -> Grupo {
    Grupo::novo(vec![
        ficha("a (1).txt", 0, None),
        ficha("a.txt", 90_000, None),
        ficha("a (2).txt", 50_000, None),
    ])
}

fn desmarcados(grupo: &Grupo) -> Vec<String> {
    let pares = grupo.arquivos.iter().zip(&grupo.marcados);
    pares.filter(|(_, m)| !**m).map(|(a, _)| a.nome()).collect()
}

#[test]
fn selecionar_todos_deixa_exatamente_um() {
    let mut grupo = grupo_de_tres();
    grupo.marcar_todos(Fica::Original);
    assert_eq!(desmarcados(&grupo), ["a.txt"]);
    grupo.marcar_todos(Fica::MaisAntigo);
    assert_eq!(desmarcados(&grupo), ["a (1).txt"]);
}

#[test]
fn nao_deixa_marcar_o_ultimo() {
    let mut grupo = grupo_de_tres();
    grupo.marcar_todos(Fica::Original);
    assert!(!grupo.alternar(0));
    assert_eq!(grupo.total_marcados(), 2);
    assert!(grupo.alternar(1));
    assert!(grupo.alternar(0));
    assert_eq!(grupo.marcados, [true, false, true]);
}

#[test]
fn retirar_o_sugerido_elege_outro_e_mantem_as_marcas() {
    let mut grupo = grupo_de_tres();
    grupo.marcar_todos(Fica::MaisAntigo);
    let segundo = grupo.arquivos.iter().position(|a| a.nome() == "a (2).txt").unwrap();
    grupo.retirar(&[0]); // "a (2).txt" falhou e continua marcado
    assert_eq!(grupo.arquivos.len(), 2);
    assert_eq!(desmarcados(&grupo), ["a (1).txt"]);
    assert_eq!(grupo.arquivos[grupo.mais_antigo].nome(), "a (1).txt");
    assert!(segundo > 0);
}

// ---------------------------------------------------------------- exclusão

/// Cria um par de iguais e devolve (fica, sai).
fn dois(p: &Pasta) -> (Arquivo, Arquivo) {
    p.criar("a.txt", b"igual", 0);
    p.criar("a (1).txt", b"igual", 0);
    let grupo = p.grupos().remove(0);
    (grupo.arquivos[0].clone(), grupo.arquivos[1].clone())
}

fn recusa(sai: &Arquivo, ficam: &[Arquivo]) {
    let nunca = |_: &Path| -> Result<(), Erro> { panic!("não podia chegar aqui") };
    assert!(matches!(apagar(sai, ficam, &NAO, nunca), Err(Erro::Falha(_))));
    assert!(fs::symlink_metadata(&sai.caminho).is_ok());
}

#[test]
fn apaga_so_o_marcado() {
    let p = Pasta::nova();
    let (fica, sai) = dois(&p);
    apagar(&sai, std::slice::from_ref(&fica), &NAO, definitivo).unwrap();
    assert!(!sai.caminho.exists() && fica.caminho.exists());
}

#[test]
fn recusa_se_o_marcado_mudou() {
    let p = Pasta::nova();
    let (fica, sai) = dois(&p);
    p.criar("a (1).txt", b"IGUAL", 60);
    recusa(&sai, &[fica]);
}

#[test]
fn recusa_se_o_que_fica_mudou_sem_mudar_tamanho_nem_data() {
    let p = Pasta::nova();
    let (fica, sai) = dois(&p);
    p.criar("a.txt", b"IGUAL", 0);
    recusa(&sai, &[fica]);
}

#[test]
fn recusa_se_o_que_fica_sumiu_ou_virou_link() {
    let p = Pasta::nova();
    let (fica, sai) = dois(&p);
    fs::remove_file(&fica.caminho).unwrap();
    recusa(&sai, std::slice::from_ref(&fica));
    fs::hard_link(&sai.caminho, &fica.caminho).unwrap();
    recusa(&sai, &[fica]);
}

#[test]
fn recusa_sem_ninguem_para_ficar() {
    let p = Pasta::nova();
    let (_, sai) = dois(&p);
    recusa(&sai, &[]);
    recusa(&sai, std::slice::from_ref(&sai));
}

#[test]
fn falha_ao_remover_vira_erro() {
    let p = Pasta::nova();
    let (fica, sai) = dois(&p);
    // Uma remoção que diz que deu certo mas não removeu.
    let r = apagar(&sai, &[fica], &NAO, |_| Ok(()));
    assert!(matches!(r, Err(Erro::Falha(_))));
}

#[test]
fn reconhece_pasta_do_onedrive() {
    use crate::exclusao::sincronizado;
    assert!(sincronizado(Path::new("/d/OneDrive/Imagens/a.jpg")));
    assert!(sincronizado(Path::new("/c/OneDrive - Empresa/a.jpg")));
    assert!(!sincronizado(Path::new("/c/Imagens/a.jpg")));
}

// ------------------------------------------------- miniaturas e abertura

#[test]
fn miniatura_reduz_e_reconhece_pelo_conteudo() {
    let p = Pasta::nova();
    let caminho = p.0.path().join("foto.jpg"); // PNG com extensão errada
    let foto = image::RgbaImage::from_pixel(1000, 500, image::Rgba([200, 30, 30, 255]));
    foto.save_with_format(&caminho, image::ImageFormat::Png).unwrap();
    let pequena = miniatura::carregar(&caminho).unwrap();
    assert_eq!((pequena.largura, pequena.altura), (320, 160));
    assert_eq!(pequena.rgba.len(), 320 * 160 * 4);
    assert_eq!(&pequena.rgba[..4], [200, 30, 30, 255]);
}

#[test]
fn imagem_ruim_so_fica_sem_miniatura() {
    let p = Pasta::nova();
    assert!(miniatura::carregar(&p.criar("texto.jpg", b"nada de imagem", 0)).is_none());
    assert!(miniatura::carregar(&p.criar("vazia.png", b"", 0)).is_none());
    assert!(miniatura::carregar(p.0.path()).is_none());
    // Cortada no meio.
    let inteira = p.0.path().join("inteira.png");
    image::RgbaImage::new(400, 400).save(&inteira).unwrap();
    let dados = fs::read(&inteira).unwrap();
    let cortada = p.criar("cortada.png", &dados[..dados.len() / 2], 0);
    assert!(miniatura::carregar(&cortada).is_none());
    // 77 bytes que declaram uma imagem de 60000 x 60000.
    let mut bomba = b"BM".to_vec();
    bomba.extend(77u32.to_le_bytes());
    bomba.extend([0; 4]);
    bomba.extend(54u32.to_le_bytes());
    bomba.extend(40u32.to_le_bytes());
    bomba.extend(60_000u32.to_le_bytes());
    bomba.extend(60_000u32.to_le_bytes());
    bomba.extend([1, 0, 24, 0]);
    bomba.extend([0; 47]);
    assert!(miniatura::carregar(&p.criar("bomba.bmp", &bomba, 0)).is_none());
}

#[test]
fn programas_pedem_confirmacao_antes_de_abrir() {
    for nome in ["a.exe", "foto.jpg.exe", "a.BAT", "a.ps1", "a.lnk", "a.desktop", "a.sh", "a.docm", "a", "a.exe "] {
        assert!(abertura::pode_executar(Path::new(nome)), "{nome}");
    }
    for nome in ["a.jpg", "A.PDF", "a.docx", "a.mp4", "a.tar.gz"] {
        assert!(!abertura::pode_executar(Path::new(nome)), "{nome}");
    }
    // U+202E inverteria o texto na tela: "fotogpj.exe" viraria "fotoexe.jpg".
    let texto = abertura::pergunta(Path::new("foto\u{202e}gpj.exe"));
    assert!(!texto.contains('\u{202e}') && texto.contains("is a .exe file"));
}

// ----------------------------------------------------------- pastas vazias

const COM_PASTAS: Opcoes = Opcoes { ocultos: false, vazios: false, pastas_vazias: true };

/// Nome e número de subpastas de cada pasta vazia encontrada.
fn vazias(p: &Pasta, opcoes: Opcoes) -> Vec<(String, usize)> {
    p.procurar(opcoes).pastas_vazias.iter().map(|v| (v.nome(), v.subpastas)).collect()
}

#[test]
fn pastas_vazias_aparecem_pelo_nivel_mais_alto() {
    let p = Pasta::nova();
    p.criar("cheia/foto.jpg", b"x", 0);
    for pasta in ["vazia", "cheia/dentro", "a/b/c", "a/d", "acento é/ção"] {
        fs::create_dir_all(p.0.path().join(pasta)).unwrap();
    }
    assert!(vazias(&p, Opcoes::default()).is_empty());
    let esperado = [("a", 3), ("acento é", 1), ("dentro", 0), ("vazia", 0)];
    assert_eq!(vazias(&p, COM_PASTAS), esperado.map(|(n, s)| (n.to_string(), s)));
}

#[test]
fn a_pasta_escolhida_nunca_entra() {
    let p = Pasta::nova();
    assert!(vazias(&p, COM_PASTAS).is_empty());
    fs::create_dir_all(p.0.path().join("a/b")).unwrap();
    assert_eq!(vazias(&p, COM_PASTAS), [("a".to_string(), 1)]);
}

#[test]
fn pasta_com_algo_ignorado_nao_esta_vazia() {
    let p = Pasta::nova();
    p.criar("oculto/.config", b"x", 0);
    p.criar("fundo/sub/.config", b"x", 0);
    p.criar("zero/nada.txt", b"", 0);
    fs::create_dir_all(p.0.path().join("pasta oculta/.git")).unwrap();
    #[cfg(unix)]
    {
        fs::create_dir(p.0.path().join("link")).unwrap();
        std::os::unix::fs::symlink(p.0.path(), p.0.path().join("link/atalho")).unwrap();
        fs::create_dir(p.0.path().join("quebrado")).unwrap();
        std::os::unix::fs::symlink("/nao/existe", p.0.path().join("quebrado/atalho")).unwrap();
    }
    assert!(vazias(&p, COM_PASTAS).is_empty());
    // Com os ocultos na busca, a pasta oculta passa a contar como pasta.
    let todas = vazias(&p, Opcoes { ocultos: true, ..COM_PASTAS });
    assert_eq!(todas, [("pasta oculta".to_string(), 1)]);
}

#[test]
fn remove_pasta_vazia_com_as_de_dentro() {
    let p = Pasta::nova();
    fs::create_dir_all(p.0.path().join("a/b/c")).unwrap();
    fs::create_dir_all(p.0.path().join("a/d")).unwrap();
    let vazia = p.procurar(COM_PASTAS).pastas_vazias.remove(0);
    apagar_pasta(&vazia, false).unwrap();
    assert_eq!(fs::read_dir(p.0.path()).unwrap().count(), 0);
}

#[test]
fn nao_remove_pasta_que_deixou_de_estar_vazia() {
    for lixeira in [false, true] {
        let p = Pasta::nova();
        fs::create_dir_all(p.0.path().join("a/b/c")).unwrap();
        fs::create_dir_all(p.0.path().join("a/d")).unwrap();
        let vazia = p.procurar(COM_PASTAS).pastas_vazias.remove(0);
        let novo = p.criar("a/b/c/.novo", b"importante", 0);
        let erro = apagar_pasta(&vazia, lixeira).unwrap_err().to_string();
        assert!(erro.contains("no longer empty"), "{erro}");
        assert!(novo.exists() && p.0.path().join("a/d").exists());
    }
}

#[test]
fn nao_remove_pasta_trocada_por_outra() {
    let p = Pasta::nova();
    let (a, outra) = (p.0.path().join("a"), p.0.path().join("outra"));
    fs::create_dir(&a).unwrap();
    let vazia = p.procurar(COM_PASTAS).pastas_vazias.remove(0);
    fs::create_dir(&outra).unwrap();
    fs::rename(&a, p.0.path().join("antiga")).unwrap();
    fs::rename(&outra, &a).unwrap();
    assert!(apagar_pasta(&vazia, false).is_err());
    assert!(a.exists());
    // Um arquivo no lugar da pasta também não.
    fs::remove_dir(&a).unwrap();
    fs::write(&a, "x").unwrap();
    assert!(apagar_pasta(&vazia, false).is_err());
    assert!(a.exists());
}

#[cfg(windows)]
#[test]
#[allow(clippy::permissions_set_readonly_false)]
fn remove_pasta_somente_leitura_no_windows() {
    let p = Pasta::nova();
    let a = p.0.path().join("a");
    fs::create_dir(&a).unwrap();
    let mut permissoes = fs::metadata(&a).unwrap().permissions();
    permissoes.set_readonly(true);
    fs::set_permissions(&a, permissoes).unwrap();
    let vazia = p.procurar(COM_PASTAS).pastas_vazias.remove(0);
    apagar_pasta(&vazia, false).unwrap();
    assert!(!a.exists());
}

// ------------------------------------------------------------------- texto

#[test]
fn formatos_de_cada_idioma() {
    assert_eq!(texto::tamanho(5_300_000), "5.1 MB");
    assert_eq!(texto::milhar(1_234_567), "1,234,567");
    let hora = Some(SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000));
    assert!(texto::data(hora).starts_with("2020-09-1"));

    idioma::usar(Idioma::Portugues);
    assert!(texto::data(hora).contains("/09/2020 "));
    assert_eq!(texto::tamanho(1023), "1023 B");
    assert_eq!(texto::tamanho(5_300_000), "5,1 MB");
    assert_eq!(texto::milhar(1_234_567), "1.234.567");
    assert_eq!(texto::contar(1, "arquivo", "arquivos"), "1 arquivo");
}

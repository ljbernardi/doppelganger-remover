//! Testes da tela de terminal: desenha na memória e simula teclas e mouse.

use std::fs;

use ratatui::backend::TestBackend;
use ratatui::Terminal;

use super::*;
use crate::idioma::{self, Idioma};

struct Prova {
    tela: Tela,
    terminal: Terminal<TestBackend>,
    pasta: tempfile::TempDir,
}

impl Prova {
    /// Dois grupos: "a" (3 arquivos) e "b" (2 arquivos), com a cópia mais antiga.
    fn nova(largura: u16, altura: u16) -> Prova {
        let pasta = tempfile::Builder::new().prefix("dup").tempdir().unwrap();
        for (nome, conteudo, segundos) in [
            ("a.txt", "aaaa", 900),
            ("a (1).txt", "aaaa", 100),
            ("a (2).txt", "aaaa", 500),
            ("b.txt", "bb", 900),
            ("b (1).txt", "bb", 100),
        ] {
            let caminho = pasta.path().join(nome);
            fs::write(&caminho, conteudo).unwrap();
            let quando = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000 + segundos);
            fs::File::options().write(true).open(caminho).unwrap().set_modified(quando).unwrap();
        }
        let mut prova = Prova {
            tela: Tela::nova(Some(pasta.path().to_path_buf()), Configuracoes::default()),
            terminal: Terminal::new(TestBackend::new(largura, altura)).unwrap(),
            pasta,
        };
        prova.esperar();
        prova
    }

    fn esperar(&mut self) {
        while self.tela.sessao.ocupada() {
            self.tela.sessao.atualizar();
            std::thread::sleep(Duration::from_millis(5));
        }
        self.desenhar();
    }

    fn desenhar(&mut self) -> String {
        self.terminal.draw(|q| self.tela.desenhar(q)).unwrap();
        let tela = self.terminal.backend().buffer();
        let largura = usize::from(tela.area.width);
        tela.content()
            .chunks(largura)
            .map(|linha| linha.iter().map(|c| c.symbol()).collect::<String>() + "\n")
            .collect()
    }

    fn tecla(&mut self, codigo: KeyCode) {
        self.tela.teclar(KeyEvent::new(codigo, KeyModifiers::NONE));
        self.esperar();
    }

    /// Clica no primeiro lugar em que o texto aparece.
    fn clicar(&mut self, texto: &str) {
        let desenho = self.desenhar();
        let achado = desenho.lines().enumerate().find_map(|(y, linha)| {
            linha.find(texto).map(|byte| (linha[..byte].chars().count(), y))
        });
        let (x, y) = achado.unwrap_or_else(|| panic!("{texto:?} não está em:\n{desenho}"));
        self.tela.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: x as u16,
            row: y as u16,
            modifiers: KeyModifiers::NONE,
        });
        self.esperar();
    }

    /// Nomes desmarcados de cada grupo.
    fn ficam(&self) -> Vec<Vec<String>> {
        self.tela
            .sessao
            .grupos
            .iter()
            .map(|g| {
                let pares = g.arquivos.iter().zip(&g.marcados);
                pares.filter(|(_, m)| !**m).map(|(a, _)| a.nome()).collect()
            })
            .collect()
    }

    fn no_disco(&self) -> Vec<String> {
        let mut nomes: Vec<String> = fs::read_dir(self.pasta.path())
            .unwrap()
            .map(|i| i.unwrap().file_name().into_string().unwrap())
            .collect();
        nomes.sort();
        nomes
    }
}

#[test]
fn selecionar_todos_vale_para_todos_os_grupos_mesmo_fora_da_tela() {
    let mut p = Prova::nova(80, 10); // só cabem 4 linhas da lista
    p.tecla(KeyCode::F(3));
    assert_eq!(p.ficam(), [["a (1).txt"], ["b (1).txt"]]);
    p.tecla(KeyCode::F(4));
    assert_eq!(p.ficam(), [["a.txt"], ["b.txt"]]);
    p.tecla(KeyCode::F(6));
    assert_eq!(p.tela.sessao.marcados().0, 0);
}

#[test]
fn rodape_cabe_em_80_colunas_e_responde_ao_mouse() {
    let mut p = Prova::nova(80, 24);
    assert!(p.desenhar().contains("F10Quit"));
    p.clicar("Keep oldest");
    assert_eq!(p.ficam(), [["a (1).txt"], ["b (1).txt"]]);
    let mut p = Prova::nova(120, 24);
    p.clicar("All but original");
    assert_eq!(p.ficam(), [["a.txt"], ["b.txt"]]);
}

#[test]
fn clique_na_caixa_marca_e_o_ultimo_nao_pode() {
    let mut p = Prova::nova(80, 24);
    p.clicar("[ ] b (1).txt");
    assert_eq!(p.ficam()[1], ["b.txt"]);
    p.clicar("[ ] b.txt");
    assert_eq!(p.ficam()[1], ["b.txt"]);
    assert!(p.desenhar().contains("must stay"));
    p.clicar("[x] b (1).txt");
    assert_eq!(p.ficam()[1].len(), 2);
}

#[test]
fn clique_fecha_o_grupo() {
    let mut p = Prova::nova(80, 24);
    p.clicar("- [ ] 3 identical");
    assert!(!p.desenhar().contains("a.txt"));
    p.tecla(KeyCode::Enter);
    assert!(p.desenhar().contains("a.txt"));
}

#[test]
fn apagar_pede_confirmacao_e_nao_e_o_padrao() {
    let mut p = Prova::nova(80, 24);
    p.tela.sessao.lixeira = false;
    p.tecla(KeyCode::F(3));
    p.tecla(KeyCode::F(9));
    assert!(p.desenhar().contains("PERMANENTLY"));
    p.tecla(KeyCode::Enter); // "Não" vem destacado
    assert_eq!(p.no_disco().len(), 5);

    p.clicar("F9");
    // Com a pergunta aberta, os botões de trás não respondem.
    p.clicar("F10");
    assert!(!p.tela.sair);
    p.clicar("Yes");
    assert_eq!(p.no_disco(), ["a (1).txt", "b (1).txt"]);
    assert!(p.desenhar().contains("3 files deleted"));
}

#[test]
fn seletor_de_pasta() {
    let mut p = Prova::nova(80, 24);
    fs::create_dir(p.pasta.path().join("Subpasta")).unwrap();
    p.tecla(KeyCode::F(2));
    p.clicar("Subpasta/");
    p.clicar("F5 Search here");
    assert!(p.tela.sessao.pasta.ends_with("Subpasta"));
    assert!(p.desenhar().contains("No duplicates"));
}

#[test]
fn todas_as_telas_cabem_em_qualquer_tamanho() {
    // Nenhum desenho pode sair da tela, o que derrubaria o programa.
    for (largura, altura) in [(1, 1), (40, 10), (41, 11), (60, 12), (80, 24), (95, 30), (200, 60)] {
        let mut p = Prova::nova(largura, altura);
        fs::create_dir(p.pasta.path().join("vazia")).unwrap();
        p.tela.sessao.opcoes.pastas_vazias = true;
        p.tecla(KeyCode::F(5));
        p.tela.sessao.avisos.push(("/x/y".into(), "motivo".into()));
        for codigo in [KeyCode::F(1), KeyCode::F(2), KeyCode::Char('a'), KeyCode::Char('c')] {
            p.tecla(codigo);
            p.tela.dialogo = None;
        }
        p.tecla(KeyCode::F(3));
        p.tecla(KeyCode::F(9));
        p.tecla(KeyCode::Esc);
        p.tela.rolar(3);
        p.tela.rolar(-3);
        p.tecla(KeyCode::End);
        p.tecla(KeyCode::Home);
    }
}

#[test]
fn abrir_programa_pergunta_antes() {
    let mut p = Prova::nova(80, 24);
    for nome in ["prog.exe", "prog (1).exe"] {
        fs::write(p.pasta.path().join(nome), "MZ programa").unwrap();
    }
    p.tecla(KeyCode::F(5));
    p.clicar("[open]"); // o maior grupo vem primeiro
    assert!(p.desenhar().contains("RUN IT"));
    p.tecla(KeyCode::Enter); // "Não" vem destacado
    assert!(p.tela.sessao.pergunta.is_none());
}

#[test]
fn pastas_vazias_so_aparecem_se_pedidas() {
    let mut p = Prova::nova(80, 24);
    fs::create_dir_all(p.pasta.path().join("velha/sub")).unwrap();
    fs::create_dir(p.pasta.path().join("nova")).unwrap();
    p.tela.sessao.lixeira = false;
    p.tecla(KeyCode::F(5));
    assert!(!p.desenhar().contains("empty"));
    assert!(!p.desenhar().contains("F7"));
    p.tecla(KeyCode::F(7));
    assert!(p.desenhar().contains("search again"));

    p.clicar("[ ] Folders (e)");
    assert!(!p.desenhar().contains("F7"), "só vale depois de procurar");
    p.tecla(KeyCode::F(5));
    let desenho = p.desenhar();
    assert!(desenho.contains("- [ ] 2 empty folders") && desenho.contains("F10Quit"), "{desenho}");

    // Selecionar todos os duplicados não mexe nas pastas, e vice-versa.
    p.tecla(KeyCode::F(3));
    assert_eq!((p.tela.sessao.marcados().0, p.tela.sessao.pastas_marcadas()), (3, 0));
    p.tecla(KeyCode::F(6));
    p.clicar("F7");
    assert_eq!((p.tela.sessao.marcados().0, p.tela.sessao.pastas_marcadas()), (0, 2));

    p.clicar("[x] nova/");
    assert!(p.desenhar().contains("[-] 2 empty folders"));
    p.clicar("- [-]");
    assert!(!p.desenhar().contains("velha/"));
    p.tecla(KeyCode::Enter);
    p.tecla(KeyCode::F(9));
    assert!(p.desenhar().contains("delete 1 empty folder?"));
    p.clicar("Yes");
    assert!(p.desenhar().contains("1 folder removed."));
    assert_eq!(p.no_disco().len(), 6); // cinco arquivos e "nova"
}

#[test]
fn a_ajuda_cabe_em_24_linhas_nos_dois_idiomas() {
    for (idioma, fim) in [(Idioma::Ingles, "scrolls the list."), (Idioma::Portugues, "rola a lista.")] {
        idioma::usar(idioma);
        let mut p = Prova::nova(80, 24);
        p.tecla(KeyCode::F(1));
        let desenho = p.desenhar();
        assert!(desenho.contains(fim), "{desenho}");
    }
}

#[test]
fn em_portugues_o_topo_e_o_rodape_tambem_cabem_em_80_colunas() {
    idioma::usar(Idioma::Portugues);
    let mut p = Prova::nova(80, 24);
    p.tela.sessao.opcoes.pastas_vazias = true;
    p.tela.sessao.avisos.push(("/x".into(), "motivo".into()));
    assert!(p.desenhar().contains("Avisos (1)"));
    p.tecla(KeyCode::F(5));
    assert!(p.desenhar().contains("F10Sair"));
    p.tecla(KeyCode::F(3));
    p.tecla(KeyCode::F(9));
    assert!(p.desenhar().contains("Mandar 3 arquivos"));
    p.tecla(KeyCode::Char('y')); // em português a tecla é S
    assert!(p.tela.sessao.pergunta.is_some());
}

#[test]
fn configuracoes_trocam_o_idioma_na_hora() {
    let mut p = Prova::nova(80, 24);
    p.clicar("Settings (c)");
    assert!(p.desenhar().contains("< English >"));
    p.tecla(KeyCode::Right);
    let desenho = p.desenhar();
    assert!(desenho.contains("< Português (Brasil) >") && desenho.contains("Tema da janela"));
    assert!(desenho.contains("arquivos iguais") && desenho.contains("Lucas José Bernardi"));
    p.clicar("Tema da janela");
    assert_eq!(p.tela.sessao.config.tema, crate::tema::Tema::Claro);
    p.tecla(KeyCode::Up);
    p.tecla(KeyCode::Left);
    p.clicar("[ Close ]");
    assert!(p.tela.dialogo.is_none() && p.desenhar().contains("identical files"));
}

#[test]
fn mostra_a_imagem_selecionada() {
    let mut p = Prova::nova(140, 30);
    let foto = image::RgbaImage::from_pixel(64, 64, image::Rgba([10, 200, 30, 255]));
    for nome in ["foto.png", "foto (1).png"] {
        foto.save(p.pasta.path().join(nome)).unwrap();
    }
    p.tecla(KeyCode::F(5));
    let verde = |p: &Prova| {
        let tela = p.terminal.backend().buffer();
        tela.content().iter().filter(|c| c.fg == Color::Rgb(10, 200, 30)).count()
    };
    for _ in 0..200 {
        p.tela.miniaturas.virar_rodada(|imagem| imagem);
        p.desenhar();
        if verde(&p) > 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(verde(&p), 34 * 17); // o painel lateral
    p.tecla(KeyCode::Char('v'));
    assert!(verde(&p) >= 64 * 28 / 2);
    p.tecla(KeyCode::Esc);
    p.tecla(KeyCode::End); // outro grupo, que não é imagem
    p.tecla(KeyCode::Char('v'));
    assert!(p.desenhar().contains("is not an image"));
}

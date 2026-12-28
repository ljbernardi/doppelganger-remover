//! Tela de terminal (--cli), no estilo do htop, desenhada com ratatui.
//!
//! Cada desenho anota em `alvos` onde ficou cada coisa clicável. Um clique só
//! procura a posição nessa lista, e teclas e cliques acabam no mesmo lugar:
//! [`Tela::executar`].

use std::path::{Path, PathBuf};
use std::time::Duration;

use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEvent, KeyEventKind,
    KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::SetTitle;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Text};
use ratatui::widgets::{Block, Clear, Paragraph, Widget, Wrap};
use ratatui::{DefaultTerminal, Frame};

use crate::config::{Ajuste, Configuracoes};
use crate::console;
use crate::idioma::{t, tf, BIN};
use crate::miniatura::{Imagem, Miniaturas, Previa};
use crate::motor::Fica;
use crate::sessao::{Linha, Marca, Sessao};
use crate::texto::{data, tamanho};

// Cores do htop: cabeçalho verde, seleção e rodapé em ciano.
const CABECALHO: Style = Style::new().fg(Color::Black).bg(Color::Green);
const SELECAO: Style = Style::new().fg(Color::Black).bg(Color::Cyan);
const TECLA: Style = Style::new().fg(Color::White).bg(Color::Black);
const GRUPO: Style = Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD);
const MARCADO: Style = Style::new().fg(Color::LightRed);
const MANTER: Style = Style::new().fg(Color::LightGreen);
const LINK: Style = Style::new().fg(Color::LightCyan).add_modifier(Modifier::UNDERLINED);
const FRACO: Style = Style::new().fg(Color::DarkGray);
const NORMAL: Style = Style::new();

const AJUDA_EN: &str = "\
Arrows, PgUp, PgDn, Home, End  move in the list
Space                          select or clear
Enter                          expand or collapse the group
o                              open the file or folder
v                              view the image

F3  t     select all except the oldest in each group
F4  g     select all except the original in each group
F7  m     select all empty folders, if they were searched for
F6  n     clear all            F8  l     use the recycle bin or not
F9  Del   delete the selected

F2  p     choose the folder    F5  r     search
h         include hidden       z         include empty files
e         find empty folders   a         see the warnings
c         settings (language)
Esc       cancel the work      F10 q     quit

Mouse: click the box [ ] to select, + or - to expand and collapse
the group, [open] and the buttons. The wheel scrolls the list.";

const AJUDA_PT: &str = "\
Setas, PgUp, PgDn, Home, End   andar na lista
Espaço                         marcar ou desmarcar
Enter                          abrir ou fechar o grupo
o                              abrir o arquivo ou a pasta
v                              ver a imagem

F3  t     selecionar todos, menos o mais antigo de cada grupo
F4  g     selecionar todos, menos o original de cada grupo
F7  m     marcar todas as pastas vazias, se foram procuradas
F6  n     desmarcar todos      F8  l     usar a Lixeira ou não
F9  Del   apagar os marcados

F2  p     escolher a pasta     F5  r     procurar
h         incluir ocultos      z         incluir arquivos vazios
e         buscar pastas vazias a         ver avisos
c         configurações (idioma)
Esc       cancelar o trabalho  F10 q     sair

Mouse: clique na caixa [ ] para marcar, no + ou - para abrir e
fechar o grupo, [abrir] e nos botões. A roda rola a lista.";

#[derive(Clone, Debug, PartialEq)]
enum Acao {
    Ajuda,
    Pasta,
    Ocultos,
    Vazios,
    PastasVazias,
    Procurar,
    MarcarTodos(Fica),
    DesmarcarTodos,
    Lixeira,
    Apagar,
    Avisos,
    Configurar,
    /// Passa um item das configurações para a opção seguinte.
    Ajustar(usize),
    SiteDoAutor,
    Sair,
    /// Marca a caixa de uma linha da lista.
    Caixa(usize),
    /// Seleciona uma linha da lista.
    Linha(usize),
    /// Abre o arquivo de uma linha no programa padrão.
    Abrir(usize),
    Ver,
    MarcarPastas,
    /// Abre ou fecha o grupo de uma linha da lista.
    Dobrar(usize),
    Barra,
    Responder(bool),
    /// Fecha o diálogo aberto.
    Fechar,
    /// No seletor de pastas: entra em uma da lista.
    Entrar(usize),
    /// No seletor de pastas: procura na pasta digitada.
    Usar,
}

/// Diálogo por cima da lista. A pergunta de sim ou não vem da sessão.
enum Dialogo {
    Ajuda,
    /// Prévia da imagem selecionada.
    Imagem,
    Avisos { topo: usize },
    /// Menu de configurações, com o item selecionado.
    Configuracoes { escolhido: usize },
    Seletor(Seletor),
}

/// Escolha de pasta: um campo de texto e a lista de subpastas.
struct Seletor {
    texto: String,
    pastas: Vec<PathBuf>,
    /// None: o cursor está no campo de texto.
    escolhida: Option<usize>,
    topo: usize,
}

struct Tela {
    sessao: Sessao,
    miniaturas: Miniaturas<Imagem>,
    escolhida: usize,
    topo: usize,
    /// Quantas linhas da lista cabem na tela (medido no último desenho).
    altura: usize,
    dialogo: Option<Dialogo>,
    /// Botão em destaque na pergunta: começa sempre em "Não".
    sim: bool,
    /// Áreas clicáveis do último desenho; as de cima ficam por último.
    alvos: Vec<(Rect, Acao)>,
    /// Último clique em uma linha, para reconhecer o clique duplo.
    ultimo_clique: Option<(usize, std::time::Instant)>,
    arrastando_barra: bool,
    sair: bool,
}

pub fn abrir(pasta: Option<PathBuf>, config: Configuracoes) -> Result<(), String> {
    console::preparar_terminal()?;
    // try_init também garante que o terminal volte ao normal se o programa cair.
    let mut terminal = ratatui::try_init().map_err(|e| tf!("Unsupported terminal: {e}", "Terminal não suportado: {e}"))?;
    if cfg!(windows) {
        // A janela é do programa; no Linux o título é do terminal da pessoa.
        let _ = execute!(std::io::stdout(), SetTitle(crate::NOME));
    }
    let mouse = execute!(std::io::stdout(), EnableMouseCapture);
    let resultado = mouse.and_then(|()| Tela::nova(pasta, config).rodar(&mut terminal));
    let _ = execute!(std::io::stdout(), DisableMouseCapture);
    ratatui::restore();
    resultado.map_err(|e| tf!("Terminal error: {e}", "Erro no terminal: {e}"))
}

impl Tela {
    fn nova(pasta: Option<PathBuf>, config: Configuracoes) -> Tela {
        let sem_pasta = pasta.is_none();
        let mut tela = Tela {
            sessao: Sessao::nova(pasta, config),
            // Não precisa avisar: rodar() acorda sozinho enquanto carrega.
            miniaturas: Miniaturas::novas(|| {}),
            escolhida: 0,
            topo: 0,
            altura: 1,
            dialogo: None,
            sim: false,
            alvos: Vec::new(),
            ultimo_clique: None,
            arrastando_barra: false,
            sair: false,
        };
        if sem_pasta {
            tela.abrir_seletor();
        }
        tela
    }

    fn rodar(mut self, terminal: &mut DefaultTerminal) -> std::io::Result<()> {
        loop {
            self.sessao.atualizar();
            // Sair durante um trabalho espera o arquivo atual terminar.
            if self.sair && !self.sessao.ocupada() {
                return Ok(());
            }
            self.miniaturas.virar_rodada(|imagem| imagem);
            terminal.draw(|quadro| self.desenhar(quadro))?;
            // Parado, acorda só com teclado ou mouse; trabalhando, acorda
            // também para atualizar o andamento.
            let trabalhando = self.sessao.ocupada() || self.miniaturas.carregando();
            let espera = if trabalhando { 100 } else { 1000 };
            if event::poll(Duration::from_millis(espera))? {
                loop {
                    // Só movimentos e a roda, que chegam às dezenas, são
                    // tratados em sequência. Tecla e clique podem mudar a tela,
                    // e o próximo precisa valer para o desenho novo.
                    let mut em_serie = false;
                    match event::read()? {
                        Event::Key(tecla) if tecla.kind != KeyEventKind::Release => {
                            self.teclar(tecla);
                        }
                        Event::Mouse(mouse) => {
                            em_serie = !matches!(mouse.kind, MouseEventKind::Down(_));
                            self.mouse(mouse);
                        }
                        _ => {}
                    }
                    if !em_serie || !event::poll(Duration::ZERO)? {
                        break;
                    }
                }
            }
        }
    }

    // -------------------------------------------------------------- teclado

    fn teclar(&mut self, tecla: KeyEvent) {
        let ctrl = tecla.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && tecla.code == KeyCode::Char('c') {
            self.executar(Acao::Sair);
        } else if self.sessao.pergunta.is_some() {
            match tecla.code {
                KeyCode::Char(letra) if letra.eq_ignore_ascii_case(&letra_do_sim()) => self.executar(Acao::Responder(true)),
                KeyCode::Char('n' | 'N') | KeyCode::Esc => self.executar(Acao::Responder(false)),
                KeyCode::Left | KeyCode::Right | KeyCode::Tab | KeyCode::BackTab => {
                    self.sim = !self.sim;
                }
                KeyCode::Enter => self.executar(Acao::Responder(self.sim)),
                _ => {}
            }
        } else if self.dialogo.is_some() {
            self.teclar_no_dialogo(tecla);
        } else {
            self.teclar_na_lista(tecla.code);
        }
    }

    fn teclar_na_lista(&mut self, tecla: KeyCode) {
        let pagina = self.altura.saturating_sub(1).max(1) as isize;
        let acao = match tecla {
            KeyCode::Up => return self.andar(-1),
            KeyCode::Down => return self.andar(1),
            KeyCode::PageUp => return self.andar(-pagina),
            KeyCode::PageDown => return self.andar(pagina),
            KeyCode::Home => return self.andar(isize::MIN),
            KeyCode::End => return self.andar(isize::MAX),
            KeyCode::Char(' ') => Acao::Caixa(self.escolhida),
            KeyCode::Enter => Acao::Dobrar(self.escolhida),
            KeyCode::Char('o') => Acao::Abrir(self.escolhida),
            KeyCode::Char('v') => Acao::Ver,
            KeyCode::Esc => return self.sessao.cancelar(),
            KeyCode::F(1) | KeyCode::Char('?') => Acao::Ajuda,
            KeyCode::F(2) | KeyCode::Char('p') => Acao::Pasta,
            KeyCode::F(3) | KeyCode::Char('t') => Acao::MarcarTodos(Fica::MaisAntigo),
            KeyCode::F(4) | KeyCode::Char('g') => Acao::MarcarTodos(Fica::Original),
            KeyCode::F(5) | KeyCode::Char('r') => Acao::Procurar,
            KeyCode::F(6) | KeyCode::Char('n') => Acao::DesmarcarTodos,
            KeyCode::F(8) | KeyCode::Char('l') => Acao::Lixeira,
            KeyCode::F(9) | KeyCode::Delete => Acao::Apagar,
            KeyCode::F(10) | KeyCode::Char('q') => Acao::Sair,
            KeyCode::Char('h') => Acao::Ocultos,
            KeyCode::Char('z') => Acao::Vazios,
            KeyCode::Char('e') => Acao::PastasVazias,
            KeyCode::F(7) | KeyCode::Char('m') => Acao::MarcarPastas,
            KeyCode::Char('c') => Acao::Configurar,
            KeyCode::Char('a') => Acao::Avisos,
            _ => return,
        };
        self.executar(acao);
    }

    fn teclar_no_dialogo(&mut self, tecla: KeyEvent) {
        let avisos = self.sessao.avisos.len();
        match self.dialogo.as_mut() {
            Some(Dialogo::Avisos { topo }) => match tecla.code {
                KeyCode::Up => *topo = topo.saturating_sub(1),
                KeyCode::Down => *topo = (*topo + 1).min(avisos.saturating_sub(1)),
                KeyCode::PageUp => *topo = topo.saturating_sub(8),
                KeyCode::PageDown => *topo = (*topo + 8).min(avisos.saturating_sub(1)),
                KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => self.dialogo = None,
                _ => {}
            },
            Some(Dialogo::Configuracoes { escolhido }) => {
                let item = *escolhido;
                match tecla.code {
                    KeyCode::Up => *escolhido = item.saturating_sub(1),
                    KeyCode::Down => *escolhido = (item + 1).min(Ajuste::TODOS.len() - 1),
                    KeyCode::Left => self.ajustar(item, -1),
                    KeyCode::Right | KeyCode::Enter | KeyCode::Char(' ') => self.ajustar(item, 1),
                    KeyCode::Esc | KeyCode::Char('q' | 'c') => self.dialogo = None,
                    _ => {}
                }
            }
            Some(Dialogo::Seletor(seletor)) => match tecla.code {
                KeyCode::Esc => self.dialogo = None,
                KeyCode::F(5) => self.executar(Acao::Usar),
                KeyCode::Enter => match seletor.escolhida {
                    Some(i) => self.executar(Acao::Entrar(i)),
                    None => self.executar(Acao::Usar),
                },
                KeyCode::Up => {
                    seletor.escolhida = seletor.escolhida.and_then(|i| i.checked_sub(1));
                }
                KeyCode::Down if !seletor.pastas.is_empty() => {
                    let nova = seletor.escolhida.map_or(0, |i| i + 1);
                    seletor.escolhida = Some(nova.min(seletor.pastas.len() - 1));
                }
                KeyCode::Backspace => {
                    seletor.texto.pop();
                    seletor.listar();
                }
                KeyCode::Char('u') if tecla.modifiers.contains(KeyModifiers::CONTROL) => {
                    seletor.texto.clear();
                    seletor.listar();
                }
                // AltGr chega como Ctrl+Alt no Windows, então só Ctrl é barrado.
                KeyCode::Char(letra) if tecla.modifiers != KeyModifiers::CONTROL => {
                    seletor.texto.push(letra);
                    seletor.listar();
                }
                _ => {}
            },
            Some(Dialogo::Ajuda | Dialogo::Imagem) => self.dialogo = None,
            None => {}
        }
    }

    // ---------------------------------------------------------------- mouse

    fn mouse(&mut self, mouse: MouseEvent) {
        let ponto = Position::new(mouse.column, mouse.row);
        match mouse.kind {
            MouseEventKind::ScrollUp => self.rolar(-3),
            MouseEventKind::ScrollDown => self.rolar(3),
            MouseEventKind::Up(_) => self.arrastando_barra = false,
            MouseEventKind::Drag(MouseButton::Left) if self.arrastando_barra => {
                self.mover_barra(mouse.row);
            }
            MouseEventKind::Down(MouseButton::Left) => {
                // De trás para a frente: o que foi desenhado por último está
                // por cima.
                let alvo = self.alvos.iter().rev().find(|(area, _)| area.contains(ponto));
                let Some((_, acao)) = alvo.cloned() else { return };
                match acao {
                    Acao::Barra => {
                        self.arrastando_barra = true;
                        self.mover_barra(mouse.row);
                    }
                    Acao::Linha(i) => {
                        let agora = std::time::Instant::now();
                        let duplo = self.ultimo_clique.is_some_and(|(linha, quando)| {
                            linha == i && agora - quando < Duration::from_millis(500)
                        });
                        self.ultimo_clique = if duplo { None } else { Some((i, agora)) };
                        self.executar(if duplo { Acao::Abrir(i) } else { Acao::Linha(i) });
                    }
                    acao => self.executar(acao),
                }
            }
            _ => {}
        }
    }

    /// Roda do mouse: rola o que estiver por cima.
    fn rolar(&mut self, passo: isize) {
        if self.sessao.pergunta.is_some() {
            return;
        }
        let avisos = self.sessao.avisos.len();
        match self.dialogo.as_mut() {
            None => {
                let maximo = self.sessao.linhas().len().saturating_sub(self.altura);
                self.topo = self.topo.saturating_add_signed(passo).min(maximo);
                // A seleção acompanha para continuar visível, como no htop.
                self.escolhida =
                    self.escolhida.clamp(self.topo, self.topo + self.altura.saturating_sub(1));
            }
            Some(Dialogo::Avisos { topo }) => {
                *topo = topo.saturating_add_signed(passo).min(avisos.saturating_sub(1));
            }
            Some(Dialogo::Seletor(s)) => {
                if !s.pastas.is_empty() {
                    let atual = s.escolhida.unwrap_or(0);
                    s.escolhida = Some(atual.saturating_add_signed(passo).min(s.pastas.len() - 1));
                }
            }
            Some(Dialogo::Ajuda | Dialogo::Imagem | Dialogo::Configuracoes { .. }) => {}
        }
    }

    fn mover_barra(&mut self, y: u16) {
        let Some((area, _)) = self.alvos.iter().find(|(_, acao)| *acao == Acao::Barra) else { return };
        let fracao = f32::from(y.saturating_sub(area.y)) / f32::from(area.height.max(2) - 1);
        let maximo = self.sessao.linhas().len().saturating_sub(self.altura);
        self.topo = (fracao.min(1.0) * maximo as f32).round() as usize;
        self.escolhida = self.escolhida.clamp(self.topo, self.topo + self.altura.saturating_sub(1));
    }

    // ---------------------------------------------------------------- ações

    fn executar(&mut self, acao: Acao) {
        // Durante um trabalho, só o que não mexe na lista.
        let livre = !self.sessao.ocupada();
        match acao {
            Acao::Ajuda => self.dialogo = Some(Dialogo::Ajuda),
            Acao::Sair => {
                self.sessao.cancelar();
                self.sair = true;
            }
            Acao::Fechar => self.dialogo = None,
            Acao::Avisos if !self.sessao.avisos.is_empty() => {
                self.dialogo = Some(Dialogo::Avisos { topo: 0 });
            }
            Acao::Configurar => self.dialogo = Some(Dialogo::Configuracoes { escolhido: 0 }),
            Acao::Ajustar(i) => {
                if let Some(Dialogo::Configuracoes { escolhido }) = &mut self.dialogo {
                    *escolhido = i;
                }
                self.ajustar(i, 1);
            }
            Acao::SiteDoAutor => self.sessao.abrir_site_do_autor(),
            Acao::Linha(i) => self.escolhida = i,
            Acao::Abrir(i) => {
                self.escolhida = i;
                self.sim = false;
                if let Some(linha) = self.sessao.linhas().get(i) {
                    self.sessao.abrir(*linha);
                }
            }
            Acao::Ver => {
                if self.imagem_escolhida().is_some() {
                    self.dialogo = Some(Dialogo::Imagem);
                } else {
                    self.sessao.situacao = t("The selected row is not an image.", "A linha selecionada não é uma imagem.").into();
                }
            }
            Acao::Dobrar(i) if livre => {
                let Some(linha) = self.sessao.linhas().get(i).copied() else { return };
                let cabecalho = self.sessao.dobrar(linha);
                // A seleção fica no cabeçalho do grupo.
                let linhas = self.sessao.linhas();
                self.escolhida = linhas.iter().position(|l| *l == cabecalho).unwrap_or(0);
                self.mostrar_escolhida();
            }
            Acao::MarcarPastas if livre => {
                if !self.sessao.pastas_vazias.is_empty() {
                    self.sessao.alternar(Linha::Pastas);
                } else if self.sessao.buscou_pastas {
                    self.sessao.situacao = t(
                        "The search found no empty folders.",
                        "A busca não encontrou pastas vazias.",
                    )
                    .into();
                } else {
                    self.sessao.situacao = t(
                        "Turn on Empty folders (e) and search again (F5).",
                        "Ligue Pastas vazias (e) e procure de novo (F5).",
                    )
                    .into();
                }
            }
            Acao::Caixa(i) if livre => {
                self.escolhida = i;
                if let Some(linha) = self.sessao.linhas().get(i) {
                    self.sessao.alternar(*linha);
                }
            }
            Acao::Pasta if livre => self.abrir_seletor(),
            Acao::Ocultos if livre => {
                self.sessao.opcoes.ocultos ^= true;
                self.avisar_nova_busca();
            }
            Acao::Vazios if livre => {
                self.sessao.opcoes.vazios ^= true;
                self.avisar_nova_busca();
            }
            Acao::PastasVazias if livre => {
                self.sessao.opcoes.pastas_vazias ^= true;
                self.avisar_nova_busca();
            }
            Acao::Lixeira if livre => self.sessao.lixeira ^= true,
            Acao::Procurar if livre => {
                (self.escolhida, self.topo) = (0, 0);
                self.sim = false;
                self.sessao.pedir_busca();
            }
            Acao::MarcarTodos(fica) => self.sessao.marcar_todos(fica),
            Acao::DesmarcarTodos => self.sessao.desmarcar_todos(),
            Acao::Apagar if livre => {
                self.sim = false;
                self.sessao.pedir_exclusao();
                if self.sessao.pergunta.is_none() {
                    self.sessao.situacao = t("Nothing selected.", "Nada marcado.").into();
                }
            }
            Acao::Responder(sim) => {
                self.sessao.responder(sim);
                self.sim = false;
            }
            Acao::Entrar(i) => {
                if let Some(Dialogo::Seletor(seletor)) = &mut self.dialogo {
                    if let Some(pasta) = seletor.pastas.get(i).cloned() {
                        *seletor = Seletor::novo(&pasta);
                    }
                }
            }
            Acao::Usar => {
                if let Some(Dialogo::Seletor(seletor)) = self.dialogo.take() {
                    self.sessao.pasta = seletor.texto;
                    self.executar(Acao::Procurar);
                }
            }
            _ => {}
        }
    }

    /// Troca a opção de um item das configurações, dando a volta no fim.
    fn ajustar(&mut self, item: usize, passo: isize) {
        let ajuste = Ajuste::TODOS[item];
        let atual = self.sessao.config.escolhida(ajuste) as isize;
        let total = ajuste.opcoes().len() as isize;
        self.sessao.configurar(ajuste, (atual + passo).rem_euclid(total) as usize);
    }

    fn avisar_nova_busca(&mut self) {
        self.sessao.situacao = t(
            "The option applies to the next search (F5).",
            "A opção vale na próxima busca (F5).",
        )
        .into();
    }

    fn abrir_seletor(&mut self) {
        let atual = self.sessao.caminho();
        let inicio = if atual.is_dir() {
            atual
        } else {
            std::env::home_dir().or_else(|| std::env::current_dir().ok()).unwrap_or_default()
        };
        self.dialogo = Some(Dialogo::Seletor(Seletor::novo(&inicio)));
    }

    fn andar(&mut self, passo: isize) {
        let ultima = self.sessao.linhas().len().saturating_sub(1);
        self.escolhida = self.escolhida.saturating_add_signed(passo).min(ultima);
        self.mostrar_escolhida();
    }

    /// Ajusta a rolagem para a linha selecionada aparecer.
    fn mostrar_escolhida(&mut self) {
        if self.escolhida < self.topo {
            self.topo = self.escolhida;
        } else if self.escolhida >= self.topo + self.altura {
            self.topo = self.escolhida + 1 - self.altura;
        }
    }

    // -------------------------------------------------------------- desenho

    fn desenhar(&mut self, quadro: &mut Frame) {
        let area = quadro.area();
        let tela = quadro.buffer_mut();
        self.alvos.clear();
        if area.width < 40 || area.height < 10 {
            tela.set_stringn(0, 0, t("Make the terminal bigger.", "Aumente o terminal."), area.width.into(), NORMAL);
            return;
        }
        let faixa = |y| Rect::new(0, y, area.width, 1);

        self.desenhar_topo(tela, area.width);
        // Em terminais largos, uma faixa à direita mostra a imagem selecionada.
        // Ela aparece se houver qualquer imagem na lista, para a largura das
        // colunas não ficar mudando ao andar.
        let com_painel = area.width >= 120 && self.sessao.grupos.iter().any(|g| g.imagem);
        let painel = if com_painel { 36 } else { 0 };
        self.desenhar_lista(tela, Rect::new(0, 2, area.width - painel, area.height - 5));
        if com_painel {
            let lado = Rect::new(area.width - painel + 1, 3, painel - 2, area.height - 7);
            self.desenhar_imagem(tela, lado);
        }
        self.desenhar_detalhe(tela, faixa(area.height - 3));
        self.desenhar_situacao(tela, faixa(area.height - 2));
        self.desenhar_rodape(tela, faixa(area.height - 1));

        // Só um diálogo por vez, e os cliques atrás dele deixam de valer.
        if self.sessao.pergunta.is_some() {
            self.alvos.clear();
            self.desenhar_pergunta(tela, area);
        } else {
            if std::mem::take(&mut self.sessao.mostrar_avisos) {
                self.dialogo = Some(Dialogo::Avisos { topo: 0 });
            }
            if self.dialogo.is_some() {
                self.alvos.clear();
                self.desenhar_dialogo(tela, area);
            }
        }
    }

    /// Escreve um texto clicável e devolve a coluna seguinte.
    fn botao(&mut self, tela: &mut Buffer, x: u16, y: u16, texto: &str, estilo: Style, acao: Acao) -> u16 {
        let sobra = tela.area.right().saturating_sub(x);
        let (fim, _) = tela.set_stringn(x, y, texto, sobra.into(), estilo);
        self.alvos.push((Rect::new(x, y, fim - x, 1), acao));
        fim
    }

    fn desenhar_topo(&mut self, tela: &mut Buffer, largura: u16) {
        let pasta = if self.sessao.pasta.is_empty() { t("(none)", "(nenhuma)") } else { &self.sessao.pasta };
        let texto = tf!("Folder: {pasta}", "Pasta: {pasta}");
        self.botao(tela, 1, 0, &texto, NORMAL.add_modifier(Modifier::BOLD), Acao::Pasta);
        // No canto direito, por cima do caminho se ele for longo.
        let ajustes = t(" Settings (c)", " Configurações (c)");
        let x = largura - Line::from(ajustes).width() as u16;
        self.botao(tela, x, 0, ajustes, NORMAL, Acao::Configurar);

        let caixa = |ligada| if ligada { "[x]" } else { "[ ]" };
        // Em 80 colunas os nomes encurtam para o botão Avisos caber.
        let largo = largura >= 110;
        let (pastas, folga) = if largo { (t("Empty folders", "Pastas vazias"), 3) } else { (t("Folders", "Pastas"), 2) };
        let (ocultos, vazios) = (t("Hidden", "Ocultos"), t("0 bytes", "Vazios"));
        let lixeira = t(BIN, "Lixeira");
        let marcadas = self.sessao.opcoes;
        let cor_da_lixeira = if self.sessao.lixeira { NORMAL } else { MARCADO };
        let opcoes = [
            (format!("{} {ocultos} (h)", caixa(marcadas.ocultos)), NORMAL, Acao::Ocultos),
            (format!("{} {vazios} (z)", caixa(marcadas.vazios)), NORMAL, Acao::Vazios),
            (format!("{} {pastas} (e)", caixa(marcadas.pastas_vazias)), NORMAL, Acao::PastasVazias),
            (format!("{} {lixeira} (F8)", caixa(self.sessao.lixeira)), cor_da_lixeira, Acao::Lixeira),
        ];
        let mut x = 1;
        for (texto, estilo, acao) in opcoes {
            x = self.botao(tela, x, 1, &texto, estilo, acao) + folga;
        }
        if !self.sessao.lixeira && largo {
            let aviso = t("no undo!", "apaga de vez!");
            tela.set_stringn(x, 1, aviso, largura.saturating_sub(x).into(), MARCADO);
            x += aviso.len() as u16 + 3;
        }
        if !self.sessao.avisos.is_empty() {
            let texto = tf!("Warnings ({})", "Avisos ({})", self.sessao.avisos.len());
            self.botao(tela, x, 1, &texto, GRUPO, Acao::Avisos);
        }
    }

    fn desenhar_lista(&mut self, tela: &mut Buffer, area: Rect) {
        // A última coluna é da barra de rolagem.
        // "[open]" ou "[abrir]" ocupam até 8, se couberem.
        let link = if area.width >= 60 { 8 } else { 0 };
        let colunas = Colunas::para(area.width - 1 - link);
        tela.set_style(Rect { height: 1, ..area }, CABECALHO);
        colunas.escrever(
            tela,
            area.y,
            &[
                t("      File", "      Arquivo"),
                t("Folder", "Pasta"),
                t("Size", "Tamanho"),
                t("Modified", "Modificado"),
                t("Created", "Criado"),
                t("Note", "Observação"),
            ]
            .map(String::from),
            CABECALHO,
            CABECALHO,
        );

        let linhas = self.sessao.linhas();
        let corpo = Rect::new(area.x, area.y + 1, area.width - 1, area.height - 1);
        self.altura = corpo.height.into();
        // A lista pode ter encolhido desde o último desenho.
        self.escolhida = self.escolhida.min(linhas.len().saturating_sub(1));
        self.topo = self.topo.min(linhas.len().saturating_sub(self.altura));

        for (y, i) in (corpo.y..corpo.bottom()).zip(self.topo..linhas.len()) {
            let linha = linhas[i];
            let faixa = Rect::new(corpo.x, y, corpo.width, 1);
            let selecionada = i == self.escolhida;
            self.alvos.push((faixa, Acao::Linha(i)));
            let marca = match self.sessao.marca(linha) {
                Marca::Vazia => "[ ]",
                Marca::Parcial => "[-]",
                Marca::Cheia => "[x]",
            };
            match linha {
                Linha::Pastas | Linha::Grupo(_) => {
                    let (aberto, titulo) = match linha {
                        Linha::Grupo(g) => {
                            (self.sessao.grupos[g].aberto, self.sessao.titulo_do_grupo(g))
                        }
                        _ => (self.sessao.pastas_abertas, self.sessao.titulo_das_pastas()),
                    };
                    let sinal = if aberto { "-" } else { "+" };
                    let texto = format!("{sinal} {marca} {titulo}");
                    let estilo = if selecionada { SELECAO } else { GRUPO };
                    tela.set_style(faixa, estilo);
                    tela.set_stringn(0, y, texto, corpo.width.into(), estilo);
                    self.alvos.push((Rect::new(0, y, 2, 1), Acao::Dobrar(i)));
                    self.alvos.push((Rect::new(2, y, 3, 1), Acao::Caixa(i)));
                }
                Linha::Pasta(_) | Linha::Arquivo(..) => {
                    let estilo = match (selecionada, marca) {
                        (true, _) => SELECAO,
                        (_, "[x]") => MARCADO,
                        _ => NORMAL,
                    };
                    tela.set_style(faixa, estilo);
                    let campos = self.campos(linha, marca);
                    colunas.escrever(tela, y, &campos, estilo, if selecionada { SELECAO } else { MANTER });
                    if link > 0 {
                        let estilo = if selecionada { SELECAO } else { LINK };
                        self.botao(tela, corpo.right() - link, y, t("[open]", "[abrir]"), estilo, Acao::Abrir(i));
                    }
                    self.alvos.push((Rect::new(2, y, 3, 1), Acao::Caixa(i)));
                }
            }
        }

        // Barra de rolagem, proporcional ao que está visível.
        if linhas.len() > self.altura {
            let barra = Rect::new(area.right() - 1, corpo.y, 1, corpo.height);
            let altura = usize::from(corpo.height);
            let polegar = (altura * altura / linhas.len()).max(1);
            let inicio = (altura - polegar) * self.topo / (linhas.len() - altura);
            for i in 0..altura {
                let dentro = (inicio..inicio + polegar).contains(&i);
                let (simbolo, estilo) = if dentro { ("█", NORMAL) } else { ("│", FRACO) };
                tela.set_string(barra.x, barra.y + i as u16, simbolo, estilo);
            }
            self.alvos.push((barra, Acao::Barra));
        }
    }

    /// Textos das colunas de um arquivo ou de uma pasta vazia.
    fn campos(&self, linha: Linha, marca: &str) -> [String; 6] {
        match linha {
            Linha::Arquivo(g, a) => {
                let arquivo = &self.sessao.grupos[g].arquivos[a];
                [
                    format!("  {marca} {}", arquivo.nome()),
                    arquivo.pasta(),
                    tamanho(arquivo.tamanho),
                    data(Some(arquivo.modificado)),
                    data(arquivo.criado),
                    self.sessao.observacao(g, a),
                ]
            }
            Linha::Pasta(p) => {
                let pasta = &self.sessao.pastas_vazias[p];
                [
                    format!("  {marca} {}/", pasta.nome()),
                    pasta.pasta(),
                    String::new(),
                    data(Some(pasta.modificado)),
                    data(pasta.criado),
                    self.sessao.observacao_da_pasta(p),
                ]
            }
            Linha::Pastas | Linha::Grupo(_) => Default::default(),
        }
    }

    /// Imagem do grupo selecionado. O conteúdo do grupo é um só, então qualquer
    /// arquivo dele serve.
    fn imagem_escolhida(&self) -> Option<PathBuf> {
        let linha = *self.sessao.linhas().get(self.escolhida)?;
        let (Linha::Grupo(g) | Linha::Arquivo(g, _)) = linha else { return None };
        let grupo = &self.sessao.grupos[g];
        grupo.imagem.then(|| grupo.arquivos[0].caminho.clone())
    }

    /// Desenha a imagem com o caractere "▀", que vale por dois pixels: a cor da
    /// letra pinta a metade de cima e a cor do fundo, a de baixo. Funciona em
    /// qualquer terminal com cores de 24 bits.
    fn desenhar_imagem(&mut self, tela: &mut Buffer, area: Rect) {
        let Some(caminho) = self.imagem_escolhida() else { return };
        let imagem = match self.miniaturas.obter(&caminho) {
            Previa::Pronta(imagem) => imagem,
            Previa::Carregando => {
                tela.set_stringn(area.x, area.y, t("Loading…", "Carregando…"), area.width.into(), FRACO);
                return;
            }
            Previa::Falhou => {
                let texto = t(
                    "Could not show this image.",
                    "Não foi possível mostrar esta imagem.",
                );
                Paragraph::new(texto).style(FRACO).wrap(Wrap { trim: true }).render(area, tela);
                return;
            }
        };
        // Cabe na área sem distorcer, e sem ampliar imagens pequenas.
        let (maximo_x, maximo_y) = (usize::from(area.width), usize::from(area.height) * 2);
        let escala = (maximo_x as f32 / imagem.largura as f32)
            .min(maximo_y as f32 / imagem.altura as f32)
            .min(1.0);
        let largura = ((imagem.largura as f32 * escala) as usize).clamp(1, maximo_x.max(1));
        let altura = ((imagem.altura as f32 * escala) as usize).clamp(1, maximo_y.max(1));
        for y in 0..altura.div_ceil(2).min(area.height.into()) {
            for x in 0..largura.min(area.width.into()) {
                let cima = media(imagem, x, y * 2, largura, altura);
                let baixo = if y * 2 + 1 < altura {
                    media(imagem, x, y * 2 + 1, largura, altura)
                } else {
                    Color::Reset
                };
                let posicao = (area.x + x as u16, area.y + y as u16);
                tela[posicao].set_symbol("▀").set_style(Style::new().fg(cima).bg(baixo));
            }
        }
    }

    /// Caminho completo da linha selecionada, que na lista pode estar cortado.
    fn desenhar_detalhe(&self, tela: &mut Buffer, area: Rect) {
        let caminho = match self.sessao.linhas().get(self.escolhida) {
            Some(Linha::Arquivo(g, a)) => &self.sessao.grupos[*g].arquivos[*a].caminho,
            Some(Linha::Pasta(p)) => &self.sessao.pastas_vazias[*p].caminho,
            _ => return,
        };
        tela.set_stringn(1, area.y, caminho.to_string_lossy(), usize::from(area.width) - 2, FRACO);
    }

    fn desenhar_situacao(&self, tela: &mut Buffer, area: Rect) {
        let largura = usize::from(area.width) - 2;
        let Some((texto, fracao)) = self.sessao.andamento() else {
            tela.set_stringn(1, area.y, &self.sessao.situacao, largura, NORMAL);
            return;
        };
        let texto = tf!("{texto} (Esc cancels)", "{texto} (Esc cancela)");
        let mut x = 1;
        if let Some(fracao) = fracao {
            // Medidor do htop: [|||||     40%]
            let cheios = (fracao * 20.0).round() as usize;
            let barra = format!("{:<20}", "|".repeat(cheios.min(20)));
            tela.set_string(1, area.y, "[", NORMAL.add_modifier(Modifier::BOLD));
            tela.set_string(2, area.y, barra, Style::new().fg(Color::Green));
            tela.set_string(22, area.y, format!("{:>4.0}%]", fracao * 100.0), NORMAL);
            x = 29;
        }
        tela.set_stringn(x, area.y, texto, (largura + 1).saturating_sub(x.into()), NORMAL);
    }

    fn desenhar_rodape(&mut self, tela: &mut Buffer, area: Rect) {
        tela.set_style(area, SELECAO);
        // Nomes completos quando cabem; curtos em terminais de 80 colunas.
        let largo = area.width >= 100;
        let nome = |curto, longo| if largo { longo } else { curto };
        let mut botoes = vec![
            ("F1", t("Help", "Ajuda"), Acao::Ajuda),
            ("F2", t("Folder", "Pasta"), Acao::Pasta),
            ("F3", nome(t("Keep oldest", "Fica antigo"), t("All but oldest", "Todos menos o antigo")), Acao::MarcarTodos(Fica::MaisAntigo)),
            ("F4", nome(t("Keep orig.", "Fica original"), t("All but original", "Todos menos o original")), Acao::MarcarTodos(Fica::Original)),
            ("F5", nome(t("Search", "Busca"), t("Search", "Buscar")), Acao::Procurar),
            ("F6", t("None", "Nenhum"), Acao::DesmarcarTodos),
            ("F9", t("Delete", "Apagar"), Acao::Apagar),
            ("F10", t("Quit", "Sair"), Acao::Sair),
        ];
        if self.sessao.buscou_pastas {
            botoes.insert(6, ("F7", nome(t("Empty", "Vazias"), t("All empty", "Todas as vazias")), Acao::MarcarPastas));
        }
        let folga = if largo { " " } else { "" };
        let mut x = 0;
        for (tecla, nome, acao) in botoes {
            if x >= area.width {
                break;
            }
            x = self.botao(tela, x, area.y, tecla, TECLA, acao.clone());
            x = self.botao(tela, x, area.y, &format!("{nome}{folga}"), SELECAO, acao);
        }
        if let Some(resumo) = self.sessao.resumo_dos_marcados() {
            let texto = format!("{resumo} ");
            let largura = Line::from(texto.as_str()).width() as u16;
            if x + largura < area.width {
                tela.set_string(area.width - largura, area.y, texto, SELECAO);
            }
        }
    }

    // ------------------------------------------------------------- diálogos

    fn desenhar_pergunta(&mut self, tela: &mut Buffer, area: Rect) {
        let Some(pergunta) = &self.sessao.pergunta else { return };
        let texto = Paragraph::new(pergunta.texto.clone()).wrap(Wrap { trim: true });
        let largura = area.width.min(66);
        // Altura aproximada: cada parágrafo quebrado na largura, com folga.
        let linhas: usize =
            pergunta.texto.lines().map(|l| l.chars().count() / (usize::from(largura) - 8) + 1).sum();
        let dentro = caixa(tela, area, largura, linhas as u16 + 4, t("Confirm", "Confirmação"));
        texto.render(Rect { height: dentro.height.saturating_sub(2), ..dentro }, tela);
        let y = dentro.bottom().saturating_sub(1);
        let estilo = |ativo| if ativo { SELECAO } else { NORMAL.add_modifier(Modifier::BOLD) };
        let meio = dentro.x + dentro.width / 2;
        self.botao(tela, meio - 11, y, t("[  No  ]", "[  Não  ]"), estilo(!self.sim), Acao::Responder(false));
        self.botao(tela, meio + 2, y, t("[  Yes  ]", "[  Sim  ]"), estilo(self.sim), Acao::Responder(true));
    }

    fn desenhar_dialogo(&mut self, tela: &mut Buffer, area: Rect) {
        // Tira o diálogo durante o desenho para poder anotar os botões.
        let Some(mut dialogo) = self.dialogo.take() else { return };
        match &mut dialogo {
            Dialogo::Ajuda => {
                let dentro = caixa(tela, area, 68, 24, &tf!("{} - Help", "{} - Ajuda", crate::NOME));
                Paragraph::new(t(AJUDA_EN, AJUDA_PT)).wrap(Wrap { trim: false }).render(dentro, tela);
                self.alvos.push((area, Acao::Fechar)); // clique em qualquer lugar
            }
            Dialogo::Imagem => {
                let (largura, altura) = (area.width.min(100), area.height - 2);
                let dentro = caixa(tela, area, largura, altura, t("Image (any key closes)", "Imagem (qualquer tecla fecha)"));
                self.desenhar_imagem(tela, dentro);
                self.alvos.push((area, Acao::Fechar));
            }
            Dialogo::Avisos { topo } => {
                let avisos = &self.sessao.avisos;
                let altura = (avisos.len() as u16).saturating_mul(2).saturating_add(4);
                let altura = altura.min(area.height - 2);
                let dentro = caixa(tela, area, area.width - 4, altura, t(
                    "Not checked or not deleted",
                    "Não verificados ou não apagados",
                ));
                let mut texto = Text::default();
                for (caminho, motivo) in avisos.iter().skip(*topo).take(area.height.into()) {
                    texto.push_line(Line::from(caminho.to_string_lossy().into_owned()));
                    texto.push_line(Line::styled(format!("   {motivo}"), GRUPO));
                }
                Paragraph::new(texto).render(Rect { height: dentro.height - 1, ..dentro }, tela);
                self.botao(tela, dentro.x, dentro.bottom() - 1, t("[ Close ]", "[ Fechar ]"), SELECAO, Acao::Fechar);
            }
            Dialogo::Configuracoes { escolhido } => {
                self.desenhar_configuracoes(tela, area, *escolhido);
            }
            Dialogo::Seletor(seletor) => self.desenhar_seletor(tela, area, seletor),
        }
        self.dialogo = Some(dialogo);
    }

    fn desenhar_configuracoes(&mut self, tela: &mut Buffer, area: Rect, escolhido: usize) {
        let altura = Ajuste::TODOS.len() as u16 + 8;
        let dentro = caixa(tela, area, 60, altura, t("Settings", "Configurações"));
        let largura = usize::from(dentro.width);
        let mut y = dentro.y;
        // Em terminais baixos, o que não couber fica de fora.
        let fim = dentro.bottom().saturating_sub(1);
        for (i, ajuste) in Ajuste::TODOS.into_iter().enumerate() {
            if y >= fim {
                break;
            }
            let opcao = ajuste.opcoes()[self.sessao.config.escolhida(ajuste)];
            let texto = format!("{:<20}< {opcao} >", ajuste.titulo());
            let estilo = if i == escolhido { SELECAO } else { NORMAL };
            let faixa = Rect::new(dentro.x, y, dentro.width, 1);
            tela.set_style(faixa, estilo);
            tela.set_stringn(faixa.x, y, texto, largura, estilo);
            self.alvos.push((faixa, Acao::Ajustar(i)));
            y += 1;
        }
        let programa = format!("{} {} - {}", crate::NOME, env!("CARGO_PKG_VERSION"), t("MIT License", "Licença MIT"));
        let autor = tf!("Author: {}", "Autor: {}", crate::AUTOR);
        y += 1;
        for (texto, estilo) in [(programa.as_str(), FRACO), (&autor, FRACO), (crate::SITE_DO_AUTOR, LINK)] {
            if y >= fim {
                break;
            }
            tela.set_stringn(dentro.x, y, texto, largura, estilo);
            if estilo == LINK {
                self.alvos.push((Rect::new(dentro.x, y, dentro.width, 1), Acao::SiteDoAutor));
            }
            y += 1;
        }
        let x = self.botao(tela, dentro.x, fim, t("[ Close ]", "[ Fechar ]"), SELECAO, Acao::Fechar);
        let dica = t("↑↓ choose, ←→ change", "↑↓ escolhem, ←→ mudam");
        tela.set_stringn(x + 2, fim, dica, usize::from(dentro.right().saturating_sub(x + 2)), FRACO);
    }

    fn desenhar_seletor(&mut self, tela: &mut Buffer, area: Rect, seletor: &mut Seletor) {
        let dentro = caixa(tela, area, area.width.min(90), area.height - 2, t("Folder to search", "Pasta onde procurar"));
        let largura = usize::from(dentro.width);

        // Campo de texto: mostra o final quando não cabe, onde está o cursor.
        let visivel = final_que_cabe(&seletor.texto, largura.saturating_sub(1));
        let campo = Rect { height: 1, ..dentro };
        let fundo = Style::new().fg(Color::White).bg(Color::Blue);
        tela.set_style(campo, fundo);
        let (fim, _) = tela.set_stringn(campo.x, campo.y, visivel, largura, fundo);
        if seletor.escolhida.is_none() {
            tela.set_string(fim, campo.y, " ", fundo.add_modifier(Modifier::REVERSED));
        }

        let lista = Rect::new(dentro.x, dentro.y + 2, dentro.width, dentro.height.saturating_sub(4));
        let altura = usize::from(lista.height);
        let escolhida = seletor.escolhida.unwrap_or(0);
        if escolhida < seletor.topo {
            seletor.topo = escolhida;
        } else if escolhida >= seletor.topo + altura {
            seletor.topo = escolhida + 1 - altura;
        }
        if !seletor.valida() {
            tela.set_stringn(lista.x, lista.y, t("That folder does not exist.", "Essa pasta não existe."), largura, MARCADO);
        }
        for (y, i) in (lista.y..lista.bottom()).zip(seletor.topo..seletor.pastas.len()) {
            let estilo = if seletor.escolhida == Some(i) { SELECAO } else { NORMAL };
            let faixa = Rect::new(lista.x, y, lista.width, 1);
            tela.set_style(faixa, estilo);
            tela.set_stringn(lista.x, y, seletor.rotulo(i), largura, estilo);
            self.alvos.push((faixa, Acao::Entrar(i)));
        }

        let y = dentro.bottom() - 1;
        let x = self.botao(tela, dentro.x, y, t("[ F5 Search here ]", "[ F5 Procurar aqui ]"), SELECAO, Acao::Usar);
        let x = self.botao(tela, x + 2, y, t("[ Esc Cancel ]", "[ Esc Cancelar ]"), NORMAL, Acao::Fechar);
        let dica = t(
            "↑↓ and Enter, or click: go into the folder",
            "↑↓ e Enter ou clique: entrar na pasta",
        );
        tela.set_stringn(x + 2, y, dica, usize::from(dentro.right().saturating_sub(x + 2)), FRACO);
    }
}

/// Cor média do pedaço da imagem que corresponde ao ponto (x, y) de uma versão
/// reduzida para largura × altura. Transparência vira fundo escuro.
fn media(imagem: &Imagem, x: usize, y: usize, largura: usize, altura: usize) -> Color {
    let faixa = |i: usize, partes: usize, total: usize| {
        let inicio = (i * total / partes).min(total - 1);
        inicio..((i + 1) * total / partes).clamp(inicio + 1, total)
    };
    let (mut soma, mut n) = ([0u32; 3], 0);
    for py in faixa(y, altura, imagem.altura) {
        for px in faixa(x, largura, imagem.largura) {
            let pixel = &imagem.rgba[(py * imagem.largura + px) * 4..][..4];
            for (total, cor) in soma.iter_mut().zip(pixel) {
                *total += u32::from(*cor) * u32::from(pixel[3]) / 255;
            }
            n += 1;
        }
    }
    let [r, g, b] = soma.map(|total| (total / n) as u8);
    Color::Rgb(r, g, b)
}

/// Limpa um retângulo no centro, desenha a moldura e devolve a área interna.
fn caixa(tela: &mut Buffer, area: Rect, largura: u16, altura: u16, titulo: &str) -> Rect {
    let (largura, altura) = (largura.min(area.width), altura.min(area.height));
    let onde = Rect::new((area.width - largura) / 2, (area.height - altura) / 2, largura, altura);
    Clear.render(onde, tela);
    let bloco = Block::bordered().title(format!(" {titulo} "));
    let dentro = bloco.inner(onde);
    bloco.render(onde, tela);
    // Uma coluna de folga de cada lado.
    Rect { x: dentro.x + 1, width: dentro.width - 2, ..dentro }
}

/// Corta o começo do texto se ele não couber em `cabe` colunas.
fn final_que_cabe(texto: &str, cabe: usize) -> String {
    if Line::from(texto).width() <= cabe {
        return texto.to_string();
    }
    let mut letras = texto.chars();
    while letras.next().is_some() {
        if Line::from(letras.as_str()).width() < cabe {
            break;
        }
    }
    format!("…{}", letras.as_str())
}

/// Largura das colunas da lista. As menos importantes somem em telas estreitas.
struct Colunas([u16; 6]);

impl Colunas {
    fn para(largura: u16) -> Colunas {
        let modificado = if largura >= 70 { 20 } else { 0 };
        let observacao = if largura >= 95 { 28 } else { 0 };
        let criado = if largura >= 140 { 20 } else { 0 };
        let tamanho = 11;
        let sobra = largura - modificado - observacao - criado - tamanho;
        let pasta = if largura >= 85 { sobra * 45 / 100 } else { 0 };
        Colunas([sobra - pasta, pasta, tamanho, modificado, criado, observacao])
    }

    fn escrever(&self, tela: &mut Buffer, y: u16, campos: &[String; 6], estilo: Style, ultimo: Style) {
        let mut x = 0;
        for (i, (campo, largura)) in campos.iter().zip(self.0).enumerate() {
            if largura > 1 {
                let cabe = usize::from(largura) - 1; // um espaço entre colunas
                let alinhado = match i {
                    1 => final_que_cabe(campo, cabe), // o fim da pasta diz mais que o começo
                    2 => format!("{campo:>cabe$}"),
                    _ => campo.clone(),
                };
                let estilo = if i == 5 { ultimo } else { estilo };
                tela.set_stringn(x, y, alinhado, cabe, estilo);
            }
            x += largura;
        }
    }
}

impl Seletor {
    fn novo(pasta: &Path) -> Seletor {
        let mut seletor = Seletor {
            texto: pasta.to_string_lossy().into_owned(),
            pastas: Vec::new(),
            escolhida: None,
            topo: 0,
        };
        seletor.listar();
        seletor
    }

    fn valida(&self) -> bool {
        Path::new(&self.texto).is_dir()
    }

    /// Atualiza a lista de subpastas conforme o texto.
    fn listar(&mut self) {
        self.pastas.clear();
        (self.escolhida, self.topo) = (None, 0);
        let atual = PathBuf::from(&self.texto);
        if let Ok(itens) = std::fs::read_dir(&atual) {
            self.pastas = itens
                .flatten()
                .map(|item| item.path())
                .filter(|p| p.is_dir() && !nome(p).starts_with('.'))
                .collect();
            self.pastas.sort_by_key(|p| nome(p).to_lowercase());
        }
        match atual.parent() {
            Some(acima) if !acima.as_os_str().is_empty() => {
                self.pastas.insert(0, acima.to_path_buf());
            }
            // No topo de uma unidade do Windows, oferece as outras.
            _ if cfg!(windows) => {
                let unidades = ('A'..='Z')
                    .map(|letra| PathBuf::from(format!("{letra}:\\")))
                    .filter(|u| *u != atual && u.is_dir());
                self.pastas.splice(0..0, unidades);
            }
            _ => {}
        }
    }

    fn rotulo(&self, i: usize) -> String {
        let pasta = &self.pastas[i];
        if Path::new(&self.texto).parent() == Some(pasta) {
            t("../  (parent folder)", "../  (pasta acima)").into()
        } else if pasta.parent().is_none() {
            pasta.to_string_lossy().into_owned() // unidade, como D:\
        } else {
            format!("{}/", nome(pasta))
        }
    }
}

/// Tecla que confirma uma pergunta: Y em inglês e S em português.
fn letra_do_sim() -> char {
    t("y", "s").chars().next().unwrap()
}

fn nome(pasta: &Path) -> String {
    pasta.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

#[cfg(test)]
#[path = "testes_terminal.rs"]
mod testes;

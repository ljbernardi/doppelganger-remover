//! Tela com janela, desenhada com egui.
//!
//! O egui redesenha a tela inteira a cada evento: não há objetos "botão"
//! guardados, só código que desenha e responde ao clique na mesma linha.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::Duration;

use eframe::egui;
use egui::{Align, Button, Checkbox, Color32, Key, Label, Layout, RichText, Sense};
use egui_extras::{Column, TableBuilder};

use crate::config::{Ajuste, Configuracoes};
use crate::idioma::{t, tf, BIN};
use crate::miniatura::{Imagem, Miniaturas, Previa};
use crate::motor::Fica;
use crate::sessao::{Linha, Marca, Sessao};
use crate::tema::{self, Tema};
use crate::texto::{data, milhar, tamanho};

const ALTURA_LINHA: f32 = 24.0;
/// Linhas com miniatura são mais altas.
const ALTURA_IMAGEM: f32 = 48.0;

pub fn abrir(pasta: Option<PathBuf>, config: Configuracoes) -> Result<(), String> {
    let icone = eframe::icon_data::from_png_bytes(include_bytes!("../recursos/icone.png"))
        .expect("ícone embutido no programa");
    let opcoes = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(crate::NOME)
            .with_app_id(crate::COMANDO)
            .with_inner_size([1160.0, 700.0])
            .with_min_inner_size([860.0, 400.0])
            .with_icon(icone),
        ..Default::default()
    };
    eframe::run_native(
        crate::NOME,
        opcoes,
        Box::new(|contexto| {
            contexto.egui_ctx.all_styles_mut(|estilo| {
                // Texto selecionável roubaria o clique das linhas da lista.
                estilo.interaction.selectable_labels = false;
                // Contorno nas caixas e botões e texto mais forte que o padrão.
                let controles = &mut estilo.visuals.widgets;
                let texto = controles.inactive.fg_stroke.color;
                controles.inactive.bg_stroke = egui::Stroke::new(1.0, texto.gamma_multiply(0.5));
                controles.noninteractive.fg_stroke.color = texto;
            });
            Ok(Box::new(Janela::nova(pasta, config, &contexto.egui_ctx)))
        }),
    )
    .map_err(|erro| {
        let comando = crate::COMANDO;
        tf!(
            "Could not open the window: {erro}\n\n\
             The terminal mode does not depend on graphics: {comando} --cli",
            "Não foi possível abrir a janela: {erro}\n\n\
             O modo terminal não depende de vídeo: {comando} --cli"
        )
    })
}

struct Janela {
    sessao: Sessao,
    miniaturas: Miniaturas<egui::TextureHandle>,
    selecionada: Option<usize>,
    /// Rolar a lista até a linha selecionada no próximo desenho.
    rolar: bool,
    /// Resposta da caixa "escolher pasta", que roda em outra thread.
    escolhendo: Option<Receiver<Option<PathBuf>>>,
    /// Pediram para fechar durante um trabalho; fecha quando ele parar.
    fechar_ao_terminar: bool,
    /// Tema em uso. Se for diferente do configurado, é hora de trocar.
    tema: Tema,
    configurando: bool,
    /// O sistema está no escuro? Vale quando o tema é automático.
    sistema_escuro: Option<bool>,
    /// Resposta da consulta ao sistema, feita em outra thread.
    consultando_tema: Option<Receiver<Option<bool>>>,
    /// Foco e tema informados pela janela na última consulta. Se mudarem, é
    /// hora de consultar de novo.
    visto: (bool, Option<egui::Theme>),
}

impl eframe::App for Janela {
    /// Roda antes de cada desenho e informa ao egui qual é o tema do sistema.
    /// Sozinho ele não descobre isso no Linux, e no Windows fica com um valor
    /// antigo se o tema do sistema mudar enquanto outro estiver fixado aqui.
    fn raw_input_hook(&mut self, ctx: &egui::Context, entrada: &mut egui::RawInput) {
        let agora = (entrada.focused, entrada.system_theme);
        if agora != self.visto {
            self.visto = agora;
            self.consultar_tema(ctx);
        }
        self.receber_tema(Duration::ZERO);
        let escuro = self.sistema_escuro.unwrap_or(entrada.system_theme == Some(egui::Theme::Dark));
        entrada.system_theme = Some(if escuro { egui::Theme::Dark } else { egui::Theme::Light });
    }

    fn ui(&mut self, ui: &mut egui::Ui, quadro: &mut eframe::Frame) {
        self.sessao.atualizar();
        self.receber_pasta();
        self.miniaturas.virar_rodada(|imagem| textura(ui.ctx(), &imagem));
        self.cuidar_do_fechamento(ui.ctx());
        self.teclado(ui.ctx());

        egui::Panel::top("topo").show(ui, |ui| self.topo(ui, quadro));
        egui::Panel::bottom("rodape").show(ui, |ui| self.rodape(ui));
        egui::CentralPanel::default().show(ui, |ui| self.lista(ui));
        self.dialogos(ui.ctx());

        if self.miniaturas.carregando() {
            // Os pedidos feitos neste desenho são publicados no próximo.
            ui.ctx().request_repaint_after(Duration::from_millis(30));
        }
        if self.sessao.ocupada() || self.escolhendo.is_some() {
            // Sem isto a tela só seria redesenhada ao mexer o mouse.
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
    }
}

impl Janela {
    fn nova(pasta: Option<PathBuf>, config: Configuracoes, ctx: &egui::Context) -> Janela {
        let tema = config.tema;
        ctx.set_theme(preferencia(tema));
        let ao_carregar = ctx.clone();
        let mut janela = Janela {
            sessao: Sessao::nova(pasta, config),
            miniaturas: Miniaturas::novas(move || ao_carregar.request_repaint()),
            selecionada: None,
            rolar: false,
            escolhendo: None,
            fechar_ao_terminar: false,
            tema,
            configurando: false,
            sistema_escuro: None,
            consultando_tema: None,
            visto: (false, None),
        };
        // Uma espera curta evita que a janela pisque no tema errado ao abrir.
        janela.consultar_tema(ctx);
        janela.receber_tema(Duration::from_millis(300));
        janela
    }

    // ----------------------------------------------------------------- tema

    fn consultar_tema(&mut self, ctx: &egui::Context) {
        let (envio, chegada) = channel();
        self.consultando_tema = Some(chegada);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = envio.send(tema::sistema_escuro());
            ctx.request_repaint();
        });
    }

    fn receber_tema(&mut self, espera: Duration) {
        let Some(chegada) = &self.consultando_tema else { return };
        if let Ok(resposta) = chegada.recv_timeout(espera) {
            self.sistema_escuro = resposta;
            self.consultando_tema = None;
        }
    }

    fn aplicar_tema(&mut self, ctx: &egui::Context) {
        let escolhido = self.sessao.config.tema;
        if self.tema != escolhido {
            self.tema = escolhido;
            ctx.set_theme(preferencia(escolhido));
            self.consultar_tema(ctx);
        }
    }

    // --------------------------------------------------------------- partes

    fn topo(&mut self, ui: &mut egui::Ui, quadro: &eframe::Frame) {
        let livre = !self.sessao.ocupada();
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(t("Folder:", "Pasta:"));
            // Da direita para a esquerda, para o campo ocupar o que sobrar.
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add_enabled(!livre, Button::new(t("Cancel", "Cancelar"))).clicked() {
                    self.sessao.cancelar();
                }
                let mut procurar = ui.add_enabled(livre, Button::new(t("Search", "Procurar"))).clicked();
                let pode_escolher = livre && self.escolhendo.is_none();
                if ui.add_enabled(pode_escolher, Button::new(t("Browse…", "Escolher…"))).clicked() {
                    self.escolher_pasta(ui.ctx(), quadro);
                }
                let campo = egui::TextEdit::singleline(&mut self.sessao.pasta)
                    .desired_width(f32::INFINITY)
                    .hint_text(t("Type the path or click Browse", "Digite o caminho ou clique em Escolher"));
                let campo = ui.add_enabled(livre, campo);
                procurar |= campo.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if procurar {
                    self.selecionada = None;
                    self.sessao.pedir_busca();
                }
            });
        });
        ui.horizontal(|ui| {
            ui.add_enabled_ui(livre, |ui| {
                let opcoes = &mut self.sessao.opcoes;
                ui.checkbox(&mut opcoes.ocultos, t("Include hidden files and folders", "Incluir arquivos e pastas ocultos"));
                ui.add_space(10.0);
                ui.checkbox(&mut opcoes.vazios, t("Include empty files (0 bytes)", "Incluir arquivos vazios (0 bytes)"));
                ui.add_space(10.0);
                ui.checkbox(&mut opcoes.pastas_vazias, t("Find empty folders", "Procurar pastas vazias"))
                    .on_hover_text(t(
                        "Folders with no files at all, not even in subfolders.",
                        "Pastas sem nenhum arquivo, nem nas subpastas.",
                    ));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button(t("Settings", "Configurações")).clicked() {
                    self.configurando = true;
                }
            });
        });
        ui.add_space(4.0);
    }

    fn rodape(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let andamento = self.sessao.andamento();
                if let Some((_, fracao)) = &andamento {
                    match fracao {
                        Some(f) => {
                            ui.add(egui::ProgressBar::new(*f).desired_width(200.0).show_percentage());
                        }
                        None => {
                            ui.spinner();
                        }
                    }
                } else if !self.sessao.avisos.is_empty() {
                    let texto = tf!("Warnings ({})", "Avisos ({})", self.sessao.avisos.len());
                    if ui.button(texto).clicked() {
                        self.sessao.mostrar_avisos = true;
                    }
                }
                let texto = andamento.map_or_else(|| self.sessao.situacao.clone(), |(t, _)| t);
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(Label::new(texto).truncate());
                });
            });
        });
        ui.add_space(4.0);
        let livre = !self.sessao.ocupada();
        if self.sessao.buscou_pastas && livre {
            self.caixa_das_pastas(ui);
            ui.add_space(4.0);
        }
        ui.horizontal(|ui| {
            let ativo = livre && !self.sessao.grupos.is_empty();
            ui.label(t("Select all except:", "Selecionar todos, menos:"));
            let antigo = ui
                .add_enabled(ativo, Button::new(t("the oldest", "o mais antigo")))
                .on_hover_text(t(
                    "In every group, the file with the oldest date is left out, whatever its name.",
                    "Em todos os grupos, fica desmarcado o de data mais antiga, seja qual for o nome.",
                ));
            if antigo.clicked() {
                self.sessao.marcar_todos(Fica::MaisAntigo);
            }
            let original = ui
                .add_enabled(ativo, Button::new(t("the original", "o original")))
                .on_hover_text(t(
                    "In every group, the file whose name has no copy mark is left out. If the names \
                     do not decide, the oldest.",
                    "Em todos os grupos, fica desmarcado o de nome sem marca de cópia. Se o nome não \
                     decidir, o mais antigo.",
                ));
            if original.clicked() {
                self.sessao.marcar_todos(Fica::Original);
            }
            ui.add_space(8.0);
            let marcado = self.sessao.resumo_dos_marcados();
            let algo = livre && marcado.is_some();
            if ui.add_enabled(algo, Button::new(t("Clear all", "Desmarcar todos"))).clicked() {
                self.sessao.desmarcar_todos();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let botao = match marcado {
                    None => Button::new(t("Delete selected", "Apagar marcados")),
                    Some(resumo) => {
                        let texto = tf!("Delete {resumo}", "Apagar {resumo}");
                        let texto = RichText::new(texto).color(Color32::WHITE);
                        Button::new(texto).fill(VERMELHO_BOTAO)
                    }
                };
                if ui.add_enabled(algo, botao).clicked() {
                    self.sessao.pedir_exclusao();
                }
                ui.add_space(8.0);
                let caixa = Checkbox::new(
                    &mut self.sessao.lixeira,
                    tf!("Move to the {BIN}", "Mandar para a Lixeira"),
                );
                ui.add_enabled(livre, caixa);
            });
        });
        ui.add_space(6.0);
    }

    /// Marca ou desmarca todas as pastas vazias. Só existe quando a última busca
    /// procurou por elas.
    fn caixa_das_pastas(&mut self, ui: &mut egui::Ui) {
        let total = self.sessao.pastas_vazias.len();
        if total == 0 {
            ui.add_enabled(false, Checkbox::new(&mut false, t("No empty folders found", "Nenhuma pasta vazia encontrada")));
            return;
        }
        let marca = self.sessao.marca(Linha::Pastas);
        let mut cheia = marca == Marca::Cheia;
        let texto = tf!(
            "Select all empty folders ({})",
            "Marcar todas as pastas vazias ({})",
            milhar(total as u64)
        );
        let caixa = Checkbox::new(&mut cheia, texto).indeterminate(marca == Marca::Parcial);
        if ui.add(caixa).clicked() {
            self.sessao.alternar(Linha::Pastas);
        }
    }

    fn lista(&mut self, ui: &mut egui::Ui) {
        let linhas = self.sessao.linhas();
        if linhas.is_empty() {
            return;
        }
        // Ações anotadas durante o desenho e feitas depois dele, porque o
        // desenho só empresta a sessão para leitura.
        let (mut alternar, mut abrir, mut dobrar) = (None, None, None);
        let vermelho = if ui.visuals().dark_mode { Color32::from_rgb(255, 120, 110) } else { VERMELHO_TEXTO };
        let verde = if ui.visuals().dark_mode { Color32::from_rgb(120, 210, 130) } else { VERDE_TEXTO };

        // Colunas de largura fixa somam cerca de 690; o resto é do nome e da pasta.
        let sobra = (ui.available_width() - 715.0).max(300.0);
        let mut tabela = TableBuilder::new(ui)
            .striped(false)
            .sense(Sense::click())
            .cell_layout(Layout::left_to_right(Align::Center))
            .auto_shrink(false)
            .column(Column::initial(sobra * 0.52).at_least(150.0).resizable(true).clip(true))
            .column(Column::initial(sobra * 0.48).at_least(100.0).resizable(true).clip(true))
            .column(Column::exact(44.0))
            .column(Column::exact(76.0))
            .column(Column::exact(136.0))
            .column(Column::exact(136.0))
            .column(Column::remainder().at_least(150.0).clip(true));
        if std::mem::take(&mut self.rolar) {
            if let Some(i) = self.selecionada {
                tabela = tabela.scroll_to_row(i, None);
            }
        }
        let tabela = tabela.header(ALTURA_LINHA, |mut cabecalho| {
            for titulo in [
                t("File", "Arquivo"),
                t("Folder", "Pasta"),
                "",
                t("Size", "Tamanho"),
                t("Modified", "Modificado"),
                t("Created", "Criado"),
                t("Note", "Observação"),
            ] {
                cabecalho.col(|ui| {
                    ui.strong(titulo);
                });
            }
        });
        let sessao = &self.sessao;
        let livre = !sessao.ocupada();
        let selecionada = &mut self.selecionada;
        let miniaturas = &mut self.miniaturas;
        let alturas = linhas.iter().map(|linha| match linha {
            Linha::Arquivo(g, _) if sessao.grupos[*g].imagem => ALTURA_IMAGEM,
            _ => ALTURA_LINHA,
        });
        // Só as linhas visíveis são desenhadas, então listas enormes não pesam.
        tabela.body(|corpo| {
            corpo.heterogeneous_rows(alturas, |mut desenho| {
                let i = desenho.index();
                let linha = linhas[i];
                desenho.set_selected(*selecionada == Some(i));
                let marca = sessao.marca(linha);
                let mut seta = |ui: &mut egui::Ui, aberto: bool| {
                    let (_, area) = ui.allocate_exact_size([16.0, 16.0].into(), Sense::click());
                    let abertura = if aberto { 1.0 } else { 0.0 };
                    egui::collapsing_header::paint_default_icon(ui, abertura, &area);
                    if area.clicked() {
                        dobrar = Some(linha);
                    }
                };
                let pintar = |texto: String| {
                    let texto = RichText::new(texto);
                    if marca == Marca::Cheia { texto.color(vermelho) } else { texto }
                };
                let caixa = |ui: &mut egui::Ui| {
                    let mut cheia = marca == Marca::Cheia;
                    let caixa = Checkbox::without_text(&mut cheia)
                        .indeterminate(marca == Marca::Parcial);
                    ui.add_enabled(livre, caixa).clicked()
                };
                match linha {
                    Linha::Pastas => {
                        desenho.col(|ui| {
                            seta(ui, sessao.pastas_abertas);
                            if caixa(ui) {
                                alternar = Some(linha);
                            }
                            let titulo = RichText::new(sessao.titulo_das_pastas()).strong();
                            ui.add(Label::new(titulo).truncate());
                        });
                        for _ in 0..6 {
                            desenho.col(|_| {});
                        }
                    }
                    Linha::Pasta(p) => {
                        let pasta = &sessao.pastas_vazias[p];
                        desenho.col(|ui| {
                            ui.add_space(24.0);
                            if caixa(ui) {
                                alternar = Some(linha);
                            }
                            ui.add(Label::new(pintar(pasta.nome())).truncate());
                        });
                        desenho.col(|ui| {
                            ui.add(Label::new(pintar(pasta.pasta())).truncate());
                        });
                        desenho.col(|ui| {
                            let dica = t("Open in the file manager", "Abrir no gerenciador de arquivos");
                            if ui.link(t("Open", "Abrir")).on_hover_text(dica).clicked() {
                                abrir = Some(linha);
                            }
                        });
                        desenho.col(|_| {});
                        desenho.col(|ui| {
                            ui.label(pintar(data(Some(pasta.modificado))));
                        });
                        desenho.col(|ui| {
                            ui.label(pintar(data(pasta.criado)));
                        });
                        desenho.col(|ui| {
                            ui.add(Label::new(sessao.observacao_da_pasta(p)).truncate());
                        });
                    }
                    Linha::Grupo(g) => {
                        desenho.col(|ui| {
                            seta(ui, sessao.grupos[g].aberto);
                            if caixa(ui) {
                                alternar = Some(linha);
                            }
                            let quantos = tf!(
                                "{} identical files",
                                "{} arquivos iguais",
                                sessao.grupos[g].arquivos.len()
                            );
                            ui.add(Label::new(RichText::new(quantos).strong()).truncate());
                        });
                        desenho.col(|ui| {
                            let espaco = tamanho(sessao.grupos[g].desperdicio());
                            let espaco = tf!("{espaco} to free", "{espaco} a liberar");
                            ui.add(Label::new(RichText::new(espaco).strong()).truncate());
                        });
                        for _ in 0..5 {
                            desenho.col(|_| {});
                        }
                    }
                    Linha::Arquivo(g, a) => {
                        let arquivo = &sessao.grupos[g].arquivos[a];
                        desenho.col(|ui| {
                            ui.add_space(24.0);
                            if caixa(ui) {
                                alternar = Some(linha);
                            }
                            if sessao.grupos[g].imagem {
                                // O conteúdo do grupo é um só, então a miniatura também.
                                let caminho = &sessao.grupos[g].arquivos[0].caminho;
                                mostrar_miniatura(ui, miniaturas.obter(caminho));
                            }
                            ui.add(Label::new(pintar(arquivo.nome())).truncate());
                        });
                        desenho.col(|ui| {
                            ui.add(Label::new(pintar(arquivo.pasta())).truncate());
                        });
                        desenho.col(|ui| {
                            let dica = t("Open in the default program", "Abrir no programa padrão do sistema");
                            if ui.link(t("Open", "Abrir")).on_hover_text(dica).clicked() {
                                abrir = Some(linha);
                            }
                        });
                        desenho.col(|ui| {
                            ui.label(pintar(tamanho(arquivo.tamanho)));
                        });
                        desenho.col(|ui| {
                            ui.label(pintar(data(Some(arquivo.modificado))));
                        });
                        desenho.col(|ui| {
                            ui.label(pintar(data(arquivo.criado)));
                        });
                        desenho.col(|ui| {
                            let texto = RichText::new(sessao.observacao(g, a)).color(verde);
                            ui.add(Label::new(texto).truncate());
                        });
                    }
                }
                let resposta = desenho.response();
                if resposta.clicked() {
                    *selecionada = Some(i);
                }
                if resposta.double_clicked() {
                    abrir = Some(linha);
                }
            });
        });

        if let Some(linha) = alternar {
            self.sessao.alternar(linha);
        }
        if let Some(linha) = abrir {
            self.sessao.abrir(linha);
        }
        if let Some(linha) = dobrar {
            self.sessao.dobrar(linha);
            self.selecionada = None;
        }
    }

    // ------------------------------------------------------------- diálogos

    fn dialogos(&mut self, ctx: &egui::Context) {
        if let Some(pergunta) = &self.sessao.pergunta {
            let texto = pergunta.texto.clone();
            let mut resposta = None;
            let modal = egui::Modal::new(egui::Id::unique("pergunta")).show(ctx, |ui| {
                ui.set_width(440.0);
                ui.label(RichText::new(texto).size(14.0));
                ui.add_space(12.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button(t("   No   ", "   Não   ")).clicked() {
                        resposta = Some(false);
                    }
                    if ui.button(t("   Yes   ", "   Sim   ")).clicked() {
                        resposta = Some(true);
                    }
                });
            });
            // Esc ou clique fora valem como "não".
            if resposta.is_none() && modal.should_close() {
                resposta = Some(false);
            }
            if let Some(sim) = resposta {
                self.sessao.responder(sim);
            }
        } else if self.sessao.mostrar_avisos {
            let avisos = &self.sessao.avisos;
            let mut fechar = false;
            let modal = egui::Modal::new(egui::Id::unique("avisos")).show(ctx, |ui| {
                ui.set_width(680.0);
                ui.strong(t(
                    "These items were not checked or not deleted:",
                    "Estes itens não foram verificados ou não foram apagados:",
                ));
                ui.add_space(6.0);
                let altura = 40.0;
                egui::ScrollArea::vertical().max_height(320.0).auto_shrink([false, true]).show_rows(
                    ui,
                    altura,
                    avisos.len(),
                    |ui, faixa| {
                        for (caminho, motivo) in &avisos[faixa] {
                            ui.allocate_ui([ui.available_width(), altura].into(), |ui| {
                                ui.set_min_height(altura);
                                ui.vertical(|ui| {
                                    ui.add(Label::new(caminho.to_string_lossy()).truncate());
                                    ui.add(Label::new(RichText::new(motivo).weak()).truncate());
                                });
                            });
                        }
                    },
                );
                ui.add_space(8.0);
                fechar = ui.button(t("Close", "Fechar")).clicked();
            });
            if fechar || modal.should_close() {
                self.sessao.mostrar_avisos = false;
            }
        } else if self.configurando {
            self.configuracoes(ctx);
        }
    }

    /// Menu de configurações. Cada item de [`Ajuste`] vira uma linha, então uma
    /// opção nova aparece aqui sem mudar o desenho.
    fn configuracoes(&mut self, ctx: &egui::Context) {
        let mut mudanca = None;
        let mut fechar = false;
        let modal = egui::Modal::new(egui::Id::unique("configuracoes")).show(ctx, |ui| {
            ui.set_width(400.0);
            ui.heading(t("Settings", "Configurações"));
            ui.add_space(10.0);
            egui::Grid::new("ajustes").num_columns(2).spacing([24.0, 10.0]).show(ui, |ui| {
                for ajuste in Ajuste::TODOS {
                    ui.label(ajuste.titulo());
                    let (opcoes, atual) = (ajuste.opcoes(), self.sessao.config.escolhida(ajuste));
                    egui::ComboBox::from_id_salt(ajuste as usize)
                        .selected_text(opcoes[atual])
                        .width(200.0)
                        .show_ui(ui, |ui| {
                            for (i, nome) in opcoes.iter().enumerate() {
                                if ui.selectable_label(i == atual, *nome).clicked() && i != atual {
                                    mudanca = Some((ajuste, i));
                                }
                            }
                        });
                    ui.end_row();
                }
            });
            ui.add_space(10.0);
            ui.separator();
            ui.label(format!("{} {}", crate::NOME, env!("CARGO_PKG_VERSION")));
            ui.horizontal(|ui| {
                ui.label(t("Author:", "Autor:"));
                if ui.link(crate::AUTOR).on_hover_text(crate::SITE_DO_AUTOR).clicked() {
                    self.sessao.abrir_site_do_autor();
                }
            });
            ui.label(t("MIT License", "Licença MIT"));
            ui.add_space(8.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                fechar = ui.button(t("Close", "Fechar")).clicked();
            });
        });
        if let Some((ajuste, opcao)) = mudanca {
            self.sessao.configurar(ajuste, opcao);
            self.aplicar_tema(ctx);
        }
        if fechar || modal.should_close() {
            self.configurando = false;
        }
    }

    /// Abre a caixa do sistema em outra thread, para a janela não travar.
    fn escolher_pasta(&mut self, ctx: &egui::Context, quadro: &eframe::Frame) {
        let mut caixa = rfd::FileDialog::new().set_title(t("Folder to search", "Pasta onde procurar")).set_parent(quadro);
        let atual = self.sessao.caminho();
        if atual.is_dir() {
            caixa = caixa.set_directory(atual);
        } else if let Some(casa) = std::env::home_dir() {
            caixa = caixa.set_directory(casa);
        }
        let (envio, chegada) = channel();
        self.escolhendo = Some(chegada);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = envio.send(caixa.pick_folder());
            ctx.request_repaint();
        });
    }

    fn receber_pasta(&mut self) {
        let Some(chegada) = &self.escolhendo else { return };
        match chegada.try_recv() {
            Err(TryRecvError::Empty) => return,
            Ok(Some(pasta)) => self.sessao.definir_pasta(pasta),
            Ok(None) | Err(TryRecvError::Disconnected) => {}
        }
        self.escolhendo = None;
    }

    // -------------------------------------------------- teclado e fechamento

    /// Setas andam na lista e espaço marca, quando não há outro controle ativo.
    fn teclado(&mut self, ctx: &egui::Context) {
        let ocupado = ctx.memory(|m| m.focused().is_some());
        if ocupado || self.sessao.pergunta.is_some() || self.sessao.mostrar_avisos || self.configurando {
            return;
        }
        let linhas = self.sessao.linhas();
        if linhas.is_empty() {
            return;
        }
        let ultima = linhas.len() - 1;
        let (passo, espaco) = ctx.input_mut(|entrada| {
            let sem = egui::Modifiers::NONE;
            let baixo = entrada.count_and_consume_key(sem, Key::ArrowDown) as isize
                + 15 * entrada.count_and_consume_key(sem, Key::PageDown) as isize;
            let cima = entrada.count_and_consume_key(sem, Key::ArrowUp) as isize
                + 15 * entrada.count_and_consume_key(sem, Key::PageUp) as isize;
            (baixo - cima, entrada.consume_key(sem, Key::Space))
        });
        if passo != 0 {
            let nova = match self.selecionada {
                Some(i) => i.saturating_add_signed(passo).min(ultima),
                None => 0,
            };
            self.selecionada = Some(nova);
            self.rolar = true;
        }
        if let Some(linha) = self.selecionada.and_then(|i| linhas.get(i)).filter(|_| espaco) {
            self.sessao.alternar(*linha);
        }
    }

    /// Fechar no meio de uma exclusão espera o arquivo atual terminar.
    fn cuidar_do_fechamento(&mut self, ctx: &egui::Context) {
        if !self.sessao.ocupada() {
            if std::mem::take(&mut self.fechar_ao_terminar) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        } else if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.sessao.cancelar();
            self.fechar_ao_terminar = true;
        }
    }
}

fn preferencia(tema: Tema) -> egui::ThemePreference {
    match tema {
        Tema::Automatico => egui::ThemePreference::System,
        Tema::Claro => egui::ThemePreference::Light,
        Tema::Escuro => egui::ThemePreference::Dark,
    }
}

fn textura(ctx: &egui::Context, imagem: &Imagem) -> egui::TextureHandle {
    let cores =
        egui::ColorImage::from_rgba_unmultiplied([imagem.largura, imagem.altura], &imagem.rgba);
    // Com mipmap a redução para o tamanho da lista fica suave.
    let opcoes = egui::TextureOptions {
        mipmap_mode: Some(egui::TextureFilter::Linear),
        ..egui::TextureOptions::LINEAR
    };
    ctx.load_texture("miniatura", cores, opcoes)
}

/// Quadradinho da lista. Com o mouse em cima, mostra a imagem maior.
fn mostrar_miniatura(ui: &mut egui::Ui, previa: Previa<egui::TextureHandle>) {
    let lado = ALTURA_IMAGEM - 6.0;
    let (area, resposta) = ui.allocate_exact_size([lado, lado].into(), Sense::hover());
    match previa {
        Previa::Pronta(textura) => {
            let tamanho = textura.resolution_vec2();
            // Cabe no quadrado sem distorcer; imagem pequena não é ampliada.
            let escala = (lado / tamanho.max_elem()).min(1.0);
            let onde = egui::Rect::from_center_size(area.center(), tamanho * escala);
            let inteira = egui::Rect::from_min_max([0.0, 0.0].into(), [1.0, 1.0].into());
            ui.painter().image(textura.id(), onde, inteira, Color32::WHITE);
            resposta.on_hover_ui(|ui| {
                ui.image((textura.id(), tamanho));
            });
        }
        Previa::Carregando => {
            ui.painter().rect_filled(area.shrink(4.0), 3.0, ui.visuals().faint_bg_color);
        }
        Previa::Falhou => {
            let (fonte, cor) = (egui::FontId::proportional(18.0), ui.visuals().weak_text_color());
            ui.painter().text(area.center(), egui::Align2::CENTER_CENTER, "?", fonte, cor);
            resposta.on_hover_text(t("Could not show this image", "Não foi possível mostrar esta imagem"));
        }
    }
}

const VERMELHO_BOTAO: Color32 = Color32::from_rgb(185, 28, 28);
const VERMELHO_TEXTO: Color32 = Color32::from_rgb(185, 28, 28);
const VERDE_TEXTO: Color32 = Color32::from_rgb(21, 110, 50);

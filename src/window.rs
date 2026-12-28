//! Window screen, drawn with egui.
//!
//! egui redraws the whole screen on every event: there are no stored "button"
//! objects, only code that draws and responds to the click on the same line.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::Duration;

use eframe::egui;
use egui::{Align, Button, Checkbox, Color32, Key, Label, Layout, RichText, Sense};
use egui_extras::{Column, TableBuilder};

use crate::config::{Setting, Settings};
use crate::engine::Keep;
use crate::format::{date, size, thousands};
use crate::language::{t, tf, BIN};
use crate::session::{Mark, Row, Session};
use crate::theme::{self, Theme};
use crate::thumbnail::{Image, Preview, Thumbnails};

const ROW_HEIGHT: f32 = 24.0;
/// Rows with a thumbnail are taller.
const IMAGE_HEIGHT: f32 = 48.0;

pub fn open(folder: Option<PathBuf>, config: Settings) -> Result<(), String> {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../resources/icon.png"))
        .expect("icon built into the program");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(crate::NAME)
            .with_app_id(crate::COMMAND)
            .with_inner_size([1160.0, 700.0])
            .with_min_inner_size([860.0, 400.0])
            .with_icon(icon),
        ..Default::default()
    };
    eframe::run_native(
        crate::NAME,
        options,
        Box::new(|context| {
            context.egui_ctx.all_styles_mut(|style| {
                // Selectable text would steal the clicks from the list rows.
                style.interaction.selectable_labels = false;
                // Outline on boxes and buttons, and text stronger than the default.
                let widgets = &mut style.visuals.widgets;
                let text = widgets.inactive.fg_stroke.color;
                widgets.inactive.bg_stroke = egui::Stroke::new(1.0, text.gamma_multiply(0.5));
                widgets.noninteractive.fg_stroke.color = text;
            });
            Ok(Box::new(Window::new(folder, config, &context.egui_ctx)))
        }),
    )
    .map_err(|error| {
        let command = crate::COMMAND;
        tf!(
            "Could not open the window: {error}\n\n\
             The terminal mode does not depend on graphics: {command} --cli",
            "Não foi possível abrir a janela: {error}\n\n\
             O modo terminal não depende de vídeo: {command} --cli"
        )
    })
}

struct Window {
    session: Session,
    thumbnails: Thumbnails<egui::TextureHandle>,
    highlighted: Option<usize>,
    /// Scroll the list to the highlighted row on the next draw.
    scroll: bool,
    /// Reply from the "choose folder" dialog, which runs in another thread.
    choosing: Option<Receiver<Option<PathBuf>>>,
    /// Asked to close while working; closes when the work stops.
    close_when_done: bool,
    /// Theme in use. If it differs from the configured one, it is time to
    /// switch.
    theme: Theme,
    settings_open: bool,
    /// Is the system dark? Used when the theme is automatic.
    system_dark: Option<bool>,
    /// Reply of the query to the system, made in another thread.
    querying_theme: Option<Receiver<Option<bool>>>,
    /// Focus and theme reported by the window in the last query. If they
    /// change, it is time to query again.
    seen: (bool, Option<egui::Theme>),
}

impl eframe::App for Window {
    /// Runs before each draw and tells egui what the system theme is. On its
    /// own it does not find out on Linux, and on Windows it keeps an old value
    /// if the system theme changes while another one is fixed here.
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        let now = (input.focused, input.system_theme);
        if now != self.seen {
            self.seen = now;
            self.query_theme(ctx);
        }
        self.receive_theme(Duration::ZERO);
        let dark = self.system_dark.unwrap_or(input.system_theme == Some(egui::Theme::Dark));
        input.system_theme = Some(if dark { egui::Theme::Dark } else { egui::Theme::Light });
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.session.update();
        self.receive_folder();
        self.thumbnails.turn_round(|image| texture(ui.ctx(), &image));
        self.handle_closing(ui.ctx());
        self.keyboard(ui.ctx());

        egui::Panel::top("top").show(ui, |ui| self.top_bar(ui, frame));
        egui::Panel::bottom("footer").show(ui, |ui| self.footer(ui));
        egui::CentralPanel::default().show(ui, |ui| self.list(ui));
        self.dialogs(ui.ctx());

        if self.thumbnails.loading() {
            // The requests made in this draw are published in the next one.
            ui.ctx().request_repaint_after(Duration::from_millis(30));
        }
        if let Some(left) = self.session.notice_left() {
            // Redraws when the message has to disappear.
            ui.ctx().request_repaint_after(left);
        }
        if self.session.busy() || self.choosing.is_some() {
            // Without this the screen would only be redrawn when the mouse moves.
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
    }
}

impl Window {
    fn new(folder: Option<PathBuf>, config: Settings, ctx: &egui::Context) -> Window {
        let theme = config.theme;
        ctx.set_theme(preference(theme));
        let on_load = ctx.clone();
        let mut window = Window {
            session: Session::new(folder, config),
            thumbnails: Thumbnails::new(move || on_load.request_repaint()),
            highlighted: None,
            scroll: false,
            choosing: None,
            close_when_done: false,
            theme,
            settings_open: false,
            system_dark: None,
            querying_theme: None,
            seen: (false, None),
        };
        // A short wait keeps the window from flashing in the wrong theme on opening.
        window.query_theme(ctx);
        window.receive_theme(Duration::from_millis(300));
        window
    }

    // ------------------------------------------------------------------------- theme

    fn query_theme(&mut self, ctx: &egui::Context) {
        let (sender, incoming) = channel();
        self.querying_theme = Some(incoming);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = sender.send(theme::system_dark());
            ctx.request_repaint();
        });
    }

    fn receive_theme(&mut self, wait_time: Duration) {
        let Some(incoming) = &self.querying_theme else { return };
        if let Ok(reply) = incoming.recv_timeout(wait_time) {
            self.system_dark = reply;
            self.querying_theme = None;
        }
    }

    fn apply_theme(&mut self, ctx: &egui::Context) {
        let chosen = self.session.config.theme;
        if self.theme != chosen {
            self.theme = chosen;
            ctx.set_theme(preference(chosen));
            self.query_theme(ctx);
        }
    }

    // ------------------------------------------------------------------------- parts

    fn top_bar(&mut self, ui: &mut egui::Ui, frame: &eframe::Frame) {
        let idle = !self.session.busy();
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(t("Folder:", "Pasta:"));
            // From right to left, so the field takes whatever space is left.
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add_enabled(!idle, Button::new(t("Cancel", "Cancelar"))).clicked() {
                    self.session.cancel();
                }
                let mut search = ui.add_enabled(idle, Button::new(t("Search", "Procurar"))).clicked();
                let can_choose = idle && self.choosing.is_none();
                if ui.add_enabled(can_choose, Button::new(t("Browse…", "Escolher…"))).clicked() {
                    self.choose_folder(ui.ctx(), frame);
                }
                let field = egui::TextEdit::singleline(&mut self.session.folder)
                    .desired_width(f32::INFINITY)
                    .hint_text(t("Type the path or click Browse", "Digite o caminho ou clique em Escolher"));
                let field = ui.add_enabled(idle, field);
                search |= field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if search {
                    self.highlighted = None;
                    self.session.request_search();
                }
            });
        });
        ui.horizontal(|ui| {
            ui.add_enabled_ui(idle, |ui| {
                let options = &mut self.session.options;
                ui.checkbox(
                    &mut options.hidden,
                    t("Include hidden files and folders", "Incluir arquivos e pastas ocultos"),
                );
                ui.add_space(10.0);
                ui.checkbox(
                    &mut options.empty_files,
                    t("Include empty files (0 bytes)", "Incluir arquivos vazios (0 bytes)"),
                );
                ui.add_space(10.0);
                ui.checkbox(&mut options.empty_folders, t("Find empty folders", "Procurar pastas vazias"))
                    .on_hover_text(t(
                        "Folders with no files at all, not even in subfolders.",
                        "Pastas sem nenhum arquivo, nem nas subpastas.",
                    ));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button(t("Settings", "Configurações")).clicked() {
                    self.settings_open = true;
                }
            });
        });
        ui.add_space(4.0);
    }

    fn footer(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let progress_text = self.session.progress_text();
                if let Some((_, fraction)) = &progress_text {
                    match fraction {
                        Some(f) => {
                            ui.add(egui::ProgressBar::new(*f).desired_width(200.0).show_percentage());
                        }
                        None => {
                            ui.spinner();
                        }
                    }
                } else if !self.session.warnings.is_empty() {
                    let text = tf!("Warnings ({})", "Avisos ({})", self.session.warnings.len());
                    if ui.button(text).clicked() {
                        self.session.show_warnings = true;
                    }
                }
                let text = progress_text.map_or_else(|| self.session.message().to_string(), |(t, _)| t);
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(Label::new(text).truncate());
                });
            });
        });
        ui.add_space(4.0);
        let idle = !self.session.busy();
        if self.session.searched_folders && idle {
            self.folders_check_box(ui);
            ui.add_space(4.0);
        }
        ui.horizontal(|ui| {
            let active = idle && !self.session.groups.is_empty();
            ui.label(t("Select all except:", "Selecionar todos, menos:"));
            let old = ui.add_enabled(active, Button::new(t("the oldest", "o mais antigo"))).on_hover_text(t(
                "In every group, the file with the oldest date is left out, whatever its name.",
                "Em todos os grupos, fica desmarcado o de data mais antiga, seja qual for o nome.",
            ));
            if old.clicked() {
                self.session.select_all(Keep::Oldest);
            }
            let original = ui.add_enabled(active, Button::new(t("the original", "o original"))).on_hover_text(t(
                "In every group, the file whose name has no copy mark is left out. If the names \
                     do not decide, the oldest.",
                "Em todos os grupos, fica desmarcado o de nome sem marca de cópia. Se o nome não \
                     decidir, o mais antigo.",
            ));
            if original.clicked() {
                self.session.select_all(Keep::Original);
            }
            ui.add_space(8.0);
            let summary = self.session.selection_summary();
            let something = idle && summary.is_some();
            if ui.add_enabled(something, Button::new(t("Clear all", "Desmarcar todos"))).clicked() {
                self.session.clear_all();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let button = match summary {
                    None => Button::new(t("Delete selected", "Apagar marcados")),
                    Some(summary) => {
                        let text = tf!("Delete {summary}", "Apagar {summary}");
                        let text = RichText::new(text).color(Color32::WHITE);
                        Button::new(text).fill(RED_BUTTON)
                    }
                };
                if ui.add_enabled(something, button).clicked() {
                    self.session.request_deletion();
                }
                ui.add_space(8.0);
                let check_box =
                    Checkbox::new(&mut self.session.recycle, tf!("Move to the {BIN}", "Mandar para a Lixeira"));
                ui.add_enabled(idle, check_box);
            });
        });
        ui.add_space(6.0);
    }

    /// Selects or clears all the empty folders. Only exists when the last
    /// search looked for them.
    fn folders_check_box(&mut self, ui: &mut egui::Ui) {
        let total = self.session.empty_folders.len();
        if total == 0 {
            ui.add_enabled(
                false,
                Checkbox::new(&mut false, t("No empty folders found", "Nenhuma pasta vazia encontrada")),
            );
            return;
        }
        let mark = self.session.mark(Row::Folders);
        let mut full = mark == Mark::Full;
        let text = tf!("Select all empty folders ({})", "Marcar todas as pastas vazias ({})", thousands(total as u64));
        let check_box = Checkbox::new(&mut full, text).indeterminate(mark == Mark::Partial);
        if ui.add(check_box).clicked() {
            self.session.toggle(Row::Folders);
        }
    }

    fn list(&mut self, ui: &mut egui::Ui) {
        let rows = self.session.rows();
        if rows.is_empty() {
            return;
        }
        // Actions noted during the drawing and done after it, because the drawing only
        // borrows the session for reading.
        let (mut toggle, mut open, mut fold) = (None, None, None);
        let red = if ui.visuals().dark_mode { Color32::from_rgb(255, 120, 110) } else { RED_TEXT };
        let green = if ui.visuals().dark_mode { Color32::from_rgb(120, 210, 130) } else { GREEN_TEXT };

        // The fixed-width columns add up to about 690; the rest goes to the name and the
        // folder.
        let leftover = (ui.available_width() - 715.0).max(300.0);
        let mut table = TableBuilder::new(ui)
            .striped(false)
            .sense(Sense::click())
            .cell_layout(Layout::left_to_right(Align::Center))
            .auto_shrink(false)
            .column(Column::initial(leftover * 0.52).at_least(150.0).resizable(true).clip(true))
            .column(Column::initial(leftover * 0.48).at_least(100.0).resizable(true).clip(true))
            .column(Column::exact(44.0))
            .column(Column::exact(76.0))
            .column(Column::exact(136.0))
            .column(Column::exact(136.0))
            .column(Column::remainder().at_least(150.0).clip(true));
        if std::mem::take(&mut self.scroll) {
            if let Some(i) = self.highlighted {
                table = table.scroll_to_row(i, None);
            }
        }
        let table = table.header(ROW_HEIGHT, |mut header| {
            for title in [
                t("File", "Arquivo"),
                t("Folder", "Pasta"),
                "",
                t("Size", "Tamanho"),
                t("Modified", "Modificado"),
                t("Created", "Criado"),
                t("Note", "Observação"),
            ] {
                header.col(|ui| {
                    ui.strong(title);
                });
            }
        });
        let session = &self.session;
        let idle = !session.busy();
        let highlighted = &mut self.highlighted;
        let thumbnails = &mut self.thumbnails;
        let heights = rows.iter().map(|row| match row {
            Row::FileEntry(g, _) if session.groups[*g].image => IMAGE_HEIGHT,
            _ => ROW_HEIGHT,
        });
        // Only the visible rows are drawn, so huge lists cost nothing extra.
        table.body(|body| {
            body.heterogeneous_rows(heights, |mut drawing| {
                let i = drawing.index();
                let row = rows[i];
                drawing.set_selected(*highlighted == Some(i));
                let mark = session.mark(row);
                let mut arrow = |ui: &mut egui::Ui, is_open: bool| {
                    let (_, area) = ui.allocate_exact_size([16.0, 16.0].into(), Sense::click());
                    let opening = if is_open { 1.0 } else { 0.0 };
                    egui::collapsing_header::paint_default_icon(ui, opening, &area);
                    if area.clicked() {
                        fold = Some(row);
                    }
                };
                let paint = |text: String| {
                    let text = RichText::new(text);
                    if mark == Mark::Full {
                        text.color(red)
                    } else {
                        text
                    }
                };
                let check_box = |ui: &mut egui::Ui| {
                    let mut full = mark == Mark::Full;
                    let check_box = Checkbox::without_text(&mut full).indeterminate(mark == Mark::Partial);
                    ui.add_enabled(idle, check_box).clicked()
                };
                match row {
                    Row::Folders => {
                        drawing.col(|ui| {
                            arrow(ui, session.folders_open);
                            if check_box(ui) {
                                toggle = Some(row);
                            }
                            let title = RichText::new(session.folders_title()).strong();
                            ui.add(Label::new(title).truncate());
                        });
                        for _ in 0..6 {
                            drawing.col(|_| {});
                        }
                    }
                    Row::Folder(p) => {
                        let folder = &session.empty_folders[p];
                        drawing.col(|ui| {
                            ui.add_space(24.0);
                            if check_box(ui) {
                                toggle = Some(row);
                            }
                            ui.add(Label::new(paint(folder.name())).truncate());
                        });
                        drawing.col(|ui| {
                            ui.add(Label::new(paint(folder.folder())).truncate());
                        });
                        drawing.col(|ui| {
                            let hint = t("Open in the file manager", "Abrir no gerenciador de arquivos");
                            if ui.link(t("Open", "Abrir")).on_hover_text(hint).clicked() {
                                open = Some(row);
                            }
                        });
                        drawing.col(|_| {});
                        drawing.col(|ui| {
                            ui.label(paint(date(Some(folder.modified))));
                        });
                        drawing.col(|ui| {
                            ui.label(paint(date(folder.created)));
                        });
                        drawing.col(|ui| {
                            ui.add(Label::new(session.folder_note(p)).truncate());
                        });
                    }
                    Row::Group(g) => {
                        drawing.col(|ui| {
                            arrow(ui, session.groups[g].is_open);
                            if check_box(ui) {
                                toggle = Some(row);
                            }
                            let how_many =
                                tf!("{} identical files", "{} arquivos iguais", session.groups[g].files.len());
                            ui.add(Label::new(RichText::new(how_many).strong()).truncate());
                        });
                        drawing.col(|ui| {
                            let space = size(session.groups[g].wasted());
                            let space = tf!("{space} to free", "{space} a liberar");
                            ui.add(Label::new(RichText::new(space).strong()).truncate());
                        });
                        for _ in 0..5 {
                            drawing.col(|_| {});
                        }
                    }
                    Row::FileEntry(g, a) => {
                        let file = &session.groups[g].files[a];
                        drawing.col(|ui| {
                            ui.add_space(24.0);
                            if check_box(ui) {
                                toggle = Some(row);
                            }
                            if session.groups[g].image {
                                // The group has a single content, so it has a single
                                // thumbnail too.
                                let path = &session.groups[g].files[0].path;
                                show_thumbnail(ui, thumbnails.get(path));
                            }
                            ui.add(Label::new(paint(file.name())).truncate());
                        });
                        drawing.col(|ui| {
                            ui.add(Label::new(paint(file.folder())).truncate());
                        });
                        drawing.col(|ui| {
                            let hint = t("Open in the default program", "Abrir no programa padrão do sistema");
                            if ui.link(t("Open", "Abrir")).on_hover_text(hint).clicked() {
                                open = Some(row);
                            }
                        });
                        drawing.col(|ui| {
                            ui.label(paint(size(file.size)));
                        });
                        drawing.col(|ui| {
                            ui.label(paint(date(Some(file.modified))));
                        });
                        drawing.col(|ui| {
                            ui.label(paint(date(file.created)));
                        });
                        drawing.col(|ui| {
                            let text = RichText::new(session.note(g, a)).color(green);
                            ui.add(Label::new(text).truncate());
                        });
                    }
                }
                let reply = drawing.response();
                if reply.clicked() {
                    *highlighted = Some(i);
                }
                if reply.double_clicked() {
                    open = Some(row);
                }
            });
        });

        if let Some(row) = toggle {
            self.session.toggle(row);
        }
        if let Some(row) = open {
            self.session.open(row);
        }
        if let Some(row) = fold {
            self.session.fold(row);
            self.highlighted = None;
        }
    }

    // ----------------------------------------------------------------------- dialogs

    fn dialogs(&mut self, ctx: &egui::Context) {
        if let Some(question) = &self.session.question {
            let text = question.text.clone();
            let mut reply = None;
            let modal = egui::Modal::new(egui::Id::unique("question")).show(ctx, |ui| {
                ui.set_width(440.0);
                ui.label(RichText::new(text).size(14.0));
                ui.add_space(12.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button(t("   No   ", "   Não   ")).clicked() {
                        reply = Some(false);
                    }
                    if ui.button(t("   Yes   ", "   Sim   ")).clicked() {
                        reply = Some(true);
                    }
                });
            });
            // Esc or a click outside counts as "no".
            if reply.is_none() && modal.should_close() {
                reply = Some(false);
            }
            if let Some(yes) = reply {
                self.session.answer(yes);
            }
        } else if self.session.show_warnings {
            let warnings = &self.session.warnings;
            let mut close = false;
            let modal = egui::Modal::new(egui::Id::unique("warnings")).show(ctx, |ui| {
                ui.set_width(680.0);
                ui.strong(t(
                    "These items were not checked or not deleted:",
                    "Estes itens não foram verificados ou não foram apagados:",
                ));
                ui.add_space(6.0);
                let height = 40.0;
                egui::ScrollArea::vertical().max_height(320.0).auto_shrink([false, true]).show_rows(
                    ui,
                    height,
                    warnings.len(),
                    |ui, range| {
                        for (path, reason) in &warnings[range] {
                            ui.allocate_ui([ui.available_width(), height].into(), |ui| {
                                ui.set_min_height(height);
                                ui.vertical(|ui| {
                                    ui.add(Label::new(path.to_string_lossy()).truncate());
                                    ui.add(Label::new(RichText::new(reason).weak()).truncate());
                                });
                            });
                        }
                    },
                );
                ui.add_space(8.0);
                close = ui.button(t("Close", "Fechar")).clicked();
            });
            if close || modal.should_close() {
                self.session.show_warnings = false;
            }
        } else if self.settings_open {
            self.settings_menu(ctx);
        }
    }

    /// Settings menu. Each item of [`Setting`] becomes a row, so a new option
    /// shows up here without changing the drawing.
    fn settings_menu(&mut self, ctx: &egui::Context) {
        let mut change = None;
        let mut close = false;
        let modal = egui::Modal::new(egui::Id::unique("settings")).show(ctx, |ui| {
            ui.set_width(400.0);
            ui.heading(t("Settings", "Configurações"));
            ui.add_space(10.0);
            egui::Grid::new("settings_grid").num_columns(2).spacing([24.0, 10.0]).show(ui, |ui| {
                for setting in Setting::ALL {
                    ui.label(setting.title());
                    let (options, current) = (setting.options(), self.session.config.selected_index(setting));
                    egui::ComboBox::from_id_salt(setting as usize)
                        .selected_text(options[current])
                        .width(200.0)
                        .show_ui(ui, |ui| {
                            for (i, name) in options.iter().enumerate() {
                                if ui.selectable_label(i == current, *name).clicked() && i != current {
                                    change = Some((setting, i));
                                }
                            }
                        });
                    ui.end_row();
                }
            });
            ui.add_space(10.0);
            ui.separator();
            ui.label(format!("{} {}", crate::NAME, env!("CARGO_PKG_VERSION")));
            ui.horizontal(|ui| {
                ui.label(t("Author:", "Autor:"));
                if ui.link(crate::AUTHOR).on_hover_text(crate::AUTHOR_SITE).clicked() {
                    self.session.open_author_site();
                }
            });
            ui.label(t("MIT License", "Licença MIT"));
            ui.add_space(8.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                close = ui.button(t("Close", "Fechar")).clicked();
            });
        });
        if let Some((setting, option)) = change {
            self.session.configure(setting, option);
            self.apply_theme(ctx);
        }
        if close || modal.should_close() {
            self.settings_open = false;
        }
    }

    /// Opens the system dialog in another thread, so the window does not
    /// freeze.
    fn choose_folder(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        let mut dialog =
            rfd::FileDialog::new().set_title(t("Folder to search", "Pasta onde procurar")).set_parent(frame);
        let current = self.session.path();
        if current.is_dir() {
            dialog = dialog.set_directory(current);
        } else if let Some(home) = std::env::home_dir() {
            dialog = dialog.set_directory(home);
        }
        let (sender, incoming) = channel();
        self.choosing = Some(incoming);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = sender.send(dialog.pick_folder());
            ctx.request_repaint();
        });
    }

    fn receive_folder(&mut self) {
        let Some(incoming) = &self.choosing else { return };
        match incoming.try_recv() {
            Err(TryRecvError::Empty) => return,
            Ok(Some(folder)) => self.session.set_folder(folder),
            Ok(None) | Err(TryRecvError::Disconnected) => {}
        }
        self.choosing = None;
    }

    // ---------------------------------------------------------- keyboard and closing

    /// Arrows move through the list and space selects, when no other control is
    /// active.
    fn keyboard(&mut self, ctx: &egui::Context) {
        let has_focus = ctx.memory(|m| m.focused().is_some());
        if has_focus || self.session.question.is_some() || self.session.show_warnings || self.settings_open {
            return;
        }
        let rows = self.session.rows();
        if rows.is_empty() {
            return;
        }
        let last = rows.len() - 1;
        let (step, space) = ctx.input_mut(|input| {
            let none = egui::Modifiers::NONE;
            let down = input.count_and_consume_key(none, Key::ArrowDown) as isize
                + 15 * input.count_and_consume_key(none, Key::PageDown) as isize;
            let up = input.count_and_consume_key(none, Key::ArrowUp) as isize
                + 15 * input.count_and_consume_key(none, Key::PageUp) as isize;
            (down - up, input.consume_key(none, Key::Space))
        });
        if step != 0 {
            let new = match self.highlighted {
                Some(i) => i.saturating_add_signed(step).min(last),
                None => 0,
            };
            self.highlighted = Some(new);
            self.scroll = true;
        }
        if let Some(row) = self.highlighted.and_then(|i| rows.get(i)).filter(|_| space) {
            self.session.toggle(*row);
        }
    }

    /// Closing in the middle of a deletion waits for the current file to
    /// finish.
    fn handle_closing(&mut self, ctx: &egui::Context) {
        if !self.session.busy() {
            if std::mem::take(&mut self.close_when_done) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        } else if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.session.cancel();
            self.close_when_done = true;
        }
    }
}

fn preference(theme: Theme) -> egui::ThemePreference {
    match theme {
        Theme::Automatic => egui::ThemePreference::System,
        Theme::Light => egui::ThemePreference::Light,
        Theme::Dark => egui::ThemePreference::Dark,
    }
}

fn texture(ctx: &egui::Context, image: &Image) -> egui::TextureHandle {
    let colors = egui::ColorImage::from_rgba_unmultiplied([image.width, image.height], &image.rgba);
    // With mipmaps the reduction to the list size looks smooth.
    let options =
        egui::TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..egui::TextureOptions::LINEAR };
    ctx.load_texture("miniatura", colors, options)
}

/// Small square in the list. With the mouse over it, shows the larger image.
fn show_thumbnail(ui: &mut egui::Ui, preview: Preview<egui::TextureHandle>) {
    let side = IMAGE_HEIGHT - 6.0;
    let (area, reply) = ui.allocate_exact_size([side, side].into(), Sense::hover());
    match preview {
        Preview::Ready(texture) => {
            let size = texture.resolution_vec2();
            // Fits the square without distortion; a small image is not enlarged.
            let scale = (side / size.max_elem()).min(1.0);
            let location = egui::Rect::from_center_size(area.center(), size * scale);
            let whole = egui::Rect::from_min_max([0.0, 0.0].into(), [1.0, 1.0].into());
            ui.painter().image(texture.id(), location, whole, Color32::WHITE);
            reply.on_hover_ui(|ui| {
                ui.image((texture.id(), size));
            });
        }
        Preview::Loading => {
            ui.painter().rect_filled(area.shrink(4.0), 3.0, ui.visuals().faint_bg_color);
        }
        Preview::Unreadable => {
            let (font, color) = (egui::FontId::proportional(18.0), ui.visuals().weak_text_color());
            ui.painter().text(area.center(), egui::Align2::CENTER_CENTER, "?", font, color);
            reply.on_hover_text(t("Could not show this image", "Não foi possível mostrar esta imagem"));
        }
    }
}

const RED_BUTTON: Color32 = Color32::from_rgb(185, 28, 28);
const RED_TEXT: Color32 = Color32::from_rgb(185, 28, 28);
const GREEN_TEXT: Color32 = Color32::from_rgb(21, 110, 50);

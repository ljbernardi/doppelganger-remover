//! Terminal screen (--cli), in the style of htop, drawn with ratatui.
//!
//! Each draw notes in `targets` where each clickable thing ended up. A click
//! just looks up its position in that list, and keys and clicks end up in the
//! same place: [`Screen::run`].

use std::path::{Path, PathBuf};
use std::time::Duration;

use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton,
    MouseEvent, MouseEventKind,
};
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::SetTitle;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Text};
use ratatui::widgets::{Block, Clear, Paragraph, Widget, Wrap};
use ratatui::{DefaultTerminal, Frame};

use crate::config::{Setting, Settings};
use crate::console;
use crate::engine::Keep;
use crate::format::{date, size};
use crate::language::{t, tf, BIN};
use crate::session::{Mark, Row, Session};
use crate::thumbnail::{Image, Preview, Thumbnails};

// htop colors: green header, cyan selection and footer.
const HEADER: Style = Style::new().fg(Color::Black).bg(Color::Green);
const HIGHLIGHT: Style = Style::new().fg(Color::Black).bg(Color::Cyan);
const KEY: Style = Style::new().fg(Color::White).bg(Color::Black);
const GROUP: Style = Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD);
const SELECTED: Style = Style::new().fg(Color::LightRed);
const KEEP: Style = Style::new().fg(Color::LightGreen);
const LINK: Style = Style::new().fg(Color::LightCyan).add_modifier(Modifier::UNDERLINED);
const DIM: Style = Style::new().fg(Color::DarkGray);
const NORMAL: Style = Style::new();

const HELP_EN: &str = "\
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

const HELP_PT: &str = "\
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
enum Action {
    Help,
    Folder,
    ToggleHidden,
    ToggleEmptyFiles,
    ToggleEmptyFolders,
    RunSearch,
    SelectAll(Keep),
    ClearAll,
    ToggleBin,
    Delete,
    Warnings,
    OpenSettings,
    /// Moves a settings item to its next option.
    Adjust(usize),
    OpenAuthorSite,
    Quit,
    /// Ticks the box of a list row.
    ToggleBox(usize),
    /// Highlights a list row.
    Row(usize),
    /// Opens the file of a row in the default program.
    Open(usize),
    View,
    SelectFolders,
    /// Expands or collapses the group of a list row.
    Fold(usize),
    Bar,
    Answer(bool),
    /// Closes the open dialog.
    CloseDialog,
    /// In the folder picker: enters one from the list.
    EnterFolder(usize),
    /// In the folder picker: searches the typed folder.
    UseFolder,
}

/// Dialog on top of the list. The yes-or-no question comes from the session.
enum Dialog {
    Help,
    /// Preview of the highlighted image.
    Image,
    Warnings {
        top_row: usize,
    },
    /// Settings menu, with the highlighted item.
    Settings {
        chosen: usize,
    },
    Picker(Picker),
}

/// Folder picker: a text field and the list of subfolders.
struct Picker {
    text: String,
    folders: Vec<PathBuf>,
    /// None: the cursor is in the text field.
    selected_index: Option<usize>,
    top_row: usize,
}

struct Screen {
    session: Session,
    thumbnails: Thumbnails<Image>,
    selected_index: usize,
    top_row: usize,
    /// How many list rows fit on the screen (measured in the last draw).
    height: usize,
    dialog: Option<Dialog>,
    /// Highlighted button in the question: always starts at "No".
    yes: bool,
    /// Clickable areas of the last draw; the topmost ones come last.
    targets: Vec<(Rect, Action)>,
    /// Last click on a row, to recognize a double click.
    last_click: Option<(usize, std::time::Instant)>,
    dragging_bar: bool,
    quit: bool,
}

pub fn open(folder: Option<PathBuf>, config: Settings) -> Result<(), String> {
    console::prepare_terminal()?;
    // try_init also makes sure the terminal goes back to normal if the program
    // crashes.
    let mut terminal =
        ratatui::try_init().map_err(|e| tf!("Unsupported terminal: {e}", "Terminal não suportado: {e}"))?;
    if cfg!(windows) {
        // On Windows the console belongs to the program; on Linux the title belongs to the
        // user's terminal.
        let _ = execute!(std::io::stdout(), SetTitle(crate::NAME));
    }
    let mouse = execute!(std::io::stdout(), EnableMouseCapture);
    let result = mouse.and_then(|()| Screen::new(folder, config).run_loop(&mut terminal));
    let _ = execute!(std::io::stdout(), DisableMouseCapture);
    ratatui::restore();
    result.map_err(|e| tf!("Terminal error: {e}", "Erro no terminal: {e}"))
}

impl Screen {
    fn new(folder: Option<PathBuf>, config: Settings) -> Screen {
        let no_folder = folder.is_none();
        let mut screen = Screen {
            session: Session::new(folder, config),
            // No need to notify: run_loop() wakes up by itself while loading.
            thumbnails: Thumbnails::new(|| {}),
            selected_index: 0,
            top_row: 0,
            height: 1,
            dialog: None,
            yes: false,
            targets: Vec::new(),
            last_click: None,
            dragging_bar: false,
            quit: false,
        };
        if no_folder {
            screen.open_picker();
        }
        screen
    }

    fn run_loop(mut self, terminal: &mut DefaultTerminal) -> std::io::Result<()> {
        loop {
            self.session.update();
            // Quitting during a job waits for the current file to finish.
            if self.quit && !self.session.busy() {
                return Ok(());
            }
            self.thumbnails.turn_round(|image| image);
            terminal.draw(|frame| self.draw(frame))?;
            // When idle, wakes up only for the keyboard or mouse; when working, also wakes
            // up to update the progress.
            let working = self.session.busy() || self.thumbnails.loading();
            let wait_time = if working { 100 } else { 1000 };
            if event::poll(Duration::from_millis(wait_time))? {
                loop {
                    // Only movements and the wheel, which arrive by the dozen, are handled
                    // in sequence. A key or click may change the screen, and the next one
                    // must apply to the new drawing.
                    let mut in_series = false;
                    match event::read()? {
                        Event::Key(key) if key.kind != KeyEventKind::Release => {
                            self.press(key);
                        }
                        Event::Mouse(mouse) => {
                            in_series = !matches!(mouse.kind, MouseEventKind::Down(_));
                            self.mouse(mouse);
                        }
                        _ => {}
                    }
                    if !in_series || !event::poll(Duration::ZERO)? {
                        break;
                    }
                }
            }
        }
    }

    // ---------------------------------------------------------------------- keyboard

    fn press(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && key.code == KeyCode::Char('c') {
            self.run(Action::Quit);
        } else if self.session.question.is_some() {
            match key.code {
                KeyCode::Char(letter) if letter.eq_ignore_ascii_case(&yes_letter()) => self.run(Action::Answer(true)),
                KeyCode::Char('n' | 'N') | KeyCode::Esc => self.run(Action::Answer(false)),
                KeyCode::Left | KeyCode::Right | KeyCode::Tab | KeyCode::BackTab => {
                    self.yes = !self.yes;
                }
                KeyCode::Enter => self.run(Action::Answer(self.yes)),
                _ => {}
            }
        } else if self.dialog.is_some() {
            self.press_in_dialog(key);
        } else {
            self.press_in_list(key.code);
        }
    }

    fn press_in_list(&mut self, key: KeyCode) {
        let page = self.height.saturating_sub(1).max(1) as isize;
        let action = match key {
            KeyCode::Up => return self.move_by(-1),
            KeyCode::Down => return self.move_by(1),
            KeyCode::PageUp => return self.move_by(-page),
            KeyCode::PageDown => return self.move_by(page),
            KeyCode::Home => return self.move_by(isize::MIN),
            KeyCode::End => return self.move_by(isize::MAX),
            KeyCode::Char(' ') => Action::ToggleBox(self.selected_index),
            KeyCode::Enter => Action::Fold(self.selected_index),
            KeyCode::Char('o') => Action::Open(self.selected_index),
            KeyCode::Char('v') => Action::View,
            KeyCode::Esc => return self.session.cancel(),
            KeyCode::F(1) | KeyCode::Char('?') => Action::Help,
            KeyCode::F(2) | KeyCode::Char('p') => Action::Folder,
            KeyCode::F(3) | KeyCode::Char('t') => Action::SelectAll(Keep::Oldest),
            KeyCode::F(4) | KeyCode::Char('g') => Action::SelectAll(Keep::Original),
            KeyCode::F(5) | KeyCode::Char('r') => Action::RunSearch,
            KeyCode::F(6) | KeyCode::Char('n') => Action::ClearAll,
            KeyCode::F(8) | KeyCode::Char('l') => Action::ToggleBin,
            KeyCode::F(9) | KeyCode::Delete => Action::Delete,
            KeyCode::F(10) | KeyCode::Char('q') => Action::Quit,
            KeyCode::Char('h') => Action::ToggleHidden,
            KeyCode::Char('z') => Action::ToggleEmptyFiles,
            KeyCode::Char('e') => Action::ToggleEmptyFolders,
            KeyCode::F(7) | KeyCode::Char('m') => Action::SelectFolders,
            KeyCode::Char('c') => Action::OpenSettings,
            KeyCode::Char('a') => Action::Warnings,
            _ => return,
        };
        self.run(action);
    }

    fn press_in_dialog(&mut self, key: KeyEvent) {
        let warnings = self.session.warnings.len();
        match self.dialog.as_mut() {
            Some(Dialog::Warnings { top_row }) => match key.code {
                KeyCode::Up => *top_row = top_row.saturating_sub(1),
                KeyCode::Down => *top_row = (*top_row + 1).min(warnings.saturating_sub(1)),
                KeyCode::PageUp => *top_row = top_row.saturating_sub(8),
                KeyCode::PageDown => *top_row = (*top_row + 8).min(warnings.saturating_sub(1)),
                KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => self.dialog = None,
                _ => {}
            },
            Some(Dialog::Settings { chosen }) => {
                let item = *chosen;
                match key.code {
                    KeyCode::Up => *chosen = item.saturating_sub(1),
                    KeyCode::Down => *chosen = (item + 1).min(Setting::ALL.len() - 1),
                    KeyCode::Left => self.adjust(item, -1),
                    KeyCode::Right | KeyCode::Enter | KeyCode::Char(' ') => self.adjust(item, 1),
                    KeyCode::Esc | KeyCode::Char('q' | 'c') => self.dialog = None,
                    _ => {}
                }
            }
            Some(Dialog::Picker(picker)) => match key.code {
                KeyCode::Esc => self.dialog = None,
                KeyCode::F(5) => self.run(Action::UseFolder),
                KeyCode::Enter => match picker.selected_index {
                    Some(i) => self.run(Action::EnterFolder(i)),
                    None => self.run(Action::UseFolder),
                },
                KeyCode::Up => {
                    picker.selected_index = picker.selected_index.and_then(|i| i.checked_sub(1));
                }
                KeyCode::Down if !picker.folders.is_empty() => {
                    let new = picker.selected_index.map_or(0, |i| i + 1);
                    picker.selected_index = Some(new.min(picker.folders.len() - 1));
                }
                KeyCode::Backspace => {
                    picker.text.pop();
                    picker.refresh();
                }
                KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    picker.text.clear();
                    picker.refresh();
                }
                // AltGr arrives as Ctrl+Alt on Windows, so only Ctrl is blocked.
                KeyCode::Char(letter) if key.modifiers != KeyModifiers::CONTROL => {
                    picker.text.push(letter);
                    picker.refresh();
                }
                _ => {}
            },
            Some(Dialog::Help | Dialog::Image) => self.dialog = None,
            None => {}
        }
    }

    // ------------------------------------------------------------------------- mouse

    fn mouse(&mut self, mouse: MouseEvent) {
        let point = Position::new(mouse.column, mouse.row);
        match mouse.kind {
            MouseEventKind::ScrollUp => self.scroll(-3),
            MouseEventKind::ScrollDown => self.scroll(3),
            MouseEventKind::Up(_) => self.dragging_bar = false,
            MouseEventKind::Drag(MouseButton::Left) if self.dragging_bar => {
                self.move_bar(mouse.row);
            }
            MouseEventKind::Down(MouseButton::Left) => {
                // Backwards: what was drawn last is on top.
                let target = self.targets.iter().rev().find(|(area, _)| area.contains(point));
                let Some((_, action)) = target.cloned() else { return };
                match action {
                    Action::Bar => {
                        self.dragging_bar = true;
                        self.move_bar(mouse.row);
                    }
                    Action::Row(i) => {
                        let now = std::time::Instant::now();
                        let is_double = self
                            .last_click
                            .is_some_and(|(row, when)| row == i && now - when < Duration::from_millis(500));
                        self.last_click = if is_double { None } else { Some((i, now)) };
                        self.run(if is_double { Action::Open(i) } else { Action::Row(i) });
                    }
                    action => self.run(action),
                }
            }
            _ => {}
        }
    }

    /// Mouse wheel: scrolls whatever is on top.
    fn scroll(&mut self, step: isize) {
        if self.session.question.is_some() {
            return;
        }
        let warnings = self.session.warnings.len();
        match self.dialog.as_mut() {
            None => {
                let maximum = self.session.rows().len().saturating_sub(self.height);
                self.top_row = self.top_row.saturating_add_signed(step).min(maximum);
                // The highlight follows so it stays visible, as in htop.
                self.selected_index =
                    self.selected_index.clamp(self.top_row, self.top_row + self.height.saturating_sub(1));
            }
            Some(Dialog::Warnings { top_row }) => {
                *top_row = top_row.saturating_add_signed(step).min(warnings.saturating_sub(1));
            }
            Some(Dialog::Picker(s)) => {
                if !s.folders.is_empty() {
                    let current = s.selected_index.unwrap_or(0);
                    s.selected_index = Some(current.saturating_add_signed(step).min(s.folders.len() - 1));
                }
            }
            Some(Dialog::Help | Dialog::Image | Dialog::Settings { .. }) => {}
        }
    }

    fn move_bar(&mut self, y: u16) {
        let Some((area, _)) = self.targets.iter().find(|(_, action)| *action == Action::Bar) else { return };
        let fraction = f32::from(y.saturating_sub(area.y)) / f32::from(area.height.max(2) - 1);
        let maximum = self.session.rows().len().saturating_sub(self.height);
        self.top_row = (fraction.min(1.0) * maximum as f32).round() as usize;
        self.selected_index = self.selected_index.clamp(self.top_row, self.top_row + self.height.saturating_sub(1));
    }

    // ----------------------------------------------------------------------- actions

    fn run(&mut self, action: Action) {
        // During a job, only what does not touch the list.
        let idle = !self.session.busy();
        match action {
            Action::Help => self.dialog = Some(Dialog::Help),
            Action::Quit => {
                self.session.cancel();
                self.quit = true;
            }
            Action::CloseDialog => self.dialog = None,
            Action::Warnings if !self.session.warnings.is_empty() => {
                self.dialog = Some(Dialog::Warnings { top_row: 0 });
            }
            Action::OpenSettings => self.dialog = Some(Dialog::Settings { chosen: 0 }),
            Action::Adjust(i) => {
                if let Some(Dialog::Settings { chosen }) = &mut self.dialog {
                    *chosen = i;
                }
                self.adjust(i, 1);
            }
            Action::OpenAuthorSite => self.session.open_author_site(),
            Action::Row(i) => self.selected_index = i,
            Action::Open(i) => {
                self.selected_index = i;
                self.yes = false;
                if let Some(row) = self.session.rows().get(i) {
                    self.session.open(*row);
                }
            }
            Action::View => {
                if self.selected_image().is_some() {
                    self.dialog = Some(Dialog::Image);
                } else {
                    self.session
                        .notify(t("The selected row is not an image.", "A linha selecionada não é uma imagem."));
                }
            }
            Action::Fold(i) if idle => {
                let Some(row) = self.session.rows().get(i).copied() else { return };
                let header = self.session.fold(row);
                // The highlight stays on the group's header.
                let rows = self.session.rows();
                self.selected_index = rows.iter().position(|l| *l == header).unwrap_or(0);
                self.reveal_selected_row();
            }
            Action::SelectFolders if idle => {
                if !self.session.empty_folders.is_empty() {
                    self.session.toggle(Row::Folders);
                } else if self.session.searched_folders {
                    self.session
                        .notify(t("The search found no empty folders.", "A busca não encontrou pastas vazias."));
                } else {
                    self.session.notify(t(
                        "Turn on Empty folders (e) and search again (F5).",
                        "Ligue Pastas vazias (e) e procure de novo (F5).",
                    ));
                }
            }
            Action::ToggleBox(i) if idle => {
                self.selected_index = i;
                if let Some(row) = self.session.rows().get(i) {
                    self.session.toggle(*row);
                }
            }
            Action::Folder if idle => self.open_picker(),
            Action::ToggleHidden if idle => {
                self.session.options.hidden ^= true;
                self.announce_next_search();
            }
            Action::ToggleEmptyFiles if idle => {
                self.session.options.empty_files ^= true;
                self.announce_next_search();
            }
            Action::ToggleEmptyFolders if idle => {
                self.session.options.empty_folders ^= true;
                self.announce_next_search();
            }
            Action::ToggleBin if idle => self.session.recycle ^= true,
            Action::RunSearch if idle => {
                (self.selected_index, self.top_row) = (0, 0);
                self.yes = false;
                self.session.request_search();
            }
            Action::SelectAll(keep) => self.session.select_all(keep),
            Action::ClearAll => self.session.clear_all(),
            Action::Delete if idle => {
                self.yes = false;
                self.session.request_deletion();
                if self.session.question.is_none() {
                    self.session.notify(t("Nothing selected.", "Nada marcado."));
                }
            }
            Action::Answer(yes) => {
                self.session.answer(yes);
                self.yes = false;
            }
            Action::EnterFolder(i) => {
                if let Some(Dialog::Picker(picker)) = &mut self.dialog {
                    if let Some(folder) = picker.folders.get(i).cloned() {
                        *picker = Picker::new(&folder);
                    }
                }
            }
            Action::UseFolder => {
                if let Some(Dialog::Picker(picker)) = self.dialog.take() {
                    self.session.folder = picker.text;
                    self.run(Action::RunSearch);
                }
            }
            _ => {}
        }
    }

    /// Changes the option of a settings item, wrapping around at the end.
    fn adjust(&mut self, item: usize, step: isize) {
        let setting = Setting::ALL[item];
        let current = self.session.config.selected_index(setting) as isize;
        let total = setting.options().len() as isize;
        self.session.configure(setting, (current + step).rem_euclid(total) as usize);
    }

    fn announce_next_search(&mut self) {
        self.session.notify(t("The option applies to the next search (F5).", "A opção vale na próxima busca (F5)."));
    }

    fn open_picker(&mut self) {
        let current = self.session.path();
        let start = if current.is_dir() {
            current
        } else {
            std::env::home_dir().or_else(|| std::env::current_dir().ok()).unwrap_or_default()
        };
        self.dialog = Some(Dialog::Picker(Picker::new(&start)));
    }

    fn move_by(&mut self, step: isize) {
        let last = self.session.rows().len().saturating_sub(1);
        self.selected_index = self.selected_index.saturating_add_signed(step).min(last);
        self.reveal_selected_row();
    }

    /// Adjusts the scrolling so the highlighted row is visible.
    fn reveal_selected_row(&mut self) {
        if self.selected_index < self.top_row {
            self.top_row = self.selected_index;
        } else if self.selected_index >= self.top_row + self.height {
            self.top_row = self.selected_index + 1 - self.height;
        }
    }

    // ----------------------------------------------------------------------- drawing

    fn draw(&mut self, frame: &mut Frame) {
        let area = frame.area();
        let screen = frame.buffer_mut();
        self.targets.clear();
        if area.width < 40 || area.height < 10 {
            screen.set_stringn(0, 0, t("Make the terminal bigger.", "Aumente o terminal."), area.width.into(), NORMAL);
            return;
        }
        let range = |y| Rect::new(0, y, area.width, 1);

        self.draw_top(screen, area.width);
        // On wide terminals, a strip on the right shows the highlighted image. It appears
        // if there is any image in the list, so the column widths do not keep changing
        // while moving around.
        let with_panel = area.width >= 120 && self.session.groups.iter().any(|g| g.image);
        let panel = if with_panel { 36 } else { 0 };
        self.draw_list(screen, Rect::new(0, 2, area.width - panel, area.height - 5));
        if with_panel {
            let side = Rect::new(area.width - panel + 1, 3, panel - 2, area.height - 7);
            self.draw_image(screen, side);
        }
        self.draw_detail(screen, range(area.height - 3));
        self.draw_status(screen, range(area.height - 2));
        self.draw_footer(screen, range(area.height - 1));

        // Only one dialog at a time, and the clicks behind it no longer count.
        if self.session.question.is_some() {
            self.targets.clear();
            self.draw_question(screen, area);
        } else {
            if std::mem::take(&mut self.session.show_warnings) {
                self.dialog = Some(Dialog::Warnings { top_row: 0 });
            }
            if self.dialog.is_some() {
                self.targets.clear();
                self.draw_dialog(screen, area);
            }
        }
    }

    /// Writes a clickable text and returns the next column.
    fn button(&mut self, screen: &mut Buffer, x: u16, y: u16, text: &str, style: Style, action: Action) -> u16 {
        let leftover = screen.area.right().saturating_sub(x);
        let (end, _) = screen.set_stringn(x, y, text, leftover.into(), style);
        self.targets.push((Rect::new(x, y, end - x, 1), action));
        end
    }

    fn draw_top(&mut self, screen: &mut Buffer, width: u16) {
        let folder = if self.session.folder.is_empty() { t("(none)", "(nenhuma)") } else { &self.session.folder };
        let text = tf!("Folder: {folder}", "Pasta: {folder}");
        self.button(screen, 1, 0, &text, NORMAL.add_modifier(Modifier::BOLD), Action::Folder);
        // In the right corner, on top of the path if it is long.
        let settings_label = t(" Settings (c)", " Configurações (c)");
        let x = width - Line::from(settings_label).width() as u16;
        self.button(screen, x, 0, settings_label, NORMAL, Action::OpenSettings);

        let check_box = |enabled| if enabled { "[x]" } else { "[ ]" };
        // At 80 columns the names get shorter so the Warnings button fits.
        let wide = width >= 110;
        let (folders, gap) = if wide { (t("Empty folders", "Pastas vazias"), 3) } else { (t("Folders", "Pastas"), 2) };
        let (hidden, empty_files) = (t("Hidden", "Ocultos"), t("0 bytes", "Vazios"));
        let recycle = t(BIN, "Lixeira");
        let current = self.session.options;
        let bin_color = if self.session.recycle { NORMAL } else { SELECTED };
        let options = [
            (format!("{} {hidden} (h)", check_box(current.hidden)), NORMAL, Action::ToggleHidden),
            (format!("{} {empty_files} (z)", check_box(current.empty_files)), NORMAL, Action::ToggleEmptyFiles),
            (format!("{} {folders} (e)", check_box(current.empty_folders)), NORMAL, Action::ToggleEmptyFolders),
            (format!("{} {recycle} (F8)", check_box(self.session.recycle)), bin_color, Action::ToggleBin),
        ];
        let mut x = 1;
        for (text, style, action) in options {
            x = self.button(screen, x, 1, &text, style, action) + gap;
        }
        if !self.session.recycle && wide {
            let warning = t("no undo!", "apaga de vez!");
            screen.set_stringn(x, 1, warning, width.saturating_sub(x).into(), SELECTED);
            x += warning.len() as u16 + 3;
        }
        if !self.session.warnings.is_empty() {
            let text = tf!("Warnings ({})", "Avisos ({})", self.session.warnings.len());
            self.button(screen, x, 1, &text, GROUP, Action::Warnings);
        }
    }

    fn draw_list(&mut self, screen: &mut Buffer, area: Rect) {
        // The last column belongs to the scroll bar. "[open]" or "[abrir]" take up to 8, if
        // they fit.
        let link = if area.width >= 60 { 8 } else { 0 };
        let columns = Columns::for_width(area.width - 1 - link);
        screen.set_style(Rect { height: 1, ..area }, HEADER);
        columns.write(
            screen,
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
            HEADER,
            HEADER,
        );

        let rows = self.session.rows();
        let body = Rect::new(area.x, area.y + 1, area.width - 1, area.height - 1);
        self.height = body.height.into();
        // The list may have shrunk since the last draw.
        self.selected_index = self.selected_index.min(rows.len().saturating_sub(1));
        self.top_row = self.top_row.min(rows.len().saturating_sub(self.height));

        for (y, i) in (body.y..body.bottom()).zip(self.top_row..rows.len()) {
            let row = rows[i];
            let range = Rect::new(body.x, y, body.width, 1);
            let highlighted = i == self.selected_index;
            self.targets.push((range, Action::Row(i)));
            let mark = match self.session.mark(row) {
                Mark::Unmarked => "[ ]",
                Mark::Partial => "[-]",
                Mark::Full => "[x]",
            };
            match row {
                Row::Folders | Row::Group(_) => {
                    let (is_open, title) = match row {
                        Row::Group(g) => (self.session.groups[g].is_open, self.session.group_title(g)),
                        _ => (self.session.folders_open, self.session.folders_title()),
                    };
                    let sign = if is_open { "-" } else { "+" };
                    let text = format!("{sign} {mark} {title}");
                    let style = if highlighted { HIGHLIGHT } else { GROUP };
                    screen.set_style(range, style);
                    screen.set_stringn(0, y, text, body.width.into(), style);
                    self.targets.push((Rect::new(0, y, 2, 1), Action::Fold(i)));
                    self.targets.push((Rect::new(2, y, 3, 1), Action::ToggleBox(i)));
                }
                Row::Folder(_) | Row::FileEntry(..) => {
                    let style = match (highlighted, mark) {
                        (true, _) => HIGHLIGHT,
                        (_, "[x]") => SELECTED,
                        _ => NORMAL,
                    };
                    screen.set_style(range, style);
                    let fields = self.fields(row, mark);
                    columns.write(screen, y, &fields, style, if highlighted { HIGHLIGHT } else { KEEP });
                    if link > 0 {
                        let style = if highlighted { HIGHLIGHT } else { LINK };
                        self.button(screen, body.right() - link, y, t("[open]", "[abrir]"), style, Action::Open(i));
                    }
                    self.targets.push((Rect::new(2, y, 3, 1), Action::ToggleBox(i)));
                }
            }
        }

        // Scroll bar, proportional to what is visible.
        if rows.len() > self.height {
            let bar = Rect::new(area.right() - 1, body.y, 1, body.height);
            let height = usize::from(body.height);
            let thumb = (height * height / rows.len()).max(1);
            let start = (height - thumb) * self.top_row / (rows.len() - height);
            for i in 0..height {
                let inside = (start..start + thumb).contains(&i);
                let (symbol, style) = if inside { ("█", NORMAL) } else { ("│", DIM) };
                screen.set_string(bar.x, bar.y + i as u16, symbol, style);
            }
            self.targets.push((bar, Action::Bar));
        }
    }

    /// Column texts of a file or of an empty folder.
    fn fields(&self, row: Row, mark: &str) -> [String; 6] {
        match row {
            Row::FileEntry(g, a) => {
                let file = &self.session.groups[g].files[a];
                [
                    format!("  {mark} {}", file.name()),
                    file.folder(),
                    size(file.size),
                    date(Some(file.modified)),
                    date(file.created),
                    self.session.note(g, a),
                ]
            }
            Row::Folder(p) => {
                let folder = &self.session.empty_folders[p];
                [
                    format!("  {mark} {}/", folder.name()),
                    folder.folder(),
                    String::new(),
                    date(Some(folder.modified)),
                    date(folder.created),
                    self.session.folder_note(p),
                ]
            }
            Row::Folders | Row::Group(_) => Default::default(),
        }
    }

    /// Image of the highlighted group. The group has a single content, so any
    /// of its files will do.
    fn selected_image(&self) -> Option<PathBuf> {
        let row = *self.session.rows().get(self.selected_index)?;
        let (Row::Group(g) | Row::FileEntry(g, _)) = row else { return None };
        let group = &self.session.groups[g];
        group.image.then(|| group.files[0].path.clone())
    }

    /// Draws the image with the character "▀", which is worth two pixels: the
    /// text color paints the upper half and the background color the lower one.
    /// Works in any terminal with 24-bit colors.
    fn draw_image(&mut self, screen: &mut Buffer, area: Rect) {
        let Some(path) = self.selected_image() else { return };
        let image = match self.thumbnails.get(&path) {
            Preview::Ready(image) => image,
            Preview::Loading => {
                screen.set_stringn(area.x, area.y, t("Loading…", "Carregando…"), area.width.into(), DIM);
                return;
            }
            Preview::Unreadable => {
                let text = t("Could not show this image.", "Não foi possível mostrar esta imagem.");
                Paragraph::new(text).style(DIM).wrap(Wrap { trim: true }).render(area, screen);
                return;
            }
        };
        // Fits the area without distortion, and without enlarging small images.
        let (maximum_x, maximum_y) = (usize::from(area.width), usize::from(area.height) * 2);
        let scale = (maximum_x as f32 / image.width as f32).min(maximum_y as f32 / image.height as f32).min(1.0);
        let width = ((image.width as f32 * scale) as usize).clamp(1, maximum_x.max(1));
        let height = ((image.height as f32 * scale) as usize).clamp(1, maximum_y.max(1));
        for y in 0..height.div_ceil(2).min(area.height.into()) {
            for x in 0..width.min(area.width.into()) {
                let top = average(image, x, y * 2, width, height);
                let bottom =
                    if y * 2 + 1 < height { average(image, x, y * 2 + 1, width, height) } else { Color::Reset };
                let position = (area.x + x as u16, area.y + y as u16);
                screen[position].set_symbol("▀").set_style(Style::new().fg(top).bg(bottom));
            }
        }
    }

    /// Full path of the highlighted row, which may be cut off in the list.
    fn draw_detail(&self, screen: &mut Buffer, area: Rect) {
        let path = match self.session.rows().get(self.selected_index) {
            Some(Row::FileEntry(g, a)) => &self.session.groups[*g].files[*a].path,
            Some(Row::Folder(p)) => &self.session.empty_folders[*p].path,
            _ => return,
        };
        screen.set_stringn(1, area.y, path.to_string_lossy(), usize::from(area.width) - 2, DIM);
    }

    fn draw_status(&self, screen: &mut Buffer, area: Rect) {
        let width = usize::from(area.width) - 2;
        let Some((text, fraction)) = self.session.progress_text() else {
            screen.set_stringn(1, area.y, self.session.message(), width, NORMAL);
            return;
        };
        let text = tf!("{text} (Esc cancels)", "{text} (Esc cancela)");
        let mut x = 1;
        if let Some(fraction) = fraction {
            // htop meter: [|||||     40%]
            let filled = (fraction * 20.0).round() as usize;
            let bar = format!("{:<20}", "|".repeat(filled.min(20)));
            screen.set_string(1, area.y, "[", NORMAL.add_modifier(Modifier::BOLD));
            screen.set_string(2, area.y, bar, Style::new().fg(Color::Green));
            screen.set_string(22, area.y, format!("{:>4.0}%]", fraction * 100.0), NORMAL);
            x = 29;
        }
        screen.set_stringn(x, area.y, text, (width + 1).saturating_sub(x.into()), NORMAL);
    }

    fn draw_footer(&mut self, screen: &mut Buffer, area: Rect) {
        screen.set_style(area, HIGHLIGHT);
        // Full names when they fit; short ones on 80-column terminals.
        let wide = area.width >= 100;
        let name = |short, long| if wide { long } else { short };
        let mut buttons = vec![
            ("F1", t("Help", "Ajuda"), Action::Help),
            ("F2", t("Folder", "Pasta"), Action::Folder),
            (
                "F3",
                name(t("Keep oldest", "Fica antigo"), t("All but oldest", "Todos menos o antigo")),
                Action::SelectAll(Keep::Oldest),
            ),
            (
                "F4",
                name(t("Keep orig.", "Fica original"), t("All but original", "Todos menos o original")),
                Action::SelectAll(Keep::Original),
            ),
            ("F5", name(t("Search", "Busca"), t("Search", "Buscar")), Action::RunSearch),
            ("F6", t("None", "Nenhum"), Action::ClearAll),
            ("F9", t("Delete", "Apagar"), Action::Delete),
            ("F10", t("Quit", "Sair"), Action::Quit),
        ];
        if self.session.searched_folders {
            buttons.insert(
                6,
                ("F7", name(t("Empty", "Vazias"), t("All empty", "Todas as vazias")), Action::SelectFolders),
            );
        }
        let gap = if wide { " " } else { "" };
        let mut x = 0;
        for (key, name, action) in buttons {
            if x >= area.width {
                break;
            }
            x = self.button(screen, x, area.y, key, KEY, action.clone());
            x = self.button(screen, x, area.y, &format!("{name}{gap}"), HIGHLIGHT, action);
        }
        if let Some(summary) = self.session.selection_summary() {
            let text = format!("{summary} ");
            let width = Line::from(text.as_str()).width() as u16;
            if x + width < area.width {
                screen.set_string(area.width - width, area.y, text, HIGHLIGHT);
            }
        }
    }

    // ----------------------------------------------------------------------- dialogs

    fn draw_question(&mut self, screen: &mut Buffer, area: Rect) {
        let Some(question) = &self.session.question else { return };
        let text = Paragraph::new(question.text.clone()).wrap(Wrap { trim: true });
        let width = area.width.min(66);
        // Approximate height: each paragraph wrapped to the width, with some slack.
        let rows: usize = question.text.lines().map(|l| l.chars().count() / (usize::from(width) - 8) + 1).sum();
        let inside = dialog_box(screen, area, width, rows as u16 + 4, t("Confirm", "Confirmação"));
        text.render(Rect { height: inside.height.saturating_sub(2), ..inside }, screen);
        let y = inside.bottom().saturating_sub(1);
        let style = |active| if active { HIGHLIGHT } else { NORMAL.add_modifier(Modifier::BOLD) };
        let middle = inside.x + inside.width / 2;
        self.button(screen, middle - 11, y, t("[  No  ]", "[  Não  ]"), style(!self.yes), Action::Answer(false));
        self.button(screen, middle + 2, y, t("[  Yes  ]", "[  Sim  ]"), style(self.yes), Action::Answer(true));
    }

    fn draw_dialog(&mut self, screen: &mut Buffer, area: Rect) {
        // Takes the dialog out during the drawing so the buttons can be noted.
        let Some(mut dialog) = self.dialog.take() else { return };
        match &mut dialog {
            Dialog::Help => {
                let inside = dialog_box(screen, area, 68, 24, &tf!("{} - Help", "{} - Ajuda", crate::NAME));
                Paragraph::new(t(HELP_EN, HELP_PT)).wrap(Wrap { trim: false }).render(inside, screen);
                self.targets.push((area, Action::CloseDialog)); // click anywhere
            }
            Dialog::Image => {
                let (width, height) = (area.width.min(100), area.height - 2);
                let inside = dialog_box(
                    screen,
                    area,
                    width,
                    height,
                    t("Image (any key closes)", "Imagem (qualquer tecla fecha)"),
                );
                self.draw_image(screen, inside);
                self.targets.push((area, Action::CloseDialog));
            }
            Dialog::Warnings { top_row } => {
                let warnings = &self.session.warnings;
                let height = (warnings.len() as u16).saturating_mul(2).saturating_add(4);
                let height = height.min(area.height - 2);
                let inside = dialog_box(
                    screen,
                    area,
                    area.width - 4,
                    height,
                    t("Not checked or not deleted", "Não verificados ou não apagados"),
                );
                let mut text = Text::default();
                for (path, reason) in warnings.iter().skip(*top_row).take(area.height.into()) {
                    text.push_line(Line::from(path.to_string_lossy().into_owned()));
                    text.push_line(Line::styled(format!("   {reason}"), GROUP));
                }
                Paragraph::new(text).render(Rect { height: inside.height - 1, ..inside }, screen);
                self.button(
                    screen,
                    inside.x,
                    inside.bottom() - 1,
                    t("[ Close ]", "[ Fechar ]"),
                    HIGHLIGHT,
                    Action::CloseDialog,
                );
            }
            Dialog::Settings { chosen } => {
                self.draw_settings(screen, area, *chosen);
            }
            Dialog::Picker(picker) => self.draw_picker(screen, area, picker),
        }
        self.dialog = Some(dialog);
    }

    fn draw_settings(&mut self, screen: &mut Buffer, area: Rect, chosen: usize) {
        let height = Setting::ALL.len() as u16 + 8;
        let inside = dialog_box(screen, area, 60, height, t("Settings", "Configurações"));
        let width = usize::from(inside.width);
        let mut y = inside.y;
        // On short terminals, what does not fit is left out.
        let end = inside.bottom().saturating_sub(1);
        for (i, setting) in Setting::ALL.into_iter().enumerate() {
            if y >= end {
                break;
            }
            let option = setting.options()[self.session.config.selected_index(setting)];
            let text = format!("{:<20}< {option} >", setting.title());
            let style = if i == chosen { HIGHLIGHT } else { NORMAL };
            let range = Rect::new(inside.x, y, inside.width, 1);
            screen.set_style(range, style);
            screen.set_stringn(range.x, y, text, width, style);
            self.targets.push((range, Action::Adjust(i)));
            y += 1;
        }
        let program = format!("{} {} - {}", crate::NAME, env!("CARGO_PKG_VERSION"), t("MIT License", "Licença MIT"));
        let author = tf!("Author: {}", "Autor: {}", crate::AUTHOR);
        y += 1;
        for (text, style) in [(program.as_str(), DIM), (&author, DIM), (crate::AUTHOR_SITE, LINK)] {
            if y >= end {
                break;
            }
            screen.set_stringn(inside.x, y, text, width, style);
            if style == LINK {
                self.targets.push((Rect::new(inside.x, y, inside.width, 1), Action::OpenAuthorSite));
            }
            y += 1;
        }
        let x = self.button(screen, inside.x, end, t("[ Close ]", "[ Fechar ]"), HIGHLIGHT, Action::CloseDialog);
        let hint = t("↑↓ choose, ←→ change", "↑↓ escolhem, ←→ mudam");
        screen.set_stringn(x + 2, end, hint, usize::from(inside.right().saturating_sub(x + 2)), DIM);
    }

    fn draw_picker(&mut self, screen: &mut Buffer, area: Rect, picker: &mut Picker) {
        let inside =
            dialog_box(screen, area, area.width.min(90), area.height - 2, t("Folder to search", "Pasta onde procurar"));
        let width = usize::from(inside.width);

        // Text field: when it does not fit, shows the end, where the cursor is.
        let visible = ending_that_fits(&picker.text, width.saturating_sub(1));
        let field = Rect { height: 1, ..inside };
        let background = Style::new().fg(Color::White).bg(Color::Blue);
        screen.set_style(field, background);
        let (end, _) = screen.set_stringn(field.x, field.y, visible, width, background);
        if picker.selected_index.is_none() {
            screen.set_string(end, field.y, " ", background.add_modifier(Modifier::REVERSED));
        }

        let list = Rect::new(inside.x, inside.y + 2, inside.width, inside.height.saturating_sub(4));
        let height = usize::from(list.height);
        let selected_index = picker.selected_index.unwrap_or(0);
        if selected_index < picker.top_row {
            picker.top_row = selected_index;
        } else if selected_index >= picker.top_row + height {
            picker.top_row = selected_index + 1 - height;
        }
        if !picker.is_valid() {
            screen.set_stringn(
                list.x,
                list.y,
                t("That folder does not exist.", "Essa pasta não existe."),
                width,
                SELECTED,
            );
        }
        for (y, i) in (list.y..list.bottom()).zip(picker.top_row..picker.folders.len()) {
            let style = if picker.selected_index == Some(i) { HIGHLIGHT } else { NORMAL };
            let range = Rect::new(list.x, y, list.width, 1);
            screen.set_style(range, style);
            screen.set_stringn(list.x, y, picker.label(i), width, style);
            self.targets.push((range, Action::EnterFolder(i)));
        }

        let y = inside.bottom() - 1;
        let x = self.button(
            screen,
            inside.x,
            y,
            t("[ F5 Search here ]", "[ F5 Procurar aqui ]"),
            HIGHLIGHT,
            Action::UseFolder,
        );
        let x = self.button(screen, x + 2, y, t("[ Esc Cancel ]", "[ Esc Cancelar ]"), NORMAL, Action::CloseDialog);
        let hint = t("↑↓ and Enter, or click: go into the folder", "↑↓ e Enter ou clique: entrar na pasta");
        screen.set_stringn(x + 2, y, hint, usize::from(inside.right().saturating_sub(x + 2)), DIM);
    }
}

/// Average color of the part of the image that corresponds to the point (x, y)
/// of a version reduced to width × height. Transparency becomes a dark
/// background.
fn average(image: &Image, x: usize, y: usize, width: usize, height: usize) -> Color {
    let range = |i: usize, parts: usize, total: usize| {
        let start = (i * total / parts).min(total - 1);
        start..((i + 1) * total / parts).clamp(start + 1, total)
    };
    let (mut sum, mut n) = ([0u32; 3], 0);
    for py in range(y, height, image.height) {
        for px in range(x, width, image.width) {
            let pixel = &image.rgba[(py * image.width + px) * 4..][..4];
            for (total, color) in sum.iter_mut().zip(pixel) {
                *total += u32::from(*color) * u32::from(pixel[3]) / 255;
            }
            n += 1;
        }
    }
    let [r, g, b] = sum.map(|total| (total / n) as u8);
    Color::Rgb(r, g, b)
}

/// Clears a rectangle in the center, draws the frame and returns the inner
/// area.
fn dialog_box(screen: &mut Buffer, area: Rect, width: u16, height: u16, title: &str) -> Rect {
    let (width, height) = (width.min(area.width), height.min(area.height));
    let location = Rect::new((area.width - width) / 2, (area.height - height) / 2, width, height);
    Clear.render(location, screen);
    let block = Block::bordered().title(format!(" {title} "));
    let inside = block.inner(location);
    block.render(location, screen);
    // One column of slack on each side.
    Rect { x: inside.x + 1, width: inside.width - 2, ..inside }
}

/// Cuts the beginning of the text if it does not fit in `fits` columns.
fn ending_that_fits(text: &str, fits: usize) -> String {
    if Line::from(text).width() <= fits {
        return text.to_string();
    }
    let mut letters = text.chars();
    while letters.next().is_some() {
        if Line::from(letters.as_str()).width() < fits {
            break;
        }
    }
    format!("…{}", letters.as_str())
}

/// Width of the list columns. The least important ones disappear on narrow
/// screens.
struct Columns([u16; 6]);

impl Columns {
    fn for_width(width: u16) -> Columns {
        let modified = if width >= 70 { 20 } else { 0 };
        let note = if width >= 95 { 28 } else { 0 };
        let created = if width >= 140 { 20 } else { 0 };
        let size = 11;
        let leftover = width - modified - note - created - size;
        let folder = if width >= 85 { leftover * 45 / 100 } else { 0 };
        Columns([leftover - folder, folder, size, modified, created, note])
    }

    fn write(&self, screen: &mut Buffer, y: u16, fields: &[String; 6], style: Style, last_style: Style) {
        let mut x = 0;
        for (i, (field, width)) in fields.iter().zip(self.0).enumerate() {
            if width > 1 {
                let fits = usize::from(width) - 1; // one space between columns
                let aligned = match i {
                    1 => ending_that_fits(field, fits), // the end of the folder says more than its beginning
                    2 => format!("{field:>fits$}"),
                    _ => field.clone(),
                };
                let style = if i == 5 { last_style } else { style };
                screen.set_stringn(x, y, aligned, fits, style);
            }
            x += width;
        }
    }
}

impl Picker {
    fn new(folder: &Path) -> Picker {
        let mut picker = Picker {
            text: folder.to_string_lossy().into_owned(),
            folders: Vec::new(),
            selected_index: None,
            top_row: 0,
        };
        picker.refresh();
        picker
    }

    fn is_valid(&self) -> bool {
        Path::new(&self.text).is_dir()
    }

    /// Updates the list of subfolders to match the text.
    fn refresh(&mut self) {
        self.folders.clear();
        (self.selected_index, self.top_row) = (None, 0);
        let current = PathBuf::from(&self.text);
        if let Ok(items) = std::fs::read_dir(&current) {
            self.folders =
                items.flatten().map(|item| item.path()).filter(|p| p.is_dir() && !name(p).starts_with('.')).collect();
            self.folders.sort_by_key(|p| name(p).to_lowercase());
        }
        match current.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => {
                self.folders.insert(0, parent.to_path_buf());
            }
            // At the top of a Windows drive, offers the other ones.
            _ if cfg!(windows) => {
                let drives = ('A'..='Z')
                    .map(|letter| PathBuf::from(format!("{letter}:\\")))
                    .filter(|u| *u != current && u.is_dir());
                self.folders.splice(0..0, drives);
            }
            _ => {}
        }
    }

    fn label(&self, i: usize) -> String {
        let folder = &self.folders[i];
        if Path::new(&self.text).parent() == Some(folder) {
            t("../  (parent folder)", "../  (pasta acima)").into()
        } else if folder.parent().is_none() {
            folder.to_string_lossy().into_owned() // a drive, such as D:\
        } else {
            format!("{}/", name(folder))
        }
    }
}

/// Key that confirms a question: Y in English and S in Portuguese.
fn yes_letter() -> char {
    t("y", "s").chars().next().unwrap()
}

fn name(folder: &Path) -> String {
    folder.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

#[cfg(test)]
#[path = "terminal_tests.rs"]
mod tests;

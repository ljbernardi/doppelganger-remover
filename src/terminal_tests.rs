//! Terminal screen tests: they draw in memory and simulate keys and mouse.

use std::fs;

use ratatui::backend::TestBackend;
use ratatui::Terminal;

use super::*;
use crate::language::{self, Language};

struct Fixture {
    screen: Screen,
    terminal: Terminal<TestBackend>,
    folder: tempfile::TempDir,
}

impl Fixture {
    /// Two groups: "a" (3 files) and "b" (2 files), with the copy being older.
    fn new(width: u16, height: u16) -> Fixture {
        let folder = tempfile::Builder::new().prefix("dup").tempdir().unwrap();
        for (name, content, seconds) in [
            ("a.txt", "aaaa", 900),
            ("a (1).txt", "aaaa", 100),
            ("a (2).txt", "aaaa", 500),
            ("b.txt", "bb", 900),
            ("b (1).txt", "bb", 100),
        ] {
            let path = folder.path().join(name);
            fs::write(&path, content).unwrap();
            let when = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000 + seconds);
            fs::File::options().write(true).open(path).unwrap().set_modified(when).unwrap();
        }
        let mut fixture = Fixture {
            screen: Screen::new(Some(folder.path().to_path_buf()), Settings::default()),
            terminal: Terminal::new(TestBackend::new(width, height)).unwrap(),
            folder,
        };
        fixture.wait();
        fixture
    }

    fn wait(&mut self) {
        while self.screen.session.busy() {
            self.screen.session.update();
            std::thread::sleep(Duration::from_millis(5));
        }
        self.draw();
    }

    fn draw(&mut self) -> String {
        self.terminal.draw(|q| self.screen.draw(q)).unwrap();
        let screen = self.terminal.backend().buffer();
        let width = usize::from(screen.area.width);
        screen.content().chunks(width).map(|row| row.iter().map(|c| c.symbol()).collect::<String>() + "\n").collect()
    }

    fn key(&mut self, code: KeyCode) {
        self.screen.press(KeyEvent::new(code, KeyModifiers::NONE));
        self.wait();
    }

    /// Clicks the first place where the text appears.
    fn click(&mut self, text: &str) {
        let drawing = self.draw();
        let found = drawing
            .lines()
            .enumerate()
            .find_map(|(y, row)| row.find(text).map(|byte| (row[..byte].chars().count(), y)));
        let (x, y) = found.unwrap_or_else(|| panic!("{text:?} is not in:\n{drawing}"));
        self.screen.mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: x as u16,
            row: y as u16,
            modifiers: KeyModifiers::NONE,
        });
        self.wait();
    }

    /// Unselected names of each group.
    fn staying(&self) -> Vec<Vec<String>> {
        self.screen
            .session
            .groups
            .iter()
            .map(|g| {
                let pairs = g.files.iter().zip(&g.selected);
                pairs.filter(|(_, m)| !**m).map(|(a, _)| a.name()).collect()
            })
            .collect()
    }

    fn on_disk(&self) -> Vec<String> {
        let mut names: Vec<String> =
            fs::read_dir(self.folder.path()).unwrap().map(|i| i.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }
}

#[test]
fn select_all_applies_to_every_group_even_off_screen() {
    let mut p = Fixture::new(80, 10); // only 4 list rows fit
    p.key(KeyCode::F(3));
    assert_eq!(p.staying(), [["a (1).txt"], ["b (1).txt"]]);
    p.key(KeyCode::F(4));
    assert_eq!(p.staying(), [["a.txt"], ["b.txt"]]);
    p.key(KeyCode::F(6));
    assert_eq!(p.screen.session.selected().0, 0);
}

#[test]
fn footer_fits_80_columns_and_responds_to_the_mouse() {
    let mut p = Fixture::new(80, 24);
    assert!(p.draw().contains("F10Quit"));
    p.click("Keep oldest");
    assert_eq!(p.staying(), [["a (1).txt"], ["b (1).txt"]]);
    let mut p = Fixture::new(120, 24);
    p.click("All but original");
    assert_eq!(p.staying(), [["a.txt"], ["b.txt"]]);
}

#[test]
fn clicking_the_box_selects_and_the_last_one_is_refused() {
    let mut p = Fixture::new(80, 24);
    p.click("[ ] b (1).txt");
    assert_eq!(p.staying()[1], ["b.txt"]);
    p.click("[ ] b.txt");
    assert_eq!(p.staying()[1], ["b.txt"]);
    assert!(p.draw().contains("must stay"));
    p.click("[x] b (1).txt");
    assert_eq!(p.staying()[1].len(), 2);
}

#[test]
fn click_collapses_the_group() {
    let mut p = Fixture::new(80, 24);
    p.click("- [ ] 3 identical");
    assert!(!p.draw().contains("a.txt"));
    p.key(KeyCode::Enter);
    assert!(p.draw().contains("a.txt"));
}

#[test]
fn deleting_asks_first_and_no_is_the_default() {
    let mut p = Fixture::new(80, 24);
    p.screen.session.recycle = false;
    p.key(KeyCode::F(3));
    p.key(KeyCode::F(9));
    assert!(p.draw().contains("PERMANENTLY"));
    p.key(KeyCode::Enter); // "No" comes highlighted
    assert_eq!(p.on_disk().len(), 5);

    p.click("F9");
    // With the question open, the buttons behind it do not respond.
    p.click("F10");
    assert!(!p.screen.quit);
    p.click("Yes");
    assert_eq!(p.on_disk(), ["a (1).txt", "b (1).txt"]);
    assert!(p.draw().contains("3 files deleted"));
}

#[test]
fn folder_picker() {
    let mut p = Fixture::new(80, 24);
    fs::create_dir(p.folder.path().join("Subpasta")).unwrap();
    p.key(KeyCode::F(2));
    p.click("Subpasta/");
    p.click("F5 Search here");
    assert!(p.screen.session.folder.ends_with("Subpasta"));
    assert!(p.draw().contains("No duplicates"));
}

#[test]
fn every_screen_fits_any_size() {
    // No drawing may go off the screen, which would crash the program.
    for (width, height) in [(1, 1), (40, 10), (41, 11), (60, 12), (80, 24), (95, 30), (200, 60)] {
        let mut p = Fixture::new(width, height);
        fs::create_dir(p.folder.path().join("vazia")).unwrap();
        p.screen.session.options.empty_folders = true;
        p.key(KeyCode::F(5));
        p.screen.session.warnings.push(("/x/y".into(), "reason".into()));
        for code in [KeyCode::F(1), KeyCode::F(2), KeyCode::Char('a'), KeyCode::Char('c')] {
            p.key(code);
            p.screen.dialog = None;
        }
        p.key(KeyCode::F(3));
        p.key(KeyCode::F(9));
        p.key(KeyCode::Esc);
        p.screen.scroll(3);
        p.screen.scroll(-3);
        p.key(KeyCode::End);
        p.key(KeyCode::Home);
    }
}

#[test]
fn opening_a_program_asks_first() {
    let mut p = Fixture::new(80, 24);
    for name in ["prog.exe", "prog (1).exe"] {
        fs::write(p.folder.path().join(name), "MZ programa").unwrap();
    }
    p.key(KeyCode::F(5));
    p.click("[open]"); // the largest group comes first
    assert!(p.draw().contains("RUN IT"));
    p.key(KeyCode::Enter); // "No" comes highlighted
    assert!(p.screen.session.question.is_none());
}

#[test]
fn empty_folders_only_appear_if_requested() {
    let mut p = Fixture::new(80, 24);
    fs::create_dir_all(p.folder.path().join("velha/sub")).unwrap();
    fs::create_dir(p.folder.path().join("nova")).unwrap();
    p.screen.session.recycle = false;
    p.key(KeyCode::F(5));
    assert!(!p.draw().contains("empty"));
    assert!(!p.draw().contains("F7"));
    p.key(KeyCode::F(7));
    assert!(p.draw().contains("search again"));

    p.click("[ ] Folders (e)");
    assert!(!p.draw().contains("F7"), "only applies after a search");
    p.key(KeyCode::F(5));
    let drawing = p.draw();
    assert!(drawing.contains("- [ ] 2 empty folders") && drawing.contains("F10Quit"), "{drawing}");

    // Selecting all the duplicates does not touch the folders, and vice versa.
    p.key(KeyCode::F(3));
    assert_eq!((p.screen.session.selected().0, p.screen.session.selected_folders()), (3, 0));
    p.key(KeyCode::F(6));
    p.click("F7");
    assert_eq!((p.screen.session.selected().0, p.screen.session.selected_folders()), (0, 2));

    p.click("[x] nova/");
    assert!(p.draw().contains("[-] 2 empty folders"));
    p.click("- [-]");
    assert!(!p.draw().contains("velha/"));
    p.key(KeyCode::Enter);
    p.key(KeyCode::F(9));
    assert!(p.draw().contains("delete 1 empty folder?"));
    p.click("Yes");
    assert!(p.draw().contains("1 folder removed."));
    assert_eq!(p.on_disk().len(), 6); // five files and "nova"
}

#[test]
fn help_fits_in_24_lines_in_both_languages() {
    for (lang, end) in [(Language::English, "scrolls the list."), (Language::Portuguese, "rola a lista.")] {
        language::set_current(lang);
        let mut p = Fixture::new(80, 24);
        p.key(KeyCode::F(1));
        let drawing = p.draw();
        assert!(drawing.contains(end), "{drawing}");
    }
}

#[test]
fn in_portuguese_top_and_footer_also_fit_80_columns() {
    language::set_current(Language::Portuguese);
    let mut p = Fixture::new(80, 24);
    p.screen.session.options.empty_folders = true;
    p.screen.session.warnings.push(("/x".into(), "reason".into()));
    assert!(p.draw().contains("Avisos (1)"));
    p.key(KeyCode::F(5));
    assert!(p.draw().contains("F10Sair"));
    p.key(KeyCode::F(3));
    p.key(KeyCode::F(9));
    assert!(p.draw().contains("Mandar 3 arquivos"));
    p.key(KeyCode::Char('y')); // in Portuguese the key is S
    assert!(p.screen.session.question.is_some());
}

#[test]
fn settings_switch_the_language_immediately() {
    let mut p = Fixture::new(80, 24);
    p.click("Settings (c)");
    assert!(p.draw().contains("< English >"));
    p.key(KeyCode::Right);
    let drawing = p.draw();
    assert!(drawing.contains("< Português (Brasil) >") && drawing.contains("Tema da janela"));
    assert!(drawing.contains("arquivos iguais") && drawing.contains("Lucas José Bernardi"));
    p.click("Tema da janela");
    assert_eq!(p.screen.session.config.theme, crate::theme::Theme::Light);
    p.key(KeyCode::Up);
    p.key(KeyCode::Left);
    p.click("[ Close ]");
    assert!(p.screen.dialog.is_none() && p.draw().contains("identical files"));
}

#[test]
fn shows_the_selected_image() {
    let mut p = Fixture::new(140, 30);
    let photo = image::RgbaImage::from_pixel(64, 64, image::Rgba([10, 200, 30, 255]));
    for name in ["foto.png", "foto (1).png"] {
        photo.save(p.folder.path().join(name)).unwrap();
    }
    p.key(KeyCode::F(5));
    let green = |p: &Fixture| {
        let screen = p.terminal.backend().buffer();
        screen.content().iter().filter(|c| c.fg == Color::Rgb(10, 200, 30)).count()
    };
    for _ in 0..200 {
        p.screen.thumbnails.turn_round(|image| image);
        p.draw();
        if green(&p) > 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(green(&p), 34 * 17); // the side panel
    p.key(KeyCode::Char('v'));
    assert!(green(&p) >= 64 * 28 / 2);
    p.key(KeyCode::Esc);
    p.key(KeyCode::End); // another group, which is not an image
    p.key(KeyCode::Char('v'));
    assert!(p.draw().contains("is not an image"));
}

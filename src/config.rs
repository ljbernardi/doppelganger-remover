//! Program settings, saved in a text file.
//!
//! Both screens build the settings menu from [`Setting`]. To add an option:
//! 1. create the field in [`Settings`], and load and save it;
//! 2. create the item in [`Setting`] and handle it in the methods below.
//!
//! The drawing code of the window and of the terminal needs no change.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::language::{self, t, Language};
use crate::theme::Theme;

/// Folder names used so far, newest first. Up to version 2.2 there was only the
/// theme, in a file of its own.
const THEME_FOLDERS: [&str; 2] = [crate::COMMAND, "duplicados"];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    pub lang: Language,
    pub theme: Theme,
    /// Lines this version does not know. They are written back on save, so an
    /// old version does not erase the options of a newer one.
    others: Vec<String>,
    /// None: do not save (in tests, and if the system does not say where to
    /// save).
    file: Option<PathBuf>,
}

/// Item of the settings menu.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Setting {
    Language,
    Theme,
}

impl Setting {
    pub const ALL: [Setting; 2] = [Setting::Language, Setting::Theme];

    pub fn title(self) -> &'static str {
        match self {
            Setting::Language => t("Language", "Idioma"),
            Setting::Theme => t("Window theme", "Tema da janela"),
        }
    }

    /// Names of the possible choices.
    pub fn options(self) -> Vec<&'static str> {
        match self {
            Setting::Language => Language::ALL.map(Language::name).to_vec(),
            Setting::Theme => Theme::ALL.map(Theme::name).to_vec(),
        }
    }
}

impl Settings {
    /// Loads the user's settings and switches to the chosen language.
    pub fn load() -> Settings {
        let config = user_config_folder().map(|base| Self::read(&base)).unwrap_or_default();
        language::set_current(config.lang);
        config
    }

    /// `base` is the user's settings folder. A missing file or an unknown value
    /// becomes the default.
    pub fn read(base: &Path) -> Settings {
        let file = base.join(crate::COMMAND).join("settings.txt");
        let text = fs::read_to_string(&file).unwrap_or_default();
        let mut config = Settings { file: Some(file), ..Default::default() };
        let mut theme = None;
        for row in text.lines() {
            let (key, value) = row.split_once('=').unwrap_or((row, ""));
            let value = value.trim();
            match key.trim() {
                "language" => {
                    let found = Language::ALL.into_iter().find(|i| i.code() == value);
                    config.lang = found.unwrap_or_default();
                }
                "theme" => theme = Some(Theme::from_code(value).unwrap_or_default()),
                "" => {}
                _ => config.others.push(row.to_string()),
            }
        }
        config.theme = theme.or_else(|| old_theme(base)).unwrap_or_default();
        config
    }

    fn save(&self) -> io::Result<()> {
        let Some(file) = &self.file else { return Ok(()) };
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder)?;
        }
        let mut text = format!("language = {}\ntheme = {}\n", self.lang.code(), self.theme.code());
        for row in &self.others {
            text.push_str(row);
            text.push('\n');
        }
        fs::write(file, text)
    }

    /// Position of the current choice in [`Setting::options`].
    pub fn selected_index(&self, setting: Setting) -> usize {
        let position = match setting {
            Setting::Language => Language::ALL.iter().position(|i| *i == self.lang),
            Setting::Theme => Theme::ALL.iter().position(|t| *t == self.theme),
        };
        position.unwrap_or(0)
    }

    /// Changes an option, effective immediately, and saves it.
    pub fn choose(&mut self, setting: Setting, option: usize) -> io::Result<()> {
        match setting {
            Setting::Language => {
                self.lang = Language::ALL[option];
                language::set_current(self.lang);
            }
            Setting::Theme => self.theme = Theme::ALL[option],
        }
        self.save()
    }
}

/// `%APPDATA%` on Windows, `~/.config` on Linux.
fn user_config_folder() -> Option<PathBuf> {
    if cfg!(windows) {
        return std::env::var_os("APPDATA").map(PathBuf::from);
    }
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::home_dir().map(|home| home.join(".config")))
}

/// Theme saved by a version up to 2.2.
fn old_theme(base: &Path) -> Option<Theme> {
    THEME_FOLDERS.iter().find_map(|folder| {
        let text = fs::read_to_string(base.join(folder).join("tema.txt")).ok()?;
        match text.trim() {
            "claro" => Some(Theme::Light),
            "escuro" => Some(Theme::Dark),
            _ => Some(Theme::Automatic),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(base: &Path, name: &str, text: &str) {
        let file = base.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    #[test]
    fn without_a_file_english_and_automatic_theme_apply() {
        let base = tempfile::tempdir().unwrap();
        let config = Settings::read(base.path());
        assert_eq!((config.lang, config.theme), (Language::English, Theme::Automatic));
    }

    #[test]
    fn saves_and_loads_each_option() {
        let base = tempfile::tempdir().unwrap();
        for setting in Setting::ALL {
            for option in (0..setting.options().len()).rev() {
                let mut config = Settings::read(base.path());
                config.choose(setting, option).unwrap();
                assert_eq!(Settings::read(base.path()), config);
                assert_eq!(config.selected_index(setting), option);
            }
        }
    }

    #[test]
    fn odd_value_becomes_default_and_unknown_option_is_kept() {
        let base = tempfile::tempdir().unwrap();
        let name = "doppel-remover/settings.txt";
        write(base.path(), name, "language = xx\nfuture = 1\ntheme=dark\n");
        let mut config = Settings::read(base.path());
        assert_eq!((config.lang, config.theme), (Language::English, Theme::Dark));
        config.choose(Setting::Language, 1).unwrap();
        let text = fs::read_to_string(base.path().join(name)).unwrap();
        assert_eq!(text, "language = pt-BR\ntheme = dark\nfuture = 1\n");
    }

    #[test]
    fn reuses_the_theme_from_old_versions() {
        let base = tempfile::tempdir().unwrap();
        write(base.path(), "duplicados/tema.txt", "escuro");
        assert_eq!(Settings::read(base.path()).theme, Theme::Dark);
        write(base.path(), "doppel-remover/tema.txt", "claro");
        assert_eq!(Settings::read(base.path()).theme, Theme::Light);
        write(base.path(), "doppel-remover/settings.txt", "theme = auto\n");
        assert_eq!(Settings::read(base.path()).theme, Theme::Automatic);
    }
}

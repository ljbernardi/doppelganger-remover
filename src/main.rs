//! Doppelganger Remover: finds and deletes duplicate files.
//!
//! `doppel-remover` opens the window; `doppel-remover --cli` opens the terminal
//! screen.
//!
//! How the code is organized:
//! - `engine`: finds the duplicates;
//! - `choice`: decides which file of each group stays;
//! - `deletion`: deletes safely;
//! - `thumbnail`: reads and shrinks the images;
//! - `opening`: opens files, with extra care for programs;
//! - `session`: state and rules shared by both screens;
//! - `window` and `terminal`: the two screens;
//! - `config`: saved settings and their menu;
//! - `language`: texts in English and Portuguese;
//! - `theme`: light or dark theme of the window;
//! - `console`: Windows differences for messages and terminal;
//! - `crash`: message and record of fatal errors;
//! - `format`: numbers and dates in each language's format.

// On Windows, marks the program as "windowed": it opens without a console
// behind it. The --cli mode creates its own console (see console.rs).
#![windows_subsystem = "windows"]

mod choice;
mod config;
mod console;
mod crash;
mod deletion;
mod engine;
mod format;
mod language;
mod opening;
mod session;
mod terminal;
mod theme;
mod thumbnail;
mod window;

#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::process::ExitCode;

use config::Settings;
use language::{t, tf};

/// Name shown to the user.
const NAME: &str = "Doppelganger Remover";
const AUTHOR: &str = env!("CARGO_PKG_AUTHORS");
const AUTHOR_SITE: &str = env!("CARGO_PKG_HOMEPAGE");
/// Name of the executable, of the settings folder and of the error file. It
/// comes from Cargo.toml.
const COMMAND: &str = env!("CARGO_PKG_NAME");

const HELP_EN: &str = "\
Doppelganger Remover
Finds and deletes duplicate files

Usage: doppel-remover [--cli] [FOLDER]

  FOLDER         folder to search; the search starts by itself
  --cli          opens in the terminal, with keyboard and mouse
  -h, --help     shows this help
  -V, --version  shows the version

With no options, opens the window.

Author: Lucas José Bernardi - https://carreira.bernardi.inf.br/";

const HELP_PT: &str = "\
Doppelganger Remover
Encontra e apaga arquivos duplicados

Uso: doppel-remover [--cli] [PASTA]

  PASTA          pasta onde procurar; a busca começa sozinha
  --cli          abre no terminal, com teclado e mouse
  -h, --help     mostra esta ajuda
  -V, --version  mostra a versão

Sem opções, abre a janela.

Autor: Lucas José Bernardi - https://carreira.bernardi.inf.br/";

fn main() -> ExitCode {
    crash::prepare();
    // Before anything else, because it sets the language of the messages below.
    let config = Settings::load();
    let help = t(HELP_EN, HELP_PT);
    let mut cli = false;
    let mut folder: Option<PathBuf> = None;
    for arg in std::env::args_os().skip(1) {
        match arg.to_str() {
            Some("--cli") => cli = true,
            Some("-h" | "--help") => {
                console::inform(help);
                return ExitCode::SUCCESS;
            }
            Some("-V" | "--version") => {
                console::inform(concat!(env!("CARGO_PKG_NAME"), " ", env!("CARGO_PKG_VERSION")));
                return ExitCode::SUCCESS;
            }
            Some(option) if option.starts_with('-') => {
                console::error(&tf!("Unknown option: {option}\n\n{help}", "Opção desconhecida: {option}\n\n{help}"));
                return ExitCode::from(2);
            }
            _ if folder.is_some() => {
                console::error(&tf!("Give only one folder.\n\n{help}", "Informe uma pasta só.\n\n{help}"));
                return ExitCode::from(2);
            }
            _ => folder = Some(arg.into()),
        }
    }

    let result = crash::protect(|| if cli { terminal::open(folder, config) } else { window::open(folder, config) });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(reason) => {
            crash::notify(&reason);
            ExitCode::FAILURE
        }
    }
}

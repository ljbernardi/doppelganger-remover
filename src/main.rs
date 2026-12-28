//! Doppelganger Remover: encontra e apaga arquivos duplicados.
//!
//! `doppel-remover` abre a janela; `doppel-remover --cli` abre a tela de
//! terminal.
//!
//! Organização do código:
//! - `motor`: encontra os duplicados;
//! - `escolha`: decide qual arquivo de cada grupo fica;
//! - `exclusao`: apaga com segurança;
//! - `miniatura`: lê e reduz as imagens;
//! - `abertura`: abre arquivos, com cuidado extra para programas;
//! - `sessao`: estado e regras comuns às duas telas;
//! - `janela` e `terminal`: as duas telas;
//! - `config`: configurações gravadas e o menu delas;
//! - `idioma`: textos em inglês e português;
//! - `tema`: tema claro ou escuro da janela;
//! - `console`: diferenças do Windows para mensagens e terminal;
//! - `falha`: mensagem e registro de erros fatais;
//! - `texto`: números e datas no formato de cada idioma.

// No Windows, marca o programa como "de janela": ele abre sem nenhum console
// atrás. O modo --cli cria o próprio console (veja console.rs).
#![windows_subsystem = "windows"]

mod abertura;
mod config;
mod console;
mod escolha;
mod exclusao;
mod idioma;
mod falha;
mod janela;
mod miniatura;
mod motor;
mod sessao;
mod tema;
mod terminal;
mod texto;

#[cfg(test)]
mod testes;

use std::path::PathBuf;
use std::process::ExitCode;

use config::Configuracoes;
use idioma::{t, tf};

/// Nome mostrado para a pessoa.
const NOME: &str = "Doppelganger Remover";
const AUTOR: &str = env!("CARGO_PKG_AUTHORS");
const SITE_DO_AUTOR: &str = env!("CARGO_PKG_HOMEPAGE");
/// Nome do executável, da pasta de configurações e do arquivo de erros. Vem do
/// Cargo.toml.
const COMANDO: &str = env!("CARGO_PKG_NAME");

const AJUDA_EN: &str = "\
Doppelganger Remover
Finds and deletes duplicate files

Usage: doppel-remover [--cli] [FOLDER]

  FOLDER         folder to search; the search starts by itself
  --cli          opens in the terminal, with keyboard and mouse
  -h, --help     shows this help
  -V, --version  shows the version

With no options, opens the window.

Author: Lucas José Bernardi - https://carreira.bernardi.inf.br/";

const AJUDA_PT: &str = "\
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
    falha::preparar();
    // Antes de tudo, porque define o idioma das mensagens abaixo.
    let config = Configuracoes::carregar();
    let ajuda = t(AJUDA_EN, AJUDA_PT);
    let mut cli = false;
    let mut pasta: Option<PathBuf> = None;
    for argumento in std::env::args_os().skip(1) {
        match argumento.to_str() {
            Some("--cli") => cli = true,
            Some("-h" | "--help") => {
                console::informar(ajuda);
                return ExitCode::SUCCESS;
            }
            Some("-V" | "--version") => {
                console::informar(concat!(env!("CARGO_PKG_NAME"), " ", env!("CARGO_PKG_VERSION")));
                return ExitCode::SUCCESS;
            }
            Some(opcao) if opcao.starts_with('-') => {
                console::erro(&tf!(
                    "Unknown option: {opcao}\n\n{ajuda}",
                    "Opção desconhecida: {opcao}\n\n{ajuda}"
                ));
                return ExitCode::from(2);
            }
            _ if pasta.is_some() => {
                console::erro(&tf!(
                    "Give only one folder.\n\n{ajuda}",
                    "Informe uma pasta só.\n\n{ajuda}"
                ));
                return ExitCode::from(2);
            }
            _ => pasta = Some(argumento.into()),
        }
    }

    let resultado =
        falha::proteger(|| {
            if cli { terminal::abrir(pasta, config) } else { janela::abrir(pasta, config) }
        });
    match resultado {
        Ok(()) => ExitCode::SUCCESS,
        Err(motivo) => {
            falha::avisar(&motivo);
            ExitCode::FAILURE
        }
    }
}

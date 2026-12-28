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
//! - `tema`: tema claro ou escuro da janela;
//! - `console`: diferenças do Windows para mensagens e terminal;
//! - `falha`: mensagem e registro de erros fatais;
//! - `texto`: números e datas em formato brasileiro.

// No Windows, marca o programa como "de janela": ele abre sem nenhum console
// atrás. O modo --cli cria o próprio console (veja console.rs).
#![windows_subsystem = "windows"]

mod abertura;
mod console;
mod escolha;
mod exclusao;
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

/// Nome mostrado para a pessoa.
const NOME: &str = "Doppelganger Remover";
/// Nome do executável, da pasta de configurações e do arquivo de erros. Vem do
/// Cargo.toml.
const COMANDO: &str = env!("CARGO_PKG_NAME");

const AJUDA: &str = "\
Doppelganger Remover
Encontra e apaga arquivos duplicados

Uso: doppel-remover [--cli] [PASTA]

  PASTA          pasta onde procurar; a busca começa sozinha
  --cli          abre no terminal, com teclado e mouse
  -h, --help     mostra esta ajuda
  -V, --version  mostra a versão

Sem opções, abre a janela.";

fn main() -> ExitCode {
    falha::preparar();
    let mut cli = false;
    let mut pasta: Option<PathBuf> = None;
    for argumento in std::env::args_os().skip(1) {
        match argumento.to_str() {
            Some("--cli") => cli = true,
            Some("-h" | "--help") => {
                console::informar(AJUDA);
                return ExitCode::SUCCESS;
            }
            Some("-V" | "--version") => {
                console::informar(concat!(env!("CARGO_PKG_NAME"), " ", env!("CARGO_PKG_VERSION")));
                return ExitCode::SUCCESS;
            }
            Some(opcao) if opcao.starts_with('-') => {
                console::erro(&format!("Opção desconhecida: {opcao}\n\n{AJUDA}"));
                return ExitCode::from(2);
            }
            _ if pasta.is_some() => {
                console::erro(&format!("Informe uma pasta só.\n\n{AJUDA}"));
                return ExitCode::from(2);
            }
            _ => pasta = Some(argumento.into()),
        }
    }

    let resultado =
        falha::proteger(|| if cli { terminal::abrir(pasta) } else { janela::abrir(pasta) });
    match resultado {
        Ok(()) => ExitCode::SUCCESS,
        Err(motivo) => {
            falha::avisar(&motivo);
            ExitCode::FAILURE
        }
    }
}

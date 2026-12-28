//! Erros fatais: nunca fechar calado.
//!
//! Tudo que derruba o programa vai para o arquivo `doppel-remover-error.txt`, ao
//! lado do programa (ou na pasta temporária, se ali não der para gravar), e aparece
//! em uma mensagem.

use std::fs::OpenOptions;
use std::io::Write;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;

use crate::idioma::{t, tf};

/// Nome das threads de miniatura. Imagem corrompida pode causar pânico no
/// decodificador; isso é esperado, já é tratado lá e não vai para o arquivo.
pub const THREAD_DE_MINIATURA: &str = "miniatura";

/// Acrescenta um registro e devolve onde ele foi gravado.
fn registrar(texto: &str) -> Option<PathBuf> {
    let quando = crate::texto::data(Some(std::time::SystemTime::now()));
    let programa = crate::COMANDO;
    let versao = env!("CARGO_PKG_VERSION");
    let sistema = std::env::consts::OS;
    let linha = format!("[{quando}] {programa} {versao} ({sistema})\n{texto}\n\n");
    let ao_lado = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.to_path_buf()));
    ao_lado.into_iter().chain([std::env::temp_dir()]).find_map(|pasta| {
        let caminho = pasta.join(format!("{programa}-error.txt"));
        let mut arquivo = OpenOptions::new().create(true).append(true).open(&caminho).ok()?;
        arquivo.write_all(linha.as_bytes()).ok()?;
        Some(caminho)
    })
}

/// Grava o erro e mostra a mensagem.
pub fn avisar(texto: &str) {
    let onde = match registrar(texto) {
        Some(caminho) => {
            let caminho = caminho.display();
            tf!("\n\nThe error was saved to:\n{caminho}", "\n\nO erro foi gravado em:\n{caminho}")
        },
        None => String::new(),
    };
    crate::console::erro(&format!("{texto}{onde}"));
}

/// Liga a captura de falhas. Chamar no começo do programa.
pub fn preparar() {
    let padrao = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panico| {
        if std::thread::current().name() != Some(THREAD_DE_MINIATURA) {
            registrar(&tf!("Internal error: {panico}", "Erro interno: {panico}"));
            padrao(panico);
        }
    }));
    #[cfg(windows)]
    windows::preparar();
}

/// Roda uma das telas; se ela cair por um erro interno, devolve a mensagem.
pub fn proteger(tela: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    catch_unwind(AssertUnwindSafe(tela))
        .unwrap_or_else(|_| {
            Err(t(
                "The program stopped because of an internal error.",
                "O programa parou por um erro interno.",
            )
            .into())
        })
}

/// Falhas que o Rust não captura, como acesso inválido à memória dentro de um
/// driver de vídeo. Sem isto, o Windows fecha o programa sem dizer nada.
#[cfg(windows)]
mod windows {
    use windows_sys::Win32::System::Diagnostics::Debug::{
        SetUnhandledExceptionFilter, EXCEPTION_POINTERS,
    };
    use windows_sys::Win32::System::LibraryLoader::{
        GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
        GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    };

    pub fn preparar() {
        // SAFETY: a função registrada tem a assinatura exigida e vive para sempre.
        unsafe { SetUnhandledExceptionFilter(Some(tratar)) };
    }

    unsafe extern "system" fn tratar(falha: *const EXCEPTION_POINTERS) -> i32 {
        // SAFETY: o Windows entrega ponteiros válidos durante esta chamada.
        let registro = unsafe { &*(*falha).ExceptionRecord };
        let endereco = registro.ExceptionAddress;
        // Descobre em qual módulo (exe ou DLL) fica o endereço que falhou.
        let mut modulo = std::ptr::null_mut();
        let mut nome = [0u16; 260];
        // SAFETY: `modulo` e `nome` são graváveis e do tamanho informado.
        let tamanho = unsafe {
            GetModuleHandleExW(
                GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS
                    | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                endereco as _,
                &mut modulo,
            );
            GetModuleFileNameW(modulo, nome.as_mut_ptr(), nome.len() as u32)
        };
        let codigo = registro.ExceptionCode;
        let nome = String::from_utf16_lossy(&nome[..tamanho as usize]);
        let deslocamento = (endereco as usize).wrapping_sub(modulo as usize);
        super::avisar(&crate::idioma::tf!(
            "The program stopped because of a system failure.\nCode: 0x{codigo:08X}\n\
             Module: {nome}\nOffset: 0x{deslocamento:X}",
            "O programa parou por uma falha do sistema.\nCódigo: 0x{codigo:08X}\n\
             Módulo: {nome}\nDeslocamento: 0x{deslocamento:X}"
        ));
        1 // EXCEPTION_EXECUTE_HANDLER: encerra
    }
}

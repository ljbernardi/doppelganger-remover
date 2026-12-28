//! Mensagens fora das telas e preparação do terminal.
//!
//! No Linux isso é trivial. No Windows, um programa "de janela" não tem console
//! nem saída de texto: as mensagens vão para uma caixa de diálogo, e o --cli
//! precisa criar o próprio console.

#[cfg(not(windows))]
mod sistema {
    use crate::idioma::t;

    pub fn informar(texto: &str) {
        println!("{texto}");
    }

    pub fn erro(texto: &str) {
        eprintln!("{texto}");
    }

    pub fn preparar_terminal() -> Result<(), String> {
        use std::io::IsTerminal;
        if std::io::stdin().is_terminal() && std::io::stdout().is_terminal() {
            Ok(())
        } else {
            Err(t(
                "The --cli mode must be started inside a terminal.",
                "O modo --cli precisa ser aberto dentro de um terminal.",
            )
            .into())
        }
    }
}

#[cfg(windows)]
mod sistema {
    use std::fs::OpenOptions;
    use std::io;
    use std::os::windows::io::IntoRawHandle;
    use std::ptr::null_mut;

    use windows_sys::Win32::System::Console::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    use crate::idioma::tf;

    /// Texto no formato das funções do Windows: UTF-16 terminado em zero.
    fn largo(texto: &str) -> Vec<u16> {
        texto.encode_utf16().chain([0]).collect()
    }

    fn caixa(texto: &str, icone: MESSAGEBOX_STYLE) {
        let (texto, titulo) = (largo(texto), largo(crate::NOME));
        // Em uma thread própria: depois que a janela principal fecha, a fila de
        // mensagens da thread dela pode ter um pedido de encerrar pendente, que
        // fecharia a caixa antes de alguém ler.
        let mostrar = move || {
            // SAFETY: os dois textos terminam em zero e vivem até a chamada voltar.
            unsafe { MessageBoxW(null_mut(), texto.as_ptr(), titulo.as_ptr(), MB_OK | icone) };
        };
        let _ = std::thread::spawn(mostrar).join();
    }

    pub fn informar(texto: &str) {
        caixa(texto, MB_ICONINFORMATION);
    }

    pub fn erro(texto: &str) {
        caixa(texto, MB_ICONERROR);
    }

    /// Cria uma janela de console só para o programa.
    ///
    /// Aproveitar o console de quem chamou (cmd, PowerShell) não funciona: eles
    /// não esperam um programa de janela terminar e continuariam lendo o mesmo
    /// teclado, disputando cada tecla com o --cli.
    pub fn preparar_terminal() -> Result<(), String> {
        let abrir = || -> io::Result<()> {
            // SAFETY: chamadas sem ponteiros. FreeConsole pode falhar se não
            // havia console, e isso não importa.
            unsafe {
                FreeConsole();
                if AllocConsole() == 0 {
                    return Err(io::Error::last_os_error());
                }
            }
            // Liga a entrada e as saídas padrão ao console recém-criado.
            for (nome, destino) in [
                ("CONIN$", STD_INPUT_HANDLE),
                ("CONOUT$", STD_OUTPUT_HANDLE),
                ("CONOUT$", STD_ERROR_HANDLE),
            ] {
                let arquivo = OpenOptions::new().read(true).write(true).open(nome)?;
                // into_raw_handle: fica aberto até o programa terminar.
                // SAFETY: o identificador é válido e não será fechado.
                if unsafe { SetStdHandle(destino, arquivo.into_raw_handle() as _) } == 0 {
                    return Err(io::Error::last_os_error());
                }
            }
            // Cores e posição do cursor chegam como códigos ANSI, que o console
            // do Windows 10 e 11 só interpreta depois de avisado.
            // SAFETY: `modo` é gravável e o identificador é o do console novo.
            unsafe {
                let saida = GetStdHandle(STD_OUTPUT_HANDLE);
                let mut modo = 0;
                if GetConsoleMode(saida, &mut modo) == 0
                    || SetConsoleMode(
                        saida,
                        modo | ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING,
                    ) == 0
                {
                    return Err(io::Error::last_os_error());
                }
            }
            let titulo = largo(crate::NOME);
            // SAFETY: texto terminado em zero.
            unsafe { SetConsoleTitleW(titulo.as_ptr()) };
            Ok(())
        };
        abrir().map_err(|erro| {
            tf!("Could not open the terminal: {erro}", "Não foi possível abrir o terminal: {erro}")
        })
    }
}

pub use sistema::{erro, informar, preparar_terminal};

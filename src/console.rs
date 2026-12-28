//! Messages outside the screens, and terminal preparation.
//!
//! On Linux this is trivial. On Windows, a "windowed" program has no console
//! and no text output: messages go to a dialog box, and --cli has to create its
//! own console.

#[cfg(not(windows))]
mod system {
    use crate::language::t;

    pub fn inform(text: &str) {
        println!("{text}");
    }

    pub fn error(text: &str) {
        eprintln!("{text}");
    }

    pub fn prepare_terminal() -> Result<(), String> {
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
mod system {
    use std::fs::OpenOptions;
    use std::io;
    use std::os::windows::io::IntoRawHandle;
    use std::ptr::null_mut;

    use windows_sys::Win32::System::Console::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    use crate::language::tf;

    /// Text in the format Windows functions expect: zero-terminated UTF-16.
    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    fn message_box(text: &str, icon: MESSAGEBOX_STYLE) {
        let (text, title) = (wide(text), wide(crate::NAME));
        // In a thread of its own: after the main window closes, its thread's message queue
        // may hold a pending quit request, which would close the box before anyone could
        // read it.
        let show = move || {
            // SAFETY: both texts are zero-terminated and live until the call returns.
            unsafe { MessageBoxW(null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | icon) };
        };
        let _ = std::thread::spawn(show).join();
    }

    pub fn inform(text: &str) {
        message_box(text, MB_ICONINFORMATION);
    }

    pub fn error(text: &str) {
        message_box(text, MB_ICONERROR);
    }

    /// Creates a console window just for this program.
    ///
    /// Reusing the caller's console (cmd, PowerShell) does not work: they do
    /// not wait for a windowed program to finish and would keep reading the
    /// same keyboard, competing with --cli for every key.
    pub fn prepare_terminal() -> Result<(), String> {
        let open = || -> io::Result<()> {
            // SAFETY: calls without pointers. FreeConsole may fail if there was no console,
            // and that does not matter.
            unsafe {
                FreeConsole();
                if AllocConsole() == 0 {
                    return Err(io::Error::last_os_error());
                }
            }
            // Connects the standard input and outputs to the new console.
            for (name, destination) in
                [("CONIN$", STD_INPUT_HANDLE), ("CONOUT$", STD_OUTPUT_HANDLE), ("CONOUT$", STD_ERROR_HANDLE)]
            {
                let file = OpenOptions::new().read(true).write(true).open(name)?;
                // into_raw_handle: stays open until the program ends.
                // SAFETY: the handle is valid and will not be closed.
                if unsafe { SetStdHandle(destination, file.into_raw_handle() as _) } == 0 {
                    return Err(io::Error::last_os_error());
                }
            }
            // Colors and cursor positions arrive as ANSI codes, which the Windows 10 and 11
            // console only interprets when told to.
            // SAFETY: `mode` is writable and the handle is the new console's.
            unsafe {
                let output = GetStdHandle(STD_OUTPUT_HANDLE);
                let mut mode = 0;
                if GetConsoleMode(output, &mut mode) == 0
                    || SetConsoleMode(output, mode | ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING) == 0
                {
                    return Err(io::Error::last_os_error());
                }
            }
            let title = wide(crate::NAME);
            // SAFETY: zero-terminated text.
            unsafe { SetConsoleTitleW(title.as_ptr()) };
            Ok(())
        };
        open()
            .map_err(|error| tf!("Could not open the terminal: {error}", "Não foi possível abrir o terminal: {error}"))
    }
}

pub use system::{error, inform, prepare_terminal};

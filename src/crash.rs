//! Fatal errors: never close silently.
//!
//! Everything that brings the program down goes to the file
//! `doppel-remover-error.txt`, next to the program (or in the temporary folder,
//! if it cannot be written there), and is shown in a message.

use std::fs::OpenOptions;
use std::io::Write;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;

use crate::language::{t, tf};

/// Name of the thumbnail threads. A corrupted image may cause a panic in the
/// decoder; that is expected, already handled there, and does not go to the
/// file.
pub const THUMBNAIL_THREAD: &str = "thumbnail";

/// Appends a record and returns where it was saved.
fn log(text: &str) -> Option<PathBuf> {
    let when = crate::format::date(Some(std::time::SystemTime::now()));
    let program = crate::COMMAND;
    let version = env!("CARGO_PKG_VERSION");
    let system = std::env::consts::OS;
    let entry = format!("[{when}] {program} {version} ({system})\n{text}\n\n");
    let beside_exe = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.to_path_buf()));
    beside_exe.into_iter().chain([std::env::temp_dir()]).find_map(|folder| {
        let path = folder.join(format!("{program}-error.txt"));
        let mut file = OpenOptions::new().create(true).append(true).open(&path).ok()?;
        file.write_all(entry.as_bytes()).ok()?;
        Some(path)
    })
}

/// Saves the error and shows the message.
pub fn notify(text: &str) {
    let location = match log(text) {
        Some(path) => {
            let path = path.display();
            tf!("\n\nThe error was saved to:\n{path}", "\n\nO erro foi gravado em:\n{path}")
        }
        None => String::new(),
    };
    crate::console::error(&format!("{text}{location}"));
}

/// Turns crash capture on. Call it at the start of the program.
pub fn prepare() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        if std::thread::current().name() != Some(THUMBNAIL_THREAD) {
            log(&tf!("Internal error: {panic}", "Erro interno: {panic}"));
            default_hook(panic);
        }
    }));
    #[cfg(windows)]
    windows::prepare();
}

/// Runs one of the screens; if it crashes on an internal error, returns the
/// message.
pub fn protect(screen: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    catch_unwind(AssertUnwindSafe(screen)).unwrap_or_else(|_| {
        Err(t("The program stopped because of an internal error.", "O programa parou por um erro interno.").into())
    })
}

/// Crashes that Rust does not capture, such as an invalid memory access inside
/// a video driver. Without this, Windows closes the program without saying
/// anything.
#[cfg(windows)]
mod windows {
    use windows_sys::Win32::System::Diagnostics::Debug::{SetUnhandledExceptionFilter, EXCEPTION_POINTERS};
    use windows_sys::Win32::System::LibraryLoader::{
        GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
        GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    };

    pub fn prepare() {
        // SAFETY: the registered function has the required signature and lives forever.
        unsafe { SetUnhandledExceptionFilter(Some(handle_exception)) };
    }

    unsafe extern "system" fn handle_exception(exception: *const EXCEPTION_POINTERS) -> i32 {
        // SAFETY: Windows provides valid pointers during this call.
        let record = unsafe { &*(*exception).ExceptionRecord };
        let address = record.ExceptionAddress;
        // Finds out which module (exe or DLL) contains the address that failed.
        let mut module = std::ptr::null_mut();
        let mut name = [0u16; 260];
        // SAFETY: `module` and `name` are writable and have the stated size.
        let size = unsafe {
            GetModuleHandleExW(
                GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                address as _,
                &mut module,
            );
            GetModuleFileNameW(module, name.as_mut_ptr(), name.len() as u32)
        };
        let code = record.ExceptionCode;
        let name = String::from_utf16_lossy(&name[..size as usize]);
        let offset = (address as usize).wrapping_sub(module as usize);
        super::notify(&crate::language::tf!(
            "The program stopped because of a system failure.\nCode: 0x{code:08X}\n\
             Module: {name}\nOffset: 0x{offset:X}",
            "O programa parou por uma falha do sistema.\nCódigo: 0x{code:08X}\n\
             Módulo: {name}\nDeslocamento: 0x{offset:X}"
        ));
        1 // EXCEPTION_EXECUTE_HANDLER: terminates
    }
}

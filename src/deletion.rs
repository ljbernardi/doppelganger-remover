//! Safe deletion. The rule is: when in doubt, do not delete.
//!
//! Hours may pass between the search and the deletion, and files may change. So
//! each file is deleted only after proving, at that moment, that an identical
//! copy will remain in place.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::engine::{EmptyFolder, Error, FileEntry, CHUNK};
use crate::language::{t, tf, BIN};

fn refusal(text: &str) -> Error {
    Error::Failed(tf!("{text}; not deleted", "{text}; não foi apagado"))
}

/// Compares two files byte by byte, from beginning to end.
pub fn identical(a: &Path, b: &Path, cancel: &AtomicBool) -> Result<bool, Error> {
    let (mut a, mut b) = (File::open(a)?, File::open(b)?);
    let (mut chunk_a, mut chunk_b) = (Vec::with_capacity(CHUNK), Vec::with_capacity(CHUNK));
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        read_chunk(&mut a, &mut chunk_a)?;
        read_chunk(&mut b, &mut chunk_b)?;
        if chunk_a != chunk_b {
            return Ok(false);
        }
        if chunk_a.is_empty() {
            return Ok(true); // both ended together
        }
    }
}

/// Fills the chunk. It comes back smaller than CHUNK only at the end of the
/// file.
fn read_chunk(file: &mut File, chunk: &mut Vec<u8>) -> io::Result<()> {
    chunk.clear();
    file.take(CHUNK as u64).read_to_end(chunk)?;
    Ok(())
}

/// Deletes `target` after proving that one of the `keepers` is identical.
///
/// `remove` does the actual deletion (Recycle Bin or permanent). If any proof
/// fails, it is not called and the file stays where it was.
pub fn delete(
    target: &FileEntry,
    keepers: &[FileEntry],
    cancel: &AtomicBool,
    remove: impl Fn(&Path) -> Result<(), Error>,
) -> Result<(), Error> {
    // 1. Is the target still the file the user saw in the list?
    if !target.is_unchanged()? {
        return Err(refusal(t("changed after the scan", "mudou depois da verificação")));
    }

    // 2. Is there another real file with the same content right now?
    let mut proven = false;
    for other in keepers {
        let Ok(Some(now)) = FileEntry::read(&other.path) else { continue };
        if now.id == target.id {
            continue; // became a hard link to the target: it is not another copy
        }
        match identical(&target.path, &other.path, cancel) {
            Ok(true) => {
                proven = true;
                break;
            }
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            Ok(false) | Err(_) => continue,
        }
    }
    if !proven {
        return Err(refusal(t(
            "no identical copy was found to keep",
            "nenhuma cópia idêntica foi encontrada para ficar",
        )));
    }

    // 3. The comparison can take long with large files; check again.
    if !target.is_unchanged()? {
        return Err(refusal(t("changed during the check", "mudou durante a conferência")));
    }

    remove(&target.path)?;
    if fs::symlink_metadata(&target.path).is_ok() {
        return Err(Error::Failed(t("the system did not remove the file", "o sistema não removeu o arquivo").into()));
    }
    Ok(())
}

/// Lists the folders inside `root`, deepest ones last. Returns None if there is
/// anything that is not a folder.
fn only_folders(root: &Path) -> io::Result<Option<Vec<PathBuf>>> {
    let mut folders = vec![root.to_path_buf()];
    let mut read_count = 0;
    while read_count < folders.len() {
        for item in fs::read_dir(&folders[read_count])? {
            let item = item?;
            // A link to a folder does not count as a folder.
            if !item.file_type()?.is_dir() {
                return Ok(None);
            }
            folders.push(item.path());
        }
        read_count += 1;
    }
    Ok(Some(folders))
}

/// Removes an empty folder, after checking again that it is empty.
pub fn delete_folder(target: &EmptyFolder, recycle: bool) -> Result<(), Error> {
    let same = EmptyFolder::read(&target.path, 0)?.is_some_and(|now| now.id == target.id);
    if !same {
        return Err(refusal(t("was replaced after the scan", "foi trocada depois da verificação")));
    }
    let Some(folders) = only_folders(&target.path)? else {
        return Err(refusal(t("is no longer empty", "não está mais vazia")));
    };
    if recycle {
        to_bin(&target.path)?;
    } else {
        // One at a time, from the inside out. The system itself refuses if someone has put
        // a file there in the meantime.
        for folder in folders.iter().rev() {
            remove_folder(folder)?;
        }
    }
    if fs::symlink_metadata(&target.path).is_ok() {
        return Err(Error::Failed(t("the system did not remove the folder", "o sistema não removeu a pasta").into()));
    }
    Ok(())
}

#[cfg(not(windows))]
fn remove_folder(folder: &Path) -> io::Result<()> {
    fs::remove_dir(folder)
}

/// Windows does not remove folders with the "read-only" attribute, which it
/// sets itself on customized folders.
#[cfg(windows)]
fn remove_folder(folder: &Path) -> io::Result<()> {
    let Err(error) = fs::remove_dir(folder) else { return Ok(()) };
    let before = fs::symlink_metadata(folder)?.permissions();
    if error.kind() != io::ErrorKind::PermissionDenied || !before.readonly() {
        return Err(error);
    }
    let mut released = before.clone();
    #[allow(clippy::permissions_set_readonly_false)] // the lint is about Unix
    released.set_readonly(false);
    fs::set_permissions(folder, released)?;
    fs::remove_dir(folder).inspect_err(|_| {
        let _ = fs::set_permissions(folder, before);
    })
}

/// Sends to the system's Recycle Bin. If the volume has none, the library
/// returns an error instead of deleting permanently.
pub fn to_bin(path: &Path) -> Result<(), Error> {
    trash::delete(path).map_err(|error| {
        let reason = match error {
            trash::Error::Os { description, .. } => description,
            other => other.to_string(),
        };
        Error::Failed(tf!(
            "not moved to the {BIN} ({reason}); not deleted",
            "não foi para a Lixeira ({reason}); não foi apagado"
        ))
    })
}

/// Deletes permanently.
pub fn permanent(path: &Path) -> Result<(), Error> {
    Ok(fs::remove_file(path)?)
}

/// Is the path in a OneDrive folder? The folder may have been moved and its
/// name varies ("OneDrive - Company"), so any part of the path that starts this
/// way counts.
pub fn is_synced(path: &Path) -> bool {
    path.components().any(|part| part.as_os_str().to_string_lossy().to_lowercase().starts_with("onedrive"))
}

/// On Windows, USB drives and network folders usually have no Recycle Bin.
#[cfg(windows)]
pub fn has_no_bin(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    const FIXED_DRIVE: u32 = 3;

    let Some(Component::Prefix(prefix)) = path.components().next() else { return false };
    match prefix.kind() {
        Prefix::UNC(..) | Prefix::VerbatimUNC(..) => true,
        Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
            let root = [u16::from(letter), u16::from(b':'), u16::from(b'\\'), 0];
            // SAFETY: zero-terminated text, as the function requires.
            unsafe { GetDriveTypeW(root.as_ptr()) != FIXED_DRIVE }
        }
        _ => false,
    }
}

#[cfg(not(windows))]
pub fn has_no_bin(_path: &Path) -> bool {
    false
}

/// Does the folder contain files of the system or of installed programs?
/// Necessary copies are common there, so the screen asks for confirmation
/// before searching.
pub fn is_system_folder(folder: &Path) -> bool {
    let normalize = |p: &Path| {
        let p = fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        if cfg!(windows) {
            p.to_string_lossy().to_lowercase().into()
        } else {
            p
        }
    };
    #[cfg(windows)]
    let sensitive: Vec<std::path::PathBuf> = ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramData"]
        .iter()
        .filter_map(std::env::var_os)
        .map(Into::into)
        .collect();
    #[cfg(not(windows))]
    let sensitive: Vec<std::path::PathBuf> =
        ["/usr", "/etc", "/bin", "/sbin", "/lib", "/lib64", "/boot", "/opt", "/var"].iter().map(Into::into).collect();

    let folder = normalize(folder);
    // Inside a sensitive folder, or above it (such as C:\ or /).
    sensitive.iter().map(|s| normalize(s)).any(|s| folder.starts_with(&s) || s.starts_with(&folder))
}

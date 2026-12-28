//! Search for duplicate files.
//!
//! Two files are duplicates only when their whole content is equal, checked by
//! the SHA-256 of the complete file. The search has three steps:
//!
//! 1. list the folder and group the files by size;
//! 2. among those of the same size, discard the ones that already start
//!    differently;
//! 3. read the remaining ones completely.
//!
//! Steps 1 and 2 only discard. What states that two files are equal is always
//! the complete reading.
//!
//! Since the listing already goes through all the folders, it also notes the
//! empty ones.

use std::collections::HashMap;
use std::fmt;
use std::fs::{self, File};
use std::hash::Hash;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::SystemTime;

use sha2::{Digest, Sha256};

use crate::choice::{choose, oldest, Reason};
use crate::language::{t, tf};
use crate::thumbnail::is_image;

/// How much is read from the beginning of each file in step 2.
pub const SAMPLE: u64 = 64 * 1024;
/// Size of each read. Large chunks keep the disk from jumping between files
/// when several are read at the same time.
pub const CHUNK: usize = 4 * 1024 * 1024;

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

#[derive(Debug)]
pub enum Error {
    /// The user asked to stop.
    Cancelled,
    /// Something went wrong; the text goes to the screen.
    Failed(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::Cancelled => f.write_str(t("cancelled", "cancelado")),
            Error::Failed(text) => write!(f, "{text}"),
        }
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Error::Failed(match error.kind() {
            io::ErrorKind::NotFound => t("not found", "não encontrado").into(),
            io::ErrorKind::PermissionDenied => t("permission denied", "sem permissão de acesso").into(),
            _ => error.to_string(),
        })
    }
}

fn changed() -> Error {
    Error::Failed(t("the file changed while being read", "o arquivo mudou durante a leitura").into())
}

// ---------------------------------------------------------------------------
// Metadata of a file
// ---------------------------------------------------------------------------

/// Identity of a file on disk: volume and internal number. Two paths with the
/// same identity are the same file (hard links), not copies.
pub type Identity = (u64, u64);

#[derive(Clone, Debug, PartialEq)]
pub struct FileEntry {
    pub path: PathBuf,
    pub size: u64,
    pub modified: SystemTime,
    /// Not every file system reports it.
    pub created: Option<SystemTime>,
    pub id: Identity,
    /// How many names (hard links) this file has on disk.
    pub links: u64,
}

impl FileEntry {
    /// Reads the metadata. Returns None if the path is not a regular file
    /// (symbolic links are not followed).
    pub fn read(path: &Path) -> io::Result<Option<FileEntry>> {
        let (data, id, links) = system::metadata(path)?;
        if !data.is_file() {
            return Ok(None);
        }
        Ok(Some(FileEntry {
            path: path.to_path_buf(),
            size: data.len(),
            modified: data.modified()?,
            created: data.created().ok(),
            id,
            links,
        }))
    }

    /// File name as text. Invalid bytes become "�"; use `path` for any
    /// operation on disk.
    pub fn name(&self) -> String {
        self.path.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }

    pub fn folder(&self) -> String {
        self.path.parent().unwrap_or(Path::new("")).to_string_lossy().into_owned()
    }

    /// Is the file on disk still the same one that was checked?
    pub fn is_unchanged(&self) -> io::Result<bool> {
        Ok(FileEntry::read(&self.path)?
            .is_some_and(|now| now.id == self.id && now.size == self.size && now.modified == self.modified))
    }
}

/// What differs between Linux and Windows when reading metadata.
#[cfg(unix)]
mod system {
    use super::*;
    use std::os::unix::fs::MetadataExt;

    pub fn metadata(path: &Path) -> io::Result<(fs::Metadata, Identity, u64)> {
        let data = fs::symlink_metadata(path)?;
        let (id, links) = ((data.dev(), data.ino()), data.nlink());
        Ok((data, id, links))
    }

    pub fn is_hidden(name: &str, _data: &fs::Metadata) -> bool {
        name.starts_with('.')
    }

    pub fn cloud_only(_data: &fs::Metadata) -> bool {
        false
    }

    /// Folders that do not hold real files.
    pub fn is_virtual(path: &Path) -> bool {
        ["/proc", "/sys", "/dev", "/run"].iter().any(|p| path == Path::new(p))
    }
}

#[cfg(windows)]
mod system {
    use super::*;
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::*;

    pub fn metadata(path: &Path) -> io::Result<(fs::Metadata, Identity, u64)> {
        // Opens only to query attributes, without reading the content and without following
        // links. Works even while another program is using the file.
        let file = fs::OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)?;
        // SAFETY: the structure has only numbers, and zeros are valid values.
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: the handle comes from an open file and `info` is writable.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle() as _, &mut info) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let number = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
        let id = (u64::from(info.dwVolumeSerialNumber), number);
        Ok((file.metadata()?, id, u64::from(info.nNumberOfLinks)))
    }

    pub fn is_hidden(name: &str, data: &fs::Metadata) -> bool {
        name.starts_with('.') || data.file_attributes() & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) != 0
    }

    /// OneDrive file (or similar) that is not on this computer. Opening one
    /// would make Windows download it.
    pub fn cloud_only(data: &fs::Metadata) -> bool {
        let marks = FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_OPEN | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;
        data.file_attributes() & marks != 0
    }

    pub fn is_virtual(_path: &Path) -> bool {
        false
    }
}

/// Recycle bins are left out: what is in them has already been deleted.
fn is_bin(path: &Path, name: &str) -> bool {
    let name = name.to_lowercase();
    if ["$recycle.bin", "recycler", "system volume information", ".trash"].contains(&name.as_str())
        || name.starts_with(".trash-")
    {
        return true;
    }
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|home| home.join(".local/share")));
    name == "trash" && data.is_some_and(|d| path == d.join("Trash"))
}

// ---------------------------------------------------------------------------
// Group of identical files
// ---------------------------------------------------------------------------

/// Which file of each group stays unselected when selecting all.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Keep {
    /// The one with the original name; if the name does not decide, the oldest.
    Original,
    /// The oldest, whatever its name.
    Oldest,
}

/// Files with identical content, and which of them are selected for deletion.
#[derive(Debug)]
pub struct Group {
    /// The first one is always the one the program suggests keeping.
    pub files: Vec<FileEntry>,
    /// One mark per file, in the same order.
    pub selected: Vec<bool>,
    /// Why the first one was chosen.
    pub reason: Reason,
    /// Position of the oldest, which may not be the suggested one.
    pub oldest: usize,
    /// Is there a thumbnail to show? One name indicating an image is enough,
    /// since all have the same content.
    pub image: bool,
    /// On screen: show the files, or only the group's row?
    pub is_open: bool,
}

impl Group {
    pub fn new(mut files: Vec<FileEntry>) -> Group {
        let (which, reason) = choose(&files);
        let kept = files.remove(which);
        files.sort_by(|a, b| (a.modified, &a.path).cmp(&(b.modified, &b.path)));
        files.insert(0, kept);
        Group {
            selected: vec![false; files.len()],
            oldest: oldest(&files),
            image: files.iter().any(|a| is_image(&a.path)),
            files,
            reason,
            is_open: true,
        }
    }

    pub fn size(&self) -> u64 {
        self.files[0].size
    }

    /// Space freed if a single file stays.
    pub fn wasted(&self) -> u64 {
        self.size() * (self.files.len() as u64 - 1)
    }

    pub fn selected_count(&self) -> usize {
        self.selected.iter().filter(|&&m| m).count()
    }

    /// Selects all, except the one that will stay.
    pub fn select_all(&mut self, keep: Keep) {
        self.selected.fill(true);
        self.selected[match keep {
            Keep::Original => 0,
            Keep::Oldest => self.oldest,
        }] = false;
    }

    pub fn clear_all(&mut self) {
        self.selected.fill(false);
    }

    /// Flips a mark. Returns false, changing nothing, if that would leave the
    /// group without any file.
    #[must_use]
    pub fn toggle(&mut self, which: usize) -> bool {
        if !self.selected[which] && self.selected_count() + 1 >= self.files.len() {
            return false;
        }
        self.selected[which] = !self.selected[which];
        true
    }

    /// Takes the deleted files out of the list. The marks that remain (of files
    /// that could not be deleted) are kept.
    pub fn take_out(&mut self, deleted: &[usize]) {
        let mut leftover: Vec<(FileEntry, bool)> = std::mem::take(&mut self.files)
            .into_iter()
            .zip(std::mem::take(&mut self.selected))
            .enumerate()
            .filter(|(i, _)| !deleted.contains(i))
            .map(|(_, pair)| pair)
            .collect();
        if leftover.len() > 1 && deleted.contains(&0) {
            // The suggested one is gone (the user's choice); elect another.
            let files: Vec<FileEntry> = leftover.iter().map(|(a, _)| a.clone()).collect();
            let (which, reason) = choose(&files);
            let kept = leftover.remove(which);
            leftover.insert(0, kept);
            self.reason = reason;
        }
        (self.files, self.selected) = leftover.into_iter().unzip();
        if !self.files.is_empty() {
            self.oldest = oldest(&self.files);
        }
    }
}

// ---------------------------------------------------------------------------
// Empty folders
// ---------------------------------------------------------------------------

/// Folder without any file, not even in the subfolders. When a folder contains
/// only other empty folders, it appears once, at the highest level, because
/// removing the top one takes the inner ones along.
#[derive(Clone, Debug)]
pub struct EmptyFolder {
    pub path: PathBuf,
    pub id: Identity,
    pub modified: SystemTime,
    pub created: Option<SystemTime>,
    /// How many folders, also empty, exist inside it.
    pub subfolders: usize,
    pub selected: bool,
}

impl EmptyFolder {
    pub fn read(path: &Path, subfolders: usize) -> io::Result<Option<EmptyFolder>> {
        let (data, id, _) = system::metadata(path)?;
        if !data.is_dir() {
            return Ok(None);
        }
        Ok(Some(EmptyFolder {
            path: path.to_path_buf(),
            id,
            modified: data.modified()?,
            created: data.created().ok(),
            subfolders,
            selected: false,
        }))
    }

    pub fn name(&self) -> String {
        self.path.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }

    pub fn folder(&self) -> String {
        self.path.parent().unwrap_or(Path::new("")).to_string_lossy().into_owned()
    }
}

/// Folder visited in the search.
struct Visited {
    path: PathBuf,
    /// Position of the folder that contains this one. The root points to
    /// itself.
    parent_index: usize,
    /// Does it have anything besides folders? Counts everything the search
    /// leaves out: hidden items, links, items without permission or that are
    /// only in the cloud.
    busy: bool,
    /// The folder itself is only in the cloud, so its listing may be
    /// incomplete.
    cloud_only: bool,
}

/// Picks the empty ones among the visited folders. The root is never included.
fn empties(mut visited: Vec<Visited>, warnings: &mut Vec<(PathBuf, String)>) -> Vec<EmptyFolder> {
    let mut subfolders = vec![0; visited.len()];
    // A folder always comes after the one that contains it, so going backwards
    // its content has already been decided when its turn comes.
    for i in (1..visited.len()).rev() {
        let parent_index = visited[i].parent_index;
        if !visited[i].busy && visited[i].cloud_only {
            visited[i].busy = true;
            let reason = t(
                "looks empty, but is only in the cloud; not listed",
                "parece vazia, mas está só na nuvem; não foi listada",
            );
            warnings.push((visited[i].path.clone(), reason.into()));
        }
        if visited[i].busy {
            visited[parent_index].busy = true;
        } else {
            subfolders[parent_index] += subfolders[i] + 1;
        }
    }
    let mut list = Vec::new();
    for (i, folder) in visited.iter().enumerate().skip(1) {
        let inside_another = folder.parent_index != 0 && !visited[folder.parent_index].busy;
        if folder.busy || inside_another {
            continue;
        }
        match EmptyFolder::read(&folder.path, subfolders[i]) {
            Ok(empty) => list.extend(empty),
            Err(error) => warnings.push((folder.path.clone(), Error::from(error).to_string())),
        }
    }
    list.sort_by(|a, b| a.path.cmp(&b.path));
    list
}

// ---------------------------------------------------------------------------
// Search
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
    pub hidden: bool,
    pub empty_files: bool,
    pub empty_folders: bool,
}

/// How far the work has gone, for the progress bar.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Progress {
    #[default]
    Starting,
    Listing {
        files: u64,
    },
    Sorting {
        done: u64,
        total: u64,
    },
    /// In bytes.
    Reading {
        done: u64,
        total: u64,
    },
    Deleting {
        done: u64,
        total: u64,
    },
}

#[derive(Debug, Default)]
pub struct SearchResult {
    pub groups: Vec<Group>,
    /// Items that could not be checked, and why.
    pub warnings: Vec<(PathBuf, String)>,
    pub total: u64,
    pub hidden_skipped: u64,
    /// OneDrive files (or similar) that are not on this computer.
    pub cloud_only: usize,
    /// Only filled in if the option is on.
    pub empty_folders: Vec<EmptyFolder>,
}

/// Looks for duplicates in `root` and its subfolders.
pub fn find_duplicates(
    root: &Path,
    options: Options,
    cancel: &AtomicBool,
    progress: &(dyn Fn(Progress) + Sync),
) -> Result<SearchResult, Error> {
    let mut result = SearchResult::default();
    let root = std::path::absolute(root)?;

    // Step 1: list. The key is the identity on disk, so hard links to the same
    // file are included only once.
    let mut physical: HashMap<Identity, Vec<FileEntry>> = HashMap::new();
    for file in list_files(&root, options, cancel, progress, &mut result)? {
        if file.size > 0 || options.empty_files {
            physical.entry(file.id).or_default().push(file);
        }
    }
    let unique_files = physical.into_values().map(|mut names| {
        let (which, _) = choose(&names);
        names.swap_remove(which)
    });
    let mut candidates = repeated(unique_files, |a| a.size);
    // Reading in path order tends to follow the order on disk.
    candidates.sort_by(|a, b| a.path.cmp(&b.path));

    let warnings = Mutex::new(std::mem::take(&mut result.warnings));
    // Computes the SHA-256 of each file; errors become warnings and the file is
    // left out.
    let digest_all = |files: Vec<FileEntry>, limit: u64, on_read: &(dyn Fn(u64) + Sync)| {
        let digests = in_parallel(&files, |a| sha256(a, limit, cancel, on_read));
        let mut good = Vec::new();
        for (file, digest) in files.into_iter().zip(digests) {
            match digest {
                Ok(digest) => good.push((file, digest)),
                Err(Error::Cancelled) => return Err(Error::Cancelled),
                Err(error) => {
                    warnings.lock().unwrap().push((file.path, error.to_string()));
                }
            }
        }
        Ok(good)
    };

    // Step 2: discard by the beginning of the file.
    let total = candidates.len() as u64;
    let sorted_count = AtomicU64::new(0);
    let count_file = |_| {
        let done = sorted_count.fetch_add(1, Ordering::Relaxed) + 1;
        progress(Progress::Sorting { done, total });
    };
    let with_sample = digest_all(candidates, SAMPLE, &count_file)?;
    let candidates = repeated(with_sample, |(a, sample)| (a.size, *sample));

    // Step 3: complete reading. Files that fit in the sample have already been
    // read whole.
    let (small_files, large): (Vec<_>, Vec<_>) = candidates.into_iter().partition(|(a, _)| a.size <= SAMPLE);
    let large: Vec<FileEntry> = large.into_iter().map(|(a, _)| a).collect();
    let total = large.iter().map(|a| a.size).sum();
    let bytes_read = AtomicU64::new(0);
    let count_bytes = |bytes| {
        let done = bytes_read.fetch_add(bytes, Ordering::Relaxed) + bytes;
        progress(Progress::Reading { done, total });
    };
    let mut complete = digest_all(large, u64::MAX, &count_bytes)?;
    complete.extend(small_files);

    let mut by_content: HashMap<(u64, [u8; 32]), Vec<FileEntry>> = HashMap::new();
    for (file, digest) in complete {
        by_content.entry((file.size, digest)).or_default().push(file);
    }
    result.groups = by_content.into_values().filter(|g| g.len() > 1).map(Group::new).collect();
    // First the groups that free the most space.
    result.groups.sort_by(|a, b| b.wasted().cmp(&a.wasted()).then_with(|| a.files[0].path.cmp(&b.files[0].path)));
    result.warnings = warnings.into_inner().unwrap();
    Ok(result)
}

/// Goes through the folder and its subfolders. It does not use recursion, so
/// the depth of the folders does not matter.
fn list_files(
    root: &Path,
    options: Options,
    cancel: &AtomicBool,
    progress: &(dyn Fn(Progress) + Sync),
    result: &mut SearchResult,
) -> Result<Vec<FileEntry>, Error> {
    let mut files = Vec::new();
    // An error in the root itself stops the search; in a subfolder, it becomes
    // a warning.
    let mut from_root = Some(fs::read_dir(root)?);
    let mut visited = vec![Visited { path: root.to_path_buf(), parent_index: 0, busy: false, cloud_only: false }];
    let mut to_visit = vec![0];
    while let Some(current) = to_visit.pop() {
        let folder = visited[current].path.clone();
        let items = match from_root.take().map_or_else(|| fs::read_dir(&folder), Ok) {
            Ok(items) => items,
            Err(error) => {
                visited[current].busy = true; // there is no way to know
                let error = Error::from(error);
                let reason = tf!("folder not read: {error}", "pasta não lida: {error}");
                result.warnings.push((folder, reason));
                continue;
            }
        };
        for item in items {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            // Any item occupies the folder, except a subfolder that will be visited.
            let was_busy = std::mem::replace(&mut visited[current].busy, true);
            let item = match item {
                Ok(item) => item,
                Err(error) => {
                    let error = Error::from(error);
                    let reason = tf!("incomplete listing: {error}", "lista incompleta: {error}");
                    result.warnings.push((folder.clone(), reason));
                    continue;
                }
            };
            let path = item.path();
            // Does not follow links, so it never leaves the chosen folder.
            let data = match item.metadata() {
                Ok(data) => data,
                Err(error) => {
                    result.warnings.push((path, Error::from(error).to_string()));
                    continue;
                }
            };
            // A symbolic link (or a Windows junction) is not a copy.
            if data.file_type().is_symlink() {
                continue;
            }
            let name = item.file_name().to_string_lossy().into_owned();
            if data.is_dir() && (system::is_virtual(&path) || is_bin(&path, &name)) {
                continue;
            }
            if !options.hidden && system::is_hidden(&name, &data) {
                result.hidden_skipped += 1;
                continue;
            }
            if data.is_dir() {
                visited[current].busy = was_busy;
                to_visit.push(visited.len());
                visited.push(Visited {
                    path,
                    parent_index: current,
                    busy: false,
                    cloud_only: system::cloud_only(&data),
                });
                continue;
            }
            if !data.is_file() {
                continue; // sockets, devices etc.
            }
            if system::cloud_only(&data) {
                let reason = t(
                    "is only in the cloud; not downloaded or compared",
                    "está só na nuvem; não foi baixado nem comparado",
                );
                result.warnings.push((path, reason.into()));
                result.cloud_only += 1;
                continue;
            }
            match FileEntry::read(&path) {
                Ok(Some(file)) => files.push(file),
                Ok(None) => continue,
                Err(error) => {
                    result.warnings.push((path, Error::from(error).to_string()));
                    continue;
                }
            }
            result.total += 1;
            if result.total % 200 == 0 {
                progress(Progress::Listing { files: result.total });
            }
        }
    }
    if options.empty_folders {
        result.empty_folders = empties(visited, &mut result.warnings);
    }
    Ok(files)
}

/// Keeps only the items whose key appears more than once.
fn repeated<T, C: Hash + Eq>(items: impl IntoIterator<Item = T>, key: impl Fn(&T) -> C) -> Vec<T> {
    let mut groups: HashMap<C, Vec<T>> = HashMap::new();
    for item in items {
        groups.entry(key(&item)).or_default().push(item);
    }
    groups.into_values().filter(|g| g.len() > 1).flatten().collect()
}

/// Applies `function` to each item with up to 4 threads and returns them in the
/// same order.
fn in_parallel<T: Sync, R: Send>(items: &[T], function: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(4);
    let next = AtomicUsize::new(0);
    let results = Mutex::new(Vec::with_capacity(items.len()));
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(item) = items.get(i) else { break };
                let r = function(item);
                results.lock().unwrap().push((i, r));
            });
        }
    });
    let mut results = results.into_inner().unwrap();
    results.sort_by_key(|(i, _)| *i);
    results.into_iter().map(|(_, r)| r).collect()
}

/// SHA-256 of the file, whole or up to `limit` bytes. `on_read` receives how
/// many bytes have just been read.
fn sha256(
    file: &FileEntry,
    limit: u64,
    cancel: &AtomicBool,
    on_read: &(dyn Fn(u64) + Sync),
) -> Result<[u8; 32], Error> {
    let mut remaining = file.size.min(limit);
    let mut memory = vec![0; remaining.min(CHUNK as u64) as usize];
    let mut reader = File::open(&file.path)?;
    let mut digest = Sha256::new();
    while remaining > 0 {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let how_much = remaining.min(memory.len() as u64) as usize;
        let bytes_read = match reader.read(&mut memory[..how_much]) {
            Ok(0) => return Err(changed()), // ended too early
            Ok(n) => n,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error.into()),
        };
        digest.update(&memory[..bytes_read]);
        remaining -= bytes_read as u64;
        on_read(bytes_read as u64);
    }
    // If someone wrote to the file while it was being read, the digest is not
    // valid.
    if !file.is_unchanged()? {
        return Err(changed());
    }
    Ok(digest.finalize().into())
}

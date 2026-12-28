//! Engine tests. Run them with `cargo test`.
//!
//! They use only temporary folders and never touch your files.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, SystemTime};

use tempfile::TempDir;

use crate::choice::{choose, copy_marks, oldest};
use crate::deletion::{delete, delete_folder, permanent};
use crate::engine::*;
use crate::language::{self, Language};
use crate::{format, opening, thumbnail};

static NO: AtomicBool = AtomicBool::new(false);

struct Folder(TempDir);

impl Folder {
    fn new() -> Folder {
        // Prefix without a dot: the folder must not look hidden.
        Folder(tempfile::Builder::new().prefix("dup").tempdir().unwrap())
    }

    fn create(&self, name: &str, content: &[u8], seconds: u64) -> PathBuf {
        let path = self.0.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        let when = SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000 + seconds);
        fs::File::options().write(true).open(&path).unwrap().set_modified(when).unwrap();
        path
    }

    fn find_duplicates(&self, options: Options) -> SearchResult {
        find_duplicates(self.0.path(), options, &NO, &|_| {}).unwrap()
    }

    fn groups(&self) -> Vec<Group> {
        self.find_duplicates(Options::default()).groups
    }
}

fn names(group: &Group) -> Vec<String> {
    let mut names: Vec<String> = group.files.iter().map(FileEntry::name).collect();
    names.sort();
    names
}

// ------------------------------------------------------------------------ search

#[test]
fn finds_identical_files_in_subfolders_with_different_names() {
    let p = Folder::new();
    p.create("a.txt", b"igual", 0);
    p.create("sub/b.dat", b"igual", 0);
    p.create("c.txt", b"outro", 0);
    let groups = p.groups();
    assert_eq!(groups.len(), 1);
    assert_eq!(names(&groups[0]), ["a.txt", "b.dat"]);
}

#[test]
fn difference_in_the_last_byte_of_a_large_file() {
    let p = Folder::new();
    let mut data: Vec<u8> = (0..9 * 1024 * 1024u32).map(|i| (i % 251) as u8).collect();
    p.create("a.bin", &data, 0);
    p.create("c.bin", &data, 0);
    *data.last_mut().unwrap() ^= 1;
    p.create("b.bin", &data, 0);
    let groups = p.groups();
    assert_eq!(groups.len(), 1);
    assert_eq!(names(&groups[0]), ["a.bin", "c.bin"]);
}

#[test]
fn sizes_around_the_sample() {
    let p = Folder::new();
    for n in [1, SAMPLE - 1, SAMPLE, SAMPLE + 1] {
        p.create(&format!("{n}/x"), &vec![b'z'; n as usize], 0);
        p.create(&format!("{n}/y"), &vec![b'z'; n as usize], 0);
    }
    assert_eq!(p.groups().len(), 4);
}

#[test]
fn different_embedded_metadata_is_not_a_duplicate() {
    let p = Folder::new();
    p.create("a.mp3", b"ID3 titulo A....som", 0);
    p.create("b.mp3", b"ID3 titulo B....som", 0);
    assert!(p.groups().is_empty());
}

#[test]
fn empty_and_hidden_files_only_on_request() {
    let p = Folder::new();
    p.create("v1", b"", 0);
    p.create("v2", b"", 0);
    p.create(".git/x", b"igual", 0);
    p.create(".git/y", b"igual", 0);
    let pattern = p.find_duplicates(Options::default());
    assert_eq!((pattern.groups.len(), pattern.hidden_skipped), (0, 1));
    assert_eq!(p.find_duplicates(Options { hidden: true, empty_files: true, ..Default::default() }).groups.len(), 2);
}

#[test]
fn a_hard_link_is_not_a_copy() {
    let p = Folder::new();
    let a = p.create("a.txt", b"igual", 0);
    fs::hard_link(&a, p.0.path().join("b.txt")).unwrap();
    assert!(p.groups().is_empty());
    p.create("c.txt", b"igual", 0);
    assert_eq!(p.groups()[0].files.len(), 2);
}

#[cfg(unix)]
#[test]
fn a_symbolic_link_is_ignored() {
    let p = Folder::new();
    let a = p.create("p/a.txt", b"igual", 0);
    std::os::unix::fs::symlink(&a, p.0.path().join("b.txt")).unwrap();
    std::os::unix::fs::symlink(p.0.path(), p.0.path().join("p/volta")).unwrap();
    assert!(p.groups().is_empty());
}

#[cfg(target_os = "linux")]
#[test]
fn name_with_invalid_bytes() {
    use std::os::unix::ffi::OsStrExt;
    let p = Folder::new();
    for name in [&b"ma\xe7a"[..], b"ma\xe7a (1)"] {
        fs::write(p.0.path().join(std::ffi::OsStr::from_bytes(name)), b"igual").unwrap();
    }
    let groups = p.groups();
    let [keep, goes] = &groups[0].files[..] else { panic!() };
    assert_eq!(keep.name(), "ma\u{fffd}a");
    delete(goes, std::slice::from_ref(keep), &NO, permanent).unwrap();
    assert!(!goes.path.exists() && keep.path.exists());
}

#[test]
fn cancelling_stops_the_search() {
    let p = Folder::new();
    p.create("a", b"igual", 0);
    let r = find_duplicates(p.0.path(), Options::default(), &AtomicBool::new(true), &|_| {});
    assert!(matches!(r, Err(Error::Cancelled)));
}

// ------------------------------------------------------------------------ choice

/// File only in memory, with the date in milliseconds.
fn handle(path: &str, modified: u64, created: Option<u64>) -> FileEntry {
    let when = |ms| SystemTime::UNIX_EPOCH + Duration::from_millis(ms);
    FileEntry { path: path.into(), size: 1, modified: when(modified), created: created.map(when), id: (0, 0), links: 1 }
}

/// Names that stay under the two rules: (original, oldest).
fn staying(files: &[FileEntry]) -> (String, String) {
    (files[choose(files).0].name(), files[oldest(files)].name())
}

fn pair(a: &str, b: &str) -> (String, String) {
    (a.into(), b.into())
}

#[test]
fn recognizes_copy_marks() {
    for name in [
        "foto (1).jpg",
        "foto - Copia.jpg",
        "foto - Cópia (2).jpg",
        "foto - Copy.jpg",
        "foto_copy.jpg",
        "foto copy 2.jpg",
        "foto (cópia).jpg",
        "foto (outra cópia).jpg",
        "foto (3rd copy).jpg",
        "Cópia de foto.jpg",
        "Copy of foto.jpg",
        "foto - Co\u{301}pia.jpg",
        "pacote (1).tar.gz",
        "foto-copia.jpg",
        "FOTO - CÓPIA.JPG",
    ] {
        assert_eq!(copy_marks(name, &[]), 1, "{name}");
    }
    assert_eq!(copy_marks("foto - Copia (1) (2).jpg", &[]), 2);
}

#[test]
fn respects_legitimate_names() {
    for name in [
        "Filme (1999).mkv",
        "IMG_001.jpg",
        "capitulo 2.docx",
        "copia.txt",
        "copy.txt",
        "fotocopia.pdf",
        "photocopy.pdf",
        "(1).txt",
        ".bashrc",
        "relatorio-2024.pdf",
        "",
        ".",
    ] {
        assert_eq!(copy_marks(name, &[]), 0, "{name}");
    }
}

#[test]
fn numeric_ending_only_counts_with_the_original_in_the_group() {
    let group = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
    assert_eq!(copy_marks("foto_1.jpg", &group(&["foto_1.jpg", "foto_2.jpg"])), 0);
    assert_eq!(copy_marks("foto_1.jpg", &group(&["Foto.JPG", "foto_1.jpg"])), 1);
    assert_eq!(copy_marks("foto_1.jpg", &group(&["foto.png", "foto_1.jpg"])), 0);
}

#[test]
fn the_two_rules_differ_when_the_copy_is_older() {
    let group = [handle("foto (1).jpg", 0, None), handle("foto.jpg", 9_000_000, None)];
    assert_eq!(staying(&group), pair("foto.jpg", "foto (1).jpg"));
}

#[test]
fn the_date_decides_when_the_name_does_not() {
    let group = [handle("a.jpg", 500_000, None), handle("z.jpg", 0, None)];
    assert_eq!(staying(&group), pair("z.jpg", "z.jpg"));
    let copies = [handle("f (1).jpg", 500_000, None), handle("f (2).jpg", 0, None)];
    assert_eq!(staying(&copies), pair("f (2).jpg", "f (2).jpg"));
}

#[test]
fn creation_breaks_modification_ties() {
    let group = [handle("a.jpg", 0, Some(900)), handle("z.jpg", 1500, Some(100))];
    assert_eq!(staying(&group), pair("z.jpg", "z.jpg"));
    // Without the creation date on all of them, the exact modification date
    // counts.
    let group = [handle("a.jpg", 1000, None), handle("z.jpg", 0, Some(100))];
    assert_eq!(staying(&group), pair("z.jpg", "z.jpg"));
}

#[test]
fn date_ties_are_decided_by_name() {
    let group = [handle("f (10).jpg", 0, None), handle("f (2).jpg", 0, None)];
    assert_eq!(staying(&group), pair("f (2).jpg", "f (2).jpg"));
    // Under the oldest rule, a tie favors the original name.
    let group = [handle("a (1).jpg", 0, None), handle("b.jpg", 0, None)];
    assert_eq!(staying(&group), pair("b.jpg", "b.jpg"));
}

// --------------------------------------------------------------------- selection

fn group_of_three() -> Group {
    Group::new(vec![handle("a (1).txt", 0, None), handle("a.txt", 90_000, None), handle("a (2).txt", 50_000, None)])
}

fn unselected(group: &Group) -> Vec<String> {
    let pairs = group.files.iter().zip(&group.selected);
    pairs.filter(|(_, m)| !**m).map(|(a, _)| a.name()).collect()
}

#[test]
fn select_all_leaves_exactly_one() {
    let mut group = group_of_three();
    group.select_all(Keep::Original);
    assert_eq!(unselected(&group), ["a.txt"]);
    group.select_all(Keep::Oldest);
    assert_eq!(unselected(&group), ["a (1).txt"]);
}

#[test]
fn does_not_allow_selecting_the_last_one() {
    let mut group = group_of_three();
    group.select_all(Keep::Original);
    assert!(!group.toggle(0));
    assert_eq!(group.selected_count(), 2);
    assert!(group.toggle(1));
    assert!(group.toggle(0));
    assert_eq!(group.selected, [true, false, true]);
}

#[test]
fn taking_out_the_suggested_picks_another_and_keeps_the_marks() {
    let mut group = group_of_three();
    group.select_all(Keep::Oldest);
    let second = group.files.iter().position(|a| a.name() == "a (2).txt").unwrap();
    group.take_out(&[0]); // "a (2).txt" failed and is still selected
    assert_eq!(group.files.len(), 2);
    assert_eq!(unselected(&group), ["a (1).txt"]);
    assert_eq!(group.files[group.oldest].name(), "a (1).txt");
    assert!(second > 0);
}

// ---------------------------------------------------------------------- deletion

/// Creates a pair of identical files and returns (kept, deleted).
fn two(p: &Folder) -> (FileEntry, FileEntry) {
    p.create("a.txt", b"igual", 0);
    p.create("a (1).txt", b"igual", 0);
    let group = p.groups().remove(0);
    (group.files[0].clone(), group.files[1].clone())
}

fn refusal(goes: &FileEntry, staying: &[FileEntry]) {
    let never = |_: &Path| -> Result<(), Error> { panic!("must not get here") };
    assert!(matches!(delete(goes, staying, &NO, never), Err(Error::Failed(_))));
    assert!(fs::symlink_metadata(&goes.path).is_ok());
}

#[test]
fn deletes_only_the_selected_file() {
    let p = Folder::new();
    let (keep, goes) = two(&p);
    delete(&goes, std::slice::from_ref(&keep), &NO, permanent).unwrap();
    assert!(!goes.path.exists() && keep.path.exists());
}

#[test]
fn refuses_if_the_selected_file_changed() {
    let p = Folder::new();
    let (keep, goes) = two(&p);
    p.create("a (1).txt", b"IGUAL", 60);
    refusal(&goes, &[keep]);
}

#[test]
fn refuses_if_the_kept_file_changed_with_same_size_and_date() {
    let p = Folder::new();
    let (keep, goes) = two(&p);
    p.create("a.txt", b"IGUAL", 0);
    refusal(&goes, &[keep]);
}

#[test]
fn refuses_if_the_kept_file_vanished_or_became_a_link() {
    let p = Folder::new();
    let (keep, goes) = two(&p);
    fs::remove_file(&keep.path).unwrap();
    refusal(&goes, std::slice::from_ref(&keep));
    fs::hard_link(&goes.path, &keep.path).unwrap();
    refusal(&goes, &[keep]);
}

#[test]
fn refuses_with_no_file_to_keep() {
    let p = Folder::new();
    let (_, goes) = two(&p);
    refusal(&goes, &[]);
    refusal(&goes, std::slice::from_ref(&goes));
}

#[test]
fn failure_to_remove_becomes_an_error() {
    let p = Folder::new();
    let (keep, goes) = two(&p);
    // A removal that says it worked but did not remove anything.
    let r = delete(&goes, &[keep], &NO, |_| Ok(()));
    assert!(matches!(r, Err(Error::Failed(_))));
}

#[test]
fn recognizes_a_onedrive_folder() {
    use crate::deletion::is_synced;
    assert!(is_synced(Path::new("/d/OneDrive/Imagens/a.jpg")));
    assert!(is_synced(Path::new("/c/OneDrive - Empresa/a.jpg")));
    assert!(!is_synced(Path::new("/c/Imagens/a.jpg")));
}

// -------------------------------------------------------- thumbnails and opening

#[test]
fn thumbnail_shrinks_and_detects_by_content() {
    let p = Folder::new();
    let path = p.0.path().join("foto.jpg"); // PNG with the wrong extension
    let photo = image::RgbaImage::from_pixel(1000, 500, image::Rgba([200, 30, 30, 255]));
    photo.save_with_format(&path, image::ImageFormat::Png).unwrap();
    let small = thumbnail::load(&path).unwrap();
    assert_eq!((small.width, small.height), (320, 160));
    assert_eq!(small.rgba.len(), 320 * 160 * 4);
    assert_eq!(&small.rgba[..4], [200, 30, 30, 255]);
}

#[test]
fn a_bad_image_just_has_no_thumbnail() {
    let p = Folder::new();
    assert!(thumbnail::load(&p.create("texto.jpg", b"nada de imagem", 0)).is_none());
    assert!(thumbnail::load(&p.create("vazia.png", b"", 0)).is_none());
    assert!(thumbnail::load(p.0.path()).is_none());
    // Cut in the middle.
    let whole = p.0.path().join("inteira.png");
    image::RgbaImage::new(400, 400).save(&whole).unwrap();
    let data = fs::read(&whole).unwrap();
    let truncated = p.create("cortada.png", &data[..data.len() / 2], 0);
    assert!(thumbnail::load(&truncated).is_none());
    // 77 bytes that declare an image of 60000 x 60000.
    let mut bomb = b"BM".to_vec();
    bomb.extend(77u32.to_le_bytes());
    bomb.extend([0; 4]);
    bomb.extend(54u32.to_le_bytes());
    bomb.extend(40u32.to_le_bytes());
    bomb.extend(60_000u32.to_le_bytes());
    bomb.extend(60_000u32.to_le_bytes());
    bomb.extend([1, 0, 24, 0]);
    bomb.extend([0; 47]);
    assert!(thumbnail::load(&p.create("bomba.bmp", &bomb, 0)).is_none());
}

#[test]
fn programs_ask_for_confirmation_before_opening() {
    for name in ["a.exe", "foto.jpg.exe", "a.BAT", "a.ps1", "a.lnk", "a.desktop", "a.sh", "a.docm", "a", "a.exe "] {
        assert!(opening::may_execute(Path::new(name)), "{name}");
    }
    for name in ["a.jpg", "A.PDF", "a.docx", "a.mp4", "a.tar.gz"] {
        assert!(!opening::may_execute(Path::new(name)), "{name}");
    }
    // U+202E would reverse the text on screen: "fotogpj.exe" would become
    // "fotoexe.jpg".
    let text = opening::question(Path::new("foto\u{202e}gpj.exe"));
    assert!(!text.contains('\u{202e}') && text.contains("is a .exe file"));
}

// ----------------------------------------------------------------- empty folders

const WITH_FOLDERS: Options = Options { hidden: false, empty_files: false, empty_folders: true };

/// Name and number of subfolders of each empty folder found.
fn empties(p: &Folder, options: Options) -> Vec<(String, usize)> {
    p.find_duplicates(options).empty_folders.iter().map(|v| (v.name(), v.subfolders)).collect()
}

#[test]
fn empty_folders_appear_at_the_highest_level() {
    let p = Folder::new();
    p.create("cheia/foto.jpg", b"x", 0);
    for folder in ["vazia", "cheia/dentro", "a/b/c", "a/d", "acento é/ção"] {
        fs::create_dir_all(p.0.path().join(folder)).unwrap();
    }
    assert!(empties(&p, Options::default()).is_empty());
    let expected = [("a", 3), ("acento é", 1), ("dentro", 0), ("vazia", 0)];
    assert_eq!(empties(&p, WITH_FOLDERS), expected.map(|(n, s)| (n.to_string(), s)));
}

#[test]
fn the_chosen_folder_is_never_listed() {
    let p = Folder::new();
    assert!(empties(&p, WITH_FOLDERS).is_empty());
    fs::create_dir_all(p.0.path().join("a/b")).unwrap();
    assert_eq!(empties(&p, WITH_FOLDERS), [("a".to_string(), 1)]);
}

#[test]
fn a_folder_with_something_ignored_is_not_empty() {
    let p = Folder::new();
    p.create("oculto/.config", b"x", 0);
    p.create("fundo/sub/.config", b"x", 0);
    p.create("zero/nada.txt", b"", 0);
    fs::create_dir_all(p.0.path().join("pasta oculta/.git")).unwrap();
    #[cfg(unix)]
    {
        fs::create_dir(p.0.path().join("link")).unwrap();
        std::os::unix::fs::symlink(p.0.path(), p.0.path().join("link/atalho")).unwrap();
        fs::create_dir(p.0.path().join("quebrado")).unwrap();
        std::os::unix::fs::symlink("/nao/existe", p.0.path().join("quebrado/atalho")).unwrap();
    }
    assert!(empties(&p, WITH_FOLDERS).is_empty());
    // With hidden items in the search, the hidden folder now counts as a
    // folder.
    let all = empties(&p, Options { hidden: true, ..WITH_FOLDERS });
    assert_eq!(all, [("pasta oculta".to_string(), 1)]);
}

#[test]
fn removes_an_empty_folder_with_those_inside() {
    let p = Folder::new();
    fs::create_dir_all(p.0.path().join("a/b/c")).unwrap();
    fs::create_dir_all(p.0.path().join("a/d")).unwrap();
    let empty = p.find_duplicates(WITH_FOLDERS).empty_folders.remove(0);
    delete_folder(&empty, false).unwrap();
    assert_eq!(fs::read_dir(p.0.path()).unwrap().count(), 0);
}

#[test]
fn does_not_remove_a_folder_that_is_no_longer_empty() {
    for recycle in [false, true] {
        let p = Folder::new();
        fs::create_dir_all(p.0.path().join("a/b/c")).unwrap();
        fs::create_dir_all(p.0.path().join("a/d")).unwrap();
        let empty = p.find_duplicates(WITH_FOLDERS).empty_folders.remove(0);
        let new = p.create("a/b/c/.novo", b"importante", 0);
        let error = delete_folder(&empty, recycle).unwrap_err().to_string();
        assert!(error.contains("no longer empty"), "{error}");
        assert!(new.exists() && p.0.path().join("a/d").exists());
    }
}

#[test]
fn does_not_remove_a_folder_replaced_by_another() {
    let p = Folder::new();
    let (a, another) = (p.0.path().join("a"), p.0.path().join("outra"));
    fs::create_dir(&a).unwrap();
    let empty = p.find_duplicates(WITH_FOLDERS).empty_folders.remove(0);
    fs::create_dir(&another).unwrap();
    fs::rename(&a, p.0.path().join("antiga")).unwrap();
    fs::rename(&another, &a).unwrap();
    assert!(delete_folder(&empty, false).is_err());
    assert!(a.exists());
    // Nor a file in place of the folder.
    fs::remove_dir(&a).unwrap();
    fs::write(&a, "x").unwrap();
    assert!(delete_folder(&empty, false).is_err());
    assert!(a.exists());
}

#[cfg(windows)]
#[test]
#[allow(clippy::permissions_set_readonly_false)]
fn removes_a_read_only_folder_on_windows() {
    let p = Folder::new();
    let a = p.0.path().join("a");
    fs::create_dir(&a).unwrap();
    let mut permissions = fs::metadata(&a).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&a, permissions).unwrap();
    let empty = p.find_duplicates(WITH_FOLDERS).empty_folders.remove(0);
    delete_folder(&empty, false).unwrap();
    assert!(!a.exists());
}

// -------------------------------------------------------------------------- text

#[test]
fn formats_of_each_language() {
    assert_eq!(format::size(5_300_000), "5.1 MB");
    assert_eq!(format::thousands(1_234_567), "1,234,567");
    let time = Some(SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000));
    assert!(format::date(time).starts_with("2020-09-1"));

    language::set_current(Language::Portuguese);
    assert!(format::date(time).contains("/09/2020 "));
    assert_eq!(format::size(1023), "1023 B");
    assert_eq!(format::size(5_300_000), "5,1 MB");
    assert_eq!(format::thousands(1_234_567), "1.234.567");
    assert_eq!(format::count_of(1, "arquivo", "arquivos"), "1 arquivo");
}

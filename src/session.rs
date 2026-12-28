//! State of the program, the same for the window and the terminal.
//!
//! The two screens only draw what is here and call these methods. This keeps
//! the rules (what can be selected, when to ask for confirmation) in a single
//! place.
//!
//! Search and deletion run in another thread, so the screen does not freeze.
//! The result comes back through a channel, collected in [`Session::update`].

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::config::{Setting, Settings};
use crate::deletion;
use crate::engine::{self, EmptyFolder, Error, FileEntry, Group, Keep, Options, Progress, SearchResult};
use crate::format::{count_of, decimal, size, thousands};
use crate::language::{t, tf, BIN};
use crate::opening;

/// How long a passing message stays on screen.
const NOTICE_TIME: Duration = Duration::from_secs(6);

/// Work in progress in the other thread.
struct Task {
    cancel: Arc<AtomicBool>,
    progress: Arc<Mutex<Progress>>,
    incoming: Receiver<Outcome>,
}

/// What the other thread returns when it finishes.
enum Outcome {
    Search(Result<SearchResult, Error>, f32),
    Deletion(Deletion),
}

/// Files to delete from a group and the ones that stay in it.
struct Plan {
    group: usize,
    delete: Vec<(usize, FileEntry)>,
    staying: Vec<FileEntry>,
}

#[derive(Default)]
struct Deletion {
    /// (group, position in the group, bytes freed)
    deleted: Vec<(usize, usize, u64)>,
    /// Positions of the removed empty folders.
    folders: Vec<usize>,
    failures: Vec<(PathBuf, String)>,
    cancelled: bool,
}

/// Yes-or-no question the screen has to show.
pub struct Question {
    pub text: String,
    action: Action,
}

enum Action {
    StartSearch(PathBuf),
    Open(PathBuf),
    Delete,
}

/// A row of the list. The empty folders, if any, come before the groups.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Row {
    /// Header of the empty folders.
    Folders,
    Folder(usize),
    /// Header of a group of identical files.
    Group(usize),
    FileEntry(usize, usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    Unmarked,
    Partial,
    Full,
}

pub struct Session {
    /// Text of the "Folder" field.
    pub folder: String,
    /// Exact path, for folders whose name cannot be written as text.
    exact_folder: Option<PathBuf>,
    pub options: Options,
    pub recycle: bool,
    pub config: Settings,
    pub groups: Vec<Group>,
    pub empty_folders: Vec<EmptyFolder>,
    /// Did the last search include empty folders? Only then do the screens show
    /// the box that selects them all.
    pub searched_folders: bool,
    /// On screen: show the empty folders or only their header?
    pub folders_open: bool,
    pub warnings: Vec<(PathBuf, String)>,
    /// Should the screen open the list of warnings?
    pub show_warnings: bool,
    /// Result of the last search, selection or deletion. Stays until the next
    /// one.
    status: String,
    /// Passing message and when it disappears. While it lasts, it covers
    /// `status`.
    notice: Option<(String, Instant)>,
    pub question: Option<Question>,
    task: Option<Task>,
}

impl Session {
    pub fn new(folder: Option<PathBuf>, config: Settings) -> Session {
        let mut session = Session {
            folder: String::new(),
            exact_folder: None,
            options: Options::default(),
            recycle: true,
            config,
            groups: Vec::new(),
            empty_folders: Vec::new(),
            searched_folders: false,
            folders_open: true,
            warnings: Vec::new(),
            show_warnings: false,
            status: starting_hint().into(),
            notice: None,
            question: None,
            task: None,
        };
        if let Some(folder) = folder {
            session.set_folder(std::path::absolute(&folder).unwrap_or(folder));
            session.request_search();
        }
        session
    }

    pub fn set_folder(&mut self, folder: PathBuf) {
        self.folder = folder.to_string_lossy().into_owned();
        self.exact_folder = Some(folder);
    }

    /// Interprets what is in the "Folder" field.
    pub fn path(&self) -> PathBuf {
        if let Some(exact) = &self.exact_folder {
            if exact.to_string_lossy() == self.folder {
                return exact.clone();
            }
        }
        let text = self.folder.trim().trim_matches('"');
        // "~" is the user's folder; "C:" alone would be the current folder of C:.
        if let (Some(rest), Some(home)) = (text.strip_prefix('~'), std::env::home_dir()) {
            if rest.is_empty() || rest.starts_with(['/', '\\']) {
                return home.join(rest.trim_start_matches(['/', '\\']));
            }
        }
        if cfg!(windows) && text.len() == 2 && text.ends_with(':') {
            return PathBuf::from(format!("{text}\\"));
        }
        PathBuf::from(text)
    }

    pub fn busy(&self) -> bool {
        self.task.is_some()
    }

    /// Changes an option of the settings menu.
    pub fn configure(&mut self, setting: Setting, option: usize) {
        match self.config.choose(setting, option) {
            Ok(()) => self.notify(t("Settings saved.", "Configurações salvas.")),
            Err(error) => self.set_status(tf!(
                "The change is active, but could not be saved: {error}",
                "A mudança já vale, mas não foi possível gravá-la: {error}"
            )),
        }
        if setting == Setting::Language {
            // The status is still in the previous language.
            self.status = match self.selection_summary() {
                Some(summary) => to_delete(&summary),
                None if self.groups.is_empty() && self.empty_folders.is_empty() => starting_hint().into(),
                None => String::new(),
            };
        }
    }

    // ---------------------------------------------------------------------- messages

    /// Text for the bottom bar when there is no work in progress.
    pub fn message(&self) -> &str {
        match &self.notice {
            Some((text, end)) if Instant::now() < *end => text,
            _ => &self.status,
        }
    }

    /// Shows a message that disappears by itself and gives way to the status.
    pub fn notify(&mut self, text: impl Into<String>) {
        self.notice = Some((text.into(), Instant::now() + NOTICE_TIME));
    }

    /// Time left for the current notice, so the window redraws when it ends.
    pub fn notice_left(&self) -> Option<Duration> {
        let (_, end) = self.notice.as_ref()?;
        end.checked_duration_since(Instant::now()).filter(|left| !left.is_zero())
    }

    fn set_status(&mut self, text: impl Into<String>) {
        self.status = text.into();
        self.notice = None;
    }

    // --------------------------------------------------------------------- selection

    pub fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        if !self.empty_folders.is_empty() {
            rows.push(Row::Folders);
            if self.folders_open {
                rows.extend((0..self.empty_folders.len()).map(Row::Folder));
            }
        }
        for (g, group) in self.groups.iter().enumerate() {
            rows.push(Row::Group(g));
            if group.is_open {
                rows.extend((0..group.files.len()).map(|a| Row::FileEntry(g, a)));
            }
        }
        rows
    }

    pub fn mark(&self, row: Row) -> Mark {
        match row {
            Row::Folders => match self.selected_folders() {
                0 => Mark::Unmarked,
                n if n == self.empty_folders.len() => Mark::Full,
                _ => Mark::Partial,
            },
            Row::Folder(p) if self.empty_folders[p].selected => Mark::Full,
            Row::Folder(_) => Mark::Unmarked,
            Row::FileEntry(g, a) if self.groups[g].selected[a] => Mark::Full,
            Row::FileEntry(..) => Mark::Unmarked,
            Row::Group(g) => match self.groups[g].selected_count() {
                0 => Mark::Unmarked,
                n if n + 1 == self.groups[g].files.len() => Mark::Full,
                _ => Mark::Partial,
            },
        }
    }

    /// Click on a box. On a header, it applies to the group.
    pub fn toggle(&mut self, row: Row) {
        if self.busy() {
            return;
        }
        match row {
            Row::Folders => {
                // Unlike the files, here all of them can be selected.
                let select = self.mark(row) != Mark::Full;
                self.empty_folders.iter_mut().for_each(|p| p.selected = select);
            }
            Row::Folder(p) => self.empty_folders[p].selected ^= true,
            Row::Group(g) if self.groups[g].selected_count() > 0 => {
                self.groups[g].clear_all();
            }
            Row::Group(g) => self.groups[g].select_all(Keep::Original),
            Row::FileEntry(g, a) => {
                if !self.groups[g].toggle(a) {
                    self.notify(t(
                        "One file in each group must stay. To delete this one, clear another file \
                         in the same group first.",
                        "Um arquivo de cada grupo precisa ficar. Para apagar este, desmarque outro \
                         do mesmo grupo antes.",
                    ));
                    return;
                }
            }
        }
        self.summarize_selected();
    }

    /// Expands or collapses a group (or the empty folders) and returns its
    /// header.
    pub fn fold(&mut self, row: Row) -> Row {
        match row {
            Row::Folders | Row::Folder(_) => {
                self.folders_open ^= true;
                Row::Folders
            }
            Row::Group(g) | Row::FileEntry(g, _) => {
                self.groups[g].is_open ^= true;
                Row::Group(g)
            }
        }
    }

    /// Selects all the files of all the groups, except one of each. Does not
    /// touch the empty folders.
    pub fn select_all(&mut self, keep: Keep) {
        if self.busy() || self.groups.is_empty() {
            return;
        }
        self.groups.iter_mut().for_each(|group| group.select_all(keep));
        let which = match keep {
            Keep::Original => t("original", "original"),
            Keep::Oldest => t("oldest", "mais antigo"),
        };
        let (n, bytes) = self.selected();
        let files = count_of(n, t("file selected", "arquivo marcado"), t("files selected", "arquivos marcados"));
        let bytes = size(bytes);
        let groups = count_of(self.groups.len(), t("group", "grupo"), t("groups", "grupos"));
        self.set_status(tf!(
            "{files} ({bytes}), in {groups}. The {which} in each group was left out.",
            "{files} ({bytes}), em {groups}. Ficou de fora o {which} de cada grupo."
        ));
    }

    pub fn clear_all(&mut self) {
        if !self.busy() {
            self.groups.iter_mut().for_each(Group::clear_all);
            self.empty_folders.iter_mut().for_each(|p| p.selected = false);
            self.summarize_selected();
        }
    }

    /// How many files are selected and how many bytes they add up to.
    pub fn selected(&self) -> (usize, u64) {
        self.groups.iter().fold((0, 0), |(n, bytes), group| {
            let selected = group.selected_count();
            (n + selected, bytes + selected as u64 * group.size())
        })
    }

    pub fn selected_folders(&self) -> usize {
        self.empty_folders.iter().filter(|p| p.selected).count()
    }

    /// "8 files (1.3 MB) and 2 empty folders". None if nothing is selected.
    pub fn selection_summary(&self) -> Option<String> {
        let (n, bytes) = self.selected();
        let files = count_of(n, t("file", "arquivo"), t("files", "arquivos"));
        let files = format!("{files} ({})", size(bytes));
        let folders = empty_folders(self.selected_folders());
        match (n, self.selected_folders()) {
            (0, 0) => None,
            (_, 0) => Some(files),
            (0, _) => Some(folders),
            _ => Some(tf!("{files} and {folders}", "{files} e {folders}")),
        }
    }

    fn summarize_selected(&mut self) {
        let text = match self.selection_summary() {
            Some(summary) => to_delete(&summary),
            None => t("Nothing selected.", "Nada marcado.").into(),
        };
        self.set_status(text);
    }

    /// Text of the Note column.
    pub fn note(&self, g: usize, a: usize) -> String {
        let group = &self.groups[g];
        let mut text = String::new();
        if a == 0 {
            let reason = group.reason.text();
            text = tf!("Suggested: {reason}", "Sugerido: {reason}");
        } else if a == group.oldest {
            text = t("Oldest", "Mais antigo").into();
        }
        let links = group.files[a].links;
        if links > 1 {
            if !text.is_empty() {
                text.push_str("; ");
            }
            text.push_str(&format!("{links} hardlinks"));
        }
        text
    }

    pub fn folders_title(&self) -> String {
        empty_folders(self.empty_folders.len())
    }

    /// Text of the Note column for an empty folder.
    pub fn folder_note(&self, p: usize) -> String {
        match self.empty_folders[p].subfolders {
            0 => String::new(),
            n => {
                let inside =
                    count_of(n, t("empty subfolder", "subpasta vazia"), t("empty subfolders", "subpastas vazias"));
                tf!("Contains {inside}", "Contém {inside}")
            }
        }
    }

    pub fn group_title(&self, g: usize) -> String {
        let group = &self.groups[g];
        let (n, bytes) = (group.files.len(), size(group.wasted()));
        tf!("{n} identical files, {bytes} to free", "{n} arquivos iguais, {bytes} a liberar")
    }

    // ----------------------------------------------------------------------- actions

    /// Starts the search, or asks first if it is a system folder.
    pub fn request_search(&mut self) {
        if self.busy() {
            return;
        }
        let folder = self.path();
        if self.folder.trim().is_empty() || !folder.is_dir() {
            self.set_status(t("That folder does not exist. Choose another.", "Essa pasta não existe. Escolha outra."));
        } else if deletion::is_system_folder(&folder) {
            self.question = Some(Question {
                text: t(
                    "This folder contains system files or installed programs. Copies are often \
                     needed there, and deleting them can make something stop working.\n\n\
                     Search it anyway?",
                    "Esta pasta contém arquivos do sistema ou de programas instalados. Ali é comum \
                     haver cópias necessárias, e apagá-las pode fazer algo parar de funcionar.\n\n\
                     Quer procurar mesmo assim?",
                )
                .into(),
                action: Action::StartSearch(folder),
            });
        } else {
            self.search(folder);
        }
    }

    /// Shows the confirmation before deleting the selected items.
    pub fn request_deletion(&mut self) {
        if self.busy() {
            return;
        }
        let Some(how_many) = self.selection_summary() else { return };
        let mut selected = self
            .groups
            .iter()
            .flat_map(|g| g.files.iter().zip(&g.selected))
            .filter(|(_, is_selected)| **is_selected)
            .map(|(file, _)| &file.path)
            .chain(self.empty_folders.iter().filter(|p| p.selected).map(|p| &p.path))
            .peekable();
        let has_no_bin = selected.peek().is_some_and(|c| deletion::has_no_bin(c));
        let mut text = if self.recycle {
            tf!("Move {how_many} to the {BIN}?", "Mandar {how_many} para a Lixeira?")
        } else {
            tf!(
                "PERMANENTLY delete {how_many}?\n\nNothing goes to the {BIN} and this cannot be \
                 undone.",
                "Apagar {how_many} DEFINITIVAMENTE?\n\nNada vai para a Lixeira e não há como \
                 desfazer."
            )
        };
        if self.recycle && has_no_bin {
            text.push_str(t(
                "\n\nThis folder is on a USB drive or on the network, where Windows usually has no \
                 Recycle Bin. If so, nothing is deleted and the items are listed in the warnings.",
                "\n\nEsta pasta está em um pendrive ou na rede, onde o Windows costuma não ter \
                 Lixeira. Nesse caso nada é apagado e os itens aparecem nos avisos.",
            ));
        }
        if selected.any(|path| deletion::is_synced(path)) {
            text.push_str(t(
                "\n\nSome items are in a OneDrive folder. Deleting them here also deletes them from \
                 the cloud and from the other devices linked to the account.",
                "\n\nHá itens em uma pasta do OneDrive. Apagar aqui apaga também na nuvem e nos \
                 outros aparelhos ligados à conta.",
            ));
        }
        if self.selected().0 > 0 {
            text.push_str(t(
                "\n\nAt least one file in each group stays in place.",
                "\n\nPelo menos um arquivo de cada grupo continua no lugar.",
            ));
        }
        if self.selected_folders() > 0 {
            text.push_str(t(
                "\n\nEach folder is only removed if it is still empty.",
                "\n\nCada pasta só é removida se ainda estiver vazia.",
            ));
        }
        self.question = Some(Question { text, action: Action::Delete });
    }

    pub fn answer(&mut self, yes: bool) {
        let Some(question) = self.question.take() else { return };
        match question.action {
            _ if !yes => {}
            Action::StartSearch(folder) => self.search(folder),
            Action::Open(path) => self.open_now(&path),
            Action::Delete => self.delete(),
        }
    }

    pub fn cancel(&mut self) {
        if let Some(task) = &self.task {
            task.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Opens a folder in the file manager or a file in the default program, to
    /// check it before deleting. If opening may run something, asks first.
    pub fn open(&mut self, row: Row) {
        let (g, a) = match row {
            Row::FileEntry(g, a) => (g, a),
            Row::Folder(p) => {
                let path = self.empty_folders[p].path.clone();
                return self.report_opening(&path, opening::open_folder(&path));
            }
            Row::Folders | Row::Group(_) => return,
        };
        let path = self.groups[g].files[a].path.clone();
        if opening::may_execute(&path) {
            let text = opening::question(&path);
            self.question = Some(Question { text, action: Action::Open(path) });
        } else {
            self.open_now(&path);
        }
    }

    pub fn open_author_site(&mut self) {
        let site = Path::new(crate::AUTHOR_SITE);
        self.report_opening(site, opening::open(site));
    }

    fn open_now(&mut self, path: &Path) {
        self.report_opening(path, opening::open(path));
    }

    fn report_opening(&mut self, path: &Path, result: Result<(), String>) {
        match result {
            Ok(()) => {
                let path = path.to_string_lossy();
                self.notify(tf!("Opening {path}…", "Abrindo {path}…"));
            }
            Err(error) => self.set_status(error),
        }
    }

    // ----------------------------------------------------------------- parallel work

    fn start_task(&mut self, job: impl FnOnce(&AtomicBool, &Mutex<Progress>) -> Outcome + Send + 'static) {
        let (sender, incoming) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(Mutex::new(Progress::default()));
        self.task = Some(Task { cancel: cancel.clone(), progress: progress.clone(), incoming });
        std::thread::spawn(move || {
            // If the screen has already closed there is no one to receive it, and that is
            // fine.
            let _ = sender.send(job(&cancel, &progress));
        });
    }

    fn search(&mut self, folder: PathBuf) {
        self.groups.clear();
        self.empty_folders.clear();
        self.searched_folders = self.options.empty_folders;
        self.warnings.clear();
        self.show_warnings = false;
        let options = self.options;
        self.start_task(move |cancel, progress| {
            let start = Instant::now();
            let result = engine::find_duplicates(&folder, options, cancel, &|p| {
                *progress.lock().unwrap() = p;
            });
            Outcome::Search(result, start.elapsed().as_secs_f32())
        });
    }

    fn delete(&mut self) {
        let plans: Vec<Plan> = self
            .groups
            .iter()
            .enumerate()
            .filter(|(_, group)| group.selected_count() > 0)
            .map(|(g, group)| {
                let (delete, staying): (Vec<_>, Vec<_>) =
                    group.files.iter().cloned().enumerate().partition(|(a, _)| group.selected[*a]);
                Plan { group: g, delete, staying: staying.into_iter().map(|(_, a)| a).collect() }
            })
            .collect();
        let marked_folders = self.empty_folders.iter().cloned().enumerate().filter(|(_, p)| p.selected);
        let folders: Vec<(usize, EmptyFolder)> = marked_folders.collect();
        self.warnings.clear();
        let recycle = self.recycle;
        self.start_task(move |cancel, progress| Outcome::Deletion(run(plans, folders, recycle, cancel, progress)));
    }

    /// Collects the result, if it has arrived. The screens call this several
    /// times per second while [`Session::busy`].
    pub fn update(&mut self) {
        let Some(task) = &self.task else { return };
        match task.incoming.try_recv() {
            Err(TryRecvError::Empty) => return,
            Ok(Outcome::Search(result, seconds)) => self.receive_search(result, seconds),
            Ok(Outcome::Deletion(deletion)) => self.receive_deletion(deletion),
            // The thread died without replying. It should not happen, but the screen must
            // work again.
            Err(TryRecvError::Disconnected) => {
                self.groups.clear();
                self.empty_folders.clear();
                self.set_status(t(
                    "The operation stopped because of an internal error. Search again.",
                    "A operação parou por um erro interno. Procure de novo.",
                ));
            }
        }
        self.task = None;
    }

    fn receive_search(&mut self, result: Result<SearchResult, Error>, seconds: f32) {
        let result = match result {
            Ok(result) => result,
            Err(Error::Cancelled) => {
                self.set_status(t("Search cancelled.", "Busca cancelada."));
                return;
            }
            Err(error) => {
                self.set_status(tf!("Could not read the folder: {error}.", "Não foi possível ler a pasta: {error}."));
                return;
            }
        };
        self.groups = result.groups;
        self.empty_folders = result.empty_folders;
        self.folders_open = true;
        self.warnings = result.warnings;
        let mut text = if self.groups.is_empty() {
            t("No duplicates found.", "Nenhum duplicado encontrado.").to_string()
        } else {
            let copies: usize = self.groups.iter().map(|g| g.files.len() - 1).sum();
            let bytes = size(self.groups.iter().map(Group::wasted).sum());
            let groups = count_of(
                self.groups.len(),
                t("group of duplicates", "grupo de duplicados"),
                t("groups of duplicates", "grupos de duplicados"),
            );
            let copies = count_of(copies, t("extra copy", "cópia a mais"), t("extra copies", "cópias a mais"));
            format!("{groups}, {copies}, {bytes}.")
        };
        if self.searched_folders {
            text.push_str(&match self.empty_folders.len() {
                0 => t(" No empty folders.", " Nenhuma pasta vazia.").to_string(),
                _ => format!(" {}.", self.folders_title()),
            });
        }
        let seconds = decimal(seconds.into());
        let total = count_of(
            result.total as usize,
            t("file checked", "arquivo verificado"),
            t("files checked", "arquivos verificados"),
        );
        text.push_str(&tf!(" {total} in {seconds} s", " {total} em {seconds} s"));
        if result.hidden_skipped > 0 {
            let hidden = result.hidden_skipped as usize;
            text.push_str("; ");
            text.push_str(&count_of(
                hidden,
                t("hidden item skipped", "item oculto ignorado"),
                t("hidden items skipped", "itens ocultos ignorados"),
            ));
        }
        if result.cloud_only > 0 {
            text.push_str("; ");
            text.push_str(&thousands(result.cloud_only as u64));
            text.push_str(t(
                " only in the cloud, not compared (see the warnings)",
                " só na nuvem, não comparados (veja os avisos)",
            ));
        }
        self.set_status(text + ".");
    }

    fn receive_deletion(&mut self, deletion: Deletion) {
        let mut by_group: HashMap<usize, Vec<usize>> = HashMap::new();
        for (g, position, _) in &deletion.deleted {
            by_group.entry(*g).or_default().push(*position);
        }
        for (g, positions) in by_group {
            self.groups[g].take_out(&positions);
        }
        self.groups.retain(|g| g.files.len() > 1);
        let removed: HashSet<usize> = deletion.folders.iter().copied().collect();
        let mut positions = 0..;
        self.empty_folders.retain(|_| !removed.contains(&positions.next().unwrap()));

        let bytes = deletion.deleted.iter().map(|x| x.2).sum();
        let n = deletion.deleted.len();
        let mut text = String::new();
        if n > 0 || deletion.folders.is_empty() {
            let files = count_of(n, t("file deleted", "arquivo apagado"), t("files deleted", "arquivos apagados"));
            text = format!("{files} ({}).", size(bytes));
        }
        if !deletion.folders.is_empty() {
            let folders = count_of(
                deletion.folders.len(),
                t("folder removed", "pasta removida"),
                t("folders removed", "pastas removidas"),
            );
            text = format!("{text} {folders}.").trim_start().to_string();
        }
        if deletion.cancelled {
            text.push_str(t(" The rest was cancelled.", " O restante foi cancelado."));
        }
        if !deletion.failures.is_empty() {
            let failures = count_of(
                deletion.failures.len(),
                t("item was not deleted", "item não foi apagado"),
                t("items were not deleted", "itens não foram apagados"),
            );
            text.push_str(&tf!(" {failures}, see the warnings.", " {failures}, veja os avisos."));
            self.show_warnings = true;
        }
        self.warnings = deletion.failures;
        self.set_status(text);
    }

    /// Text and fraction (0 to 1) of the progress. Fraction None: unknown
    /// total.
    pub fn progress_text(&self) -> Option<(String, Option<f32>)> {
        let task = self.task.as_ref()?;
        if task.cancel.load(Ordering::Relaxed) {
            return Some((t("Cancelling…", "Cancelando…").into(), None));
        }
        let fraction = |done: u64, total: u64| Some(done as f32 / total.max(1) as f32);
        let progress = *task.progress.lock().unwrap();
        Some(match progress {
            Progress::Starting => (t("Starting…", "Começando…").into(), None),
            Progress::Listing { files } => {
                let n = thousands(files);
                (tf!("Listing: {n} files…", "Listando: {n} arquivos…"), None)
            }
            Progress::Sorting { done, total } => (
                tf!(
                    "Picking candidates: {} of {}…",
                    "Separando candidatos: {} de {}…",
                    thousands(done),
                    thousands(total)
                ),
                fraction(done, total),
            ),
            Progress::Reading { done, total } => (
                tf!("Reading full content: {} of {}…", "Lendo o conteúdo completo: {} de {}…", size(done), size(total)),
                fraction(done, total),
            ),
            Progress::Deleting { done, total } => (
                tf!(
                    "Checking and deleting: {} of {}…",
                    "Conferindo e apagando: {} de {}…",
                    thousands(done),
                    thousands(total)
                ),
                fraction(done, total),
            ),
        })
    }
}

fn starting_hint() -> &'static str {
    t("Choose a folder and search.", "Escolha uma pasta e mande procurar.")
}

fn to_delete(summary: &str) -> String {
    tf!("To delete: {summary}.", "Para apagar: {summary}.")
}

fn empty_folders(n: usize) -> String {
    count_of(n, t("empty folder", "pasta vazia"), t("empty folders", "pastas vazias"))
}

/// Deletes what was planned, one item at a time. Runs in the other thread.
fn run(
    plans: Vec<Plan>,
    folders: Vec<(usize, EmptyFolder)>,
    recycle: bool,
    cancel: &AtomicBool,
    progress: &Mutex<Progress>,
) -> Deletion {
    let remove: fn(&Path) -> Result<(), Error> = if recycle { deletion::to_bin } else { deletion::permanent };
    let total = plans.iter().map(|p| p.delete.len()).sum::<usize>() as u64 + folders.len() as u64;
    let mut done = 0;
    let mut output = Deletion::default();
    for plan in plans {
        for (position, file) in plan.delete {
            *progress.lock().unwrap() = Progress::Deleting { done, total };
            let attempt = if cancel.load(Ordering::Relaxed) {
                Err(Error::Cancelled)
            } else {
                deletion::delete(&file, &plan.staying, cancel, remove)
            };
            match attempt {
                Ok(()) => {
                    // With hard links, the content stays on disk under another name.
                    let freed = if file.links == 1 { file.size } else { 0 };
                    output.deleted.push((plan.group, position, freed));
                }
                Err(Error::Cancelled) => {
                    output.cancelled = true;
                    return output;
                }
                Err(error) => output.failures.push((file.path, error.to_string())),
            }
            done += 1;
        }
    }
    for (position, folder) in folders {
        *progress.lock().unwrap() = Progress::Deleting { done, total };
        if cancel.load(Ordering::Relaxed) {
            output.cancelled = true;
            return output;
        }
        match deletion::delete_folder(&folder, recycle) {
            Ok(()) => output.folders.push(position),
            Err(error) => output.failures.push((folder.path, error.to_string())),
        }
        done += 1;
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::language::{self, Language};

    impl Session {
        fn end_notice(&mut self) {
            self.notice.as_mut().unwrap().1 = Instant::now();
        }
    }

    #[test]
    fn an_opening_message_disappears_and_the_result_comes_back() {
        let mut session = Session::new(None, Settings::default());
        session.set_status("3 files deleted.");
        session.report_opening(Path::new("photo.jpg"), Ok(()));
        assert_eq!(session.message(), "Opening photo.jpg…");
        assert!(session.notice_left().is_some());
        session.end_notice();
        assert_eq!(session.message(), "3 files deleted.");
        assert!(session.notice_left().is_none());

        session.report_opening(Path::new("photo.jpg"), Err("Could not open".into()));
        assert_eq!(session.message(), "Could not open");
        assert!(session.notice_left().is_none(), "errors stay on screen");
    }

    #[test]
    fn a_new_result_replaces_the_notice() {
        let mut session = Session::new(None, Settings::default());
        session.notify("Settings saved.");
        session.summarize_selected();
        assert_eq!(session.message(), "Nothing selected.");
    }

    #[test]
    fn no_message_in_the_old_language_comes_back() {
        let mut session = Session::new(None, Settings::default());
        session.configure(Setting::Language, 1);
        assert_eq!(session.message(), "Configurações salvas.");
        session.end_notice();
        assert_eq!(session.message(), "Escolha uma pasta e mande procurar.");
        language::set_current(Language::English);
    }
}

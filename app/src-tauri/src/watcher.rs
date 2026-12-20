//! Background watcher: checks the downloads folder every few seconds and installs new archives.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;

use crate::db;
use crate::engine::{self, Status, Step};

const POLL: Duration = Duration::from_secs(5);
const SETTLE: Duration = Duration::from_secs(10);
const GIVE_UP_WAITING: Duration = Duration::from_secs(30 * 60);
const MAX_ACTIVITY: usize = 200;
const MAX_RECYCLED: usize = 500;

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub library_dir: String,
    pub watch_dir: String,
    pub delete_archives: bool,
    /// Folders watched besides watch_dir.
    pub extra_watch_dirs: Vec<String>,
    /// Sends matching products to another library. The first match wins; the rest go to library_dir.
    pub library_rules: Vec<LibraryRule>,
    /// Where archives that can't be installed go. Empty: "DAZ Failed" inside the downloads folder.
    pub failed_dir: String,
    pub paused: bool,
    pub ask_first: bool,
    /// Also install archives that arrived while the app was closed.
    pub install_missed: bool,
    pub notifications: Notifications,
    pub keep_in_tray: bool,
    pub start_with_windows: bool,
    /// Only for a start by Windows.
    pub start_hidden: bool,
    pub check_updates: bool,
    /// The user has answered once what closing the window should do.
    pub close_asked: bool,
    /// Nothing is installed until the user has confirmed the folders once.
    pub configured: bool,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryRule {
    /// Text to look for in a product's folder paths, e.g. "Genesis 8".
    pub contains: String,
    pub dir: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Notifications {
    All,
    Failures,
    Off,
}

impl Settings {
    pub fn watch_dirs(&self) -> impl Iterator<Item = &String> {
        std::iter::once(&self.watch_dir).chain(&self.extra_watch_dirs)
    }

    pub fn library_dirs(&self) -> impl Iterator<Item = &String> {
        std::iter::once(&self.library_dir).chain(self.library_rules.iter().map(|r| &r.dir))
    }

    fn library_for(&self, folders: &[&str]) -> PathBuf {
        let matches = |r: &&LibraryRule| {
            let text = r.contains.to_lowercase();
            folders.iter().any(|f| f.to_lowercase().contains(&text))
        };
        PathBuf::from(self.library_rules.iter().find(matches).map_or(&self.library_dir, |r| &r.dir))
    }
}

impl Default for Settings {
    fn default() -> Self {
        let docs = dirs::document_dir().unwrap_or_default();
        Settings {
            library_dir: docs.join("DAZ 3D").join("Studio").join("My Library").to_string_lossy().into_owned(),
            watch_dir: dirs::download_dir().unwrap_or_default().to_string_lossy().into_owned(),
            delete_archives: true,
            extra_watch_dirs: vec![],
            library_rules: vec![],
            failed_dir: String::new(),
            paused: false,
            ask_first: false,
            install_missed: false,
            notifications: Notifications::All,
            keep_in_tray: false,
            start_with_windows: false,
            start_hidden: true,
            check_updates: true,
            close_asked: false,
            configured: false,
        }
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Activity {
    pub id: u64,
    pub time: i64,
    pub archive: String,
    /// installed | waiting | notdaz | skipped | failed
    pub kind: &'static str,
    pub message: String,
    pub details: Vec<String>,
    /// Library folders the product went into (library-relative).
    pub folders: Vec<String>,
}

/// Sent while an archive is installed: files done / files to do, both 0 until copying starts.
#[derive(Clone, Serialize)]
pub struct Progress<'a> {
    pub archive: &'a str,
    pub done: usize,
    pub total: usize,
}

/// Sent before copying starts, and again when the real name or cover turns up.
#[derive(Clone, Serialize)]
pub struct Preview<'a> {
    pub archive: &'a str,
    pub name: &'a str,
    pub thumbnail: Option<&'a str>,
}

/// An archive waiting for the user to say Install or Skip.
#[derive(Clone, Serialize)]
pub struct Pending {
    pub key: String,
    pub archive: String,
    pub name: String,
    pub size: u64,
}

/// Which archives are old. Kept on disk to install those that arrived while the app was closed.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct WatchState {
    /// Watched folders whose archives from before are in `seen`.
    dirs: HashSet<String>,
    /// Keys (see `key`) of archives in a watched folder that were there before, or were handled and stayed.
    seen: HashSet<String>,
    /// Keys of archives Daztaller installed and moved to the Recycle Bin, so restoring one doesn't re-install it.
    recycled: VecDeque<String>,
}

impl WatchState {
    /// Starts from what is there now, unless missed archives are wanted. Recycled keys always stay.
    fn load(path: &Path, keep: bool) -> Self {
        let mut st: Self = fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        if !keep {
            st.dirs.clear();
            st.seen.clear();
        }
        st
    }

    fn is_known(&self, key: &str) -> bool {
        self.seen.contains(key) || self.recycled.iter().any(|k| k == key)
    }

    fn mark_recycled(&mut self, key: String) {
        self.recycled.retain(|k| k != &key);
        self.recycled.push_back(key);
        while self.recycled.len() > MAX_RECYCLED {
            self.recycled.pop_front();
        }
    }

    /// Takes in the keys of the archives in each watched folder, None when it can't be read. Every archive that
    /// isn't in `seen` afterwards is new. Dates can't tell: a file keeps them when it's moved here.
    fn update(&mut self, now: &[(&String, Option<HashSet<String>>)]) {
        self.dirs.retain(|d| now.iter().any(|(n, _)| *n == d));
        for (dir, keys) in now {
            if let Some(keys) = keys && self.dirs.insert(dir.to_string()) {
                self.seen.extend(keys.iter().cloned());
            }
        }
        // Forget archives that are gone, but not those on a drive that is unplugged.
        self.seen.retain(|k| now.iter().any(|(dir, keys)| match keys {
            Some(keys) => keys.contains(k),
            None => key_path(k).parent() == Some(Path::new(dir)),
        }));
    }

    fn save(&self, path: &Path) {
        let _ = serde_json::to_string(self).map_err(io::Error::from).and_then(|s| write_whole(path, &s));
    }
}

/// Tells archives apart. With the time, so the same file downloaded again counts as new.
fn key(path: &Path, meta: &fs::Metadata) -> String {
    let modified = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).unwrap_or_default();
    format!("{}|{}|{}", path.display(), meta.len(), modified.as_millis())
}

fn key_path(key: &str) -> &Path {
    Path::new(key.split_once('|').map_or(key, |(p, _)| p))
}

/// The install that is running. Found at the start of the app, it's one that was cut off.
#[derive(Default, Serialize, Deserialize)]
struct Unfinished {
    key: String,
    archive: String,
    name: String,
    library: String,
    /// The files it was about to add.
    files: Vec<String>,
    /// The product's id when this was already the second try.
    product: Option<i64>,
    second_try: bool,
}

impl Unfinished {
    fn save(&self, path: &Path) {
        let _ = serde_json::to_string(self).map_err(io::Error::from).and_then(|s| write_whole(path, &s));
    }

    /// Lists the files a cut-off install added, so they can be uninstalled. The archive still has to be installed again.
    fn recover(path: &Path, db_path: &Path) -> Option<Self> {
        let mut u: Unfinished = serde_json::from_str(&fs::read_to_string(path).ok()?).ok()?;
        let library = Path::new(&u.library);
        if library.is_dir() {
            u.files.retain(|f| engine::long_path(&library.join(f)).is_file());
        }
        if !u.files.is_empty() {
            let folders: std::collections::BTreeSet<String> = u.files.iter().filter_map(|f| engine::content_folder(f)).map(String::from).collect();
            let p = db::NewProduct {
                name: &u.name, archive: &u.archive, installed_at: now_secs(), library: &u.library, folders: folders.into_iter().collect(),
                existing: 0, thumbnail: None, files: &u.files, existing_files: &[],
            };
            let saved = db::open(db_path).and_then(|mut c| match u.product {
                Some(id) => db::finish_product(&mut c, id, &p),
                None => db::add_product(&mut c, &p),
            });
            // When this fails the file stays for the next start.
            u.product = Some(saved.ok()?);
        }
        let _ = fs::remove_file(path);
        key_path(&u.key).exists().then_some(u)
    }
}

/// Writes next to the file, then renames, so a crash never leaves half a file.
fn write_whole(path: &Path, text: &str) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    let mut f = fs::File::create(&tmp)?;
    f.write_all(text.as_bytes())?;
    f.sync_all()?;
    fs::rename(&tmp, path)
}

pub struct Shared {
    pub data_dir: PathBuf,
    pub settings: Mutex<Settings>,
    pub activity: Mutex<VecDeque<Activity>>,
    pub pending: Mutex<Vec<Pending>>,
    /// The user's answers to pending archives: install or skip.
    pub answers: Mutex<HashMap<String, bool>>,
    /// Held while library files are added or removed.
    pub busy: Mutex<()>,
    /// The app is closing: start no more installs.
    pub quitting: AtomicBool,
}

impl Shared {
    pub fn load(data_dir: PathBuf) -> Self {
        let settings = fs::read_to_string(data_dir.join("settings.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        Shared { data_dir, settings: Mutex::new(settings), activity: Mutex::default(), pending: Mutex::default(), answers: Mutex::default(), busy: Mutex::default(), quitting: AtomicBool::new(false) }
    }

    pub fn save_settings(&self, s: &Settings) -> io::Result<()> {
        write_whole(&self.data_dir.join("settings.json"), &serde_json::to_string_pretty(s)?)
    }

    pub fn db_path(&self) -> PathBuf {
        self.data_dir.join("library.db")
    }

    fn temp_root(&self) -> PathBuf {
        std::env::temp_dir().join("DazAutoInstaller")
    }
}

pub fn now_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn age(t: io::Result<SystemTime>) -> Duration {
    t.ok().and_then(|t| SystemTime::now().duration_since(t).ok()).unwrap_or_default()
}

fn strip_download_suffix(name: &str) -> &str {
    let lower = name.to_ascii_lowercase();
    for suf in [".crdownload", ".part", ".tmp"] {
        if lower.ends_with(suf) {
            return &name[..name.len() - suf.len()];
        }
    }
    name
}

/// For "x.part1.rar": the later parts next to it. `include_downloading` also returns ones the browser is still writing.
fn other_volumes(path: &Path, include_downloading: bool) -> Vec<PathBuf> {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else { return vec![] };
    let Some((prefix, 1)) = engine::rar_volume(name) else { return vec![] };
    let Some(Ok(rd)) = path.parent().map(fs::read_dir) else { return vec![] };
    rd.flatten()
        .filter(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            let base = if include_downloading { strip_download_suffix(&n) } else { &n };
            matches!(engine::rar_volume(base), Some((p, k)) if k >= 2 && p.eq_ignore_ascii_case(prefix))
        })
        .map(|e| e.path())
        .collect()
}

fn is_unlocked(path: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        fs::OpenOptions::new().read(true).share_mode(0).open(path).is_ok()
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        true
    }
}

/// Finished downloading: old enough, not empty, all parts done, and no other program has any part open.
fn ready(path: &Path, meta: &fs::Metadata) -> bool {
    // Some browsers (Firefox) make an empty placeholder and download into a separate .part file.
    if age(meta.modified()) < SETTLE || meta.len() == 0 || !is_unlocked(path) {
        return false;
    }
    for v in other_volumes(path, true) {
        let Ok(m) = fs::metadata(&v) else { return false };
        let done = v.extension().is_some_and(|e| e.eq_ignore_ascii_case("rar"));
        if !done || m.len() == 0 || age(m.modified()) < SETTLE || !is_unlocked(&v) {
            return false;
        }
    }
    true
}

/// Windows deletes files for good on drives without a Recycle Bin: network drives and USB sticks.
pub fn has_recycle_bin(path: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        unsafe extern "system" {
            fn GetDriveTypeW(root: *const u16) -> u32;
        }
        const DRIVE_FIXED: u32 = 3;
        let Some(std::path::Component::Prefix(drive)) = path.components().next() else { return false };
        let root: Vec<u16> = drive.as_os_str().encode_wide().chain("\\\0".encode_utf16()).collect();
        // SAFETY: root ends with a zero and lives through the call.
        unsafe { GetDriveTypeW(root.as_ptr()) == DRIVE_FIXED }
    }
    #[cfg(not(windows))]
    true
}

/// Renames, or copies when the target is on another drive.
fn move_file(from: &Path, to: &Path) -> io::Result<()> {
    fs::rename(from, to).or_else(|_| {
        fs::copy(from, to)?;
        fs::remove_file(from)
    })
}

/// Moves the archive (and its other parts) to the failed folder with a note. Returns the folder.
/// A name clash puts the set in its own subfolder so part names stay intact.
fn move_to_failed(path: &Path, failed_dir: &str, note: &str) -> io::Result<PathBuf> {
    let failed = if failed_dir.is_empty() { path.parent().unwrap_or(Path::new(".")).join("DAZ Failed") } else { PathBuf::from(failed_dir) };
    let mut files = vec![path.to_path_buf()];
    files.extend(other_volumes(path, false));
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let mut dir = failed.clone();
    let mut i = 1;
    while files.iter().any(|f| dir.join(f.file_name().unwrap_or_default()).exists()) {
        dir = failed.join(format!("{stem} ({i})"));
        i += 1;
    }
    fs::create_dir_all(&dir)?;
    for f in &files {
        move_file(f, &dir.join(f.file_name().unwrap_or_default()))?;
    }
    let mut reason = dir.join(path.file_name().unwrap_or_default()).into_os_string();
    reason.push(".reason.txt");
    fs::write(reason, note)?;
    Ok(dir)
}

/// A readable product name from an archive name.
fn file_title(name: &str) -> String {
    let stem = engine::rar_volume(name).map(|(p, _)| p.to_string())
        .unwrap_or_else(|| Path::new(name).file_stem().unwrap_or_default().to_string_lossy().into_owned());
    engine::clean_name(&stem)
}

fn plural(n: usize, word: &str) -> String {
    if n == 1 { format!("1 {word}") } else { format!("{n} {word}s") }
}

pub fn spawn(app: AppHandle, shared: Arc<Shared>) {
    std::thread::spawn(move || {
        // Leftovers from an app that was closed mid-install.
        let _ = fs::remove_dir_all(shared.temp_root());
        let state_path = shared.data_dir.join("watch-state.json");
        let s = shared.settings.lock().unwrap().clone();
        let state = WatchState::load(&state_path, s.install_missed);
        let mut w = Watcher { app, shared, state, state_path, waiting: HashMap::new(), no_library: HashMap::new(), resume: None };
        if let Some(u) = Unfinished::recover(&w.unfinished_path(), &w.shared.db_path()) {
            if u.second_try {
                // Not again: the archive may be what stops the app.
                w.report(&u.archive, "failed", "Not installed completely: Daztaller was stopped twice while installing it".into(), vec!["The archive is still in your downloads".into()], vec![]);
            } else {
                if s.ask_first {
                    w.shared.answers.lock().unwrap().insert(u.key.clone(), true); // it was approved
                }
                w.resume = Some(u);
            }
        }
        loop {
            let s = w.shared.settings.lock().unwrap().clone();
            if s.configured {
                w.pass(&s);
            }
            std::thread::sleep(POLL);
        }
    });
}

struct Watcher {
    app: AppHandle,
    shared: Arc<Shared>,
    state: WatchState,
    state_path: PathBuf,
    /// Multi-part archives missing parts: when we last saw progress, and how many parts were there.
    waiting: HashMap<String, (Instant, usize)>,
    /// Archives whose library folder isn't there, and that folder.
    no_library: HashMap<String, String>,
    /// An install that was cut off when the app was last open.
    resume: Option<Unfinished>,
}

impl Watcher {
    fn unfinished_path(&self) -> PathBuf {
        self.shared.data_dir.join("unfinished.json")
    }

    fn mark_seen(&mut self, key: String) {
        self.state.seen.insert(key);
        self.state.save(&self.state_path);
    }

    fn mark_recycled(&mut self, key: String) {
        self.state.mark_recycled(key);
        self.state.save(&self.state_path);
    }

    fn pass(&mut self, s: &Settings) {
        let mut asking = Vec::new();
        let mut archives = Vec::new();
        let mut now = Vec::new();
        for dir in s.watch_dirs() {
            let keys = fs::read_dir(dir).ok().map(|rd| {
                let mut keys = HashSet::new();
                for e in rd.flatten() {
                    let name = e.file_name().to_string_lossy().into_owned();
                    let Ok(meta) = e.metadata() else { continue };
                    if meta.is_file() && engine::is_archive_name(&name) && !engine::is_later_volume(&name) {
                        let key = key(&e.path(), &meta);
                        keys.insert(key.clone());
                        archives.push((e.path(), meta, name, key));
                    }
                }
                keys
            });
            now.push((dir, keys));
        }
        let before = self.state.clone();
        self.state.update(&now);
        if self.state != before {
            self.state.save(&self.state_path);
        }
        for (path, meta, name, key) in archives {
            let resuming = self.resume.as_ref().is_some_and(|u| u.key == key);
            if self.state.is_known(&key) && !resuming {
                continue;
            }
            if !ready(&path, &meta) {
                continue;
            }
            // Tried again when the folder is back, or when the settings no longer use it.
            if self.no_library.get(&key).is_some_and(|d| !Path::new(d).is_dir() && s.library_dirs().any(|l| l == d)) {
                continue;
            }
            // A multi-part archive missing parts is only retried when another part shows up, or after 30 minutes.
            let wait = self.waiting.get(&key).copied();
            if let Some((since, parts)) = wait {
                if other_volumes(&path, false).len() == parts && since.elapsed() < GIVE_UP_WAITING {
                    continue;
                }
            }
            let answer = self.shared.answers.lock().unwrap().remove(&key);
            if answer == Some(false) {
                self.mark_seen(key);
                self.report(&name, "skipped", "Skipped".into(), vec!["The archive is still in your downloads".into()], vec![]);
                continue;
            }
            let approved = answer == Some(true);
            // Reading a big archive's file list is slow, so it's done once.
            let asked = self.shared.pending.lock().unwrap().iter().any(|p| p.key == key);
            if s.paused && !approved {
                // Keep already-pending prompts visible, but don't scan or ask about new archives while paused.
                if asked && s.ask_first {
                    asking.push(Pending { key, name: file_title(&name), archive: name, size: meta.len() });
                }
                continue;
            }
            if s.ask_first && !approved && (asked || engine::looks_like_daz(&path)) {
                asking.push(Pending { key, name: file_title(&name), archive: name, size: meta.len() });
                continue;
            }
            let shared = self.shared.clone();
            let _busy = shared.busy.lock().unwrap();
            if shared.quitting.load(Ordering::SeqCst) {
                return;
            }
            let status = self.handle(s, &path, &name, key.clone(), wait);
            let _ = fs::remove_file(self.unfinished_path());
            if matches!(status, Status::NoLibrary | Status::NotReady) {
                self.state.seen.remove(&key); // a resumed one is tried again too
            }
            if matches!(status, Status::NoLibrary | Status::NotReady) && approved {
                // Don't ask again when the folder is back or the last part is there.
                shared.answers.lock().unwrap().insert(key, true);
            }
        }
        self.ask(asking);
    }

    /// Shows the archives that need an answer, and announces new ones.
    fn ask(&self, asking: Vec<Pending>) {
        let answers = self.shared.answers.lock().unwrap();
        let asking: Vec<Pending> = asking.into_iter().filter(|p| !answers.contains_key(&p.key)).collect();
        drop(answers);
        let old = std::mem::replace(&mut *self.shared.pending.lock().unwrap(), asking.clone());
        if old.iter().map(|p| &p.key).eq(asking.iter().map(|p| &p.key)) {
            return;
        }
        let _ = self.app.emit("pending", &asking);
        for p in asking.iter().filter(|p| !old.iter().any(|o| o.key == p.key)) {
            self.notify(&format!("Install {}?", p.name), "Open Daztaller to install or skip it.", false);
        }
    }

    fn handle(&mut self, s: &Settings, path: &Path, name: &str, key: String, wait: Option<(Instant, usize)>) -> Status {
        // shortcut: an archive of archives goes to one library, picked by its first part. Split it when a product needs two.
        let library = std::cell::OnceCell::<PathBuf>::new();
        let pick = |folders: &[&str]| library.get_or_init(|| s.library_for(folders)).clone();
        let app = &self.app;
        // Only called for DAZ content, so other downloads never show progress.
        let last = std::cell::Cell::new(Instant::now());
        let file_title = file_title(name);
        // The first name and cover win, as they do in the saved product.
        let title = std::cell::OnceCell::<String>::new();
        let cover = std::cell::OnceCell::<String>::new();
        let preview = || {
            let _ = app.emit("install-preview", Preview {
                archive: name,
                name: title.get().unwrap_or(&file_title).as_str(),
                thumbnail: cover.get().map(String::as_str),
            });
        };
        let resumed = self.resume.take_if(|u| u.key == key);
        let unfinished_path = self.unfinished_path();
        let unfinished = std::cell::RefCell::new(Unfinished {
            key: key.clone(), archive: name.into(), name: file_title.clone(), second_try: resumed.is_some(),
            product: resumed.as_ref().and_then(|u| u.product), ..Default::default()
        });
        unfinished.borrow().save(&unfinished_path);
        let progress = |step: Step| match step {
            Step::Plan { library, new } => {
                let mut u = unfinished.borrow_mut();
                u.library = library.to_string_lossy().into_owned();
                u.files.extend_from_slice(new);
                u.save(&unfinished_path);
            }
            Step::Unpacking => preview(),
            Step::Name(n) => { if title.set(n.to_string()).is_ok() { preview() } }
            Step::Thumbnail(t) => { if cover.set(db::jpeg_url(t)).is_ok() { preview() } }
            Step::Copying { done, total } => {
                if done == 0 { preview(); }
                // At most ~10 events a second, plus each start and finish.
                if done == 0 || done == total || last.get().elapsed() >= Duration::from_millis(100) {
                    last.set(Instant::now());
                    let _ = app.emit("install-progress", Progress { archive: name, done, total });
                }
            }
        };
        let mut r = engine::install_archive(path, &pick, &self.shared.temp_root(), &progress);

        if r.status == Status::NotReady {
            let parts = other_volumes(path, false).len();
            if wait.is_none() {
                self.report(name, "waiting", "Waiting for the other parts to finish downloading".into(), vec![], vec![]);
            }
            if wait.is_none_or(|(_, p)| p != parts) {
                self.waiting.insert(key, (Instant::now(), parts));
                let _ = self.app.emit("install-paused", name);
                return r.status;
            }
            r.status = Status::Unreadable;
            r.reason = "the other parts of this multi-part archive never arrived".into();
        }
        self.waiting.remove(&key);
        if r.status == Status::NoLibrary {
            // Only the first time, not again after e.g. a settings change.
            if self.no_library.insert(key, r.detail.clone()).as_ref() != Some(&r.detail) {
                let message = format!("Waiting: the library folder isn't available ({})", r.detail);
                self.notify(&format!("Can't install {file_title} yet"), &message, true);
                self.report(name, "waiting", message, vec!["It installs as soon as the folder is back".into()], vec![]);
            }
            return r.status;
        }
        self.no_library.remove(&key);

        let mut details = Vec::new();
        let folders: Vec<String> = r.folders.iter().cloned().collect();
        let product_name = r.product_name.clone().unwrap_or(file_title);
        if r.status == Status::Installed || !r.installed.is_empty() {
            let library = library.get().map_or_else(|| s.library_dir.clone(), |l| l.to_string_lossy().into_owned());
            // Unless a library rule changed in between, it completes the product listed at the start.
            let unfinished = resumed.filter(|u| db::same_dir(&u.library, &library)).and_then(|u| u.product);
            let saved = db::open(&self.shared.db_path()).and_then(|mut c| {
                let product = db::NewProduct {
                    name: &product_name,
                    archive: name,
                    installed_at: now_secs(),
                    library: &library,
                    folders: folders.clone(),
                    existing: r.existing.len(),
                    thumbnail: r.thumbnail.as_deref(),
                    files: &r.installed,
                    existing_files: &r.existing,
                };
                match unfinished {
                    Some(id) => db::finish_product(&mut c, id, &product),
                    None => db::add_product(&mut c, &product),
                }
            });
            let _ = fs::remove_file(&unfinished_path);
            match saved {
                Ok(_) => { let _ = self.app.emit("library-changed", ()); }
                Err(e) => details.push(format!("Couldn't save it to the library list: {e}")),
            }
        }

        match r.status {
            Status::NotDaz => {
                self.mark_seen(key);
                self.report(name, "notdaz", "Ignored: no DAZ content inside".into(), details, vec![]);
            }
            Status::Installed => {
                let message = if r.installed.is_empty() {
                    "Already installed, nothing new to add".to_string()
                } else {
                    format!("Installed {}", plural(r.installed.len(), "new file"))
                };
                if !r.existing.is_empty() {
                    details.push(format!("{} already in your library (kept, not replaced)", plural(r.existing.len(), "file")));
                }
                if r.unrecognized > 0 {
                    details.push(format!("{} ignored (promo images, readmes...)", plural(r.unrecognized, "extra file")));
                }
                if r.partial {
                    self.mark_seen(key);
                    details.push("Part of it failed, so the archive was kept".into());
                } else if s.delete_archives && !has_recycle_bin(path) {
                    self.mark_seen(key);
                    details.push("Archive kept: there is no Recycle Bin on its drive".into());
                } else if s.delete_archives {
                    let mut files = vec![path.to_path_buf()];
                    files.extend(other_volumes(path, false));
                    match trash::delete_all(&files) {
                        Ok(()) => {
                            self.mark_recycled(key);
                            details.push("Archive moved to the Recycle Bin".into());
                        }
                        Err(e) => {
                            self.mark_seen(key);
                            details.push(format!("Couldn't delete the archive: {e}"));
                        }
                    }
                } else {
                    self.mark_seen(key);
                }
                self.notify(&format!("Installed {product_name}"), &message, false);
                self.report(name, "installed", message, details, folders);
            }
            // It may be anything, so it isn't touched.
            Status::Unreadable => {
                self.mark_seen(key);
                details.push("The archive was left where it is".into());
                self.report(name, "skipped", format!("Couldn't open it: {}", r.reason), details, vec![]);
            }
            Status::Failed | Status::NotReady | Status::NoLibrary => {
                let mut note = r.reason.clone();
                if !r.detail.is_empty() {
                    note.push_str(&format!("\r\n\r\nDetails: {}", r.detail));
                }
                match move_to_failed(path, &s.failed_dir, &note) {
                    Ok(dir) => details.push(format!("Moved to {}", dir.display())),
                    Err(e) => {
                        self.mark_seen(key);
                        details.push(format!("Couldn't move it to DAZ Failed: {e}"));
                    }
                }
                self.notify(&format!("Couldn't install {product_name}"), &r.reason, true);
                self.report(name, "failed", format!("Not installed: {}", r.reason), details, folders);
            }
        }
        r.status
    }

    /// Windows notification, only when the app isn't in front (the app shows its own toast then).
    fn notify(&self, title: &str, body: &str, failure: bool) {
        match self.shared.settings.lock().unwrap().notifications {
            Notifications::Off => return,
            Notifications::Failures if !failure => return,
            _ => {}
        }
        let focused = self.app.get_webview_window("main").and_then(|w| w.is_focused().ok()).unwrap_or(false);
        if !focused {
            let _ = self.app.notification().builder().title(title).body(body).show();
        }
    }

    fn report(&self, archive: &str, kind: &'static str, message: String, details: Vec<String>, folders: Vec<String>) {
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        let a = Activity { id: NEXT_ID.fetch_add(1, Ordering::Relaxed), time: now_secs(), archive: archive.to_string(), kind, message, details, folders };
        {
            let mut log = self.shared.activity.lock().unwrap();
            log.push_front(a.clone());
            log.truncate(MAX_ACTIVITY);
        }
        let _ = self.app.emit("activity", &a);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn network_folders_have_no_recycle_bin() {
        assert!(has_recycle_bin(&std::env::temp_dir()));
        assert!(!has_recycle_bin(Path::new(r"\\localhost\C$\a.zip")));
    }

    #[test]
    fn old_settings_files_still_load() {
        let s: Settings = serde_json::from_str(r#"{"libraryDir":"L","watchDir":"W","deleteArchives":false,"configured":true}"#).unwrap();
        assert!(s.configured && !s.delete_archives && !s.keep_in_tray && !s.close_asked && !s.paused);
        assert_eq!(s.watch_dirs().collect::<Vec<_>>(), ["W"]);
    }

    #[test]
    fn first_matching_rule_picks_the_library() {
        let rule = |contains: &str, dir: &str| LibraryRule { contains: contains.into(), dir: dir.into() };
        let s = Settings { library_dir: "Main".into(), library_rules: vec![rule("genesis 8", "G8"), rule("Poses", "Poses")], ..Default::default() };
        assert_eq!(s.library_for(&["People\\Genesis 8 Female\\Poses\\A"]), Path::new("G8"));
        assert_eq!(s.library_for(&["People\\Genesis 9\\Poses\\A"]), Path::new("Poses"));
        assert_eq!(s.library_for(&["Props\\A"]), Path::new("Main"));
        assert_eq!(s.library_for(&[]), Path::new("Main"));
    }

    #[test]
    fn watch_state_remembers_only_when_wanted() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        let kept = dir.path().join("kept.zip");
        fs::write(&kept, "x").unwrap();
        let key = key(&kept, &fs::metadata(&kept).unwrap());
        WatchState { dirs: ["D".into()].into(), seen: [key.clone()].into(), ..Default::default() }.save(&path);
        assert!(WatchState::load(&path, true).seen.contains(&key));
        assert!(WatchState::load(&path, false) == WatchState::default());
        assert!(WatchState::load(&dir.path().join("none.json"), true) == WatchState::default());
    }

    #[test]
    fn restored_recycled_archive_is_not_treated_as_new() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        let a = "D:\\A".to_string();
        let recycled = "D:\\A\\installed.zip|100|1000";
        let keys = |names: &[&str]| Some(names.iter().map(|n| n.to_string()).collect::<HashSet<_>>());
        let mut st = WatchState::default();
        st.mark_recycled(recycled.into());
        st.save(&path);
        // Gone from Downloads (sitting in Recycle Bin): still remembered.
        st.update(&[(&a, keys(&[]))]);
        assert!(st.is_known(recycled));
        // Restored from Recycle Bin with the same path, size and mtime: still ignored.
        st.update(&[(&a, keys(&[recycled]))]);
        assert!(st.is_known(recycled));
        // Still remembered after a restart even when install_missed is off.
        let reloaded = WatchState::load(&path, false);
        assert!(reloaded.is_known(recycled));
        // Re-downloaded with a new timestamp: treated as new.
        assert!(!reloaded.is_known("D:\\A\\installed.zip|100|2000"));
    }

    #[cfg(windows)]
    #[test]
    fn multipart_rar_is_not_ready_while_later_volume_is_open() {
        let dir = tempfile::tempdir().unwrap();
        let p1 = dir.path().join("pack.part1.rar");
        let p2 = dir.path().join("pack.part2.rar");
        let old = SystemTime::now() - Duration::from_secs(60);
        for p in [&p1, &p2] {
            fs::write(p, "x").unwrap();
            fs::File::options().write(true).open(p).unwrap().set_modified(old).unwrap();
        }
        let meta = fs::metadata(&p1).unwrap();
        assert!(ready(&p1, &meta));
        let hold = fs::File::options().write(true).open(&p2).unwrap();
        assert!(!ready(&p1, &meta));
        drop(hold);
        assert!(ready(&p1, &meta));
    }

    #[test]
    fn only_archives_that_come_later_are_new() {
        let (a, b) = ("D:\\A".to_string(), "E:\\B".to_string());
        let keys = |names: &[&str]| Some(names.iter().map(|n| n.to_string()).collect::<HashSet<_>>());
        let (old, new, usb) = ("D:\\A\\old.zip|1|1", "D:\\A\\new.zip|1|1", "E:\\B\\usb.zip|1|1");
        let mut st = WatchState::default();
        st.update(&[(&a, keys(&[old])), (&b, None)]);
        assert!(st.seen.contains(old));
        st.update(&[(&a, keys(&[old, new])), (&b, keys(&[usb]))]);
        assert!(!st.seen.contains(new) && st.seen.contains(usb), "a folder's first archives are old, also when its drive comes later");
        st.update(&[(&a, keys(&[new])), (&b, None)]);
        assert!(!st.seen.contains(old) && st.seen.contains(usb), "gone is forgotten, unplugged isn't");
        st.update(&[(&a, keys(&[old, new]))]);
        assert!(!st.seen.contains(old) && st.seen.is_empty(), "moved away and back is new");
        st.update(&[(&a, keys(&[])), (&b, keys(&[usb]))]);
        assert!(st.seen.contains(usb), "a folder that is added again starts over");
    }

    #[test]
    fn a_cut_off_install_is_listed_and_then_completed() {
        let dir = tempfile::tempdir().unwrap();
        let (path, db_path) = (dir.path().join("unfinished.json"), dir.path().join("library.db"));
        let library = dir.path().display().to_string();
        let zip = dir.path().join("Big.zip");
        fs::write(&zip, "x").unwrap();
        fs::create_dir(dir.path().join("Props")).unwrap();
        fs::write(dir.path().join("Props\\1.duf"), "x").unwrap();
        let files = ["Props\\1.duf", "Props\\2.duf"].map(String::from);
        let key = key(&zip, &fs::metadata(&zip).unwrap());
        Unfinished { key: key.clone(), archive: "Big.zip".into(), name: "Big".into(), library: library.clone(), files: files.to_vec(), ..Default::default() }.save(&path);
        let u = Unfinished::recover(&path, &db_path).unwrap();
        assert!(u.key == key && !u.second_try && !path.exists());
        let mut c = db::open(&db_path).unwrap();
        let id = u.product.unwrap();
        assert_eq!(db::product_files(&c, id).unwrap().1, files[..1]);

        // The second try finds the first file there already, but it's still the product's own.
        db::finish_product(&mut c, id, &db::NewProduct {
            name: "Big Set", archive: "Big.zip", installed_at: 2, library: &library, folders: vec!["Props".into()], existing: 1, thumbnail: None,
            files: &files[1..], existing_files: &files[..1],
        }).unwrap();
        let list = db::list_products(&c).unwrap();
        assert_eq!((list.len(), list[0].name.as_str(), list[0].file_count, list[0].existing_count), (1, "Big Set", 2, 0));
        assert!(Unfinished::recover(&path, &db_path).is_none());
    }

    #[test]
    fn the_same_file_downloaded_again_is_new() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.zip");
        let key_after = |secs| {
            fs::write(&path, "x").unwrap();
            fs::File::options().write(true).open(&path).unwrap().set_modified(UNIX_EPOCH + Duration::from_secs(secs)).unwrap();
            key(&path, &fs::metadata(&path).unwrap())
        };
        assert_eq!(key_after(1000), key_after(1000));
        assert_ne!(key_after(1000), key_after(2000));
    }

    #[test]
    fn writing_replaces_the_whole_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        for text in ["a long first version", "short"] {
            write_whole(&path, text).unwrap();
            assert_eq!(fs::read_to_string(&path).unwrap(), text);
        }
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn failed_archives_go_to_the_chosen_folder() {
        let dir = tempfile::tempdir().unwrap();
        for (name, chosen) in [("a.zip", None), ("b.zip", Some(dir.path().join("Broken")))] {
            let archive = dir.path().join(name);
            fs::write(&archive, "x").unwrap();
            let chosen_text = chosen.as_ref().map(|c| c.display().to_string()).unwrap_or_default();
            let got = move_to_failed(&archive, &chosen_text, "why").unwrap();
            assert_eq!(got, chosen.unwrap_or(dir.path().join("DAZ Failed")));
            assert!(!archive.exists() && got.join(name).exists() && got.join(format!("{name}.reason.txt")).exists());
        }
    }
}

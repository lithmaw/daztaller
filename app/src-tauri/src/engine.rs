//! Install engine: works out where an archive's files belong in a DAZ library and copies them there.
//! Never overwrites existing files.

use std::collections::{BTreeSet, HashMap};
use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use zip::ZipArchive;

const ARCHIVE_EXTS: &[&str] = &["zip", "rar", "7z"];

// Top-level folders of a DAZ content library. An archive's content root is wherever these appear.
const KNOWN_ROOTS: &[&str] = &[
    "data", "Runtime", "People", "Props", "Environments", "Architecture", "Figures", "Animals", "Vehicles",
    "Wearables", "Light Presets", "Lights", "Camera Presets", "Cameras", "Render Presets", "Render Settings",
    "Shader Presets", "Shaders", "Materials", "Scenes", "Scene Builder", "Scene Subsets", "Scripts", "Poses",
    "Pose Presets", "Animations", "aniBlocks", "Documentation", "ReadMe's", "Readme", "Readmes",
    "Daz Studio Tutorials",
];

// File types that only show up in DAZ/Poser content. Not cr2: Canon cameras use it for photos.
const DAZ_EXTS: &[&str] = &[
    "duf", "dsf", "dsa", "dse", "dsb", "ds", "dsd", "dbz", "djl", "pz2", "pz3", "hr2", "pp2", "fc2", "lt2",
    "cm2", "mc6", "mt5",
];

const IMAGE_EXTS: &[&str] = &["jpg", "jpeg", "png"];

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    #[default]
    NotDaz,
    Installed,
    Failed,
    /// It can't be opened, so it may not be DAZ content at all.
    Unreadable,
    /// A multi-part archive is missing parts that are probably still downloading.
    NotReady,
    /// The library folder isn't there, e.g. its drive is unplugged. `detail` is the folder.
    NoLibrary,
}

#[derive(Debug, Default)]
pub struct InstallResult {
    pub status: Status,
    /// Library-relative paths of the files this archive added (used for uninstall).
    pub installed: Vec<String>,
    /// Library-relative paths of the archive's files that were there already.
    pub existing: Vec<String>,
    pub unrecognized: usize,
    /// The archive's file list shows DAZ content.
    daz: bool,
    /// Library folders you browse in DAZ Studio (data/Runtime are left out).
    pub folders: BTreeSet<String>,
    /// An inner archive failed, so the outer one should be kept.
    pub partial: bool,
    pub reason: String,
    pub detail: String,
    pub product_name: Option<String>,
    /// Small JPEG made from the product's promo image.
    pub thumbnail: Option<Vec<u8>>,
}

fn ext_of(name: &str) -> String {
    Path::new(name).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// The folder of a file you can load in DAZ Studio. Folders with only icons or readmes don't count.
pub fn content_folder(rel: &str) -> Option<&str> {
    let (dir, name) = rel.rsplit_once('\\')?;
    (!is_internal(rel) && DAZ_EXTS.contains(&ext_of(name).as_str())).then_some(dir)
}

pub fn is_archive_name(name: &str) -> bool {
    ARCHIVE_EXTS.contains(&ext_of(name).as_str())
}

/// "x.part3.rar" -> ("x", 3).
pub fn rar_volume(name: &str) -> Option<(&str, u32)> {
    let lower = name.to_ascii_lowercase();
    let stem = lower.strip_suffix(".rar")?;
    let i = stem.rfind(".part")?;
    let digits = &stem[i + 5..];
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((&name[..i], digits.parse().ok()?))
}

/// "x.part2.rar", "x.part03.rar" ... are extracted together with part 1, so they're not handled on their own.
pub fn is_later_volume(name: &str) -> bool {
    rar_volume(name).is_some_and(|(_, n)| n >= 2)
}

/// Converts a long Windows path to verbatim `\\?\` form so paths past MAX_PATH (260 chars) work
/// even when Windows' LongPathsEnabled policy is off.
pub fn long_path(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        let mut out = PathBuf::new();
        let mut prefix = None;
        for c in path.components() {
            match c {
                Component::Prefix(p) => {
                    prefix = Some(p.kind());
                    out.push(c.as_os_str());
                }
                Component::RootDir => out.push(c.as_os_str()),
                Component::CurDir => {}
                Component::ParentDir => { out.pop(); }
                Component::Normal(s) => out.push(s),
            }
        }
        if out.as_os_str().len() < 240 {
            return path.to_path_buf();
        }
        let s = out.to_string_lossy();
        match prefix {
            Some(Prefix::Disk(_)) => PathBuf::from(format!(r"\\?\{s}")),
            Some(Prefix::UNC(_, _)) => PathBuf::from(format!(r"\\?\UNC\{}", s.trim_start_matches('\\'))),
            _ => path.to_path_buf(),
        }
    }
    #[cfg(not(windows))]
    {
        path.to_path_buf()
    }
}

/// False for names that could leave the folder they are unpacked into: "..", "C:/x", "/x".
fn stays_inside(entry: &str) -> bool {
    !entry.contains(':') && !entry.starts_with(['/', '\\']) && !entry.split(['/', '\\']).any(|s| s == "..")
}

/// Windows drops spaces and dots at the end of a name, so writing "Vendor /a.duf" would look for a folder that
/// isn't there. Names of only dots stay, for the checks that refuse "..".
fn without_name_ends(entry: &str) -> String {
    let trim = |s| match str::trim_end_matches(s, [' ', '.']) { "" => s, t => t };
    entry.split(['/', '\\']).map(trim).collect::<Vec<_>>().join("/")
}

/// Where an archive entry lands in the library, or None if it isn't under a known root.
pub fn relative_target(entry: &str) -> Option<String> {
    let entry = without_name_ends(entry);
    let segs: Vec<&str> = entry.split('/').filter(|s| !s.is_empty()).collect();
    if segs.iter().any(|s| s.trim_end() == ".." || *s == "__MACOSX" || s.contains(':')) {
        return None;
    }
    let start = (0..segs.len().saturating_sub(1)).find(|&i| KNOWN_ROOTS.iter().any(|r| r.eq_ignore_ascii_case(segs[i])))?;
    Some(segs[start..].join("\\"))
}

// Content in the Poser folders of Runtime (e.g. texture add-ons) counts as DAZ even without DAZ file types.
// "data" or "Runtime" alone does not: those names are common in non-DAZ archives (code, apps, game mods).
fn is_core(rel: &str) -> bool {
    let l = rel.to_ascii_lowercase();
    ["textures\\", "libraries\\", "geometries\\", "support\\"].iter().any(|d| l.strip_prefix("runtime\\").is_some_and(|r| r.starts_with(d)))
}

fn is_internal(rel: &str) -> bool {
    let l = rel.to_ascii_lowercase();
    l.starts_with("data\\") || l.starts_with("runtime\\")
}

/// Same rule as the install step, from file names alone.
fn has_daz_content(names: &[String]) -> bool {
    names.iter().any(|n| DAZ_EXTS.contains(&ext_of(n).as_str()) || relative_target(n).is_some_and(|r| is_core(&r)))
}

/// Whether a .rar/.7z is worth unpacking: an archive inside it may hold DAZ content too.
fn worth_unpacking(names: &[String]) -> bool {
    has_daz_content(names) || names.iter().any(|n| is_archive_name(n))
}

/// Tells from its file list whether an archive may hold DAZ content. False when it can't be read.
pub fn looks_like_daz(path: &Path) -> bool {
    let ext = ext_of(&path.to_string_lossy());
    let names = if ext == "zip" {
        File::open(path).ok().and_then(|f| ZipArchive::new(f).ok()).map(|z| z.file_names().flatten().map(|n| n.into_owned()).collect())
    } else {
        list_other(path, &ext).ok()
    };
    names.is_some_and(|n: Vec<String>| worth_unpacking(&n))
}

/// Turns "IM00012345-01_CoolPoses_For_G8F" into "CoolPoses For G8F".
pub fn clean_name(stem: &str) -> String {
    let mut s = stem;
    if let Some(rest) = s.strip_prefix("IM").or_else(|| s.strip_prefix("im")) {
        if let Some(i) = rest.find('_') {
            if rest[..i].bytes().all(|b| b.is_ascii_digit() || b == b'-') {
                s = &rest[i + 1..];
            }
        }
    }
    let name = s.replace('_', " ").trim().to_string();
    if name.is_empty() { stem.to_string() } else { name }
}

// ---------------------------------------------------------------- archive access

enum Source {
    Zip(usize),
    File(PathBuf),
}

struct Item {
    /// Path inside the archive, '/' separated.
    path: String,
    name: String,
    size: u64,
    source: Source,
}

struct ArcError {
    msg: String,
    missing_volume: bool,
}

impl From<unrar::error::UnrarError> for ArcError {
    fn from(e: unrar::error::UnrarError) -> Self {
        // UnRAR reports a part it can't find as a failed open (part 1 itself was already opened fine).
        let missing_volume = e.code == unrar::error::Code::EOpen;
        ArcError { msg: e.to_string(), missing_volume }
    }
}

impl From<sevenz_rust2::Error> for ArcError {
    fn from(e: sevenz_rust2::Error) -> Self {
        ArcError { msg: e.to_string(), missing_volume: false }
    }
}

fn list_other(path: &Path, ext: &str) -> Result<Vec<String>, ArcError> {
    if ext == "rar" {
        let mut names = Vec::new();
        for h in unrar::Archive::new(path).open_for_listing()? {
            names.push(h?.filename.to_string_lossy().into_owned());
        }
        Ok(names)
    } else {
        Ok(sevenz_rust2::Archive::open(path)?.files.iter().map(|f| f.name().to_string()).collect())
    }
}

fn extract_other(path: &Path, ext: &str, dest: &Path) -> Result<(), ArcError> {
    fs::create_dir_all(long_path(dest)).map_err(|e| ArcError { msg: e.to_string(), missing_volume: false })?;
    if ext == "rar" {
        let mut a = unrar::Archive::new(path).open_for_processing()?;
        while let Some(h) = a.read_header()? {
            let name = h.entry().filename.to_string_lossy().into_owned();
            if !h.entry().is_file() || !stays_inside(&name) {
                a = h.skip()?;
                continue;
            }
            // Streamed here instead of UnRAR's own extraction: UnRAR also writes alternate data streams,
            // which can point outside the folder (CVE-2025-8088).
            let size = h.entry().unpacked_size;
            let to = long_path(&dest.join(without_name_ends(&name)));
            let mut file = to.parent().map_or(Ok(()), fs::create_dir_all)
                .and_then(|_| File::create(&to))
                .map(BufWriter::new)
                .map_err(|e| ArcError { msg: e.to_string(), missing_volume: false })?;
            let mut written = 0u64;
            let mut write_err: Option<io::Error> = None;
            let next = match h.read_with(|chunk| {
                // Alternate data streams come after the file's own `size` bytes; ignore them.
                if written < size {
                    let take = (size - written).min(chunk.len() as u64) as usize;
                    if let Err(e) = file.write_all(&chunk[..take]) {
                        write_err = Some(e);
                        return false;
                    }
                    written += take as u64;
                }
                true
            }) {
                Ok(next) => next,
                Err(e) => {
                    drop(file);
                    let _ = fs::remove_file(&to);
                    return Err(match write_err {
                        Some(io_err) => ArcError { msg: io_err.to_string(), missing_volume: false },
                        None => e.into(),
                    });
                }
            };
            if let Err(e) = file.flush() {
                drop(file);
                let _ = fs::remove_file(&to);
                return Err(ArcError { msg: e.to_string(), missing_volume: false });
            }
            drop(file);
            // WinRAR can store a repeated file as a reference to the first one, which comes out empty here.
            if written < size {
                let _ = fs::remove_file(&to);
                return Err(ArcError { msg: format!("'{name}' is stored as a reference to another file. Unpack the archive with WinRAR."), missing_volume: false });
            }
            a = next;
        }
    } else {
        sevenz_rust2::ArchiveReader::open(path, sevenz_rust2::Password::empty())?.for_each_entries(|entry, data| {
            if entry.is_directory() {
                return Ok(true);
            }
            // safe_join refuses paths outside dest.
            let to = sevenz_rust2::safe_join(dest, &without_name_ends(entry.name()))?;
            sevenz_rust2::default_entry_extract_fn(entry, data, &long_path(&to))
        })?;
    }
    Ok(())
}

fn walk(dir: &Path, prefix: &str, out: &mut Vec<Item>) -> io::Result<()> {
    for e in fs::read_dir(long_path(dir))? {
        let e = e?;
        let name = e.file_name().to_string_lossy().into_owned();
        let rel = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
        let p = dir.join(&name);
        if e.file_type()?.is_dir() {
            walk(&p, &rel, out)?;
        } else {
            out.push(Item { path: rel, name, size: e.metadata()?.len(), source: Source::File(p) });
        }
    }
    Ok(())
}

fn copy_item(zip: &mut Option<ZipArchive<File>>, item: &Item, dest: &Path) -> io::Result<()> {
    let dest = long_path(dest);
    match &item.source {
        Source::Zip(i) => {
            let z = zip.as_mut().expect("zip items come from an open zip");
            let mut f = z.by_index(*i).map_err(io::Error::other)?;
            io::copy(&mut f, &mut File::create(&dest)?)?;
        }
        Source::File(p) => {
            fs::copy(long_path(p), &dest)?;
        }
    }
    Ok(())
}

fn read_item(zip: &mut Option<ZipArchive<File>>, item: &Item, limit: u64) -> Option<Vec<u8>> {
    if item.size > limit {
        return None;
    }
    let mut buf = Vec::new();
    match &item.source {
        Source::Zip(i) => { zip.as_mut()?.by_index(*i).ok()?.read_to_end(&mut buf).ok()?; }
        Source::File(p) => { File::open(long_path(p)).ok()?.read_to_end(&mut buf).ok()?; }
    }
    Some(buf)
}

pub fn make_thumbnail(bytes: &[u8]) -> Option<Vec<u8>> {
    let img = image::load_from_memory(bytes).ok()?.thumbnail(480, 480);
    let mut out = Vec::new();
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82);
    image::DynamicImage::ImageRgb8(img.to_rgb8()).write_with_encoder(enc).ok()?;
    Some(out)
}

/// Reads ProductName from a DAZ Install Manager Supplement.dsx.
fn product_name_from_supplement(xml: &str) -> Option<String> {
    let start = xml.find("<ProductName")?;
    let rest = &xml[start..];
    let v = rest.find("VALUE=\"")? + 7;
    let end = rest[v..].find('"')?;
    let name = rest[v..v + end]
        .replace("&quot;", "\"").replace("&apos;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&");
    let name = name.trim().to_string();
    (!name.is_empty()).then_some(name)
}

/// Only images that are meant to show the product, so random texture maps never become thumbnails:
/// the DAZ store image in Runtime\Support, else an image named promo/preview, else a content icon
/// (an image named after a DAZ file next to it, e.g. "Pose.png" or "Pose.duf.png"). Biggest wins.
fn pick_thumbnail(items: &[Item], plan: &[(usize, String)], unrecognized: &[usize]) -> Option<usize> {
    let is_img = |i: usize| IMAGE_EXTS.contains(&ext_of(&items[i].name).as_str());
    let biggest = |it: &mut dyn Iterator<Item = usize>| it.filter(|&i| is_img(i)).max_by_key(|&i| items[i].size);
    let support = biggest(&mut plan.iter().filter(|(_, r)| r.to_ascii_lowercase().starts_with("runtime\\support\\")).map(|(i, _)| *i));
    let promo = || biggest(&mut unrecognized.iter().copied().filter(|&i| {
        let n = items[i].name.to_ascii_lowercase();
        n.contains("promo") || n.contains("preview")
    }));
    let daz_files: std::collections::HashSet<String> = plan.iter()
        .filter(|(i, _)| DAZ_EXTS.contains(&ext_of(&items[*i].name).as_str()))
        .map(|(_, r)| r.to_ascii_lowercase()).collect();
    let icon = || biggest(&mut plan.iter().filter(|(_, r)| {
        let l = r.to_ascii_lowercase();
        let stem = l.rsplit_once('.').map_or(l.as_str(), |(s, _)| s);
        !is_internal(r) && (daz_files.contains(stem) || DAZ_EXTS.iter().any(|e| daz_files.contains(&format!("{stem}.{e}"))))
    }).map(|(i, _)| *i));
    support.or_else(promo).or_else(icon)
}

// ---------------------------------------------------------------- install

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// What an install is doing, reported as it happens. Inner archives report too, so counts can restart.
pub enum Step<'a> {
    Unpacking,
    /// The product's own name.
    Name(&'a str),
    /// Small JPEG of the product, known before its files are copied.
    Thumbnail(&'a [u8]),
    /// The files that are about to be added to the library.
    Plan { library: &'a Path, new: &'a [String] },
    Copying { done: usize, total: usize },
}

pub type Progress<'a> = &'a dyn Fn(Step);

/// Chooses the library for a product from the folders its files go into.
pub type PickLibrary<'a> = &'a dyn Fn(&[&str]) -> PathBuf;

pub fn install_archive(path: &Path, pick: PickLibrary, temp_root: &Path, progress: Progress) -> InstallResult {
    install_at_depth(path, pick, temp_root, 0, progress)
}

fn install_at_depth(path: &Path, pick: PickLibrary, temp_root: &Path, depth: u32, progress: Progress) -> InstallResult {
    let work = temp_root.join(format!("{}-{}", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed)));
    let r = install_inner(path, pick, &work, depth, progress);
    let _ = fs::remove_dir_all(&work);
    r
}

fn fail(mut r: InstallResult, reason: &str, detail: impl ToString) -> InstallResult {
    r.status = if r.daz { Status::Failed } else { Status::Unreadable };
    r.reason = reason.to_string();
    r.detail = detail.to_string();
    r
}

fn install_inner(path: &Path, pick: PickLibrary, work: &Path, depth: u32, progress: Progress) -> InstallResult {
    let mut res = InstallResult::default();
    let file_name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = ext_of(&file_name);
    let mut zip: Option<ZipArchive<File>> = None;
    let mut locked = false;

    // Items: either zip entries or files unpacked into the work folder.
    let mut items: Vec<Item> = Vec::new();
    if ext == "zip" {
        match File::open(long_path(path)).map_err(|e| e.to_string()).and_then(|f| ZipArchive::new(f).map_err(|e| e.to_string())) {
            Ok(z) => zip = Some(z),
            Err(e) => return fail(res, "the zip is corrupt or incomplete", e),
        }
        let z = zip.as_mut().unwrap();
        for i in 0..z.len() {
            // Raw, because the normal way fails for files that need a password.
            let Ok(f) = z.by_index_raw(i) else { continue };
            if f.is_dir() {
                continue;
            }
            locked |= f.encrypted();
            let Ok(name) = f.name() else { continue };
            let p = name.replace('\\', "/");
            let n = p.rsplit('/').next().unwrap_or_default().to_string();
            if !n.is_empty() {
                items.push(Item { path: p, name: n, size: f.size(), source: Source::Zip(i) });
            }
        }
    } else {
        let unpacked = work.join("x");
        // Look at the names first so big non-DAZ archives are never unpacked.
        let step = list_other(path, &ext).and_then(|names| {
            res.daz = has_daz_content(&names);
            if worth_unpacking(&names) { progress(Step::Unpacking); extract_other(path, &ext, &unpacked).map(|_| true) } else { Ok(false) }
        });
        match step {
            Ok(false) => return res,
            Ok(true) => {}
            Err(e) => {
                let first_volume = rar_volume(&file_name).is_some_and(|(_, n)| n == 1);
                let mut r = fail(res, "the archive is corrupt, incomplete or password-protected", e.msg);
                if depth == 0 && first_volume && e.missing_volume {
                    r.status = Status::NotReady;
                }
                return r;
            }
        }
        if let Err(e) = walk(&unpacked, "", &mut items) {
            return fail(res, "the archive could not be read after unpacking", e);
        }
    }
    items.retain(|it| !it.name.contains(':') && it.name != ".DS_Store" && !it.path.contains("__MACOSX/"));

    let mut plan: Vec<(usize, String)> = Vec::new();
    let mut unrecognized: Vec<usize> = Vec::new();
    let mut has_daz = false;
    for (i, it) in items.iter().enumerate() {
        if DAZ_EXTS.contains(&ext_of(&it.name).as_str()) {
            has_daz = true;
        }
        match relative_target(&it.path) {
            Some(rel) => plan.push((i, rel)),
            None => unrecognized.push(i),
        }
    }
    let root_is_core = plan.iter().any(|(_, rel)| is_core(rel));
    res.daz = has_daz || root_is_core;
    // Without DAZ files of its own it's a bundle: then a folder like "Poses" only sorts the archives inside.
    let inner_all: Vec<usize> = (0..items.len()).filter(|i| is_archive_name(&items[*i].name) && (!res.daz || unrecognized.contains(i))).collect();
    let inner: Vec<usize> = inner_all.iter().copied().filter(|&i| !is_later_volume(&items[i].name)).collect();

    if let Some(sup) = items.iter().find(|it| it.name.eq_ignore_ascii_case("Supplement.dsx")) {
        res.product_name = read_item(&mut zip, sup, 1 << 20).and_then(|b| product_name_from_supplement(&String::from_utf8_lossy(&b)));
        if let Some(n) = &res.product_name { progress(Step::Name(n)); }
    }

    if !plan.is_empty() && res.daz {
        if locked {
            return fail(res, "the zip is password-protected", "");
        }
        let content: Vec<&str> = plan.iter().filter_map(|(_, rel)| content_folder(rel)).collect();
        let library = pick(&content);
        if !library.is_dir() {
            res.status = Status::NoLibrary;
            res.detail = library.display().to_string();
            return res;
        }
        if let Some(i) = pick_thumbnail(&items, &plan, &unrecognized) {
            res.thumbnail = read_item(&mut zip, &items[i], 40 << 20).and_then(|b| make_thumbnail(&b));
        }
        if let Some(t) = &res.thumbnail { progress(Step::Thumbnail(t)); }
        let new: Vec<String> = plan.iter().map(|(_, rel)| rel).filter(|rel| !long_path(&library.join(rel)).exists()).cloned().collect();
        progress(Step::Plan { library: &library, new: &new });
        let copying = |done| progress(Step::Copying { done, total: plan.len() });
        copying(0);
        for (k, (i, rel)) in plan.iter().enumerate() {
            if k > 0 { copying(k); }
            let dest = library.join(rel);
            if !dest.starts_with(&library) {
                continue;
            }
            if let Some(dir) = content_folder(rel) {
                res.folders.insert(dir.to_string());
            }
            let dest_fs = long_path(&dest);
            if dest_fs.exists() {
                res.existing.push(rel.clone());
                continue;
            }
            // Write to .tmp then rename, so a closed app never leaves a cut-off file that later counts as "existing".
            let mut tmp = dest.clone().into_os_string();
            tmp.push(".tmp");
            let tmp_fs = long_path(&PathBuf::from(tmp));
            let step = dest_fs.parent().map_or(Ok(()), fs::create_dir_all)
                .and_then(|_| copy_item(&mut zip, &items[*i], &tmp_fs))
                .and_then(|_| fs::rename(&tmp_fs, &dest_fs));
            if let Err(e) = step {
                let _ = fs::remove_file(&tmp_fs);
                let n = res.installed.len();
                return fail(res, &format!("an error happened while copying ({n} files were already copied)"), e);
            }
            res.installed.push(rel.clone());
        }
        copying(plan.len());
        res.unrecognized = unrecognized.iter().filter(|&&i| !is_archive_name(&items[i].name)).count();
        res.status = Status::Installed;
    }

    // Archives inside the archive (common for multi-part products).
    if !inner.is_empty() && depth < 2 && !locked {
        // Take every inner archive out under its own name, one folder per archive folder,
        // so the parts of a multi-part .rar end up next to each other.
        let mut dirs: HashMap<String, PathBuf> = HashMap::new();
        let mut on_disk: HashMap<usize, PathBuf> = HashMap::new();
        for &i in &inner_all {
            let it = &items[i];
            let p = match &it.source {
                Source::File(p) => p.clone(),
                Source::Zip(_) => {
                    let key = it.path[..it.path.len() - it.name.len()].to_ascii_lowercase();
                    let n = dirs.len();
                    let dir = dirs.entry(key).or_insert_with(|| work.join(format!("i{n}"))).clone();
                    let p = dir.join(&it.name);
                    if let Err(e) = fs::create_dir_all(long_path(&dir)).and_then(|_| copy_item(&mut zip, it, &p)) {
                        return fail(res, "an inner archive could not be unpacked", e);
                    }
                    p
                }
            };
            on_disk.insert(i, p);
        }
        for &i in &inner {
            let r = install_at_depth(&on_disk[&i], pick, work, depth + 1, progress);
            res.installed.extend(r.installed);
            res.existing.extend(r.existing);
            res.unrecognized += r.unrecognized;
            res.folders.extend(r.folders);
            if res.product_name.is_none() { res.product_name = r.product_name; }
            if res.thumbnail.is_none() { res.thumbnail = r.thumbnail; }
            let failed = matches!(r.status, Status::Failed | Status::Unreadable);
            if failed || r.partial {
                res.partial = true;
            }
            if r.status == Status::NoLibrary && res.status != Status::Installed {
                res.status = r.status;
                res.detail = r.detail;
                return res;
            }
            if r.status == Status::Installed {
                res.status = Status::Installed;
            } else if failed && !matches!(res.status, Status::Installed | Status::Failed) {
                res.status = r.status;
                res.reason = r.reason;
                res.detail = format!("inner archive '{}': {}", items[i].name, r.detail);
            }
        }
    }

    if has_daz && matches!(res.status, Status::NotDaz | Status::Unreadable) {
        res.status = Status::Failed;
        res.reason = "it has DAZ files but no library folders (data, People, Props...), so it needs sorting by hand".into();
    }
    res
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn make_zip(path: &Path, files: &[(&str, &[u8])]) {
        let mut w = zip::ZipWriter::new(File::create(path).unwrap());
        for (name, data) in files {
            w.start_file(*name, SimpleFileOptions::default()).unwrap();
            w.write_all(data).unwrap();
        }
        w.finish().unwrap();
    }

    fn png() -> Vec<u8> {
        let mut out = Vec::new();
        image::RgbImage::from_pixel(64, 40, image::Rgb([200, 30, 30]))
            .write_to(&mut io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
        out
    }

    struct Env { _dir: tempfile::TempDir, root: PathBuf, lib: PathBuf, tmp: PathBuf }

    fn env() -> Env {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let (lib, tmp) = (root.join("lib"), root.join("tmp"));
        fs::create_dir_all(&lib).unwrap();
        Env { _dir: dir, root, lib, tmp }
    }

    #[test]
    fn volumes() {
        assert_eq!(rar_volume("x.part1.rar"), Some(("x", 1)));
        assert_eq!(rar_volume("My.Product.part03.RAR"), Some(("My.Product", 3)));
        assert_eq!(rar_volume("x.rar"), None);
        assert!(is_later_volume("x.part2.rar") && !is_later_volume("x.part1.rar"));
    }

    #[test]
    fn names() {
        assert_eq!(clean_name("IM00012345-01_CoolPoses_For_G8F"), "CoolPoses For G8F");
        assert_eq!(clean_name("Plain Name"), "Plain Name");
    }

    #[test]
    fn installs_daz_zip_with_name_folder_and_thumbnail() {
        let e = env();
        let z = e.root.join("Pose.zip");
        let sup = br#"<ProductSupplement><ProductName VALUE="Cool &amp; Poses"/></ProductSupplement>"#;
        make_zip(&z, &[
            ("Content/People/Genesis 8 Female/Poses/Test/Pose1.duf", b"x"),
            ("Content/data/Test/a.dsf", b"x"),
            ("Supplement.dsx", sup),
            ("promo.png", &png()),
        ]);
        let steps = std::cell::RefCell::new(Vec::new());
        let r = install_archive(&z, &|_| e.lib.clone(), &e.tmp, &|s| steps.borrow_mut().push(match s {
            Step::Unpacking => "unpacking",
            Step::Name(_) => "name",
            Step::Thumbnail(_) => "thumbnail",
            Step::Plan { new, .. } => { assert_eq!(new.len(), 2); "plan" }
            Step::Copying { .. } => "copying",
        }));
        assert_eq!(steps.into_inner(), ["name", "thumbnail", "plan", "copying", "copying", "copying"]);
        assert_eq!(r.status, Status::Installed);
        assert!(e.lib.join("People/Genesis 8 Female/Poses/Test/Pose1.duf").exists());
        assert_eq!(r.installed.len(), 2);
        assert_eq!(r.folders.iter().collect::<Vec<_>>(), ["People\\Genesis 8 Female\\Poses\\Test"]);
        assert_eq!(r.product_name.as_deref(), Some("Cool & Poses"));
        assert!(r.thumbnail.is_some());

        // Second time: nothing new, nothing overwritten.
        let r = install_archive(&z, &|_| e.lib.clone(), &e.tmp, &|_| {});
        assert_eq!((r.status, r.installed.len(), r.existing.len()), (Status::Installed, 0, 2));
    }

    #[test]
    fn thumbnail_only_from_promo_support_or_icons() {
        let e = env();
        // Texture maps alone: no thumbnail.
        let z = e.root.join("Tex.zip");
        make_zip(&z, &[
            ("People/Genesis 8 Female/Poses/P/Pose1.duf", b"x"),
            ("Textures/skin_diffuse.png", &png()),
            ("People/Genesis 8 Female/Poses/P/random.png", &png()),
        ]);
        assert!(install_archive(&z, &|_| e.lib.clone(), &e.tmp, &|_| {}).thumbnail.is_none());
        // Content icon next to its .duf, and the DAZ store image, are used.
        let z = e.root.join("Icon.zip");
        make_zip(&z, &[("People/Genesis 8 Female/Poses/Q/Pose2.duf", b"x"), ("People/Genesis 8 Female/Poses/Q/Pose2.png", &png())]);
        assert!(install_archive(&z, &|_| e.lib.clone(), &e.tmp, &|_| {}).thumbnail.is_some());
        let z = e.root.join("Store.zip");
        make_zip(&z, &[("Content/People/G/R/Pose3.duf", b"x"), ("Content/Runtime/Support/DAZ_3D_1_Thing.jpg", &png())]);
        assert!(install_archive(&z, &|_| e.lib.clone(), &e.tmp, &|_| {}).thumbnail.is_some());
    }

    #[test]
    fn folders_skip_places_with_only_icons_or_readmes() {
        let e = env();
        let z = e.root.join("Dress.zip");
        make_zip(&z, &[
            ("People/Genesis 9/Clothing/Vendor.png", b"x"),
            ("People/Genesis 9/Clothing/Vendor/Dress/Dress.duf", b"x"),
            ("Documentation/Dress.pdf", b"x"),
            ("data/Vendor/Dress/Dress.dsf", b"x"),
        ]);
        let r = install_archive(&z, &|_| e.lib.clone(), &e.tmp, &|_| {});
        assert_eq!(r.folders.iter().collect::<Vec<_>>(), ["People\\Genesis 9\\Clothing\\Vendor\\Dress"]);
    }

    #[test]
    fn a_7z_never_writes_outside_the_temp_folder() {
        let e = env();
        let evil = e.root.join("evil.txt");
        let install = |names: &[&str]| {
            let z = e.root.join("Pack.7z");
            let mut w = sevenz_rust2::ArchiveWriter::create(&z).unwrap();
            for name in names {
                let mut entry = sevenz_rust2::ArchiveEntry::default();
                (entry.name, entry.has_stream) = (name.to_string(), true);
                w.push_archive_entry(entry, Some(&b"x"[..])).unwrap();
            }
            w.finish().unwrap();
            install_archive(&z, &|_| e.lib.clone(), &e.tmp, &|_| {})
        };
        for bad in [evil.to_string_lossy().replace('\\', "/").as_str(), "/evil.txt", "../../evil.txt"] {
            assert_eq!(install(&["People/G/A/a.duf", bad]).status, Status::Failed);
        }
        assert!(!evil.exists() && !Path::new("/evil.txt").exists());
        let r = install(&["People/G/A/a.duf"]);
        assert_eq!((r.status, r.installed), (Status::Installed, vec!["People\\G\\A\\a.duf".to_string()]));
        assert!(stays_inside("People/a..b.duf") && !stays_inside("C:x") && !stays_inside("\\\\server\\x"));
    }

    #[test]
    fn rar_with_alternate_data_streams_installs_only_the_files() {
        let rar_exe = Path::new(r"C:\Program Files\WinRAR\Rar.exe");
        if !rar_exe.exists() {
            eprintln!("skipped: WinRAR not installed");
            return;
        }
        let e = env();
        let dir = e.root.join("src/People/G/A");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("a.duf"), "pose").unwrap();
        fs::write(dir.join("a.duf:extra"), "stream").unwrap();
        fs::write(dir.join("b.duf"), "").unwrap();
        let rar = e.root.join("S.rar");
        assert!(std::process::Command::new(rar_exe).args(["a", "-r", "-os", "-idq"]).arg(&rar).arg("*").current_dir(e.root.join("src")).status().unwrap().success());
        let r = install_archive(&rar, &|_| e.lib.clone(), &e.tmp, &|_| {});
        assert_eq!((r.status, r.installed.len()), (Status::Installed, 2), "{}", r.detail);
        assert_eq!(fs::read(e.lib.join("People/G/A/a.duf")).unwrap(), b"pose");
        assert!(fs::read(e.lib.join("People/G/A/a.duf:extra")).is_err());
    }

    #[test]
    fn a_rar_with_references_fails_instead_of_installing_empty_files() {
        let e = env();
        let r = install_archive(Path::new("tests/references.rar"), &|_| e.lib.clone(), &e.tmp, &|_| {});
        assert_eq!((r.status, r.installed.len()), (Status::Failed, 0));
        assert!(r.detail.contains("reference"), "{}", r.detail);
    }

    #[test]
    fn unreadable_archives_are_not_called_daz() {
        let e = env();
        let status = |p: &Path| install_archive(p, &|_| e.lib.clone(), &e.tmp, &|_| {}).status;
        for name in ["a.zip", "a.rar", "a.7z"] {
            let p = e.root.join(name);
            fs::write(&p, "not an archive").unwrap();
            assert_eq!(status(&p), Status::Unreadable, "{name}");
        }
        let outer = e.root.join("Outer.zip");
        make_zip(&outer, &[("game/a.zip", b"not an archive")]);
        assert_eq!(status(&outer), Status::Unreadable);
        make_zip(&outer, &[("game/a.zip", b"not an archive"), ("thing.duf", b"x")]);
        assert_eq!(status(&outer), Status::Failed);
    }

    #[test]
    fn camera_photos_are_not_daz() {
        let e = env();
        let z = e.root.join("Trip.zip");
        make_zip(&z, &[("Trip/Animals/IMG_1.CR2", b"x"), ("IMG_2.CR2", b"x")]);
        assert_eq!(install_archive(&z, &|_| e.lib.clone(), &e.tmp, &|_| {}).status, Status::NotDaz);
        make_zip(&z, &[("Runtime/Libraries/Character/V4.cr2", b"x")]);
        assert_eq!(install_archive(&z, &|_| e.lib.clone(), &e.tmp, &|_| {}).status, Status::Installed);
    }

    #[test]
    fn names_ending_in_a_space_install() {
        let e = env();
        let names = ["People/G/Vendor /Set./a.duf", "People/G/b.duf"];
        let z = e.root.join("Space.zip");
        make_zip(&z, &names.map(|n| (n, &b"x"[..])));
        let s = e.root.join("Space.7z");
        let mut w = sevenz_rust2::ArchiveWriter::create(&s).unwrap();
        for n in names {
            let mut entry = sevenz_rust2::ArchiveEntry::default();
            (entry.name, entry.has_stream) = (n.to_string(), true);
            w.push_archive_entry(entry, Some(&b"x"[..])).unwrap();
        }
        w.finish().unwrap();
        for p in [z, s] {
            let lib = e.root.join(p.extension().unwrap());
            fs::create_dir_all(&lib).unwrap();
            let r = install_archive(&p, &|_| lib.clone(), &e.tmp, &|_| {});
            assert_eq!((r.status, r.installed.len()), (Status::Installed, 2), "{p:?} {}", r.detail);
            assert!(lib.join("People/G/Vendor/Set/a.duf").is_file());
        }
        assert_eq!(relative_target("People/../../x"), None);
        assert_eq!(relative_target("People/.. /.. /x"), None);
    }

    #[test]
    fn missing_library_is_left_alone() {
        let e = env();
        let inner = e.root.join("In.zip");
        make_zip(&inner, &[("People/G/A/a.duf", b"x")]);
        let outer = e.root.join("Out.zip");
        make_zip(&outer, &[("In.zip", &fs::read(&inner).unwrap())]);
        let gone = e.root.join("unplugged");
        for z in [inner, outer] {
            let r = install_archive(&z, &|_| gone.clone(), &e.tmp, &|_| {});
            assert_eq!((r.status, r.detail), (Status::NoLibrary, gone.display().to_string()));
            assert!(!gone.exists());
        }
    }

    #[test]
    fn password_protected_zip_says_so() {
        let e = env();
        let z = e.root.join("Locked.zip");
        for (name, status) in [("People/G/A/a.duf", Status::Failed), ("bank/statement.pdf", Status::NotDaz), ("bank/all.zip", Status::NotDaz)] {
            make_zip(&z, &[(name, b"x")]);
            // Sets the "encrypted" bit in the local and the central header.
            let mut b = fs::read(&z).unwrap();
            for i in 0..b.len() - 10 {
                if b[i..].starts_with(b"PK\x03\x04") { b[i + 6] |= 1; }
                if b[i..].starts_with(b"PK\x01\x02") { b[i + 8] |= 1; }
            }
            fs::write(&z, b).unwrap();
            let r = install_archive(&z, &|_| e.lib.clone(), &e.tmp, &|_| {});
            assert_eq!(r.status, status, "{name}");
            assert_eq!(r.reason.contains("password"), status == Status::Failed);
        }
    }

    #[test]
    fn reports_progress() {
        let e = env();
        let z = e.root.join("Prog.zip");
        make_zip(&z, &[("People/G/A/1.duf", b"x"), ("People/G/A/2.duf", b"x"), ("People/G/A/3.duf", b"x")]);
        let seen = std::cell::RefCell::new(Vec::new());
        install_archive(&z, &|_| e.lib.clone(), &e.tmp, &|s| if let Step::Copying { done, total } = s { seen.borrow_mut().push((done, total)) });
        assert_eq!(seen.into_inner(), [(0, 3), (1, 3), (2, 3), (3, 3)]);
    }

    #[test]
    fn ignores_zip_with_only_a_data_folder() {
        let e = env();
        let z = e.root.join("proj-main.zip");
        make_zip(&z, &[("proj-main/tests/data/a.json", b"{}"), ("proj-main/README.md", b"hi")]);
        assert_eq!(install_archive(&z, &|_| e.lib.clone(), &e.tmp, &|_| {}).status, Status::NotDaz);
        assert!(!e.lib.join("data").exists());
    }

    #[test]
    fn a_runtime_folder_counts_only_with_poser_folders() {
        let e = env();
        let status = |name: &str, files: &[&str]| {
            let z = e.root.join(name);
            make_zip(&z, &files.iter().map(|f| (*f, &b"x"[..])).collect::<Vec<_>>());
            install_archive(&z, &|_| e.lib.clone(), &e.tmp, &|_| {}).status
        };
        assert_eq!(status("code.zip", &["lib-main/packages/runtime/src/index.ts", "lib-main/scripts/build.js"]), Status::NotDaz);
        assert_eq!(status("app.zip", &["App/app.exe", "App/runtime/bin/java.dll"]), Status::NotDaz);
        assert_eq!(status("textures.zip", &["Runtime/Textures/Vendor/skin.jpg"]), Status::Installed);
    }

    #[test]
    fn installs_zip_inside_zip() {
        let e = env();
        let inner = e.root.join("inner.zip");
        make_zip(&inner, &[("People/Genesis 9/Hair/H1.duf", b"x")]);
        let outer = e.root.join("Outer.zip");
        for name in ["inner.zip", "Bundle/Poses/inner.zip"] {
            make_zip(&outer, &[(name, &fs::read(&inner).unwrap())]);
            let r = install_archive(&outer, &|_| e.lib.clone(), &e.tmp, &|_| {});
            assert_eq!(r.status, Status::Installed, "{name}");
            fs::remove_file(e.lib.join("People/Genesis 9/Hair/H1.duf")).unwrap();
            assert!(!e.lib.join("Poses").exists());
        }
    }

    #[test]
    fn daz_files_without_library_folders_fail() {
        let e = env();
        let z = e.root.join("Loose.zip");
        make_zip(&z, &[("Loose/thing.duf", b"x")]);
        assert_eq!(install_archive(&z, &|_| e.lib.clone(), &e.tmp, &|_| {}).status, Status::Failed);
    }

    #[test]
    fn multipart_rar_waits_for_missing_part() {
        let rar_exe = Path::new(r"C:\Program Files\WinRAR\Rar.exe");
        if !rar_exe.exists() {
            eprintln!("skipped: WinRAR not installed");
            return;
        }
        let e = env();
        let src = e.root.join("src");
        let dir = src.join("People/Genesis 8 Male/Poses/M");
        fs::create_dir_all(&dir).unwrap();
        let noise: Vec<u8> = (0..300_000u32).map(|i| (i.wrapping_mul(2654435761) >> 24) as u8).collect();
        fs::write(dir.join("Big.duf"), &noise).unwrap();
        let out = e.root.join("x.rar");
        let ok = std::process::Command::new(rar_exe)
            .args(["a", "-r", "-v120k", "-m0", "-idq"]).arg(&out).arg("*").current_dir(&src)
            .status().unwrap().success();
        assert!(ok);
        let part1 = e.root.join("x.part1.rar");
        let part3 = e.root.join("x.part3.rar");
        let hold = e.root.join("hold.bin");
        fs::rename(&part3, &hold).unwrap();
        let r = install_archive(&part1, &|_| e.lib.clone(), &e.tmp, &|_| {});
        assert_eq!(r.status, Status::NotReady, "{}", r.detail);
        fs::rename(&hold, &part3).unwrap();
        let r = install_archive(&part1, &|_| e.lib.clone(), &e.tmp, &|_| {});
        assert_eq!(r.status, Status::Installed, "{}", r.detail);
        assert!(e.lib.join("People/Genesis 8 Male/Poses/M/Big.duf").exists());
    }

    #[test]
    fn installs_paths_longer_than_windows_max_path() {
        let e = env();
        let seg = "VeryLongFolderNameSegment1234567890";
        let deep = format!("People/Genesis 9/Clothing/{seg}/{seg}/{seg}/{seg}/{seg}/{seg}/Dress.duf");
        assert!(e.lib.join(&deep).to_string_lossy().len() > 260);
        let z = e.root.join("Deep.zip");
        make_zip(&z, &[(&deep, b"duf")]);
        let r = install_archive(&z, &|_| e.lib.clone(), &e.tmp, &|_| {});
        assert_eq!((r.status, r.installed.len()), (Status::Installed, 1), "{}", r.detail);
        assert!(long_path(&e.lib.join(&deep)).is_file());
        // Second time: recognized as existing rather than failing on MAX_PATH.
        let r = install_archive(&z, &|_| e.lib.clone(), &e.tmp, &|_| {});
        assert_eq!((r.status, r.installed.len(), r.existing.len()), (Status::Installed, 0, 1));
    }
}

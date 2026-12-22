pub mod db;
pub mod engine;
mod update;
mod watcher;

use std::path::{Component, Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;

use serde::Serialize;
use tauri::menu::{CheckMenuItem, Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent, Wry};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_opener::OpenerExt;

use db::same_dir;
use watcher::{Activity, Pending, Settings, Shared};

struct AppState(Arc<Shared>);

/// The tray menu's "Pause watching".
struct PauseItem(CheckMenuItem<Wry>);

/// Passed by Windows when it starts the app at sign-in.
const AUTOSTART_ARG: &str = "--autostart";

fn show_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// Closes the app, after the install or uninstall that is running.
fn finish_and_quit(app: &AppHandle) {
    finish_then(app, |app| app.exit(0));
}

fn finish_then(app: &AppHandle, then: impl FnOnce(&AppHandle) + Send + 'static) {
    let app = app.clone();
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.hide();
    }
    // Not on this thread: the install needs it to finish.
    std::thread::spawn(move || {
        let shared = app.state::<AppState>().0.clone();
        shared.quitting.store(true, Ordering::SeqCst);
        if shared.busy.try_lock().is_err() {
            let _ = app.notification().builder().title("Daztaller is closing").body("It finishes the current install first.").show();
        }
        let _busy = shared.busy.lock();
        then(&app);
    });
}

/// Saves the settings and tells the tray and the window about them.
fn apply_settings(app: &AppHandle, s: Settings) -> Result<(), String> {
    let shared = &app.state::<AppState>().0;
    shared.save_settings(&s).map_err(|e| e.to_string())?;
    *shared.settings.lock().unwrap() = s.clone();
    let _ = app.state::<PauseItem>().0.set_checked(s.paused);
    let _ = app.emit("settings", s);
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    settings: Settings,
    activity: Vec<Activity>,
    pending: Vec<Pending>,
}

#[tauri::command]
fn get_state(state: State<AppState>) -> Snapshot {
    Snapshot {
        settings: state.0.settings.lock().unwrap().clone(),
        activity: state.0.activity.lock().unwrap().iter().cloned().collect(),
        pending: state.0.pending.lock().unwrap().clone(),
    }
}

/// Keeps each watched folder once.
fn drop_repeated_dirs(s: &mut Settings) {
    let mut dirs = vec![s.watch_dir.clone()];
    for d in s.extra_watch_dirs.drain(..) {
        if !dirs.iter().any(|k| same_dir(k, &d)) {
            dirs.push(d);
        }
    }
    s.extra_watch_dirs = dirs.split_off(1);
}

#[tauri::command(async)]
fn save_settings(app: AppHandle, state: State<AppState>, mut settings: Settings) -> Result<Settings, String> {
    let old = state.0.settings.lock().unwrap().clone();
    // Comparing folders waits half a minute for a network drive that is off, so only when they change.
    let folders = |s: &Settings| (s.watch_dir.clone(), s.extra_watch_dirs.clone(), s.failed_dir.clone());
    let compare = !old.configured || folders(&old) != folders(&settings);
    if compare {
        drop_repeated_dirs(&mut settings);
    }
    // Only new folders are checked, so an unplugged drive doesn't block the other settings.
    let known: Vec<&String> = if old.configured {
        old.watch_dirs().chain(old.library_dirs()).chain([&old.failed_dir]).collect()
    } else {
        vec![]
    };
    let dirs = settings.library_dirs().map(|d| ("Library", d))
        .chain(settings.watch_dirs().map(|d| ("Downloads", d)))
        .chain(Some(("Failed downloads", &settings.failed_dir)).filter(|(_, d)| !d.is_empty()));
    for (label, dir) in dirs {
        if !known.contains(&dir) && !Path::new(dir).is_dir() {
            return Err(format!("{label} folder not found: {dir}"));
        }
    }
    if compare && settings.watch_dirs().any(|d| same_dir(d, &settings.failed_dir)) {
        // Failed archives would be picked up again and again.
        return Err("Failed downloads can't go to a folder that is being watched".into());
    }
    if settings.library_rules.iter().any(|r| r.contains.trim().is_empty()) {
        return Err("A library rule needs some text to look for".into());
    }
    if settings.start_with_windows != old.start_with_windows {
        let auto = app.autolaunch();
        if settings.start_with_windows { auto.enable() } else { auto.disable() }.map_err(|e| format!("Couldn't change the Windows startup setting: {e}"))?;
    }
    settings.configured = true;
    apply_settings(&app, settings.clone())?;
    Ok(settings)
}

/// The answer to the question the first close asks: what to do now, and what closing does from then on.
#[tauri::command]
fn answer_close(app: AppHandle, state: State<AppState>, to_tray: bool, keep_in_tray: bool) {
    let settings = Settings { keep_in_tray, close_asked: true, ..state.0.settings.lock().unwrap().clone() };
    // If it can't be saved, the next close asks again.
    let _ = apply_settings(&app, settings);
    if !to_tray {
        finish_and_quit(&app);
    } else if let Some(w) = app.get_webview_window("main") {
        let _ = w.hide();
    }
}

/// Replaces the app with the latest version and restarts it.
#[tauri::command(async)]
fn install_update(app: AppHandle) -> Result<(), String> {
    if tauri::is_dev() {
        return Err("Only the released app can update itself".into());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    update::install_latest(&exe)?;
    finish_then(&app, move |app| {
        // Otherwise the new app only brings up this one.
        tauri_plugin_single_instance::destroy(app);
        // Not app.restart(): it repeats AUTOSTART_ARG, which can start the app hidden.
        let _ = std::process::Command::new(exe).spawn();
        app.exit(0);
    });
    Ok(())
}

#[tauri::command]
fn answer_pending(state: State<AppState>, key: String, install: bool) {
    state.0.pending.lock().unwrap().retain(|p| p.key != key);
    state.0.answers.lock().unwrap().insert(key, install);
}

#[tauri::command(async)]
fn export_products(state: State<AppState>, path: PathBuf) -> Result<(), String> {
    // The save dialog already asked about replacing it, and SQLite refuses to write over a file.
    if path == state.0.db_path() {
        return Err("Choose another file name".into());
    }
    if path.exists() {
        trash::delete(&path).map_err(|e| e.to_string())?;
    }
    db::open(&state.0.db_path()).and_then(|c| db::export(&c, &path)).map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn import_products(state: State<AppState>, path: PathBuf) -> Result<(usize, usize), String> {
    let settings = state.0.settings.lock().unwrap().clone();
    let mut c = db::open(&state.0.db_path()).map_err(|e| e.to_string())?;
    db::import(&mut c, &path, |library| settings.library_dirs().any(|d| same_dir(d, library)))
}

#[tauri::command(async)]
fn list_products(state: State<AppState>) -> Result<Vec<db::Product>, String> {
    db::open(&state.0.db_path()).and_then(|c| db::list_products(&c)).map_err(|e| e.to_string())
}

/// Sends the files a product added to the Recycle Bin and forgets the product. Returns how many files were removed.
#[tauri::command(async)]
fn uninstall_product(state: State<AppState>, id: i64) -> Result<usize, String> {
    let _busy = state.0.busy.lock().unwrap();
    let mut c = db::open(&state.0.db_path()).map_err(|e| e.to_string())?;
    db::uninstall(&mut c, id, |paths| trash::delete_all(paths).map_err(|e| e.to_string()))
}

/// False when uninstalling from this folder deletes files for good.
#[tauri::command(async)]
fn has_recycle_bin(dir: PathBuf) -> bool {
    watcher::has_recycle_bin(&dir)
}

/// Opens one of a product's folders (relative to its library) in Explorer.
#[tauri::command(async)]
fn open_product_folder(app: AppHandle, state: State<AppState>, id: i64, folder: String) -> Result<(), String> {
    if Path::new(&folder).components().any(|c| !matches!(c, Component::Normal(_))) {
        return Err("invalid folder".into());
    }
    let c = db::open(&state.0.db_path()).map_err(|e| e.to_string())?;
    let (library, _) = db::product_files(&c, id).map_err(|e| e.to_string())?;
    let path = Path::new(&library).join(folder);
    // Opening anything else could start a program: the path may come from an imported list.
    if !path.is_dir() {
        return Err(format!("Folder not found: {}", path.display()));
    }
    app.opener().open_path(path.to_string_lossy(), None::<&str>).map_err(|e| e.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let mut context = tauri::generate_context!();
    // The default is the 256px icon, whose thin lines vanish when Windows shrinks it for the title bar and tray.
    context.set_default_window_icon(Some(tauri::include_image!("icons/32x32.png")));
    tauri::Builder::default()
        // Must be first. A second start only brings up the running app, so there is never a second watcher.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| show_window(app)))
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec![AUTOSTART_ARG])))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            let shared = Arc::new(Shared::load(data_dir));
            let settings = shared.settings.lock().unwrap().clone();
            app.manage(AppState(shared.clone()));
            if !tauri::is_dev() {
                if let Ok(exe) = std::env::current_exe() {
                    update::remove_old(&exe);
                }
                // No installer registers the app, so without this its notifications show the identifier as their name.
                let _ = windows_registry::CURRENT_USER
                    .create(format!(r"Software\Classes\AppUserModelId\{}", app.config().identifier))
                    .and_then(|k| k.set_string("DisplayName", "Daztaller"));
                // The .exe may have been moved since. Left alone when it was turned off in Windows.
                let auto = app.autolaunch();
                if settings.start_with_windows && auto.is_enabled().unwrap_or(false) {
                    let _ = auto.enable();
                }
            }

            let open = MenuItem::with_id(app, "open", "Open Daztaller", true, None::<&str>)?;
            let pause = CheckMenuItem::with_id(app, "pause", "Pause watching", true, settings.paused, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open, &pause, &quit])?;
            app.manage(PauseItem(pause));
            TrayIconBuilder::new()
                .icon(app.default_window_icon().ok_or("no app icon")?.clone())
                .tooltip("Daztaller")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, e| match e.id.as_ref() {
                    "open" => show_window(app),
                    "pause" => {
                        let mut s = app.state::<AppState>().0.settings.lock().unwrap().clone();
                        s.paused = !s.paused;
                        let _ = apply_settings(app, s);
                    }
                    "quit" => finish_and_quit(app),
                    _ => {}
                })
                .on_tray_icon_event(|tray, e| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                        show_window(tray.app_handle());
                    }
                })
                .build(app)?;

            if let Some(w) = app.get_webview_window("main") {
                let _ = w.center();
            }
            let by_windows = std::env::args().any(|a| a == AUTOSTART_ARG);
            if !(by_windows && settings.start_hidden && settings.configured) {
                show_window(app.handle());
            }
            watcher::spawn(app.handle().clone(), shared);
            Ok(())
        })
        .on_window_event(|window, e| {
            let WindowEvent::CloseRequested { api, .. } = e else { return };
            let app = window.app_handle();
            let s = app.state::<AppState>().0.settings.lock().unwrap().clone();
            api.prevent_close();
            if !s.configured {
                finish_and_quit(app);
            } else if !s.close_asked {
                // It can be closed from the taskbar while minimized.
                show_window(app);
                let _ = app.emit("close-asked", ());
            } else if s.keep_in_tray {
                let _ = window.hide();
            } else {
                finish_and_quit(app);
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_state, save_settings, list_products, uninstall_product, open_product_folder, answer_pending, answer_close, install_update, export_products, import_products, has_recycle_bin
        ])
        .run(context)
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_downloads_folder_is_kept_once() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path().display().to_string();
        let mut s = Settings { watch_dir: d.clone(), extra_watch_dirs: vec![format!("{d}\\"), "X:\\a".into(), d, "X:\\a".into()], ..Default::default() };
        drop_repeated_dirs(&mut s);
        assert_eq!(s.extra_watch_dirs, ["X:\\a"]);
    }
}

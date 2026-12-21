#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use stickerz2move_lib::convert::{self, Output};
use tauri::http::{Response, StatusCode};
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

/// Signal allows at most 200 stickers per pack.
const PACK_LIMIT: usize = 200;

struct Sticker {
    original: Vec<u8>,
    /// Ready file when nothing had to be reduced.
    ready: Option<Output>,
    /// Reduced animation; the user decides whether to use it.
    reduced: Option<Output>,
    /// Still image for animations that do not fit.
    still: Option<Output>,
}

#[derive(Default)]
struct AppState {
    stickers: Mutex<Vec<Sticker>>,
    busy: AtomicBool,
    last_export: Mutex<Option<PathBuf>>,
}

#[derive(Serialize, Clone)]
struct Item {
    id: usize,
    animated: bool,
    /// "ok", "choice" or "error"
    status: &'static str,
    changes: Vec<String>,
    kb: usize,
    error: Option<String>,
    can_animate: bool,
    can_still: bool,
}

#[derive(Serialize, Clone)]
struct Loaded {
    items: Vec<Item>,
    duplicates: usize,
}

#[derive(Serialize, Clone)]
struct Progress {
    done: usize,
    total: usize,
}

fn png(bytes: Vec<u8>) -> Output {
    Output { bytes, ext: "png" }
}

fn process(id: usize, data: Vec<u8>) -> (Sticker, Item) {
    let mut st = Sticker { original: data, ready: None, reduced: None, still: None };
    let mut item = Item { id, animated: false, status: "ok", changes: vec![], kb: 0, error: None, can_animate: false, can_still: false };
    let frames = match convert::decode(&st.original) {
        Ok(f) => f,
        Err(e) => {
            item.status = "error";
            item.error = Some(e);
            return (st, item);
        }
    };
    if frames.len() == 1 {
        match convert::encode_still(Some(&st.original), &frames[0].img) {
            Ok(o) => {
                item.kb = o.bytes.len() / 1000;
                st.ready = Some(o);
            }
            Err(e) => {
                item.status = "error";
                item.error = Some(e);
            }
        }
        return (st, item);
    }
    item.animated = true;
    match convert::encode_animated(&frames) {
        Ok(Some(a)) if a.changes.is_empty() => {
            item.kb = a.bytes.len() / 1000;
            st.ready = Some(png(a.bytes));
            return (st, item);
        }
        Ok(Some(a)) => {
            item.kb = a.bytes.len() / 1000;
            item.changes = a.changes;
            item.can_animate = true;
            st.reduced = Some(png(a.bytes));
        }
        Ok(None) => {}
        Err(e) => item.error = Some(e),
    }
    item.status = "choice";
    if let Ok(o) = convert::encode_still(None, convert::best_still(&frames)) {
        item.can_still = true;
        st.still = Some(o);
    }
    if !item.can_animate && !item.can_still {
        item.status = "error";
        item.error.get_or_insert_with(|| "Lässt sich nicht umwandeln.".into());
    }
    (st, item)
}

/// Reads and converts a chat export in the background and reports progress to the window.
fn load(app: AppHandle, path: PathBuf) {
    let state = app.state::<AppState>();
    if state.busy.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        let _ = app.emit("loading", ());
        let result = convert::read_zip(&path).and_then(|(stickers, duplicates)| {
            if stickers.is_empty() {
                return Err("In dieser ZIP-Datei sind keine Sticker. Exportiere den Chat mit „Medien anhängen“.".into());
            }
            let total = stickers.len();
            let done = AtomicUsize::new(0);
            let _ = app.emit("progress", Progress { done: 0, total });
            let (stickers, items): (Vec<Sticker>, Vec<Item>) = stickers
                .into_par_iter()
                .enumerate()
                .map(|(i, d)| {
                    let r = process(i, d);
                    let n = done.fetch_add(1, Ordering::SeqCst) + 1;
                    let _ = app.emit("progress", Progress { done: n, total });
                    r
                })
                .unzip();
            *state.stickers.lock().unwrap() = stickers;
            Ok(Loaded { items, duplicates })
        });
        match result {
            Ok(l) => app.emit("loaded", l),
            Err(e) => app.emit("load-error", e),
        }
        .ok();
        state.busy.store(false, Ordering::SeqCst);
    });
}

#[tauri::command]
fn pick_zip(app: AppHandle) {
    app.dialog().file().add_filter("WhatsApp-Chat-Export", &["zip"]).pick_file(move |f| {
        if let Some(p) = f.and_then(|f| f.into_path().ok()) {
            load(app, p);
        }
    });
}

#[derive(Deserialize)]
struct Choice {
    id: usize,
    /// "keep", "anim", "still" or "skip"
    take: String,
}

#[derive(Serialize)]
struct Exported {
    folders: Vec<String>,
    count: usize,
}

/// Folder name from the pack name, without characters Windows or macOS refuse.
fn safe_name(name: &str) -> String {
    let s: String = name
        .chars()
        .filter(|c| !c.is_control() && !"<>:\"/\\|?*".contains(*c))
        .take(60)
        .collect();
    let s = s.trim().trim_matches('.').trim().to_string();
    if s.is_empty() { "Meine Sticker".into() } else { s }
}

/// A folder name inside `parent` that does not exist yet, so nothing gets overwritten.
fn free_dir(parent: &Path, base: &str) -> PathBuf {
    let mut p = parent.join(base);
    let mut n = 2;
    while p.exists() {
        p = parent.join(format!("{base} ({n})"));
        n += 1;
    }
    p
}

#[tauri::command]
async fn export(app: AppHandle, name: String, choices: Vec<Choice>) -> Result<Option<Exported>, String> {
    // Debug builds only: fixed target folder for end-to-end checks without a dialog.
    #[cfg(debug_assertions)]
    let forced = std::env::var("STICKERZ_EXPORT_DIR").ok().map(PathBuf::from);
    #[cfg(not(debug_assertions))]
    let forced: Option<PathBuf> = None;
    let parent = match forced {
        Some(p) => p,
        None => match app.dialog().file().set_title("Ordner für das Sticker-Pack wählen").blocking_pick_folder() {
            Some(p) => p.into_path().map_err(|e| e.to_string())?,
            None => return Ok(None),
        },
    };
    let state = app.state::<AppState>();
    let stickers = state.stickers.lock().unwrap();
    let files: Vec<&Output> = choices
        .iter()
        .filter_map(|c| {
            let s = stickers.get(c.id)?;
            match c.take.as_str() {
                "keep" => s.ready.as_ref(),
                "anim" => s.reduced.as_ref(),
                "still" => s.still.as_ref(),
                _ => None,
            }
        })
        .collect();
    if files.is_empty() {
        return Err("Keine Sticker ausgewählt.".into());
    }
    let base = safe_name(&name);
    let packs = files.len().div_ceil(PACK_LIMIT);
    let mut folders = Vec::new();
    for (p, chunk) in files.chunks(PACK_LIMIT).enumerate() {
        let dir_name = if packs > 1 { format!("{base} {}", p + 1) } else { base.clone() };
        let dir = free_dir(&parent, &dir_name);
        std::fs::create_dir_all(&dir).map_err(|e| format!("Ordner lässt sich nicht anlegen: {e}"))?;
        for (i, o) in chunk.iter().enumerate() {
            std::fs::write(dir.join(format!("{:03}.{}", i + 1, o.ext)), &o.bytes)
                .map_err(|e| format!("Datei lässt sich nicht speichern: {e}"))?;
        }
        folders.push(dir.to_string_lossy().into_owned());
    }
    *state.last_export.lock().unwrap() = Some(PathBuf::from(&folders[0]));
    Ok(Some(Exported { folders, count: files.len() }))
}

/// Shows the last exported folder. Takes no path from the page on purpose.
#[tauri::command]
fn reveal(app: AppHandle, state: State<AppState>) -> Result<(), String> {
    let p = state.last_export.lock().unwrap().clone().ok_or("Noch nichts exportiert.")?;
    app.opener().reveal_item_in_dir(p).map_err(|e| e.to_string())
}

/// Serves sticker previews to the page: /orig/<id>, /out/<id>, /still/<id>.
fn serve(app: &AppHandle, path: &str) -> Option<(Vec<u8>, &'static str)> {
    let mut parts = path.trim_start_matches('/').split('/');
    let (kind, id) = (parts.next()?, parts.next()?.parse::<usize>().ok()?);
    let state = app.state::<AppState>();
    let stickers = state.stickers.lock().unwrap();
    let s = stickers.get(id)?;
    let (bytes, ext) = match kind {
        "orig" => (s.original.clone(), "webp"),
        "out" => s.ready.as_ref().or(s.reduced.as_ref()).map(|o| (o.bytes.clone(), o.ext))?,
        "still" => s.still.as_ref().map(|o| (o.bytes.clone(), o.ext))?,
        _ => return None,
    };
    Some((bytes, if ext == "png" { "image/png" } else { "image/webp" }))
}

/// macOS expects every command in the menu bar, plus the standard edit items for text fields.
#[cfg(target_os = "macos")]
fn mac_menu(app: &AppHandle) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    use tauri::menu::{Menu, MenuItem, PredefinedMenuItem as P, Submenu};
    let open = MenuItem::with_id(app, "open", "ZIP-Datei öffnen …", true, Some("CmdOrCtrl+O"))?;
    Menu::with_items(
        app,
        &[
            &Submenu::with_items(
                app,
                "Stickerz2Move",
                true,
                &[
                    &P::about(app, Some("Über Stickerz2Move"), None)?,
                    &P::separator(app)?,
                    &P::hide(app, Some("Stickerz2Move ausblenden"))?,
                    &P::hide_others(app, Some("Andere ausblenden"))?,
                    &P::show_all(app, Some("Alle einblenden"))?,
                    &P::separator(app)?,
                    &P::quit(app, Some("Stickerz2Move beenden"))?,
                ],
            )?,
            &Submenu::with_items(app, "Ablage", true, &[&open, &P::separator(app)?, &P::close_window(app, Some("Fenster schließen"))?])?,
            &Submenu::with_items(
                app,
                "Bearbeiten",
                true,
                &[
                    &P::undo(app, Some("Widerrufen"))?,
                    &P::redo(app, Some("Wiederholen"))?,
                    &P::separator(app)?,
                    &P::cut(app, Some("Ausschneiden"))?,
                    &P::copy(app, Some("Kopieren"))?,
                    &P::paste(app, Some("Einsetzen"))?,
                    &P::select_all(app, Some("Alles auswählen"))?,
                ],
            )?,
            &Submenu::with_items(app, "Fenster", true, &[&P::minimize(app, Some("Im Dock ablegen"))?, &P::fullscreen(app, Some("Vollbild"))?])?,
        ],
    )
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(AppState::default())
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_menu(mac_menu(app.handle())?)?;
            // Debug builds only: open a ZIP on start, used for screenshots and end-to-end checks.
            #[cfg(debug_assertions)]
            if let Ok(p) = std::env::var("STICKERZ_OPEN") {
                let h = app.handle().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(2));
                    load(h, p.into());
                });
            }
            let _ = app;
            Ok(())
        })
        .on_menu_event(|app, e| {
            if e.id() == "open" {
                pick_zip(app.clone());
            }
        })
        .register_uri_scheme_protocol("sticker", |ctx, req| {
            match serve(ctx.app_handle(), req.uri().path()) {
                Some((body, mime)) => Response::builder()
                    .header("Content-Type", mime)
                    .header("Cache-Control", "no-store")
                    .body(body),
                None => Response::builder().status(StatusCode::NOT_FOUND).body(Vec::new()),
            }
            .unwrap()
        })
        .on_window_event(|window, event| {
            if let WindowEvent::DragDrop(tauri::DragDropEvent::Drop { paths, .. }) = event {
                if let Some(p) = paths.iter().find(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip"))) {
                    load(window.app_handle().clone(), p.clone());
                } else {
                    let _ = window.app_handle().emit("load-error", "Bitte eine ZIP-Datei ablegen (WhatsApp-Chat-Export).");
                }
            }
        })
        .invoke_handler(tauri::generate_handler![pick_zip, export, reveal])
        .run(tauri::generate_context!())
        .expect("Stickerz2Move konnte nicht starten");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_name_strips_path_characters() {
        assert_eq!(safe_name("../..\\Pack:1*"), "Pack1");
        assert_eq!(safe_name("  ..  "), "Meine Sticker");
        assert_eq!(safe_name("Katzen & Memes"), "Katzen & Memes");
    }
}

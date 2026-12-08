#![cfg_attr(all(not(debug_assertions), windows), windows_subsystem = "windows")]

use slint::{ComponentHandle, Image, ModelRc, SharedPixelBuffer, SharedString, VecModel};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use wsios_core::{engine, library};

slint::include_modules!();

fn load_icon(dir: &std::path::Path, file: &Option<String>) -> Option<Image> {
    let bytes = std::fs::read(dir.join(file.as_ref()?)).ok()?;
    let img = wsios_core::icon::decode(&bytes)?;
    let buf = SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&img.pixels, img.width, img.height);
    Some(Image::from_rgba8(buf))
}

fn refresh(ui: &MainWindow, lib: &library::Library, dir: &std::path::Path) {
    let items: Vec<AppItem> = lib
        .entries
        .iter()
        .map(|e| {
            let icon = load_icon(dir, &e.icon_file);
            AppItem {
                name: e.name.clone().into(),
                version: e.version.clone().into(),
                has_icon: icon.is_some(),
                icon: icon.unwrap_or_default(),
                bundle_id: e.bundle_id.clone().into(),
            }
        })
        .collect();
    ui.set_apps(ModelRc::from(Rc::new(VecModel::from(items))));
}

fn engine_label(dir: &std::path::Path) -> (String, bool) {
    match engine::installed(dir) {
        Some(m) => (format!("Engine {}", m.version), true),
        None => ("Engine not installed".into(), false),
    }
}

fn main() {
    let ui = MainWindow::new().unwrap();
    let lib_dir = library::default_dir();
    let eng_dir = engine::default_dir();
    let lib = Arc::new(Mutex::new(library::Library::load(&lib_dir).unwrap_or_default()));

    refresh(&ui, &lib.lock().unwrap(), &lib_dir);
    let (label, ready) = engine_label(&eng_dir);
    ui.set_engine_status(label.into());
    ui.set_engine_ready(ready);

    {
        let (weak, lib, dir) = (ui.as_weak(), lib.clone(), lib_dir.clone());
        ui.on_import_ipa(move || {
            let Some(path) = rfd::FileDialog::new().add_filter("iOS app", &["ipa"]).pick_file() else { return };
            let ui = weak.unwrap();
            let mut l = lib.lock().unwrap();
            match l.import(&dir, &path) {
                Ok(e) => ui.set_message(format!("Added “{}”.", e.name).into()),
                Err(e) => ui.set_message(e.to_string().into()),
            }
            refresh(&ui, &l, &dir);
        });
    }
    {
        let (weak, lib, dir) = (ui.as_weak(), lib.clone(), lib_dir.clone());
        ui.on_remove(move |id| {
            let ui = weak.unwrap();
            let mut l = lib.lock().unwrap();
            if let Err(e) = l.remove(&dir, id.as_str()) {
                ui.set_message(e.to_string().into());
            }
            refresh(&ui, &l, &dir);
        });
    }
    {
        let (weak, lib, lib_dir, eng_dir) = (ui.as_weak(), lib.clone(), lib_dir.clone(), eng_dir.clone());
        ui.on_launch(move |id| {
            let ui = weak.unwrap();
            let l = lib.lock().unwrap();
            let Some(e) = l.entries.iter().find(|e| e.bundle_id == id.as_str()) else { return };
            match engine::launch(&eng_dir, &lib_dir.join(&e.ipa_file)) {
                Ok(log) => ui.set_message(format!("Started “{}”. Log: {}", e.name, log.display()).into()),
                Err(err) => ui.set_message(err.to_string().into()),
            }
        });
    }
    {
        let (weak, eng_dir) = (ui.as_weak(), eng_dir.clone());
        ui.on_install_engine(move || {
            let ui = weak.unwrap();
            ui.set_busy(true);
            ui.set_message("Downloading engine…".into());
            let (weak, dir) = (weak.clone(), eng_dir.clone());
            std::thread::spawn(move || {
                let before = engine::installed(&dir).map(|m| m.version);
                let result = engine::fetch_manifest(engine::DEFAULT_MANIFEST_URL)
                    .and_then(|m| engine::install(&dir, &m).map(|_| m.version));
                let (label, ready) = engine_label(&dir);
                let msg: SharedString = match result {
                    Ok(v) if before.as_deref() == Some(v.as_str()) => format!(
                        "Already up to date: {v} is the newest published engine. \
                         (A new build appears here only after its GitHub run finishes.)"
                    )
                    .into(),
                    Ok(v) => match before {
                        Some(b) => format!("Updated engine: {b} → {v}.").into(),
                        None => format!("Engine {v} installed.").into(),
                    },
                    Err(e) => e.to_string().into(),
                };
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    ui.set_busy(false);
                    ui.set_message(msg);
                    ui.set_engine_status(label.into());
                    ui.set_engine_ready(ready);
                });
            });
        });
    }

    ui.run().unwrap();
}

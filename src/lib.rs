mod model;
mod store;
mod esphome;

slint::include_modules!();

use std::sync::{Arc, atomic::{AtomicU64, Ordering}};
use std::rc::Rc;
use tokio::runtime::Runtime;

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: slint::android::AndroidApp) {
    slint::android::init(app.clone()).expect("Could not initialize Android backend");
    run_app(Some(app));
}
#[cfg(not(target_os = "android"))]
pub fn run_preview() { run_app(None); }

fn refresh_ui(ui: &MainWindow, store: &store::AppStore) {
    let blinds = store.blinds().into_iter().map(|b| BlindItem {
        name: b.name.into(), host: b.host.into(), position: b.position as i32,
        group_name: b.group.unwrap_or_default().into(), linked: b.cover_key.is_some(),
    }).collect::<Vec<_>>();
    ui.set_blinds(Rc::new(slint::VecModel::from(blinds)).into());
    let groups = store.groups().into_iter().map(|g| {
        let count = g.members.len() as i32;
        GroupItem { name: g.name.into(), members: g.members.join(", ").into(), member_count: count }
    }).collect::<Vec<_>>();
    ui.set_groups(Rc::new(slint::VecModel::from(groups)).into());
}

#[cfg(target_os = "android")]
type PlatformApp = slint::android::AndroidApp;
#[cfg(not(target_os = "android"))]
type PlatformApp = ();

fn run_app(platform_app: Option<PlatformApp>) {
    let ui = MainWindow::new().expect("Could not create main window");
    let store = store::AppStore::load_default();
    refresh_ui(&ui, &store);
    let runtime = Arc::new(tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("Could not create Tokio runtime"));

    let slider_generation = Arc::new(AtomicU64::new(0));
    let store_position = store.clone();
    let runtime_position = runtime.clone();
    let weak_position = ui.as_weak();
    let generation_position = slider_generation.clone();
    ui.on_set_position(move |name, percent| {
        let position = percent.clamp(0, 100) as u8;
        store_position.set_cached_position(name.as_str(), position);
        let blind = match store_position.blind(name.as_str()) { Some(b) => b, None => return };
        let key = match blind.cover_key {
            Some(k) => k,
            None => { if let Some(ui) = weak_position.upgrade() { ui.set_connection_status(format!("'{name}' mangler en tilknyttet ESPHome-cover.").into()); } return; }
        };
        let generation = generation_position.fetch_add(1, Ordering::SeqCst) + 1;
        let generation_check = generation_position.clone();
        let runtime = runtime_position.clone();
        let weak = weak_position.clone();
        let store = store_position.clone();
        runtime_position.spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            if generation_check.load(Ordering::SeqCst) != generation { return; }
            match esphome::control_cover(&blind.host, blind.port, key, esphome::CoverAction::Position(position)).await {
                Ok(actual) => {
                    if let Some(v) = actual { store.set_cached_position(name.as_str(), v); }
                    let message = actual.map(|v| format!("Position bekræftet af ESP32: {v}%")).unwrap_or_else(|| "Kommando sendt; status afventes.".into());
                    let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = weak.upgrade() { ui.set_connection_status(message.into()); refresh_ui(&ui, &store); } });
                }
                Err(error) => { let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = weak.upgrade() { ui.set_connection_status(error.into()); } }); }
            }
        });
    });

    let make_action = |action: esphome::CoverAction, label: &'static str| {
        let store = store.clone(); let runtime = runtime.clone(); let weak = ui.as_weak();
        move |name: slint::SharedString| {
            let name_string = name.to_string();
            let blind = match store.blind(&name_string) { Some(b) => b, None => return };
            let key = match blind.cover_key {
                Some(k) => k,
                None => { if let Some(ui) = weak.upgrade() { ui.set_connection_status(format!("'{name_string}' mangler en tilknyttet ESPHome-cover.").into()); } return; }
            };
            store.mark_last_action(&name_string, label);
            let store_task = store.clone(); let weak_task = weak.clone();
            runtime.spawn(async move {
                match esphome::control_cover(&blind.host, blind.port, key, action).await {
                    Ok(actual) => {
                        if let Some(v) = actual { store_task.set_cached_position(&name_string, v); }
                        let message = actual.map(|v| format!("{label}: status fra gardinet {v}%")).unwrap_or_else(|| format!("{label}: kommando sendt."));
                        let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = weak_task.upgrade() { ui.set_connection_status(message.into()); refresh_ui(&ui, &store_task); } });
                    }
                    Err(error) => { let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = weak_task.upgrade() { ui.set_connection_status(error.into()); } }); }
                }
            });
        }
    };
    ui.on_open_blind(make_action(esphome::CoverAction::Open, "Åbner"));
    ui.on_close_blind(make_action(esphome::CoverAction::Close, "Lukker"));
    ui.on_stop_blind(make_action(esphome::CoverAction::Stop, "Stopper"));

    let s = store.clone(); let w = ui.as_weak();
    ui.on_add_blind(move |name, host, port| { s.add_blind(name.as_str(), host.as_str(), port as u16); if let Some(ui) = w.upgrade() { refresh_ui(&ui, &s); } });
    let s = store.clone(); let w = ui.as_weak();
    ui.on_delete_blind(move |name| { s.delete_blind(name.as_str()); if let Some(ui) = w.upgrade() { refresh_ui(&ui, &s); } });
    let s = store.clone(); let w = ui.as_weak();
    ui.on_create_group(move |name| { s.add_group(name.as_str()); if let Some(ui) = w.upgrade() { refresh_ui(&ui, &s); } });
    let s = store.clone(); let w = ui.as_weak();
    ui.on_add_group_member(move |blind, group| {
        let result = s.add_to_group(blind.as_str(), group.as_str());
        if let Some(ui) = w.upgrade() { ui.set_connection_status(result.err().unwrap_or_else(|| "Gardinet er tilføjet til gruppen.".into()).into()); refresh_ui(&ui, &s); }
    });
    let s = store.clone(); let w = ui.as_weak();
    ui.on_delete_group(move |name| { s.delete_group(name.as_str()); if let Some(ui) = w.upgrade() { refresh_ui(&ui, &s); } });
    let s = store.clone(); let w = ui.as_weak();
    ui.on_move_blind(move |name, direction| { s.move_blind(name.as_str(), direction); if let Some(ui) = w.upgrade() { refresh_ui(&ui, &s); } });
    let s = store.clone(); let w = ui.as_weak();
    ui.on_move_group(move |name, direction| { s.move_group(name.as_str(), direction); if let Some(ui) = w.upgrade() { refresh_ui(&ui, &s); } });

    let runtime_discovery = runtime.clone(); let weak_discovery = ui.as_weak();
    ui.on_discover_covers(move |host, port| {
        let host = host.to_string(); let weak = weak_discovery.clone();
        if let Some(ui) = weak.upgrade() { ui.set_connection_status("Søger efter ESPHome-cover-enheder…".into()); }
        runtime_discovery.spawn(async move {
            match esphome::discover_covers(&host, port as u16).await {
                Ok(covers) => {
                    let count = covers.len();
                    let items = covers.into_iter().map(|c| CoverItem {
                        name: c.name.into(), object_id: c.object_id.into(), key: c.key as i32,
                        supports_position: c.supports_position, supports_stop: c.supports_stop,
                    }).collect::<Vec<_>>();
                    let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = weak.upgrade() { ui.set_discovered_covers(Rc::new(slint::VecModel::from(items)).into()); ui.set_connection_status(format!("Fandt {count} cover-enheder. Vælg et gardin og tryk Tilknyt.").into()); } });
                }
                Err(error) => { let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = weak.upgrade() { ui.set_connection_status(error.into()); } }); }
            }
        });
    });

    let s = store.clone(); let w = ui.as_weak();
    ui.on_bind_cover(move |target, key, object_id, cover_name, host| {
        let name = if target.trim().is_empty() { cover_name.to_string() } else { target.to_string() };
        s.add_blind(&name, host.as_str(), 6053);
        s.bind_cover(&name, key.max(0) as u32, object_id.as_str());
        if let Some(ui) = w.upgrade() { ui.set_connection_status(format!("'{name}' er tilknyttet ESPHome-coveret.").into()); refresh_ui(&ui, &s); }
    });

    let runtime_updates = runtime.clone(); let weak_updates = ui.as_weak();
    let weak_popup = ui.as_weak();
    let version = app_version();
    ui.set_app_version(format!("Installeret version: {version}").into());
    let check = move || {
        let weak = weak_updates.clone(); let version = version.clone();
        runtime_updates.spawn(async move {
            match check_latest_release(&version).await {
                Ok(Some(release)) => {
                    let status = format!("Ny version fundet: {}", release.version);
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = weak.upgrade() {
                            ui.set_update_status(status.into());
                            ui.set_latest_version(release.version.into());
                            ui.set_release_notes(release.notes.into());
                            ui.set_download_url(release.apk_url.into());
                            ui.set_show_update_popup(true);
                        }
                    });
                }
                Ok(None) => {
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = weak.upgrade() {
                            ui.set_update_status(format!("Du har den nyeste version ({version}).").into());
                        }
                    });
                }
                Err(error) => {
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = weak.upgrade() { ui.set_update_status(error.into()); }
                    });
                }
            }
        });
    };
    let startup_check = check.clone();
    ui.on_check_updates(move || { check(); });
    let weak_dismiss = ui.as_weak();
    ui.on_dismiss_update(move || { if let Some(ui) = weak_dismiss.upgrade() { ui.set_show_update_popup(false); } });
    let weak_download = ui.as_weak();
    let app_for_download = platform_app.clone();
    ui.on_download_update(move || {
        if let Some(ui) = weak_download.upgrade() {
            let url = ui.get_download_url().to_string();
            #[cfg(target_os = "android")]
            if let Some(app) = app_for_download.clone() { open_external_url(app, url); }
            #[cfg(not(target_os = "android"))]
            { let _ = url; }
            ui.set_update_status("Download åbnes i Android. Når installationen er færdig, kan APK-filen slettes fra Downloads.".into());
            ui.set_show_update_popup(false);
        }
    });
    startup_check();

    let runtime_test = runtime.clone(); let weak_test = ui.as_weak();
    ui.on_test_connection(move |host, port| {
        let host = host.to_string(); let weak = weak_test.clone();
        if let Some(ui) = weak.upgrade() { ui.set_connection_status("Forbinder…".into()); }
        runtime_test.spawn(async move {
            match esphome::discover_covers(&host, port as u16).await {
                Ok(covers) => { let message = format!("Forbundet. Fandt {} cover-enheder.", covers.len()); let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = weak.upgrade() { ui.set_connection_status(message.into()); } }); }
                Err(error) => { let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = weak.upgrade() { ui.set_connection_status(format!("Afbrudt: {error}").into()); } }); }
            }
        });
    });

    ui.run().expect("Slint event loop failed");
}

fn app_version() -> String { option_env!("VELUX_APP_VERSION").unwrap_or(env!("CARGO_PKG_VERSION")).to_string() }

#[derive(Debug)]
struct ReleaseInfo { version: String, notes: String, apk_url: String }

async fn check_latest_release(current: &str) -> Result<Option<ReleaseInfo>, String> {
    let client = reqwest::Client::builder().user_agent("Velux-Control-Android").timeout(std::time::Duration::from_secs(12)).build()
        .map_err(|e| format!("Kunne ikke starte opdateringstjek: {e}"))?;
    let response = client.get("https://api.github.com/repos/0304mattidk-source/Velux-Control/releases/latest").send().await
        .map_err(|e| format!("Opdateringstjek fejlede: {e}"))?;
    if !response.status().is_success() { return Err(format!("GitHub svarede med HTTP {}", response.status())); }
    let release: serde_json::Value = response.json().await.map_err(|e| format!("Kunne ikke læse versionsinfo: {e}"))?;
    let latest = release.get("tag_name").and_then(|v| v.as_str()).unwrap_or("").to_string();
    if latest.is_empty() { return Err("Ingen udgivelse fundet.".into()); }
    if latest == current { return Ok(None); }
    let notes = release.get("body").and_then(|v| v.as_str()).unwrap_or("Ingen ændringslog er tilgængelig.").to_string();
    let assets = release.get("assets").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let apk_url = assets.iter().find(|a| a.get("name").and_then(|v| v.as_str()) == Some("Velux-Control.apk"))
        .and_then(|a| a.get("browser_download_url")).and_then(|v| v.as_str())
        .unwrap_or("https://github.com/0304mattidk-source/Velux-Control/releases/latest").to_string();
    Ok(Some(ReleaseInfo { version: latest, notes, apk_url }))
}

#[cfg(target_os = "android")]
fn open_external_url(app: slint::android::AndroidApp, url: String) {
    app.run_on_java_main_thread(Box::new(move || {
        let vm = unsafe { jni::JavaVM::from_raw(app.vm_as_ptr() as _) };
        let _ = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
            let raw = app.activity_as_ptr() as jni::sys::jobject;
            let activity = unsafe { env.new_local_ref(jni::objects::JObject::from_raw(raw))? };
            let action = env.new_string("android.intent.action.VIEW")?;
            let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[jni::objects::JValue::Object(&action)])?;
            let url_string = env.new_string(url)?;
            let uri = env.call_static_method("android/net/Uri", "parse", "(Ljava/lang/String;)Landroid/net/Uri;", &[jni::objects::JValue::Object(&url_string)])?.l()?;
            env.call_method(&intent, "setData", "(Landroid/net/Uri;)Landroid/content/Intent;", &[jni::objects::JValue::Object(&uri)])?;
            env.call_method(&activity, "startActivity", "(Landroid/content/Intent;)V", &[jni::objects::JValue::Object(&intent)])?;
            Ok(())
        });
    }));
}

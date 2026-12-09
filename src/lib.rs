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
    let shortcut_action = read_android_shortcut_action(&app);
    slint::android::init(app.clone()).expect("Could not initialize Android backend");
    run_app(Some(app), shortcut_action);
}
#[cfg(not(target_os = "android"))]
pub fn run_preview() { run_app(None, None); }

#[cfg(target_os = "android")]
fn read_android_shortcut_action(app: &slint::android::AndroidApp) -> Option<esphome::CoverAction> {
    use jni::objects::{JObject, JString};
    use jni::JavaVM;

    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) }.ok()?;
    let mut env = vm.attach_current_thread().ok()?;
    let activity = unsafe { JObject::from_raw(app.activity_as_ptr() as jni::sys::jobject) };
    let intent = env.call_method(&activity, "getIntent", "()Landroid/content/Intent;", &[]).ok()?.l().ok()?;
    let action = env.call_method(&intent, "getAction", "()Ljava/lang/String;", &[]).ok()?.l().ok()?;
    if action.is_null() { return None; }
    let action: JString = action.into();
    let action: String = env.get_string(&action).ok()?.into();
    match action.as_str() {
        "dk.veluxcontrol.action.OPEN_ALL" => Some(esphome::CoverAction::Open),
        "dk.veluxcontrol.action.STOP_ALL" => Some(esphome::CoverAction::Stop),
        "dk.veluxcontrol.action.CLOSE_ALL" => Some(esphome::CoverAction::Close),
        _ => None,
    }
}

fn refresh_ui(ui: &MainWindow, store: &store::AppStore) {
    let selected_members = store.draft_group_members();
    let blinds = store.blinds().into_iter().map(|b| {
        let selected = selected_members.iter().any(|member| member == &b.name);
        BlindItem {
            name: b.name.into(), host: b.host.into(), position: b.position as i32, icon: b.icon.into(),
            group_name: b.group.unwrap_or_default().into(),
            linked: b.cover_key.is_some(),
            selected,
        }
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

fn run_app(platform_app: Option<PlatformApp>, initial_shortcut_action: Option<esphome::CoverAction>) {
    let ui = MainWindow::new().expect("Could not create main window");
    let store = store::AppStore::load_default();
    refresh_ui(&ui, &store);
    let runtime = Arc::new(tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("Could not create Tokio runtime"));

    // Android launcher / routine shortcuts run the selected action on every
    // configured cover after the app has restored its local device list.
    if let Some(action) = initial_shortcut_action {
        let blinds = store.blinds();
        let store_task = store.clone();
        let weak_task = ui.as_weak();
        runtime.spawn(async move {
            let mut messages = Vec::new();
            for blind in blinds {
                if let Some(key) = blind.cover_key {
                    match esphome::control_cover(&blind.host, blind.port, key, action).await {
                        Ok(Some(position)) => {
                            store_task.set_cached_position(&blind.name, position);
                            messages.push(format!("{}: {}%", blind.name, position));
                        }
                        Ok(None) => messages.push(format!("{}: kommando sendt; status afventes", blind.name)),
                        Err(error) => messages.push(format!("{}: {}", blind.name, error)),
                    }
                }
            }
            let message = if messages.is_empty() {
                "Ingen tilknyttede gardiner at styre.".to_string()
            } else {
                messages.join(" · ")
            };
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak_task.upgrade() {
                    ui.set_connection_status(message.into());
                    refresh_ui(&ui, &store_task);
                }
            });
        });
    }

    let slider_generation = Arc::new(AtomicU64::new(0));
    let store_position = store.clone();
    let runtime_position = runtime.clone();
    let weak_position = ui.as_weak();
    let generation_position = slider_generation.clone();
    ui.on_set_position(move |name, percent| {
        let position = percent.clamp(0, 100) as u8;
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
                    let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = weak.upgrade() { ui.set_connection_error(false); ui.set_connection_status(message.into()); refresh_ui(&ui, &store); } });
                }
                Err(error) => { let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = weak.upgrade() { ui.set_connection_busy(false); ui.set_connection_error(true); ui.set_connection_status(error.into()); } }); }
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

    let group_store = store.clone();
    let group_runtime = runtime.clone();
    let group_weak = ui.as_weak();
    ui.on_control_group(move |group_name, action_code| {
        let group = match group_store.group(group_name.as_str()) {
            Some(group) => group,
            None => {
                if let Some(ui) = group_weak.upgrade() { ui.set_connection_status("Gruppen blev ikke fundet.".into()); }
                return;
            }
        };
        let action = match action_code {
            0 => esphome::CoverAction::Open,
            1 => esphome::CoverAction::Stop,
            _ => esphome::CoverAction::Close,
        };
        let label = match action_code { 0 => "Åbner", 1 => "Stopper", _ => "Lukker" };
        let mut members = group.members.iter().filter_map(|name| group_store.blind(name)).collect::<Vec<_>>();
        let store_task = group_store.clone();
        let weak_task = group_weak.clone();
        let group_label = group.name.clone();
        group_runtime.spawn(async move {
            let mut success = 0usize;
            let mut errors = Vec::new();
            for blind in members.drain(..) {
                let key = match blind.cover_key {
                    Some(key) => key,
                    None => { errors.push(format!("{} mangler ESPHome-cover", blind.name)); continue; }
                };
                match esphome::control_cover(&blind.host, blind.port, key, action).await {
                    Ok(Some(position)) => { store_task.set_cached_position(&blind.name, position); success += 1; }
                    Ok(None) => { success += 1; }
                    Err(error) => errors.push(format!("{}: {}", blind.name, error)),
                }
            }
            let message = if errors.is_empty() {
                format!("{label} gruppen '{group_label}' ({success} gardiner).")
            } else {
                format!("{label} '{group_label}': {success} sendt; {}", errors.join(" · "))
            };
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak_task.upgrade() {
                    ui.set_connection_status(message.into());
                    refresh_ui(&ui, &store_task);
                }
            });
        });
    });

    let icon_store = store.clone();
    let icon_weak = ui.as_weak();
    ui.on_set_blind_icon(move |name, icon| {
        let result = icon_store.set_blind_icon(name.as_str(), icon.as_str());
        if let Some(ui) = icon_weak.upgrade() {
            ui.set_connection_status(result.err().unwrap_or_else(|| format!("Ikonet for '{name}' er ændret.")).into());
            refresh_ui(&ui, &icon_store);
        }
    });

    let s = store.clone(); let w = ui.as_weak();
    ui.on_add_blind(move |name, host, port| { s.add_blind(name.as_str(), host.as_str(), port as u16); if let Some(ui) = w.upgrade() { refresh_ui(&ui, &s); } });
    let s = store.clone(); let w = ui.as_weak();
    ui.on_delete_blind(move |name| { s.delete_blind(name.as_str()); if let Some(ui) = w.upgrade() { refresh_ui(&ui, &s); } });
    let s = store.clone(); let w = ui.as_weak();
    ui.on_create_group(move |name| {
        let result = s.create_group_from_draft(name.as_str());
        if let Some(ui) = w.upgrade() {
            match result {
                Ok(()) => {
                    ui.set_group_action_success(true);
                    ui.set_group_action_status("Gruppen er oprettet med de valgte gardiner.".into());
                }
                Err(error) => {
                    ui.set_group_action_success(false);
                    ui.set_group_action_status(error.into());
                }
            }
            refresh_ui(&ui, &s);
        }
    });
    let s = store.clone(); let w = ui.as_weak();
    ui.on_begin_group_draft(move || {
        s.begin_group_draft();
        if let Some(ui) = w.upgrade() {
            ui.set_group_action_success(false);
            ui.set_group_action_status("Vælg de gardiner, der skal med i gruppen.".into());
            refresh_ui(&ui, &s);
        }
    });
    let s = store.clone(); let w = ui.as_weak();
    ui.on_toggle_draft_group_member(move |blind| {
        let result = s.toggle_draft_group_member(blind.as_str());
        if let Some(ui) = w.upgrade() {
            match result {
                Ok(()) => {
                    ui.set_group_action_success(true);
                    ui.set_group_action_status("Valget er opdateret.".into());
                }
                Err(error) => {
                    ui.set_group_action_success(false);
                    ui.set_group_action_status(error.into());
                }
            }
            refresh_ui(&ui, &s);
        }
    });
    let s = store.clone();
    ui.on_cancel_group_draft(move || { s.cancel_group_draft(); });
    let s = store.clone(); let w = ui.as_weak();
    ui.on_add_group_member(move |blind, group| {
        let result = s.add_to_group(blind.as_str(), group.as_str());
        if let Some(ui) = w.upgrade() {
            match result {
                Ok(()) => {
                    ui.set_group_action_success(true);
                    ui.set_group_action_status(format!("'{blind}' er tilføjet til gruppen.").into());
                }
                Err(error) => {
                    ui.set_group_action_success(false);
                    ui.set_group_action_status(error.into());
                }
            }
            refresh_ui(&ui, &s);
        }
    });
    let s = store.clone(); let w = ui.as_weak();
    ui.on_delete_group(move |name| { s.delete_group(name.as_str()); if let Some(ui) = w.upgrade() { refresh_ui(&ui, &s); } });
    let s = store.clone(); let w = ui.as_weak();
    ui.on_move_blind(move |name, direction| { s.move_blind(name.as_str(), direction); if let Some(ui) = w.upgrade() { refresh_ui(&ui, &s); } });
    let s = store.clone(); let w = ui.as_weak();
    ui.on_move_group(move |name, direction| { s.move_group(name.as_str(), direction); if let Some(ui) = w.upgrade() { refresh_ui(&ui, &s); } });

    let runtime_discovery = runtime.clone(); let weak_discovery = ui.as_weak(); let store_discovery = store.clone();
    ui.on_discover_covers(move |host, port| {
        let host = host.to_string(); let weak = weak_discovery.clone(); let store = store_discovery.clone();
        if let Some(ui) = weak.upgrade() { ui.set_connection_error(false); ui.set_connection_busy(true); ui.set_connection_status("Søger efter ESPHome-cover-enheder…".into()); }
        runtime_discovery.spawn(async move {
            match esphome::discover_covers(&host, port as u16).await {
                Ok(covers) => {
                    let count = covers.len();
                    let items = covers.iter().map(|c| CoverItem {
                        name: c.name.clone().into(), object_id: c.object_id.clone().into(), key: c.key as i32,
                        supports_position: c.supports_position, supports_stop: c.supports_stop,
                    }).collect::<Vec<_>>();
                    for cover in &covers {
                        store.upsert_cover(&cover.name, &host, port as u16, cover.key, &cover.object_id);
                    }
                    let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = weak.upgrade() {
                        ui.set_discovered_covers(Rc::new(slint::VecModel::from(items)).into());
                        ui.set_connection_busy(false); ui.set_connection_error(false); ui.set_connection_status(format!("Fandt og tilføjede {count} cover-enheder. Du kan ændre navn under Gardiner.").into());
                        refresh_ui(&ui, &store);
                    } });
                }
                Err(error) => { let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = weak.upgrade() { ui.set_connection_error(true); ui.set_connection_status(error.into()); } }); }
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

    let s = store.clone(); let w = ui.as_weak();
    ui.on_remove_group_member(move |blind, group| {
        s.remove_from_group(blind.as_str(), group.as_str());
        if let Some(ui) = w.upgrade() {
            ui.set_group_action_success(true);
            ui.set_group_action_status(format!("'{blind}' er fjernet fra gruppen.").into());
            refresh_ui(&ui, &s);
        }
    });
    let s = store.clone(); let w = ui.as_weak();
    ui.on_rename_blind(move |old_name, new_name| {
        let result = s.rename_blind(old_name.as_str(), new_name.as_str());
        if let Some(ui) = w.upgrade() {
            ui.set_connection_status(result.err().unwrap_or_else(|| "Gardinnets navn er ændret.".into()).into());
            refresh_ui(&ui, &s);
        }
    });
    let s = store.clone(); let w = ui.as_weak();
    ui.on_rename_group(move |old_name, new_name| {
        let result = s.rename_group(old_name.as_str(), new_name.as_str());
        if let Some(ui) = w.upgrade() {
            match result {
                Ok(()) => {
                    ui.set_group_action_success(true);
                    ui.set_group_action_status("Gruppens navn er ændret.".into());
                }
                Err(error) => {
                    ui.set_group_action_success(false);
                    ui.set_group_action_status(error.into());
                }
            }
            refresh_ui(&ui, &s);
        }
    });

    let runtime_updates = runtime.clone(); let weak_updates = ui.as_weak();
    let version = app_version();
    ui.set_app_version(format!("Installeret version: {version}").into());
    let check = move || {
        let weak = weak_updates.clone();
        let version = version.clone();
        if let Some(ui) = weak.upgrade() {
            ui.set_update_checking(true);
            ui.set_update_status("Søger efter opdateringer…".into());
        }
        runtime_updates.spawn(async move {
            let result = check_latest_release(&version).await;
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    ui.set_update_checking(false);
                    match result {
                        Ok(Some(release)) => {
                            ui.set_update_status(format!("Ny version fundet: {}", release.version).into());
                            ui.set_latest_version(release.version.into());
                            ui.set_release_notes(release.notes.into());
                            ui.set_download_url(release.apk_url.into());
                            ui.set_update_download_started(false);
                            ui.set_update_installing(false);
                            ui.set_show_update_popup(true);
                        }
                        Ok(None) => {
                            ui.set_update_status(format!("Du har den nyeste version ({version}).").into());
                        }
                        Err(error) => {
                            ui.set_update_status(format!("Kunne ikke søge efter opdateringer: {error}").into());
                        }
                    }
                }
            });
        });
    };
    let startup_check = check.clone();
    ui.on_check_updates(move || { check(); });
    let weak_dismiss = ui.as_weak();
    ui.on_dismiss_update(move || { if let Some(ui) = weak_dismiss.upgrade() { ui.set_show_update_popup(false); } });
    #[cfg(target_os = "android")]
    {
        let android_app = platform_app.clone();
        let weak_download = ui.as_weak();
        ui.on_download_update(move || {
            let weak = weak_download.clone();
            let url = match weak.upgrade() {
                Some(ui) => {
                    let url = ui.get_download_url().to_string();
                    if url.trim().is_empty() {
                        ui.set_update_status("Der er ikke noget APK-downloadlink i udgivelsen.".into());
                        return;
                    }
                    ui.set_update_installing(true);
                    ui.set_show_advanced(false);
                    ui.set_update_progress(0);
                    ui.set_update_phase("Starter Android-download…".into());
                    ui.set_update_log("Sender APK'en til Androids Download Manager…".into());
                    url
                }
                None => return,
            };

            let Some(app) = android_app.clone() else {
                if let Some(ui) = weak.upgrade() {
                    ui.set_update_installing(false);
                    ui.set_update_status("Android Download Manager er ikke tilgængelig.".into());
                }
                return;
            };

            let app_for_java = app.clone();
            app.run_on_java_main_thread(Box::new(move || {
                let result = enqueue_android_apk_download(&app_for_java, &url);
                let weak_done = weak.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak_done.upgrade() {
                        ui.set_update_installing(false);
                        match result {
                            Ok(()) => {
                                ui.set_update_download_started(true);
                                ui.set_update_phase("Download startet".into());
                                ui.set_update_log("APK'en hentes nu af Android i baggrunden. Når Download Manager viser, at den er færdig, kan du trykke på notifikationen for at installere.".into());
                                ui.set_update_status("APK-download startet. Android giver besked, når filen er klar til installation.".into());
                            }
                            Err(error) => {
                                ui.set_update_download_started(false);
                                ui.set_update_phase("Download kunne ikke startes".into());
                                ui.set_update_log(error.clone().into());
                                ui.set_update_status(error.into());
                            }
                        }
                    }
                });
            }));
        });
    }

    #[cfg(not(target_os = "android"))]
    {
        let runtime_download = runtime.clone();
        let weak_download = ui.as_weak();
        ui.on_download_update(move || {
            let weak = weak_download.clone();
            let url = match weak.upgrade() {
                Some(ui) => {
                    let url = ui.get_download_url().to_string();
                    ui.set_update_installing(true);
                    ui.set_show_advanced(false);
                    ui.set_update_progress(0);
                    ui.set_update_phase("Forbereder download…".into());
                    ui.set_update_log("Starter opdateringsdownload…".into());
                    url
                }
                None => return,
            };
            runtime_download.spawn(async move {
                use std::io::Write;
                let result: Result<(u64, std::path::PathBuf), String> = async {
                    let client = reqwest::Client::builder()
                        .user_agent("Velux-Control-Android")
                        .timeout(std::time::Duration::from_secs(90))
                        .build()
                        .map_err(|e| format!("Kunne ikke starte download: {e}"))?;
                    let mut response = client.get(&url).send().await
                        .map_err(|e| format!("Download fejlede: {e}"))?;
                    if !response.status().is_success() {
                        return Err(format!("Downloadserver svarede HTTP {}", response.status()));
                    }
                    let total = response.content_length().unwrap_or(0);
                    let path = std::env::temp_dir().join("Velux-Control-update.apk");
                    let mut file = std::fs::File::create(&path)
                        .map_err(|e| format!("Kunne ikke oprette APK-fil: {e}"))?;
                    let mut received = 0u64;
                    let mut last_percent = 0i32;
                    while let Some(chunk) = response.chunk().await
                        .map_err(|e| format!("Download afbrudt: {e}"))? {
                        file.write_all(&chunk)
                            .map_err(|e| format!("Kunne ikke gemme APK: {e}"))?;
                        received += chunk.len() as u64;
                        if total > 0 {
                            let percent = ((received.saturating_mul(100) / total).min(100)) as i32;
                            if percent != last_percent {
                                last_percent = percent;
                                let weak_ui = weak.clone();
                                let _ = slint::invoke_from_event_loop(move || if let Some(ui) = weak_ui.upgrade() {
                                    ui.set_update_progress(percent);
                                    ui.set_update_phase("Downloader opdatering…".into());
                                    ui.set_update_log(format!("Downloading… {}%", percent).into());
                                });
                            }
                        }
                    }
                    file.sync_all()
                        .map_err(|e| format!("Kunne ikke færdiggøre APK-filen: {e}"))?;
                    if received == 0 { return Err("Downloadet var tomt.".into()); }
                    Ok((received, path))
                }.await;

                let weak_ui = weak.clone();
                let _ = slint::invoke_from_event_loop(move || if let Some(ui) = weak_ui.upgrade() {
                    ui.set_update_installing(false);
                    match result {
                        Ok((bytes, path)) => {
                            ui.set_update_progress(100);
                            ui.set_update_phase("Download færdig".into());
                            ui.set_update_log(format!("Download færdig. {} bytes gemt i {}.", bytes, path.display()).into());
                            ui.set_update_status("APK hentet. Installationen skal startes manuelt.".into());
                        }
                        Err(error) => {
                            ui.set_update_phase("Download fejlede".into());
                            ui.set_update_log(error.clone().into());
                            ui.set_update_status(error.into());
                        }
                    }
                });
            });
        });
    }
    startup_check();

    let runtime_test = runtime.clone(); let weak_test = ui.as_weak();
    ui.on_test_connection(move |host, port| {
        let host = host.to_string(); let weak = weak_test.clone();
        if let Some(ui) = weak.upgrade() { ui.set_connection_error(false); ui.set_connection_busy(true); ui.set_connection_status("Forbinder…".into()); }
        runtime_test.spawn(async move {
            match esphome::discover_covers(&host, port as u16).await {
                Ok(covers) => { let message = format!("Forbundet. Fandt {} cover-enheder.", covers.len()); let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = weak.upgrade() { ui.set_connection_busy(false); ui.set_connection_error(false); ui.set_connection_status(message.into()); } }); }
                Err(error) => { let _ = slint::invoke_from_event_loop(move || { if let Some(ui) = weak.upgrade() { ui.set_connection_busy(false); ui.set_connection_error(true); ui.set_connection_status(format!("Afbrudt: {error}").into()); } }); }
            }
        });
    });

    ui.run().expect("Slint event loop failed");
}

#[cfg(target_os = "android")]
fn enqueue_android_apk_download(
    app: &slint::android::AndroidApp,
    url: &str,
) -> Result<(), String> {
    use jni::objects::{JObject, JValue};
    use jni::JavaVM;

    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) }
        .map_err(|error| format!("Kunne ikke tilgå Android JVM: {error}"))?;
    let mut env = vm.attach_current_thread()
        .map_err(|error| format!("Kunne ikke tilknytte Android JVM: {error}"))?;

    let result = (|| -> jni::errors::Result<()> {
        // AndroidApp owns this global reference for the lifetime of the app.
        let activity = unsafe { JObject::from_raw(app.activity_as_ptr() as jni::sys::jobject) };

        let url_string = env.new_string(url)?;
        let url_object = JObject::from(url_string);
        let uri = env
            .call_static_method(
                "android/net/Uri",
                "parse",
                "(Ljava/lang/String;)Landroid/net/Uri;",
                &[JValue::Object(&url_object)],
            )?
            .l()?;

        let request = env.new_object(
            "android/app/DownloadManager$Request",
            "(Landroid/net/Uri;)V",
            &[JValue::Object(&uri)],
        )?;

        let title = JObject::from(env.new_string("Velux Control-opdatering")?);
        env.call_method(
            &request,
            "setTitle",
            "(Ljava/lang/CharSequence;)Landroid/app/DownloadManager$Request;",
            &[JValue::Object(&title)],
        )?;

        let description = JObject::from(env.new_string("Henter den nyeste Velux Control APK")?);
        env.call_method(
            &request,
            "setDescription",
            "(Ljava/lang/CharSequence;)Landroid/app/DownloadManager$Request;",
            &[JValue::Object(&description)],
        )?;

        let mime = JObject::from(env.new_string("application/vnd.android.package-archive")?);
        env.call_method(
            &request,
            "setMimeType",
            "(Ljava/lang/String;)Landroid/app/DownloadManager$Request;",
            &[JValue::Object(&mime)],
        )?;

        let downloads = JObject::from(env.new_string("Download")?);
        let filename = JObject::from(env.new_string("Velux-Control-update.apk")?);
        env.call_method(
            &request,
            "setDestinationInExternalPublicDir",
            "(Ljava/lang/String;Ljava/lang/String;)Landroid/app/DownloadManager$Request;",
            &[JValue::Object(&downloads), JValue::Object(&filename)],
        )?;

        // VISIBILITY_VISIBLE_NOTIFY_COMPLETED
        env.call_method(
            &request,
            "setNotificationVisibility",
            "(I)Landroid/app/DownloadManager$Request;",
            &[JValue::Int(1)],
        )?;

        let service = JObject::from(env.new_string("download")?);
        let manager = env
            .call_method(
                &activity,
                "getSystemService",
                "(Ljava/lang/String;)Ljava/lang/Object;",
                &[JValue::Object(&service)],
            )?
            .l()?;

        env.call_method(
            &manager,
            "enqueue",
            "(Landroid/app/DownloadManager$Request;)J",
            &[JValue::Object(&request)],
        )?;
        Ok(())
    })();

    result.map_err(|error| format!("Android kunne ikke starte APK-download: {error}"))?;
    Ok(())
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


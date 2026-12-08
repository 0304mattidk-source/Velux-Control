mod model;
mod store;
mod esphome;

slint::include_modules!();

use std::sync::Arc;
use tokio::runtime::Runtime;

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: slint::android::AndroidApp) {
    slint::android::init(app).expect("Could not initialize Android backend");
    run_app();
}

#[cfg(not(target_os = "android"))]
pub fn run_preview() {
    run_app();
}

fn run_app() {
    let ui = MainWindow::new().expect("Could not create main window");
    let store = store::AppStore::load_default();

    let initial = store.blinds();
    if initial.is_empty() {
        store.add_blind("Stue – MK08", "192.168.0.16", 6053);
        store.add_blind("Soveværelse – MK08", "192.168.0.16", 6053);
    }

    let blinds = store.blinds();
    ui.set_blind_one_name(blinds.get(0).map(|b| b.name.clone()).unwrap_or_default().into());
    ui.set_blind_two_name(blinds.get(1).map(|b| b.name.clone()).unwrap_or_default().into());
    ui.set_blind_one_position(blinds.get(0).map(|b| b.position).unwrap_or(0) as i32);
    ui.set_blind_two_position(blinds.get(1).map(|b| b.position).unwrap_or(0) as i32);

    let runtime = Arc::new(
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("Could not create Tokio runtime")
    );

    let store_for_position = store.clone();
    ui.on_set_position(move |name, percent| {
        store_for_position.set_cached_position(name.as_str(), percent.clamp(0, 100) as u8);
        eprintln!("SET POSITION requested: {name} -> {percent}% (command wiring next)");
    });

    let store_for_open = store.clone();
    ui.on_open_blind(move |name| {
        store_for_open.mark_last_action(name.as_str(), "Åbn");
        eprintln!("OPEN requested for {name} (command wiring next)");
    });

    let store_for_close = store.clone();
    ui.on_close_blind(move |name| {
        store_for_close.mark_last_action(name.as_str(), "Luk");
        eprintln!("CLOSE requested for {name} (command wiring next)");
    });

    let store_for_stop = store.clone();
    ui.on_stop_blind(move |name| {
        store_for_stop.mark_last_action(name.as_str(), "Stop");
        eprintln!("STOP requested for {name} (command wiring next)");
    });

    let store_for_add = store.clone();
    ui.on_add_blind(move |name, host, port| {
        store_for_add.add_blind(name.as_str(), host.as_str(), port as u16);
    });

    let store_for_delete = store.clone();
    ui.on_delete_blind(move |name| {
        store_for_delete.delete_blind(name.as_str());
    });

    let store_for_group = store.clone();
    ui.on_create_group(move |name| {
        store_for_group.add_group(name.as_str());
    });

    let store_for_move = store.clone();
    ui.on_move_blind(move |name, direction| {
        store_for_move.move_blind(name.as_str(), direction);
    });

    let runtime_for_updates = runtime.clone();
    let weak_for_updates = ui.as_weak();
    let current_version = app_version();
    ui.set_app_version(format!("Installeret version: {current_version}").into());
    let check_updates = move || {
        let weak = weak_for_updates.clone();
        let version = current_version.clone();
        runtime_for_updates.spawn(async move {
            let status = check_latest_release(&version).await;
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() { ui.set_update_status(status.into()); }
            });
        });
    };
    let check_updates_startup = check_updates.clone();
    ui.on_check_updates(move || { check_updates(); });
    check_updates_startup();

    let runtime_for_connect = runtime.clone();
    let weak_ui = ui.as_weak();
    ui.on_test_connection(move |host, port| {
        let host_string = host.to_string();
        let port_number = port as u16;
        if let Some(ui) = weak_ui.upgrade() {
            ui.set_connection_status("Forbinder…".into());
        }

        let weak_ui_connected = weak_ui.clone();
        let weak_ui_disconnected = weak_ui.clone();
        let display_host = host_string.clone();
        runtime_for_connect.spawn(async move {
            let result = esphome::connect_and_monitor(
                &host_string,
                port_number,
                move || {
                    let display_host = display_host.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = weak_ui_connected.upgrade() {
                            ui.set_connection_status(
                                format!("Forbundet til {display_host}:{port_number}").into()
                            );
                        }
                    });
                },
            ).await;

            if let Err(error) = result {
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak_ui_disconnected.upgrade() {
                        ui.set_connection_status(format!("Afbrudt: {error}").into());
                    }
                });
            }
        });
    });

    ui.run().expect("Slint event loop failed");
}

fn app_version() -> String {
    option_env!("VELUX_APP_VERSION").unwrap_or(env!("CARGO_PKG_VERSION")).to_string()
}

async fn check_latest_release(current: &str) -> String {
    let client = match reqwest::Client::builder()
        .user_agent("Velux-Control-Android")
        .timeout(std::time::Duration::from_secs(12))
        .build() {
        Ok(client) => client,
        Err(error) => return format!("Kunne ikke starte opdateringstjek: {error}"),
    };
    let response = match client.get("https://api.github.com/repos/0304mattidk-source/Velux-Control/releases/latest").send().await {
        Ok(response) => response,
        Err(error) => return format!("Opdateringstjek fejlede: {error}"),
    };
    if !response.status().is_success() {
        return format!("GitHub svarede med HTTP {}", response.status());
    }
    let release: serde_json::Value = match response.json().await {
        Ok(value) => value,
        Err(error) => return format!("Kunne ikke læse versionsinfo: {error}"),
    };
    let latest = release.get("tag_name").and_then(|v| v.as_str()).unwrap_or("");
    let url = release.get("html_url").and_then(|v| v.as_str()).unwrap_or("https://github.com/0304mattidk-source/Velux-Control/releases");
    if latest.is_empty() { return "Ingen udgivelse fundet.".into(); }
    if latest == current {
        format!("Du har den nyeste version ({latest}).")
    } else {
        format!("Ny version fundet: {latest}. Se og hent den her: {url}")
    }
}

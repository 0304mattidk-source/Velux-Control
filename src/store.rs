use crate::model::{AppConfig, Blind, BlindGroup};
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct AppStore { config: Arc<Mutex<AppConfig>>, path: Arc<PathBuf> }

impl AppStore {
    pub fn load_default() -> Self {
        let home = std::env::var("HOME").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
        let path = home.join(".velux-control-config.json");
        let config = fs::read_to_string(&path).ok()
            .and_then(|s| serde_json::from_str::<AppConfig>(&s).ok()).unwrap_or_default();
        Self { config: Arc::new(Mutex::new(config)), path: Arc::new(path) }
    }
    fn save_locked(&self, cfg: &AppConfig) {
        if let Some(parent) = self.path.parent() { let _ = fs::create_dir_all(parent); }
        if let Ok(json) = serde_json::to_string_pretty(cfg) { let _ = fs::write(self.path.as_ref(), json); }
    }
    pub fn blinds(&self) -> Vec<Blind> { self.config.lock().map(|c| c.blinds.clone()).unwrap_or_default() }
    pub fn groups(&self) -> Vec<BlindGroup> { self.config.lock().map(|c| c.groups.clone()).unwrap_or_default() }
    pub fn blind(&self, name: &str) -> Option<Blind> { self.config.lock().ok()?.blinds.iter().find(|b| b.name == name).cloned() }
    pub fn add_blind(&self, name: &str, host: &str, port: u16) {
        let name = name.trim();
        if name.is_empty() || host.trim().is_empty() { return; }
        if let Ok(mut cfg) = self.config.lock() {
            if cfg.blinds.iter().any(|b| b.name == name) { return; }
            cfg.blinds.push(Blind { name: name.into(), host: host.into(), port, position: 0,
                last_action: "Ikke tilsluttet".into(), group: None, cover_key: None, cover_object_id: None });
            let copy = cfg.clone(); self.save_locked(&copy);
        }
    }
    pub fn delete_blind(&self, name: &str) {
        if let Ok(mut cfg) = self.config.lock() {
            cfg.blinds.retain(|b| b.name != name);
            for group in &mut cfg.groups { group.members.retain(|m| m != name); }
            let copy = cfg.clone(); self.save_locked(&copy);
        }
    }
    pub fn upsert_cover(&self, name: &str, host: &str, port: u16, key: u32, object_id: &str) {
        if let Ok(mut cfg) = self.config.lock() {
            if let Some(b) = cfg.blinds.iter_mut().find(|b| b.cover_object_id.as_deref() == Some(object_id)) {
                b.host = host.into(); b.port = port; b.cover_key = Some(key);
            } else {
                let mut candidate = name.trim().to_string();
                if candidate.is_empty() { candidate = object_id.to_string(); }
                let base = candidate.clone();
                let mut suffix = 2;
                while cfg.blinds.iter().any(|b| b.name == candidate) {
                    candidate = format!("{base} {suffix}"); suffix += 1;
                }
                cfg.blinds.push(Blind { name: candidate, host: host.into(), port, position: 0,
                    last_action: "Fundet på ESP32".into(), group: None,
                    cover_key: Some(key), cover_object_id: Some(object_id.into()) });
            }
            let copy = cfg.clone(); self.save_locked(&copy);
        }
    }
    pub fn rename_blind(&self, old_name: &str, new_name: &str) -> Result<(), String> {
        let new_name = new_name.trim();
        if new_name.is_empty() { return Err("Navnet må ikke være tomt.".into()); }
        let mut cfg = self.config.lock().map_err(|_| "Kunne ikke åbne konfigurationen.".to_string())?;
        if cfg.blinds.iter().any(|b| b.name == new_name && b.name != old_name) { return Err("Et gardin med det navn findes allerede.".into()); }
        let blind = cfg.blinds.iter_mut().find(|b| b.name == old_name).ok_or("Gardinet blev ikke fundet.")?;
        blind.name = new_name.into();
        for group in &mut cfg.groups { for member in &mut group.members { if member == old_name { *member = new_name.into(); } } }
        let copy = cfg.clone(); self.save_locked(&copy); Ok(())
    }
    pub fn rename_group(&self, old_name: &str, new_name: &str) -> Result<(), String> {
        let new_name = new_name.trim();
        if new_name.is_empty() { return Err("Gruppen skal have et navn.".into()); }
        let mut cfg = self.config.lock().map_err(|_| "Kunne ikke åbne konfigurationen.".to_string())?;
        if cfg.groups.iter().any(|g| g.name == new_name && g.name != old_name) { return Err("En gruppe med det navn findes allerede.".into()); }
        let group = cfg.groups.iter_mut().find(|g| g.name == old_name).ok_or("Gruppen blev ikke fundet.")?;
        group.name = new_name.into();
        for b in &mut cfg.blinds { if b.group.as_deref() == Some(old_name) { b.group = Some(new_name.into()); } }
        let copy = cfg.clone(); self.save_locked(&copy); Ok(())
    }
    pub fn remove_from_group(&self, blind_name: &str, group_name: &str) {
        if let Ok(mut cfg) = self.config.lock() {
            if let Some(group) = cfg.groups.iter_mut().find(|g| g.name == group_name) { group.members.retain(|m| m != blind_name); }
            if let Some(b) = cfg.blinds.iter_mut().find(|b| b.name == blind_name) {
                if b.group.as_deref() == Some(group_name) { b.group = None; }
            }
            let copy = cfg.clone(); self.save_locked(&copy);
        }
    }
    pub fn bind_cover(&self, name: &str, key: u32, object_id: &str) {
        if let Ok(mut cfg) = self.config.lock() {
            if let Some(b) = cfg.blinds.iter_mut().find(|b| b.name == name) {
                b.cover_key = Some(key); b.cover_object_id = Some(object_id.into());
                b.last_action = "ESPHome-cover tilknyttet".into();
            }
            let copy = cfg.clone(); self.save_locked(&copy);
        }
    }
    pub fn set_cached_position(&self, name: &str, position: u8) {
        if let Ok(mut cfg) = self.config.lock() {
            if let Some(b) = cfg.blinds.iter_mut().find(|b| b.name == name) { b.position = position.min(100); }
            let copy = cfg.clone(); self.save_locked(&copy);
        }
    }
    pub fn mark_last_action(&self, name: &str, action: &str) {
        if let Ok(mut cfg) = self.config.lock() {
            if let Some(b) = cfg.blinds.iter_mut().find(|b| b.name == name) { b.last_action = action.into(); }
            let copy = cfg.clone(); self.save_locked(&copy);
        }
    }
    pub fn add_group(&self, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Skriv et gruppenavn først.".into());
        }
        let mut cfg = self.config.lock()
            .map_err(|_| "Kunne ikke åbne den lokale konfiguration.".to_string())?;
        if cfg.groups.iter().any(|g| g.name.eq_ignore_ascii_case(name)) {
            return Err(format!("Gruppen '{name}' findes allerede."));
        }
        cfg.groups.push(BlindGroup { name: name.into(), members: vec![] });
        let copy = cfg.clone();
        self.save_locked(&copy);
        Ok(())
    }
    pub fn delete_group(&self, name: &str) {
        if let Ok(mut cfg) = self.config.lock() {
            cfg.groups.retain(|g| g.name != name);
            for b in &mut cfg.blinds { if b.group.as_deref() == Some(name) { b.group = None; } }
            let copy = cfg.clone(); self.save_locked(&copy);
        }
    }
    pub fn add_to_group(&self, blind_name: &str, group_name: &str) -> Result<(), String> {
        let mut cfg = self.config.lock().map_err(|_| "Kunne ikke åbne lokal konfiguration".to_string())?;
        if !cfg.blinds.iter().any(|b| b.name == blind_name) { return Err(format!("Gardinet '{blind_name}' findes ikke")); }
        if !cfg.groups.iter().any(|g| g.name == group_name) {
            return Err(format!("Gruppen '{group_name}' findes ikke"));
        }
        // A blind can belong to only one group. Remove stale membership first.
        for group in &mut cfg.groups {
            group.members.retain(|member| member != blind_name);
        }
        if let Some(group) = cfg.groups.iter_mut().find(|g| g.name == group_name) {
            group.members.push(blind_name.into());
        }
        if let Some(b) = cfg.blinds.iter_mut().find(|b| b.name == blind_name) {
            b.group = Some(group_name.into());
        }
        let copy = cfg.clone(); self.save_locked(&copy); Ok(())
    }
    pub fn move_blind(&self, name: &str, direction: i32) {
        if let Ok(mut cfg) = self.config.lock() {
            if let Some(i) = cfg.blinds.iter().position(|b| b.name == name) {
                let t = (i as i32 + direction).clamp(0, cfg.blinds.len().saturating_sub(1) as i32) as usize;
                cfg.blinds.swap(i, t);
            }
            let copy = cfg.clone(); self.save_locked(&copy);
        }
    }
    pub fn move_group(&self, name: &str, direction: i32) {
        if let Ok(mut cfg) = self.config.lock() {
            if let Some(i) = cfg.groups.iter().position(|g| g.name == name) {
                let t = (i as i32 + direction).clamp(0, cfg.groups.len().saturating_sub(1) as i32) as usize;
                cfg.groups.swap(i, t);
            }
            let copy = cfg.clone(); self.save_locked(&copy);
        }
    }
}

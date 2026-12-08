use crate::model::{AppConfig, Blind, BlindGroup};
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct AppStore {
    config: Arc<Mutex<AppConfig>>,
    path: Arc<PathBuf>,
}

impl AppStore {
    pub fn load_default() -> Self {
        let path = PathBuf::from("velux-control-config.json");
        let config = fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<AppConfig>(&s).ok())
            .unwrap_or_default();
        Self { config: Arc::new(Mutex::new(config)), path: Arc::new(path) }
    }
    fn save_locked(&self, cfg: &AppConfig) {
        if let Ok(json) = serde_json::to_string_pretty(cfg) { let _ = fs::write(self.path.as_ref(), json); }
    }
    pub fn blinds(&self) -> Vec<Blind> { self.config.lock().map(|c| c.blinds.clone()).unwrap_or_default() }
    pub fn add_blind(&self, name: &str, host: &str, port: u16) {
        if let Ok(mut cfg) = self.config.lock() {
            if cfg.blinds.iter().any(|b| b.name == name) { return; }
            cfg.blinds.push(Blind { name: name.into(), host: host.into(), port, position: 0, last_action: "Ikke testet".into(), group: None });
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
    pub fn set_cached_position(&self, name: &str, position: u8) {
        if let Ok(mut cfg) = self.config.lock() {
            if let Some(b) = cfg.blinds.iter_mut().find(|b| b.name == name) { b.position = position; }
            let copy = cfg.clone(); self.save_locked(&copy);
        }
    }
    pub fn mark_last_action(&self, name: &str, action: &str) {
        if let Ok(mut cfg) = self.config.lock() {
            if let Some(b) = cfg.blinds.iter_mut().find(|b| b.name == name) { b.last_action = action.into(); }
            let copy = cfg.clone(); self.save_locked(&copy);
        }
    }
    pub fn add_group(&self, name: &str) {
        if let Ok(mut cfg) = self.config.lock() {
            if !cfg.groups.iter().any(|g| g.name == name) { cfg.groups.push(BlindGroup { name: name.into(), members: vec![] }); }
            let copy = cfg.clone(); self.save_locked(&copy);
        }
    }
    pub fn move_blind(&self, name: &str, direction: i32) {
        if let Ok(mut cfg) = self.config.lock() {
            if let Some(index) = cfg.blinds.iter().position(|b| b.name == name) {
                let target = (index as i32 + direction).clamp(0, cfg.blinds.len().saturating_sub(1) as i32) as usize;
                cfg.blinds.swap(index, target);
            }
            let copy = cfg.clone(); self.save_locked(&copy);
        }
    }
}

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Blind {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub position: u8,
    pub last_action: String,
    pub group: Option<String>,
    #[serde(default)]
    pub cover_key: Option<u32>,
    #[serde(default)]
    pub cover_object_id: Option<String>,
    #[serde(default = "default_blind_icon")]
    pub icon: String,
}
fn default_blind_icon() -> String { "▤".into() }

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BlindGroup { pub name: String, pub members: Vec<String> }
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AppConfig { pub blinds: Vec<Blind>, pub groups: Vec<BlindGroup> }

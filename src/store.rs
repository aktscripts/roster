use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

const HISTORY_LIMIT: usize = 60;
const RESUME_SECONDS: i64 = 90;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Account {
    pub id: String,
    pub user_id: u64,
    pub username: String,
    pub nickname: String,
    pub notes: String,
    pub muted: bool,
    pub history: Vec<Played>,
    pub servers: Vec<Server>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Played {
    pub game: u64,
    pub started: i64,
    pub seconds: i64,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Server {
    pub name: String,
    pub game: u64,
    pub link: String,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Game {
    pub name: String,
    pub place: u64,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Data {
    pub accounts: Vec<Account>,
    pub games: BTreeMap<u64, Game>,
    pub compact: bool,
    pub tray: bool,
    pub quiet: bool,
    pub alerts: bool,
    pub has_muted: bool,
}

impl Default for Data {
    fn default() -> Self {
        Data {
            accounts: Vec::new(),
            games: BTreeMap::new(),
            compact: false,
            tray: true,
            quiet: false,
            alerts: true,
            has_muted: false,
        }
    }
}

impl Account {
    pub fn name(&self) -> &str {
        if !self.nickname.is_empty() {
            &self.nickname
        } else if !self.username.is_empty() {
            &self.username
        } else {
            "New account"
        }
    }

    pub fn handle(&self) -> String {
        if self.username.is_empty() {
            "Not signed in".into()
        } else {
            format!("@{}", self.username)
        }
    }

    pub fn recent_games(&self) -> Vec<Played> {
        let mut games: Vec<Played> = Vec::new();
        for played in &self.history {
            if !games.iter().any(|seen| seen.game == played.game) {
                games.push(played.clone());
            }
        }
        games
    }

    pub fn add_played(&mut self, played: Played) {
        if let Some(last) = self.history.first_mut() {
            let gap = played.started - (last.started + last.seconds);
            if last.game == played.game && gap < RESUME_SECONDS {
                last.seconds = played.started + played.seconds - last.started;
                return;
            }
        }
        self.history.insert(0, played);
        self.history.truncate(HISTORY_LIMIT);
    }
}

fn file(folder: &Path) -> PathBuf {
    folder.join("roster.json")
}

pub fn load(folder: &Path) -> Data {
    let path = file(folder);
    let Ok(text) = fs::read_to_string(&path) else {
        return Data::default();
    };
    match serde_json::from_str(&text) {
        Ok(data) => data,
        Err(_) => {
            let _ = fs::rename(&path, folder.join("roster.broken.json"));
            Data::default()
        }
    }
}

pub fn save(folder: &Path, data: &Data) -> std::io::Result<()> {
    let path = file(folder);
    let temporary = folder.join("roster.tmp");
    let text = serde_json::to_string_pretty(data)?;
    fs::write(&temporary, text)?;
    fs::rename(temporary, path)
}

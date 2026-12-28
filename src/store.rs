use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

const HISTORY_LIMIT: usize = 60;
const RESUME_SECONDS: i64 = 90;
const PLAYER_LIMIT: usize = 6;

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

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Player {
    pub user_id: u64,
    pub name: String,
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
    pub players: Vec<Player>,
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
            players: Vec::new(),
            compact: false,
            tray: true,
            quiet: false,
            alerts: true,
            has_muted: false,
        }
    }
}

impl Data {
    pub fn add_player(&mut self, player: Player) {
        self.players.retain(|other| other.user_id != player.user_id);
        self.players.insert(0, player);
        self.players.truncate(PLAYER_LIMIT);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_latest_players_once_each() {
        let mut data = Data::default();
        for user_id in [1, 2, 3, 4, 5, 6, 7, 3] {
            data.add_player(Player { user_id, name: format!("p{user_id}") });
        }
        let order: Vec<u64> = data.players.iter().map(|player| player.user_id).collect();
        assert_eq!(order, [3, 7, 6, 5, 4, 2]);
    }
}

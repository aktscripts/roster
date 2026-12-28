use crate::links::{self, Link};
use crate::store::Player;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::thread;
use std::time::{Duration, SystemTime};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use ureq::{Agent, ResponseExt};

const AVATAR_AGE: Duration = Duration::from_secs(24 * 60 * 60);
const ART_AGE: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const IMAGE_LIMIT: u64 = 8 * 1024 * 1024;
const PAGE_LIMIT: u64 = 2 * 1024 * 1024;

pub enum Ask {
    UserId(String),
    Player(String),
    Avatar(u64),
    Place(u64),
    Game(u64),
    Art(u64),
    Page(String),
}

pub enum Answer {
    UserId(String, u64),
    Player(String, Option<Vec<Player>>),
    Avatar(u64),
    Place(u64, u64),
    Game { game: u64, name: String, place: u64 },
    Art(u64),
    Page(String, Option<Link>),
}

pub fn avatar_file(folder: &Path, user: u64) -> PathBuf {
    folder.join("images").join(format!("avatar-{user}.png"))
}

pub fn icon_file(folder: &Path, game: u64) -> PathBuf {
    folder.join("images").join(format!("icon-{game}.png"))
}

pub fn hero_file(folder: &Path, game: u64) -> PathBuf {
    folder.join("images").join(format!("hero-{game}.jpg"))
}

pub fn start(folder: PathBuf, send: impl Fn(Answer) + Send + 'static) -> Sender<Ask> {
    let (sender, asks) = channel();
    let _ = fs::create_dir_all(folder.join("images"));
    thread::spawn(move || {
        let agent = agent(Duration::from_secs(20));
        for ask in asks {
            if let Some(answer) = handle(&agent, &folder, ask) {
                send(answer);
            }
        }
    });
    sender
}

pub fn agent(limit: Duration) -> Agent {
    let tls = TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build();
    Agent::config_builder().timeout_global(Some(limit)).tls_config(tls).build().into()
}

fn handle(agent: &Agent, folder: &Path, ask: Ask) -> Option<Answer> {
    match ask {
        Ask::UserId(name) => {
            let body = json!({ "usernames": [name], "excludeBannedUsers": false });
            let mut reply = agent.post("https://users.roblox.com/v1/usernames/users").send_json(body).ok()?;
            let reply: Value = reply.body_mut().read_json().ok()?;
            let user = reply["data"][0]["id"].as_u64()?;
            Some(Answer::UserId(name, user))
        }
        Ask::Player(name) => {
            let found = find_player(agent, &name);
            Some(Answer::Player(name, found))
        }
        Ask::Avatar(user) => {
            let url = format!("https://thumbnails.roblox.com/v1/users/avatar-headshot?userIds={user}&size=150x150&format=Png&isCircular=false");
            let file = avatar_file(folder, user);
            picture(agent, &url, "/data/0/imageUrl", &file, AVATAR_AGE)?;
            Some(Answer::Avatar(user))
        }
        Ask::Place(place) => {
            let reply = get(agent, &format!("https://apis.roblox.com/universes/v1/places/{place}/universe"))?;
            Some(Answer::Place(place, reply["universeId"].as_u64()?))
        }
        Ask::Game(game) => {
            let reply = get(agent, &format!("https://games.roblox.com/v1/games?universeIds={game}"))?;
            let found = &reply["data"][0];
            Some(Answer::Game {
                game,
                name: clean_name(found["name"].as_str()?),
                place: found["rootPlaceId"].as_u64()?,
            })
        }
        Ask::Art(game) => {
            let icon = format!("https://thumbnails.roblox.com/v1/games/icons?universeIds={game}&size=256x256&format=Png&isCircular=false");
            let hero = format!("https://thumbnails.roblox.com/v1/games/multiget/thumbnails?universeIds={game}&countPerUniverse=1&defaults=true&size=768x432&format=Jpeg&isCircular=false");
            let icon = picture(agent, &icon, "/data/0/imageUrl", &icon_file(folder, game), ART_AGE);
            let hero = picture(agent, &hero, "/data/0/thumbnails/0/imageUrl", &hero_file(folder, game), ART_AGE);
            icon.or(hero).map(|_| Answer::Art(game))
        }
        Ask::Page(url) => {
            let link = open_page(agent, &url);
            Some(Answer::Page(url, link))
        }
    }
}

fn find_player(agent: &Agent, name: &str) -> Option<Vec<Player>> {
    let body = json!({ "usernames": [name], "excludeBannedUsers": true });
    let mut reply = agent.post("https://users.roblox.com/v1/usernames/users").send_json(body).ok()?;
    let reply: Value = reply.body_mut().read_json().ok()?;
    let read = |user: &Value| {
        Some(Player {
            user_id: user["id"].as_u64()?,
            name: user["name"].as_str()?.to_string(),
        })
    };
    Some(reply["data"].as_array()?.iter().filter_map(read).collect())
}

fn open_page(agent: &Agent, url: &str) -> Option<Link> {
    let mut reply = agent.get(url).config().https_only(true).build().call().ok()?;
    if let Some(link) = links::parse(&reply.get_uri().to_string()) {
        return Some(link);
    }
    let page = reply.body_mut().with_config().limit(PAGE_LIMIT).read_to_vec().ok()?;
    links::read_page(&String::from_utf8_lossy(&page))
}

pub fn get(agent: &Agent, url: &str) -> Option<Value> {
    agent.get(url).call().ok()?.body_mut().read_json().ok()
}

fn picture(agent: &Agent, url: &str, pointer: &str, file: &Path, age: Duration) -> Option<()> {
    let modified = fs::metadata(file).and_then(|data| data.modified()).ok();
    let fresh = modified.is_some_and(|time| SystemTime::now().duration_since(time).unwrap_or_default() < age);
    if fresh {
        return None;
    }
    let reply = get(agent, url)?;
    let source = reply.pointer(pointer)?.as_str()?;
    if !source.starts_with("https://") {
        return None;
    }
    let mut image = agent.get(source).call().ok()?;
    let bytes = image.body_mut().with_config().limit(IMAGE_LIMIT).read_to_vec().ok()?;
    fs::write(file, bytes).ok()
}

pub fn clean_name(name: &str) -> String {
    let mut plain = String::new();
    let mut depth = 0;
    for letter in name.chars() {
        match letter {
            '[' | '【' => depth += 1,
            ']' | '】' => depth = (depth - 1).max(0),
            _ if depth > 0 => {}
            _ if letter.is_alphanumeric() || letter.is_ascii() || "’‘“”–—·éè".contains(letter) => plain.push(letter),
            _ => plain.push(' '),
        }
    }
    let plain = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    let plain = plain.trim_matches(|letter: char| letter == '|' || letter == '-' || letter.is_whitespace());
    if plain.is_empty() { name.trim().to_string() } else { plain.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_game_names() {
        assert_eq!(clean_name("[DAY 23 🎁] Adopt Me!"), "Adopt Me!");
        assert_eq!(clean_name("⚔️ Blade Valley ⚔️"), "Blade Valley");
        assert_eq!(clean_name("[UPDATE]"), "[UPDATE]");
    }
}

use crate::links::Link;
use std::collections::VecDeque;

#[derive(Clone, Debug)]
pub enum Target {
    Game { place: u64 },
    Server { place: u64, server: String },
    Link(Link),
    With { user: u64, place: u64 },
}

#[derive(Clone, Debug)]
pub struct Launch {
    pub account: String,
    pub target: Target,
}

#[derive(PartialEq)]
pub enum Step {
    Idle,
    Opening,
    Joining,
}

pub struct Queue {
    pub waiting: VecDeque<Launch>,
    pub current: Option<Launch>,
    pub step: Step,
    pub since: i64,
    pub number: u32,
}

impl Queue {
    pub fn new() -> Self {
        Queue {
            waiting: VecDeque::new(),
            current: None,
            step: Step::Idle,
            since: 0,
            number: 0,
        }
    }

    pub fn finish(&mut self) {
        self.current = None;
        self.step = Step::Idle;
        self.number += 1;
    }
}

impl Target {
    pub fn page(&self) -> String {
        match self {
            Target::Game { place } | Target::Server { place, .. } | Target::With { place, .. } => {
                format!("https://www.roblox.com/games/{place}")
            }
            Target::Link(link) if link.private => link.url.clone(),
            Target::Link(link) => format!("https://www.roblox.com/games/{}", link.place),
        }
    }

    pub fn script(&self) -> Option<String> {
        let call = match self {
            Target::Game { place } | Target::With { place, .. } => format!("joinMultiplayerGame({place})"),
            Target::Server { place, server } => join(*place, server),
            Target::Link(link) if link.private => return None,
            Target::Link(link) if !link.server.is_empty() => join(link.place, &link.server),
            Target::Link(link) => format!("joinMultiplayerGame({})", link.place),
        };
        Some(format!(
            "(() => {{ let tries = 0; const timer = setInterval(() => {{ const launcher = window.Roblox && window.Roblox.GameLauncher; if (launcher && launcher.joinGameInstance) {{ clearInterval(timer); launcher.{call}; }} else if (++tries > 150) {{ clearInterval(timer); }} }}, 100); }})()"
        ))
    }
}

fn join(place: u64, server: &str) -> String {
    let server: String = server.chars().filter(|letter| letter.is_ascii_alphanumeric() || *letter == '-').collect();
    format!("joinGameInstance({place}, '{server}')")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_ids_cannot_break_out_of_the_script() {
        let target = Target::Server {
            place: 5,
            server: "ab-1'); alert(1); ('".into(),
        };
        assert!(target.script().unwrap().contains("joinGameInstance(5, 'ab-1alert1')"));
    }

    #[test]
    fn private_links_use_their_own_page() {
        let link = crate::links::parse("https://www.roblox.com/share?code=abc&type=Server").unwrap();
        let target = Target::Link(link);
        assert_eq!(target.page(), "https://www.roblox.com/share?code=abc&type=Server");
        assert!(target.script().is_none());
    }
}

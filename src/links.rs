#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub url: String,
    pub place: u64,
    pub server: String,
    pub private: bool,
}

pub fn parse(text: &str) -> Option<Link> {
    let text = text.trim();
    if let Ok(place) = text.parse::<u64>() {
        return Some(Link {
            url: String::new(),
            place,
            server: String::new(),
            private: false,
        });
    }

    let rest = text.strip_prefix("https://").or_else(|| text.strip_prefix("http://")).unwrap_or(text);
    let (host, path) = rest.split_once('/')?;
    let host = host.to_ascii_lowercase();
    if host != "roblox.com" && !host.ends_with(".roblox.com") {
        return None;
    }
    if path.chars().any(|letter| letter.is_whitespace() || letter.is_control()) {
        return None;
    }

    let path = path.split('#').next().unwrap_or("");
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let value = |name: &str| {
        query
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.to_string())
    };

    let mut parts = path.split('/').skip_while(|part| *part != "games");
    let from_path = parts.nth(1).and_then(|part| part.parse().ok());
    let place = from_path.or_else(|| value("placeId")?.parse().ok()).unwrap_or(0);
    let server = value("gameInstanceId").unwrap_or_default();
    let shared = path.starts_with("share") && value("code").is_some();
    let private = shared || value("privateServerLinkCode").is_some();
    if place == 0 && !shared {
        return None;
    }

    let query = if query.is_empty() { String::new() } else { format!("?{query}") };
    Some(Link {
        url: format!("https://www.roblox.com/{path}{query}"),
        place,
        server,
        private,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_game_links() {
        let link = parse("https://www.roblox.com/games/920587237/Adopt-Me").unwrap();
        assert_eq!((link.place, link.private), (920587237, false));
        assert_eq!(parse("roblox.com/en-gb/games/12/x").unwrap().place, 12);
        assert_eq!(parse(" 920587237 ").unwrap().place, 920587237);
    }

    #[test]
    fn reads_server_links() {
        let link = parse("https://www.roblox.com/games/12/x?privateServerLinkCode=99").unwrap();
        assert!(link.private);
        assert_eq!(link.url, "https://www.roblox.com/games/12/x?privateServerLinkCode=99");
        assert!(parse("https://www.roblox.com/share?code=abc&type=Server").unwrap().private);
        let link = parse("https://www.roblox.com/games/start?placeId=5&gameInstanceId=a-b").unwrap();
        assert_eq!((link.place, link.server.as_str()), (5, "a-b"));
    }

    #[test]
    fn rejects_other_sites() {
        assert_eq!(parse("https://roblox.com.evil.io/games/12"), None);
        assert_eq!(parse("https://evilroblox.com/games/12"), None);
        assert_eq!(parse("https://www.roblox.com@evil.io/games/12"), None);
        assert_eq!(parse("https://www.roblox.com/home"), None);
        assert_eq!(parse("hello"), None);
    }
}

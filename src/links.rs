const SERVER: [&str; 6] = ["instanceid", "instance_id", "jobid", "job_id", "serverid", "server_id"];
const PLACE: [&str; 2] = ["placeid", "place_id"];
const CODE: [&str; 2] = ["linkcode", "link_code"];
const SHARE: [&str; 3] = ["share?code", "share-links?code", "share_links?code"];
const SHARED: [&str; 3] = ["Server", "ExperienceDetails", "ExperienceInvite"];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Link {
    pub url: String,
    pub place: u64,
    pub server: String,
    pub private: bool,
}

pub fn parse(text: &str) -> Option<Link> {
    let text = text.trim();
    if let Ok(place) = text.parse() {
        return Some(Link { place, ..Link::default() });
    }
    match split(text) {
        Some((host, path)) if is_roblox(&host) => read_roblox(path),
        _ => find(text),
    }
}

pub fn page(text: &str) -> Option<String> {
    let (host, path) = split(text.trim())?;
    let other = !is_roblox(&host) && !path.is_empty();
    other.then(|| format!("https://{host}/{path}"))
}

pub fn read_page(page: &str) -> Option<Link> {
    let expired = values(page, &["expired"]).iter().any(|(_, value)| *value == "true");
    if expired { None } else { find(page) }
}

fn split(text: &str) -> Option<(String, &str)> {
    let rest = text.strip_prefix("https://").or_else(|| text.strip_prefix("http://")).unwrap_or(text);
    let (host, path) = rest.split_once('/')?;
    let site = host.contains('.') && host.chars().all(|letter| letter.is_ascii_alphanumeric() || letter == '.' || letter == '-');
    let clean = !path.chars().any(|letter| letter.is_whitespace() || letter.is_control());
    (site && clean).then(|| (host.to_ascii_lowercase(), path))
}

fn is_roblox(host: &str) -> bool {
    host == "roblox.com" || host.ends_with(".roblox.com")
}

fn read_roblox(path: &str) -> Option<Link> {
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

fn find(text: &str) -> Option<Link> {
    let text = text.replace("%3D", "=").replace("%3d", "=").replace("%26", "&").replace("%3F", "?").replace("%3f", "?");
    let places: Vec<(usize, u64)> = values(&text, &PLACE).into_iter().filter_map(|(start, value)| Some((start, value.parse().ok()?))).collect();
    let nearest = |start: usize| places.iter().min_by_key(|(place, _)| place.abs_diff(start)).map(|(_, place)| *place);

    if let Some((start, server)) = values(&text, &SERVER).into_iter().find(|(_, value)| is_server(value)) {
        return Some(Link {
            place: nearest(start)?,
            server: server.to_string(),
            ..Link::default()
        });
    }
    if let Some((start, code)) = values(&text, &CODE).into_iter().find(|(_, value)| is_code(value)) {
        let place = nearest(start)?;
        return Some(Link {
            url: format!("https://www.roblox.com/games/{place}?privateServerLinkCode={code}"),
            place,
            private: true,
            ..Link::default()
        });
    }
    if let Some((_, code)) = values(&text, &SHARE).into_iter().find(|(_, value)| is_code(value)) {
        let kind = SHARED.iter().find(|kind| text.contains(&format!("type={kind}")))?;
        return Some(Link {
            url: format!("https://www.roblox.com/share?code={code}&type={kind}"),
            private: true,
            ..Link::default()
        });
    }
    if text.starts_with("roblox:") {
        return nearest(0).map(|place| Link { place, ..Link::default() });
    }
    None
}

fn values<'a>(text: &'a str, names: &[&str]) -> Vec<(usize, &'a str)> {
    let lower = text.to_ascii_lowercase();
    let mut found = Vec::new();
    for name in names {
        for (start, _) in lower.match_indices(name) {
            let rest = text[start + name.len()..].trim_start_matches(['=', ':', ',', '"', '\'', '\\', ' ']);
            let end = rest.find(|letter: char| !letter.is_ascii_alphanumeric() && letter != '-' && letter != '_').unwrap_or(rest.len());
            found.push((start, &rest[..end]));
        }
    }
    found
}

fn is_server(value: &str) -> bool {
    value.len() == 36 && value.chars().all(|letter| letter.is_ascii_hexdigit() || letter == '-')
}

fn is_code(value: &str) -> bool {
    value.len() >= 16
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "01234567-89ab-cdef-0123-456789abcdef";

    fn server(place: u64) -> Option<Link> {
        Some(Link {
            place,
            server: ID.into(),
            ..Link::default()
        })
    }

    #[test]
    fn reads_game_links() {
        let link = parse("https://www.roblox.com/games/920587237/Adopt-Me").unwrap();
        assert_eq!((link.place, link.private), (920587237, false));
        assert_eq!(parse("roblox.com/en-gb/games/12/x").unwrap().place, 12);
        assert_eq!(parse(" 920587237 ").unwrap().place, 920587237);
        assert_eq!(parse("roblox://placeId=12&launchData=a").unwrap().place, 12);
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
    fn reads_links_from_other_tools() {
        let links = [
            format!("https://www.fishstrap.app/v1/joingame?placeId=12&gameInstanceId={ID}"),
            format!("https://www.roseal.live/join?placeId=12&gameInstanceId={ID}"),
            format!("https://join-rbx.vexsys.site/public?placeId=12&gameInstanceId={ID}"),
            format!("https://site.gg/join?jobId={ID}&placeId=12"),
            format!("roblox://experiences/start?placeId=12&gameInstanceId={ID}&launchData=x"),
            format!("roblox://placeID=12&gameInstanceId={ID}"),
            format!("https://ro.blox.com/Ebh5?af_dp=roblox%3A%2F%2FplaceId%3D12%26gameInstanceId%3D{ID}"),
            format!("join me https://www.roblox.com/games/start?placeId=12&gameInstanceId={ID}"),
        ];
        for link in links {
            assert_eq!(parse(&link), server(12), "{link}");
        }
    }

    #[test]
    fn reads_private_servers_from_other_tools() {
        let code = "12345678901234567890123456789012";
        let link = parse(&format!("https://join-rbx.vexsys.site/private?placeId=12&link_code={code}")).unwrap();
        assert_eq!(link.url, format!("https://www.roblox.com/games/12?privateServerLinkCode={code}"));
        assert!(link.private);
        let link = parse(&format!("roblox://navigation/share_links?code={code}&type=Server")).unwrap();
        assert_eq!(link.url, format!("https://www.roblox.com/share?code={code}&type=Server"));
        assert!(link.private);
        let link = parse(&format!("play https://www.roblox.com/share?code={code}&type=ExperienceDetails&stamp=1")).unwrap();
        assert_eq!(link.url, format!("https://www.roblox.com/share?code={code}&type=ExperienceDetails"));
        assert_eq!(parse(&format!("roblox://navigation/share_links?code={code}&type=Profile")), None);
    }

    #[test]
    fn opens_pages_that_hide_the_server() {
        assert_eq!(parse("https://ropro.io/invite/ABC123"), None);
        assert_eq!(page("https://ropro.io/invite/ABC123").unwrap(), "https://ropro.io/invite/ABC123");
        assert_eq!(page(" http://RoPro.io/join/ABC123 ").unwrap(), "https://ropro.io/join/ABC123");
        assert_eq!(page("rogold.app/s/AbCdEf1234").unwrap(), "https://rogold.app/s/AbCdEf1234");
        for text in ["hello", "https://ropro.io/", "https://www.roblox.com/home", "https://a.io/b c", "https://www.roblox.com@a.io/b"] {
            assert_eq!(page(text), None, "{text}");
        }
    }

    #[test]
    fn reads_invite_pages() {
        let ropro = format!(r#"<meta id="invite_placeid" value="7"><script>window.location.replace("roblox://experiences/start?placeId=12&gameInstanceId={ID}")</script>"#);
        assert_eq!(read_page(&ropro), server(12));
        let rogold = format!(r#"\"code\",\"AbCdEf1234\",\"place_id\",12,\"game_instance_id\",\"{ID}\",\"expired\",false,\"game\""#);
        assert_eq!(read_page(&rogold), server(12));
        assert_eq!(read_page(&rogold.replace("false", "true")), None);
        assert_eq!(read_page(r#"const placeId = params.get("placeId"); const gameInstanceId = params.get("gameInstanceId");"#), None);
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

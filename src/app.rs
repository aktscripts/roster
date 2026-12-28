use crate::api::{self, Answer, Ask};
use crate::art::{self, Art};
use crate::browser::{self, Browser, Handlers, User};
use crate::clock;
use crate::launcher::{Launch, Queue, Step, Target};
use crate::links;
use crate::notify::{self, Notice};
use crate::roblox_lock::RobloxLock;
use crate::sessions::{self, Event, Live};
use crate::sound::{Sound, Wanted};
use crate::store::{self, Account, Data, Game, Played, Player, Server};
use crate::updater::{self, Found, Update};
use crate::window;
use crate::{AccountRow, AppWindow, Tray, Choice, Dialog, DropRow, GameRow, PlayerRow, ServerRow, SessionRow, State};
use slint::{ComponentHandle, Image, ModelRc, Timer, TimerMode, VecModel, Weak};
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::time::Duration;
use windows::Win32::Foundation::RECT;

const LAUNCH_LIMIT: i64 = 45;
const JOIN_LIMIT: i64 = 90;
const JOIN_ART: (f32, f32) = (458.0, 196.0);
const UPDATE_WAIT: Duration = Duration::from_secs(12 * 60 * 60);
const HOME_PAGE: &str = "https://www.roblox.com/home";

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

#[derive(Clone)]
enum Pending {
    Nothing,
    Multi { host: Option<Live>, games: Vec<u64> },
    Server { index: Option<usize>, games: Vec<u64> },
    Account(Option<usize>),
    Remove(usize),
    Page(String),
    Join { account: String, place: u64 },
    Switch(Vec<Launch>),
    Settings,
    Blocked(Vec<Launch>),
    Update,
}

struct Disconnect {
    account: String,
    live: Live,
    closed: bool,
    since: i64,
    tried: bool,
    notice: Option<Notice>,
}

impl Disconnect {
    fn dismiss(&self) {
        if let Some(notice) = &self.notice {
            notice.hide();
        }
    }
}

struct PrivateGame {
    account: String,
    link: links::Link,
    game: u64,
}

pub struct App {
    ui: Weak<AppWindow>,
    tray: Weak<Tray>,
    folder: PathBuf,
    data: Data,
    current: usize,
    game: u64,
    search: String,
    live: Vec<Live>,
    drops: Vec<Disconnect>,
    private: Vec<PrivateGame>,
    finding: Option<(String, String)>,
    sound: Sound,
    lock: RobloxLock,
    art: Art,
    api: Sender<Ask>,
    places: Vec<(u64, u64)>,
    pending: Pending,
    queue: Queue,
    tab: Option<(String, Browser)>,
    tab_opening: Option<String>,
    tab_area: RECT,
    helper: Option<Browser>,
    hero_size: (f32, f32),
    toast_timer: Timer,
    save_timer: Timer,
    hero_timer: Timer,
    clock_timer: Timer,
    lock_timer: Timer,
    queue_timer: Timer,
    update: Option<Update>,
    downloading: bool,
    update_timer: Timer,
}

pub fn with<T>(action: impl FnOnce(&mut App) -> T) -> Option<T> {
    APP.with(|app| app.try_borrow_mut().ok()?.as_mut().map(action))
}

fn later(action: impl FnOnce(&mut App) + 'static) {
    Timer::single_shot(Duration::ZERO, move || {
        with(action);
    });
}

pub fn start(ui: &AppWindow, tray: &Tray, folder: PathBuf) {
    notify::register(&folder);
    let api = api::start(folder.clone(), |answer| {
        let _ = slint::invoke_from_event_loop(move || {
            with(|app| app.answered(answer));
        });
    });

    let app = App {
        ui: ui.as_weak(),
        tray: tray.as_weak(),
        data: store::load(&folder),
        folder,
        current: 0,
        game: 0,
        search: String::new(),
        live: Vec::new(),
        drops: Vec::new(),
        private: Vec::new(),
        finding: None,
        sound: Sound::start(),
        lock: RobloxLock::new(),
        art: Art::default(),
        api,
        places: Vec::new(),
        pending: Pending::Nothing,
        queue: Queue::new(),
        tab: None,
        tab_opening: None,
        tab_area: RECT::default(),
        helper: None,
        hero_size: (0.0, 0.0),
        toast_timer: Timer::default(),
        save_timer: Timer::default(),
        hero_timer: Timer::default(),
        clock_timer: Timer::default(),
        lock_timer: Timer::default(),
        queue_timer: Timer::default(),
        update: None,
        downloading: false,
        update_timer: Timer::default(),
    };
    APP.with(|slot| *slot.borrow_mut() = Some(app));

    connect(ui);
    with(|app| {
        app.refresh_lock();
        app.request_details();
        app.select(0);
        app.check_updates();
        app.update_timer.start(TimerMode::Repeated, UPDATE_WAIT, || {
            with(|app| app.check_updates());
        });
    });

    if let Some(logs) = std::env::var_os("LOCALAPPDATA") {
        sessions::watch(PathBuf::from(logs).join("Roblox").join("logs"), |event| {
            let _ = slint::invoke_from_event_loop(move || {
                with(|app| app.session_event(event));
            });
        });
    }
}

pub fn stop() {
    APP.with(|app| {
        if let Some(app) = app.borrow_mut().take() {
            let _ = store::save(&app.folder, &app.data);
            app.drops.iter().for_each(Disconnect::dismiss);
            app.sound.stop();
        }
    });
}

pub fn keeps_running() -> bool {
    with(|app| app.data.tray).unwrap_or(false)
}

pub fn hidden() {
    with(|app| {
        app.close_tab();
        app.art.clear();
        app.clock_timer.stop();
    });
}

pub fn show_icon() {
    with(|app| app.show_icon());
}

fn open_window() {
    let ui = with(|app| app.ui.upgrade()).flatten();
    if let Some(ui) = ui {
        crate::open(&ui);
    }
}

fn notice_clicked(account: &str, rejoin: bool) {
    let ready = with(|app| rejoin && app.lock.is_held()).unwrap_or(false);
    if !ready {
        open_window();
    }
    if rejoin {
        with(|app| app.rejoin(account));
    }
}

pub fn shown() {
    with(|app| app.render());
}

pub fn show_updates() {
    with(|app| {
        if !app.downloading {
            app.show_settings();
            app.check_updates();
        }
    });
}

fn connect(ui: &AppWindow) {
    let state = ui.global::<State>();

    state.on_search(|text| {
        with(|app| {
            app.search = text.trim().to_lowercase();
            app.render_accounts();
        });
    });
    state.on_search_enter(|| {
        with(|app| {
            let first = (0..app.data.accounts.len()).find(|index| app.matches(*index));
            if let Some(index) = first {
                app.select(index);
            }
        });
    });
    state.on_switch_account(|index| {
        with(|app| app.select(index as usize));
    });
    state.on_add_account(|| {
        with(|app| app.show_account(None));
    });
    state.on_edit_account(|index| {
        with(|app| app.show_account(Some(index as usize)));
    });
    state.on_remove_account(|| {
        with(|app| app.show_remove());
    });
    state.on_pick(|game| {
        with(|app| {
            app.game = game.parse().unwrap_or(0);
            app.render();
        });
    });
    state.on_play(|game| {
        with(|app| app.play(game.parse().unwrap_or(0)));
    });
    state.on_stop(|index| {
        with(|app| app.stop_account(index as usize));
    });
    state.on_mute(|index| {
        with(|app| app.mute_account(index as usize));
    });
    state.on_rejoin(|account| {
        with(|app| app.rejoin(&account));
    });
    state.on_dismiss(|account| {
        with(|app| {
            app.forget_drops(|drop| drop.account == account.as_str());
            app.render_sessions();
        });
    });
    state.on_stop_own(|| {
        with(|app| app.stop_account(app.current));
    });
    state.on_join(|index| {
        with(|app| app.join(index as usize));
    });
    state.on_multi(|game| {
        with(|app| app.show_multi(None, game.parse().unwrap_or(0)));
    });
    state.on_invite(|index| {
        with(|app| {
            let host = app.live_of(index as usize);
            if let Some(host) = host {
                let game = host.game;
                app.show_multi(Some(host), game);
            }
        });
    });
    state.on_pin(|game| {
        with(|app| {
            let game = game.parse().unwrap_or(0);
            let index = app.account().and_then(|account| account.servers.iter().position(|server| server.game == game));
            app.show_server(index, game);
        });
    });
    state.on_add_server(|| {
        with(|app| app.show_server(None, app.game));
    });
    state.on_edit_server(|index| {
        with(|app| app.show_server(Some(index as usize), 0));
    });
    state.on_remove_server(|| {
        with(|app| app.remove_server());
    });
    state.on_join_server(|index| {
        with(|app| app.join_server(index as usize));
    });
    state.on_open_link(|text| {
        with(|app| app.open_link(&text));
    });
    state.on_find_player(|name| {
        with(|app| app.find_player(&name));
    });
    state.on_join_player(|user| {
        with(|app| {
            let player = app.data.players.iter().find(|player| player.user_id.to_string() == user.as_str()).cloned();
            if let (Some(player), Some(account)) = (player, app.account().map(|account| account.id.clone())) {
                app.join_player(account, player);
            }
        });
    });
    state.on_forget_player(|user| {
        with(|app| {
            app.data.players.retain(|player| player.user_id.to_string() != user.as_str());
            app.save();
            app.render_players();
        });
    });
    state.on_show_history(|| {
        with(|app| {
            let title = format!("{} · Play history", app.name());
            app.show(Dialog::History, &title, "", "", Pending::Nothing);
        });
    });
    state.on_show_sessions(|| {
        with(|app| app.show(Dialog::Sessions, "Playing now", "", "", Pending::Nothing));
    });
    state.on_show_settings(|| {
        with(|app| app.show_settings());
    });
    state.on_allow_notices(|| {
        window::open_link("ms-settings:notifications");
    });
    state.on_update(|| {
        with(|app| if app.update.is_some() { app.show_update() } else { app.check_updates() });
    });
    state.on_choose_icon(|| {
        with(|app| app.choose_icon());
    });
    state.on_default_icon(|| {
        with(|app| {
            let _ = std::fs::remove_file(app.icon_file());
            app.show_icon();
        });
    });
    state.on_notes_edited(|text| {
        with(|app| app.notes_edited(&text));
    });
    state.on_tab(|web| {
        with(|app| app.open_tab(web));
    });
    state.on_toggle_choice(|index| {
        with(|app| app.toggle_choice(index));
    });
    state.on_submit(|| {
        with(|app| app.submit());
    });
    state.on_close_dialog(|| {
        with(|app| {
            app.cancel_join();
            app.close_dialog();
        });
    });
    state.on_hero_size(|width, height| {
        with(|app| {
            app.hero_size = (width, height);
            app.hero_timer.start(TimerMode::SingleShot, Duration::from_millis(16), || {
                with(|app| app.render_hero());
            });
        });
    });
    state.on_web_area(|x, y, width, height| {
        with(|app| app.move_tab(x, y, width, height));
    });
}

impl App {
    fn ui(&self, action: impl FnOnce(State)) {
        if let Some(ui) = self.ui.upgrade() {
            action(ui.global::<State>());
        }
    }

    fn scale(&self) -> f32 {
        self.ui.upgrade().map(|ui| ui.window().scale_factor()).unwrap_or(1.0)
    }

    fn account(&self) -> Option<&Account> {
        self.data.accounts.get(self.current)
    }

    fn name(&self) -> String {
        self.account().map(|account| account.name().to_string()).unwrap_or_default()
    }

    fn index_of(&self, id: &str) -> Option<usize> {
        self.data.accounts.iter().position(|account| account.id == id)
    }

    fn live_of(&self, index: usize) -> Option<Live> {
        let user = self.data.accounts.get(index)?.user_id;
        self.live.iter().find(|live| user != 0 && live.user == user).cloned()
    }

    fn game_name(&self, game: u64) -> String {
        match self.data.games.get(&game) {
            Some(found) if !found.name.is_empty() => found.name.clone(),
            _ => "Roblox game".into(),
        }
    }

    fn matches(&self, index: usize) -> bool {
        let account = &self.data.accounts[index];
        let handle = account.handle().to_lowercase();
        account.name().to_lowercase().contains(&self.search) || handle.contains(&self.search)
    }

    fn save(&mut self) {
        self.save_timer.stop();
        if store::save(&self.folder, &self.data).is_err() {
            self.toast("Could not save your changes. Check that your disk is not full.");
        }
    }

    fn show_settings(&mut self) {
        let (compact, tray, quiet, alerts) = (self.data.compact, self.data.tray, self.data.quiet, self.data.alerts);
        self.ui(|state| {
            state.set_flag_a(compact);
            state.set_flag_b(tray);
            state.set_flag_c(quiet);
            state.set_flag_d(alerts);
            state.set_notices_off(!notify::allowed());
        });
        self.show(Dialog::Settings, "Settings", "", "Done", Pending::Settings);
    }

    fn check_updates(&mut self) {
        if self.downloading {
            return;
        }
        self.show_update_state("Checking for updates…", "");
        updater::check(self.folder.clone(), |found| {
            let _ = slint::invoke_from_event_loop(move || {
                with(|app| app.update_checked(found));
            });
        });
    }

    fn update_checked(&mut self, found: Found) {
        match found {
            Found::Newest => {
                self.update = None;
                self.show_update_state(&format!("Roster {} is up to date", updater::VERSION), "Check for updates");
            }
            Found::Newer(update) => {
                let text = format!("Roster {} is ready to install", update.version);
                self.update = Some(update);
                self.show_update_state(&text, "Update");
            }
            Found::Failed => {
                self.update = None;
                self.show_update_state("Could not check for updates", "Try again");
            }
        }
    }

    fn show_update_state(&self, text: &str, button: &str) {
        self.ui(|state| {
            state.set_update_text(text.into());
            state.set_update_button(button.into());
            state.set_update_ready(self.update.is_some());
        });
    }

    fn show_update(&mut self) {
        let Some(update) = &self.update else {
            return;
        };
        if self.live.is_empty() {
            let text = format!("Roster will close, install version {} and open again.", update.version);
            self.show(Dialog::Confirm, "Update Roster?", &text, "Update", Pending::Update);
        } else {
            self.show(Dialog::Message, "Close your games first", "Roster restarts to update. Close your games, then press Update again.", "", Pending::Nothing);
        }
    }

    fn start_update(&mut self) {
        let Some(update) = self.update.clone() else {
            return;
        };
        self.ui(|state| {
            state.set_dialog_text("Downloading the update…".into());
            state.set_dialog_ok("".into());
        });
        if self.downloading {
            return;
        }
        self.downloading = true;
        updater::download(update, self.folder.clone(), |installer| {
            let _ = slint::invoke_from_event_loop(move || {
                with(|app| app.downloaded(installer));
            });
        });
    }

    fn downloaded(&mut self, installer: Option<PathBuf>) {
        self.downloading = false;
        if !matches!(self.pending, Pending::Update) {
            return;
        }
        if !self.live.is_empty() {
            self.show_update();
        } else if installer.is_some_and(|installer| updater::install(&installer)) {
            let _ = slint::quit_event_loop();
        } else {
            self.show(Dialog::Message, "The update did not work", "Check your internet connection, then try again.", "", Pending::Nothing);
        }
    }

    fn icon_file(&self) -> PathBuf {
        self.folder.join("icon.png")
    }

    fn sized_icon(&mut self, size: f32) -> Image {
        let pixels = (size * self.scale()).round() as u32;
        let file = self.icon_file();
        self.art.rounded(&file, pixels, pixels * 2 / 9)
    }

    fn show_icon(&mut self) {
        let file = self.icon_file();
        self.art.forget(&file);
        let picture = self.art.rounded(&file, 64, 14);
        let preview = self.sized_icon(36.0);
        let logo = self.sized_icon(23.0);
        let large_logo = self.sized_icon(64.0);
        self.ui(|state| {
            state.set_picture(picture.clone());
            state.set_preview(preview);
            state.set_logo(logo);
            state.set_large_logo(large_logo);
        });
        if let Some(tray) = self.tray.upgrade() {
            tray.set_picture(picture);
        }
    }

    fn choose_icon(&self) {
        let Some(window) = self.ui.upgrade().and_then(|ui| window::handle(&ui)) else {
            return;
        };
        window::choose_picture(window, |file| {
            let _ = slint::invoke_from_event_loop(move || {
                with(|app| {
                    if art::save_icon(&file, &app.icon_file()) {
                        app.show_icon();
                    } else {
                        app.toast("That picture could not be opened. Use a PNG or JPG.");
                    }
                });
            });
        });
    }

    fn toast(&self, text: &str) {
        self.ui(|state| state.set_toast(text.into()));
        let ui = self.ui.clone();
        self.toast_timer.start(TimerMode::SingleShot, Duration::from_millis(3200), move || {
            if let Some(ui) = ui.upgrade() {
                ui.global::<State>().set_toast("".into());
            }
        });
    }

    fn avatar(&mut self, user: u64, size: f32) -> Image {
        let pixels = (size * self.scale()).round() as u32;
        self.art.rounded(&api::avatar_file(&self.folder, user), pixels, pixels / 2)
    }

    fn icon(&mut self, game: u64, size: f32) -> Image {
        let scale = self.scale();
        let pixels = (size * scale).round() as u32;
        self.art.rounded(&api::icon_file(&self.folder, game), pixels, (8.0 * scale) as u32)
    }

    fn select(&mut self, index: usize) {
        if index < self.data.accounts.len() {
            self.current = index;
        }
        let playing = self.live_of(self.current).map(|live| live.game);
        let recent = self.account().and_then(|account| account.history.first()).map(|played| played.game);
        self.game = playing.or(recent).unwrap_or(0);
        self.search.clear();
        self.render();

        let web = self.ui.upgrade().is_some_and(|ui| ui.global::<State>().get_web());
        if web {
            self.open_tab(true);
        }
    }

    pub fn render(&mut self) {
        self.render_accounts();
        self.render_sessions();
        self.render_home();
        self.render_players();
        self.render_hero();
        self.run_clock();
    }

    fn render_players(&mut self) {
        let mut rows = Vec::new();
        for player in self.data.players.clone() {
            rows.push(PlayerRow {
                user: player.user_id.to_string().into(),
                avatar: self.avatar(player.user_id, 40.0),
                name: player.name.into(),
            });
        }
        let finding = self.finding.is_some();
        self.ui(|state| {
            state.set_players(ModelRc::new(VecModel::from(rows)));
            state.set_finding(finding);
        });
    }

    fn find_player(&mut self, text: &str) {
        let name = text.trim().trim_start_matches('@').to_string();
        let Some(account) = self.account().map(|account| account.id.clone()) else {
            return;
        };
        if name.is_empty() || self.finding.is_some() {
            return;
        }
        if name.len() > 20 || !name.chars().all(|letter| letter.is_ascii_alphanumeric() || letter == '_') {
            self.toast("Type their username, not their display name.");
            return;
        }
        self.finding = Some((name.clone(), account));
        let _ = self.api.send(Ask::Player(name));
        self.render_players();
    }

    fn found_player(&mut self, name: &str, found: Option<Vec<Player>>) {
        let Some((_, account)) = self.finding.take_if(|(finding, _)| finding == name) else {
            return;
        };
        self.render_players();
        match found.map(|found| found.into_iter().next()) {
            Some(Some(player)) => self.join_player(account, player),
            Some(None) => self.toast(&format!("There is no Roblox user called {name}.")),
            None => self.toast("Could not reach Roblox. Check your internet connection."),
        }
    }

    fn join_player(&mut self, account: String, player: Player) {
        self.launch(vec![Launch {
            account,
            target: Target::Player(player),
        }]);
    }

    fn close_game(&mut self, account: &str) {
        let live = self.index_of(account).and_then(|index| self.live_of(index));
        if let Some(live) = live {
            sessions::stop(live.process);
            self.live.retain(|other| other.process != live.process);
        }
        if let Some(drop) = self.drops.iter().find(|drop| drop.account == account) {
            drop.dismiss();
            if !drop.closed {
                sessions::stop(drop.live.process);
            }
        }
    }

    fn run_clock(&mut self) {
        let seconds = if self.live.is_empty() { 60 } else { 30 };
        self.clock_timer.start(TimerMode::SingleShot, Duration::from_secs(seconds), || {
            with(|app| {
                app.render_sessions();
                app.render_home();
                app.run_clock();
            });
        });
    }

    fn render_accounts(&mut self) {
        let size = if self.data.compact { 34.0 } else { 46.0 };
        let mut rows = Vec::new();
        for index in 0..self.data.accounts.len() {
            if !self.matches(index) {
                continue;
            }
            let account = self.data.accounts[index].clone();
            rows.push(AccountRow {
                index: index as i32,
                name: account.name().into(),
                user: account.handle().into(),
                avatar: self.avatar(account.user_id, size),
                live: self.live_of(index).is_some(),
                selected: index == self.current,
            });
        }
        let compact = self.data.compact;
        let any = !self.data.accounts.is_empty();
        self.ui(|state| {
            state.set_compact(compact);
            state.set_has_account(any);
            state.set_accounts(ModelRc::new(VecModel::from(rows)));
        });
    }

    fn render_sessions(&mut self) {
        let mut rows = Vec::new();
        for index in 0..self.data.accounts.len() {
            let Some(live) = self.live_of(index) else {
                continue;
            };
            rows.push(SessionRow {
                account: index as i32,
                name: self.data.accounts[index].name().into(),
                game: self.game_name(live.game).into(),
                time: clock::length(clock::now() - live.started).into(),
                icon: self.icon(live.game, 44.0),
                own: index == self.current,
                muted: self.data.accounts[index].muted,
            });
        }

        let mut drops = Vec::new();
        for index in 0..self.drops.len() {
            let drop = &self.drops[index];
            let Some(account) = self.index_of(&drop.account) else {
                continue;
            };
            let what = if drop.closed { "Closed" } else { "Disconnected" };
            let (id, game) = (drop.account.clone(), drop.live.game);
            let elsewhere = drop.tried && self.private_game(drop).is_none();
            let when = clock::ago(drop.since).to_lowercase();
            let busy = self.queue.waiting.iter().chain(&self.queue.current).any(|launch| launch.account == id);
            drops.push(DropRow {
                name: self.data.accounts[account].name().into(),
                game: self.game_name(game).into(),
                detail: format!("{} · {what} {when}", self.data.accounts[account].name()).into(),
                action: if busy { "Rejoining…" } else if elsewhere { "Try another server" } else { "Rejoin" }.into(),
                icon: self.icon(game, 44.0),
                account: id.into(),
                busy,
            });
        }
        self.ui(|state| {
            state.set_sessions(ModelRc::new(VecModel::from(rows)));
            state.set_drops(ModelRc::new(VecModel::from(drops)));
        });
    }

    fn update_sound(&mut self) {
        let muted = |live: &Live| self.data.accounts.iter().any(|account| account.user_id == live.user && account.muted);
        let games: Vec<(u32, bool)> = self.live.iter().map(|live| (live.process, muted(live))).collect();
        let quiet = self.data.quiet;
        self.data.has_muted |= quiet || games.iter().any(|(_, muted)| *muted);
        let games = if self.data.has_muted { games } else { Vec::new() };
        self.sound.set(Wanted { games, quiet });
    }

    fn mute_account(&mut self, index: usize) {
        let account = &mut self.data.accounts[index];
        account.muted = !account.muted;
        self.update_sound();
        self.save();
        self.render_sessions();
    }

    fn private_game(&self, drop: &Disconnect) -> Option<links::Link> {
        let private = self.private.iter().find(|private| private.account == drop.account && private.game == drop.live.game);
        private.map(|private| private.link.clone())
    }

    fn forget_drops(&mut self, done: impl Fn(&Disconnect) -> bool) {
        self.drops.retain(|drop| {
            let done = done(drop);
            if done {
                drop.dismiss();
            }
            !done
        });
    }

    fn lost(&mut self, live: Live, closed: bool) {
        let Some(index) = self.data.accounts.iter().position(|account| account.user_id == live.user) else {
            return;
        };
        if self.live.iter().any(|other| other.user == live.user && other.process != live.process) {
            return;
        }
        let account = self.data.accounts[index].id.clone();
        self.forget_drops(|drop| drop.account == account);

        let notice = if self.data.alerts {
            let name = self.data.accounts[index].name();
            let title = if closed { format!("{name}'s game closed") } else { format!("{name} was disconnected") };
            let picture = api::avatar_file(&self.folder, live.user);
            let id = account.clone();
            notify::show(&title, &self.game_name(live.game), &picture, move |rejoin| {
                let id = id.clone();
                let _ = slint::invoke_from_event_loop(move || notice_clicked(&id, rejoin));
            })
            .ok()
        } else {
            None
        };
        self.drops.push(Disconnect {
            account,
            live,
            closed,
            since: clock::now(),
            tried: false,
            notice,
        });
        self.render_sessions();
    }

    fn rejoin(&mut self, account: &str) {
        let Some(index) = self.drops.iter().position(|drop| drop.account == account) else {
            return;
        };
        let drop = &self.drops[index];
        let target = if let Some(link) = self.private_game(drop) {
            Target::Link(link)
        } else if drop.tried {
            Target::Game { place: drop.live.place }
        } else {
            Target::Server {
                place: drop.live.place,
                server: drop.live.server.clone(),
            }
        };
        self.drops[index].tried = true;
        self.launch(vec![Launch {
            account: account.to_string(),
            target,
        }]);
        self.render_sessions();
    }

    fn game_row(&mut self, played: &Played, playing: Option<&Live>, size: f32) -> GameRow {
        let current = playing.filter(|live| live.game == played.game);
        let seconds = current.map(|live| clock::now() - live.started).unwrap_or(played.seconds);
        GameRow {
            game: played.game.to_string().into(),
            name: self.game_name(played.game).into(),
            when: if current.is_some() { "Playing now".into() } else { clock::ago(played.started + played.seconds).into() },
            length: clock::length(seconds).into(),
            icon: self.icon(played.game, size),
            playing: current.is_some(),
            active: played.game == self.game,
        }
    }

    fn with_playing(&self, mut played: Vec<Played>, playing: Option<&Live>) -> Vec<Played> {
        if let Some(live) = playing {
            played.retain(|seen| seen.game != live.game);
            played.insert(
                0,
                Played {
                    game: live.game,
                    started: live.started,
                    seconds: clock::now() - live.started,
                },
            );
        }
        played
    }

    fn render_home(&mut self) {
        let Some(account) = self.account().cloned() else {
            return;
        };
        let playing = self.live_of(self.current);
        let played = self.with_playing(account.recent_games(), playing.as_ref());

        let recent: Vec<GameRow> = played.iter().take(3).map(|played| self.game_row(played, playing.as_ref(), 61.0)).collect();
        let mut servers = Vec::new();
        for (index, server) in account.servers.iter().enumerate() {
            servers.push(ServerRow {
                index: index as i32,
                name: server.name.clone().into(),
                game: if server.game == 0 { "Private server".into() } else { self.game_name(server.game).into() },
                icon: self.icon(server.game, 44.0),
            });
        }

        let own = playing.as_ref().is_some_and(|live| live.game == self.game);
        let shown = played.iter().find(|played| played.game == self.game);
        let info = match shown {
            Some(played) if own => format!("Playing now  ·  {} this session", clock::length(played.seconds)),
            Some(played) => format!("Last played {}  ·  {} session", clock::ago(played.started + played.seconds).to_lowercase(), clock::length(played.seconds)),
            None if self.game == 0 => "Pick a game on the Roblox tab, or paste a link above".into(),
            None => "Ready to play".into(),
        };
        let avatar = self.avatar(account.user_id, 26.0);
        let title = if self.game == 0 { "Ready to play".into() } else { self.game_name(self.game) };
        let game = if self.game == 0 { String::new() } else { self.game.to_string() };
        let pinned = account.servers.iter().any(|server| server.game == self.game && self.game != 0);

        self.ui(|state| {
            state.set_name(account.name().into());
            state.set_user(account.handle().into());
            state.set_avatar(avatar);
            state.set_game(game.into());
            state.set_game_name(title.into());
            state.set_game_info(info.into());
            state.set_game_playing(own);
            state.set_game_pinned(pinned);
            state.set_recent(ModelRc::new(VecModel::from(recent)));
            state.set_servers(ModelRc::new(VecModel::from(servers)));
            if state.get_notes() != account.notes.as_str() {
                state.set_notes(account.notes.clone().into());
            }
            state.set_notes_status("Saved on this PC".into());
        });
    }

    fn render_history(&mut self) {
        let Some(account) = self.account().cloned() else {
            return;
        };
        let rows: Vec<GameRow> = account.history.iter().map(|played| self.game_row(played, None, 44.0)).collect();
        self.ui(|state| state.set_history(ModelRc::new(VecModel::from(rows))));
    }

    fn render_hero(&mut self) {
        let scale = self.scale();
        let width = (self.hero_size.0 * scale).round() as u32;
        let height = (self.hero_size.1 * scale).round() as u32;
        let file = api::hero_file(&self.folder, self.game);
        let file = (self.game != 0).then_some(file.as_path());
        let hero = art::hero(file, width, height, 17.0 * scale, scale);
        self.ui(|state| state.set_hero(hero));
    }

    fn request_details(&mut self) {
        let mut games: Vec<u64> = self.data.games.keys().copied().collect();
        for player in &self.data.players {
            let _ = self.api.send(Ask::Avatar(player.user_id));
        }
        for account in &self.data.accounts {
            if account.user_id != 0 {
                let _ = self.api.send(Ask::Avatar(account.user_id));
            } else if !account.username.is_empty() {
                let _ = self.api.send(Ask::UserId(account.username.clone()));
            }
            games.extend(account.history.iter().map(|played| played.game));
            games.extend(account.servers.iter().map(|server| server.game));
        }
        games.sort_unstable();
        games.dedup();
        for game in games {
            self.request_game(game);
        }
    }

    fn request_game(&mut self, game: u64) {
        if game == 0 {
            return;
        }
        if self.data.games.get(&game).is_none_or(|known| known.name.is_empty() || known.place == 0) {
            let _ = self.api.send(Ask::Game(game));
        }
        let _ = self.api.send(Ask::Art(game));
    }

    fn answered(&mut self, answer: Answer) {
        match answer {
            Answer::UserId(name, user) => {
                for account in &mut self.data.accounts {
                    if account.username == name {
                        account.user_id = user;
                    }
                }
                let _ = self.api.send(Ask::Avatar(user));
                self.save();
                self.render();
            }
            Answer::Player(name, found) => self.found_player(&name, found),
            Answer::Avatar(user) => {
                self.art.forget(&api::avatar_file(&self.folder, user));
                self.render_accounts();
                self.render_home();
                self.render_players();
            }
            Answer::Place(place, game) => {
                self.places.push((place, game));
                self.data.games.entry(game).or_default().place = place;
                for account in &mut self.data.accounts {
                    for server in &mut account.servers {
                        if links::parse(&server.link).is_some_and(|link| link.place == place) {
                            server.game = game;
                        }
                    }
                }
                let _ = self.api.send(Ask::Game(game));
                let _ = self.api.send(Ask::Art(game));
                self.save();
                self.render_home();
                self.render_join();
            }
            Answer::Game { game, name, place } => {
                self.data.games.insert(game, Game { name, place });
                self.save();
                self.render_sessions();
                self.render_home();
                self.render_join();
            }
            Answer::Page(page, link) => {
                if !matches!(&self.pending, Pending::Page(waiting) if *waiting == page) {
                    return;
                }
                match link {
                    Some(link) => self.join_link(link),
                    None => self.show(Dialog::Message, "No server found", "The invite may have expired. Ask for a new link, or check your internet connection.", "", Pending::Nothing),
                }
            }
            Answer::Art(game) => {
                self.art.forget(&api::icon_file(&self.folder, game));
                self.render_sessions();
                self.render_home();
                if game == self.game {
                    self.render_hero();
                }
                self.render_join();
            }
        }
    }

    fn session_event(&mut self, event: Event) {
        match event {
            Event::Changed(live) => {
                let new: Vec<u64> = live.iter().map(|live| live.game).filter(|game| !self.live.iter().any(|old| old.game == *game)).collect();
                self.live = live;
                for index in 0..self.data.accounts.len() {
                    if let Some(live) = self.live_of(index) {
                        let account = self.data.accounts[index].id.clone();
                        self.forget_drops(|drop| drop.account == account);
                        if let Some(private) = self.private.iter_mut().find(|private| private.account == account && private.game == 0) {
                            private.game = live.game;
                        }
                    }
                }
                self.update_sound();
                for game in new {
                    self.request_game(game);
                }
                if let Some(live) = self.live_of(self.current) {
                    self.game = live.game;
                }
                self.render();
                self.advance();
            }
            Event::Ended(live, end) => {
                let account = self.data.accounts.iter_mut().find(|account| account.user_id == live.user);
                if let Some(account) = account {
                    account.add_played(Played {
                        game: live.game,
                        started: live.started,
                        seconds: (end - live.started).max(0),
                    });
                    self.save();
                }
            }
            Event::Lost { live, closed } => self.lost(live, closed),
        }
    }

    fn refresh_lock(&mut self) {
        let held = self.lock.try_hold();
        if held {
            self.lock_timer.stop();
            self.unblocked();
        } else {
            self.lock_timer.start(TimerMode::SingleShot, Duration::from_secs(1), || {
                with(|app| app.refresh_lock());
            });
        }
    }

    fn show_blocked(&mut self, launches: Vec<Launch>) {
        self.show(
            Dialog::Blocked,
            "Close Roblox to continue",
            "Roblox was opened before Roster, so only one account can play. Your open games will close.",
            "Close Roblox",
            Pending::Blocked(launches),
        );
    }

    fn unblocked(&mut self) {
        if let Pending::Blocked(launches) = self.pending.clone() {
            self.close_dialog();
            self.begin(launches);
        }
    }

    fn notes_edited(&mut self, text: &str) {
        let current = self.current;
        if let Some(account) = self.data.accounts.get_mut(current) {
            account.notes = text.to_string();
        }
        self.ui(|state| state.set_notes_status("Saving…".into()));
        self.save_timer.start(TimerMode::SingleShot, Duration::from_millis(600), || {
            with(|app| {
                app.save();
                app.ui(|state| state.set_notes_status("Saved on this PC".into()));
            });
        });
    }

    fn show(&mut self, dialog: Dialog, title: &str, text: &str, ok: &str, pending: Pending) {
        if dialog == Dialog::History {
            self.render_history();
        }
        self.pending = pending;
        if let Some(ui) = self.ui.upgrade()
            && ui.global::<State>().get_dialog() == Dialog::None
        {
            ui.global::<State>().set_backdrop(art::blurred(ui.window()));
        }
        if let Some((_, tab)) = &self.tab {
            tab.show(false);
        }
        self.ui(|state| {
            state.set_dialog_title(title.into());
            state.set_dialog_text(text.into());
            state.set_dialog_ok(ok.into());
            state.set_dialog(dialog);
        });
    }

    fn close_dialog(&mut self) {
        self.pending = Pending::Nothing;
        self.ui(|state| {
            state.set_dialog(Dialog::None);
            state.set_backdrop(Image::default());
        });
        if let Some((_, tab)) = &self.tab {
            tab.show(true);
        }
    }

    fn show_account(&mut self, index: Option<usize>) {
        let account = index.and_then(|index| self.data.accounts.get(index));
        let nickname = account.map(|account| account.name().to_string()).unwrap_or_default();
        let nickname = if nickname == "New account" { String::new() } else { nickname };
        let text = match account {
            Some(account) => account.handle(),
            None => "Next, you sign in on roblox.com. Roster never sees your password.".into(),
        };
        self.ui(|state| {
            state.set_field_a(nickname.into());
            state.set_dialog_edit(index.is_some());
        });
        match index {
            Some(_) => self.show(Dialog::Account, "Manage account", &text, "Save changes", Pending::Account(index)),
            None => self.show(Dialog::Account, "Add account", &text, "Continue to sign in", Pending::Account(None)),
        }
    }

    fn show_remove(&mut self) {
        let Pending::Account(Some(index)) = self.pending else {
            return;
        };
        let title = format!("Remove {}?", self.data.accounts[index].name());
        self.show(
            Dialog::Remove,
            &title,
            "This signs the account out of Roster and deletes its notes, pinned servers and play history from this PC. Your Roblox account is not affected.",
            "Remove",
            Pending::Remove(index),
        );
    }

    fn known_games(&self, first: u64) -> Vec<u64> {
        let mut games: Vec<u64> = Vec::new();
        if first != 0 {
            games.push(first);
        }
        let current = self.account().into_iter();
        for account in current.chain(self.data.accounts.iter()) {
            let played = account.history.iter().map(|played| played.game);
            for game in played.chain(account.servers.iter().map(|server| server.game)) {
                if game != 0 && !games.contains(&game) {
                    games.push(game);
                }
            }
        }
        games
    }

    fn set_games(&self, games: &[u64]) {
        let names: Vec<slint::SharedString> = games.iter().map(|game| self.game_name(*game).into()).collect();
        self.ui(|state| {
            state.set_games(ModelRc::new(VecModel::from(names)));
            state.set_games_index(0);
        });
    }

    fn show_multi(&mut self, host: Option<Live>, game: u64) {
        let games = self.known_games(game);
        if games.is_empty() {
            self.show(Dialog::Message, "Play a game first", "Multi-launch uses games you have played or pinned. Open one from the Roblox tab or paste a link.", "", Pending::Nothing);
            return;
        }

        let mut choices = Vec::new();
        for index in 0..self.data.accounts.len() {
            let account = self.data.accounts[index].clone();
            if host.as_ref().is_some_and(|host| host.user == account.user_id) {
                continue;
            }
            let detail = match self.live_of(index) {
                Some(live) => format!("Playing {}", self.game_name(live.game)),
                None => account.handle(),
            };
            choices.push(Choice {
                account: index as i32,
                name: account.name().into(),
                detail: detail.into(),
                avatar: self.avatar(account.user_id, 37.0),
                checked: index == self.current,
            });
        }

        let text = match &host {
            Some(host) => {
                let name = self.data.accounts.iter().find(|account| account.user_id == host.user).map(Account::name).unwrap_or("this account");
                format!("Join {name} in {}", self.game_name(host.game))
            }
            None => String::new(),
        };
        let own_game = host.is_none();
        self.set_games(&games);
        self.ui(|state| {
            state.set_flag_a(true);
            state.set_flag_b(own_game);
            state.set_choices(ModelRc::new(VecModel::from(choices)));
        });
        self.show(Dialog::Multi, "Multi-launch", &text, "Launch", Pending::Multi { host, games });
        self.count_choices();
    }

    fn choices(&self) -> Vec<Choice> {
        use slint::Model;
        let mut choices = Vec::new();
        self.ui(|state| choices = state.get_choices().iter().collect());
        choices
    }

    fn toggle_choice(&mut self, account: i32) {
        let mut choices = self.choices();
        for choice in &mut choices {
            if choice.account == account {
                choice.checked = !choice.checked;
            }
        }
        self.ui(|state| state.set_choices(ModelRc::new(VecModel::from(choices))));
        self.count_choices();
    }

    fn count_choices(&self) {
        let count = self.choices().iter().filter(|choice| choice.checked).count();
        let text = format!("Launch {count} account{}", if count == 1 { "" } else { "s" });
        self.ui(|state| {
            state.set_chosen(count as i32);
            state.set_dialog_ok(text.into());
        });
    }

    fn show_server(&mut self, index: Option<usize>, game: u64) {
        let server = index.and_then(|index| self.account()?.servers.get(index)).cloned();
        let first = server.as_ref().map(|server| server.game).unwrap_or(game);
        let games = self.known_games(first);
        self.set_games(&games);
        let text = format!("For {}", self.name());
        let title = if server.is_some() { "Edit pinned server" } else { "Pin a server" };
        let server = server.unwrap_or_default();
        self.ui(|state| {
            state.set_field_a(server.name.into());
            state.set_field_b(server.link.into());
            state.set_dialog_edit(index.is_some());
        });
        self.show(Dialog::Server, title, &text, "Save server", Pending::Server { index, games });
    }

    fn remove_server(&mut self) {
        let Pending::Server { index: Some(index), .. } = self.pending else {
            return;
        };
        let current = self.current;
        self.data.accounts[current].servers.remove(index);
        self.save();
        self.close_dialog();
        self.render_home();
    }

    fn open_link(&mut self, text: &str) {
        if text.trim().is_empty() || self.account().is_none() {
            return;
        }
        if let Some(link) = links::parse(text) {
            self.join_link(link);
        } else if let Some(page) = links::page(text) {
            self.show(Dialog::Join, "Checking the link", "", "", Pending::Page(page.clone()));
            self.render_join();
            let _ = self.api.send(Ask::Page(page));
        } else {
            self.show(Dialog::Message, "That link won't work", "Paste a link to a Roblox game or server. Links from RoPro, RoGold and similar tools work too.", "", Pending::Nothing);
        }
    }

    fn join_link(&mut self, link: links::Link) {
        let account = self.data.accounts[self.current].id.clone();
        self.launch(vec![Launch {
            account,
            target: Target::Link(link),
        }]);
    }

    fn show_join(&mut self, account: String, link: &links::Link) {
        if link.place != 0 {
            let _ = self.api.send(Ask::Place(link.place));
        }
        self.show(Dialog::Join, "You're about to join", "Opening Roblox…", "", Pending::Join { account, place: link.place });
        self.render_join();
    }

    fn found_place(&mut self, opened: &str, found: u64) {
        if let Pending::Join { account, place } = &mut self.pending
            && *place == 0
            && account == opened
        {
            *place = found;
            let _ = self.api.send(Ask::Place(found));
        }
    }

    fn render_join(&mut self) {
        let (place, waiting) = match &self.pending {
            Pending::Page(_) => (0, "Finding the server…"),
            Pending::Join { place, .. } => (*place, "Finding the game…"),
            _ => return,
        };
        let game = self.places.iter().find(|(known, _)| *known == place).map(|(_, game)| *game);
        let name = game.and_then(|game| self.data.games.get(&game)).map(|game| game.name.clone());
        let name = name.filter(|name| !name.is_empty()).unwrap_or(waiting.into());
        let file = game.map(|game| api::hero_file(&self.folder, game));
        let scale = self.scale();
        let art = art::banner(file.as_deref(), (JOIN_ART.0 * scale) as u32, (JOIN_ART.1 * scale) as u32, 16.0 * scale);
        self.ui(|state| {
            state.set_join_name(name.into());
            state.set_join_art(art);
        });
    }

    fn cancel_join(&mut self) {
        let Pending::Join { account, .. } = &self.pending else {
            return;
        };
        self.queue.waiting.retain(|launch| launch.account != *account);
        let opening = self.queue.step == Step::Opening && self.queue.current.as_ref().is_some_and(|launch| launch.account == *account);
        if opening {
            self.helper = None;
            self.queue.finish();
            self.advance();
        }
        self.render_sessions();
    }

    fn close_join(&mut self) {
        let current = self.queue.current.as_ref().map(|launch| &launch.account);
        if matches!(&self.pending, Pending::Join { account, .. } if Some(account) == current) {
            self.close_dialog();
        }
    }

    fn submit(&mut self) {
        let mut fields = (String::new(), String::new(), 0, false, false);
        let mut more = (false, false);
        self.ui(|state| {
            fields = (
                state.get_field_a().trim().to_string(),
                state.get_field_b().trim().to_string(),
                state.get_games_index().max(0) as usize,
                state.get_flag_a(),
                state.get_flag_b(),
            );
            more = (state.get_flag_c(), state.get_flag_d());
        });
        let (first, second, picked, flag_a, flag_b) = fields;

        match self.pending.clone() {
            Pending::Nothing => self.close_dialog(),
            Pending::Page(_) | Pending::Join { .. } => {}
            Pending::Settings => {
                self.data.compact = flag_a;
                self.data.tray = flag_b;
                (self.data.quiet, self.data.alerts) = more;
                self.update_sound();
                self.save();
                self.close_dialog();
                self.render_accounts();
            }
            Pending::Account(Some(index)) => {
                self.data.accounts[index].nickname = first;
                self.save();
                self.close_dialog();
                self.render();
            }
            Pending::Account(None) => {
                let id = format!("account{}", clock::now());
                self.data.accounts.push(Account {
                    id,
                    nickname: first,
                    ..Account::default()
                });
                self.save();
                self.close_dialog();
                self.ui(|state| state.set_web(true));
                self.select(self.data.accounts.len() - 1);
            }
            Pending::Remove(index) => {
                self.close_dialog();
                self.remove_account(index);
            }
            Pending::Server { index, games } => self.save_server(index, first, second, games.get(picked).copied().unwrap_or(0)),
            Pending::Blocked(_) => {
                self.ui(|state| {
                    state.set_dialog_text("Closing Roblox…".into());
                    state.set_dialog_ok("".into());
                });
                for process in sessions::processes() {
                    sessions::stop(process);
                }
            }
            Pending::Update => self.start_update(),
            Pending::Switch(launches) => {
                self.close_dialog();
                self.begin(launches);
            }
            Pending::Multi { host, games } => {
                let chosen: Vec<usize> = self.choices().iter().filter(|choice| choice.checked).map(|choice| choice.account as usize).collect();
                if chosen.is_empty() {
                    return;
                }
                self.close_dialog();
                self.launch_many(host, games.get(picked).copied().unwrap_or(0), chosen, flag_a);
            }
        }
    }

    fn launch_many(&mut self, host: Option<Live>, game: u64, chosen: Vec<usize>, together: bool) {
        let place = self.data.games.get(&game).map(|game| game.place).unwrap_or(0);
        let mut leader = None;
        let mut launches = Vec::new();
        for index in chosen {
            let account = &self.data.accounts[index];
            let target = match (&host, leader) {
                (Some(host), _) => Target::Server {
                    place: host.place,
                    server: host.server.clone(),
                },
                (None, Some(user)) if together => Target::With { user, place },
                _ => Target::Game { place },
            };
            leader = leader.or(Some(account.user_id));
            launches.push(Launch {
                account: account.id.clone(),
                target,
            });
        }
        self.launch(launches);
    }

    fn save_server(&mut self, index: Option<usize>, name: String, text: String, game: u64) {
        let link = links::parse(&text);
        if !text.is_empty() && link.is_none() {
            self.toast("Paste a private server link from roblox.com");
            return;
        }
        if text.is_empty() && game == 0 {
            self.toast("Add a private server link first");
            return;
        }
        let place = link.map(|link| link.place).unwrap_or(0);
        let fallback = if game == 0 { "Private server".into() } else { self.game_name(game) };
        let server = Server {
            name: if name.is_empty() { fallback } else { name },
            game,
            link: text,
        };
        let current = self.current;
        let servers = &mut self.data.accounts[current].servers;
        match index {
            Some(index) => servers[index] = server,
            None => servers.push(server),
        }
        if place != 0 {
            let _ = self.api.send(Ask::Place(place));
        }
        self.save();
        self.close_dialog();
        self.render_home();
    }

    fn remove_account(&mut self, index: usize) {
        let account = self.data.accounts.remove(index);
        if self.tab.as_ref().is_some_and(|(id, _)| *id == account.id) {
            self.close_tab();
        }
        self.queue.waiting.retain(|launch| launch.account != account.id);
        self.forget_drops(|drop| drop.account == account.id);
        self.private.retain(|private| private.account != account.id);
        self.save();
        self.current = if self.current > index { self.current - 1 } else { self.current.min(self.data.accounts.len().saturating_sub(1)) };
        self.ui(|state| state.set_web(false));
        self.select(self.current);
        self.render_accounts();

        let Some(window) = self.ui.upgrade().and_then(|ui| window::handle(&ui)) else {
            return;
        };
        let handlers = Handlers {
            launch: Box::new(|_| {}),
            loaded: Box::new(|_| {}),
            said: Box::new(|_| {}),
        };
        let name = account.name().to_string();
        browser::create(window, &self.folder, &account.id, handlers, move |browser| {
            let removed = browser.and_then(|browser| browser.delete_profile());
            later(move |app| {
                if removed.is_err() {
                    app.toast(&format!("{name} was removed, but its saved sign-in could not be deleted"));
                }
            });
        });
    }

    fn play(&mut self, game: u64) {
        let Some(account) = self.account() else {
            return;
        };
        let account = account.id.clone();
        let place = self.data.games.get(&game).map(|game| game.place).unwrap_or(0);
        if place == 0 {
            self.request_game(game);
            self.toast("Still loading this game. Try again in a moment.");
            return;
        }
        self.launch(vec![Launch {
            account,
            target: Target::Game { place },
        }]);
    }

    fn join(&mut self, index: usize) {
        let (Some(host), Some(account)) = (self.live_of(index), self.account()) else {
            return;
        };
        let account = account.id.clone();
        self.launch(vec![Launch {
            account,
            target: Target::Server {
                place: host.place,
                server: host.server,
            },
        }]);
    }

    fn join_server(&mut self, index: usize) {
        let Some(server) = self.account().and_then(|account| account.servers.get(index)).cloned() else {
            return;
        };
        match links::parse(&server.link) {
            Some(link) => self.join_link(link),
            None => self.play(server.game),
        }
    }

    fn stop_account(&mut self, index: usize) {
        let Some(live) = self.live_of(index) else {
            return;
        };
        sessions::stop(live.process);
        let name = self.data.accounts[index].name().to_string();
        self.toast(&format!("Closed {name}'s game"));
    }

    fn launch(&mut self, launches: Vec<Launch>) {
        if !self.lock.is_held() {
            self.show_blocked(launches);
            return;
        }
        let busy: Vec<String> = launches
            .iter()
            .filter_map(|launch| self.index_of(&launch.account))
            .filter(|index| self.live_of(*index).is_some())
            .map(|index| self.data.accounts[index].name().to_string())
            .collect();
        if busy.is_empty() {
            self.begin(launches);
            return;
        }
        let text = format!("This closes the game {} is playing now.", busy.join(", "));
        let text = if busy.len() > 1 { text.replace("the game", "the games").replace(" is ", " are ") } else { text };
        self.show(Dialog::Confirm, "Switch games?", &text, "Switch and play", Pending::Switch(launches));
    }

    fn begin(&mut self, launches: Vec<Launch>) {
        for launch in &launches {
            if !matches!(launch.target, Target::Player(_)) {
                self.close_game(&launch.account);
            }
        }
        if let [Launch { account, target: Target::Link(link) }] = launches.as_slice() {
            self.show_join(account.clone(), link);
        }
        self.queue.waiting.extend(launches);
        self.advance();
    }

    fn advance(&mut self) {
        if self.queue.step == Step::Joining {
            let user = self.queue.current.as_ref().and_then(|launch| self.index_of(&launch.account)).map(|index| self.data.accounts[index].user_id);
            let joined = user.is_some_and(|user| self.live.iter().any(|live| live.user == user));
            let expired = clock::now() - self.queue.since > JOIN_LIMIT;
            if !joined && !expired {
                self.check_queue_later();
                return;
            }
            self.queue.finish();
            self.render_sessions();
        }
        if self.queue.step == Step::Opening {
            return;
        }

        let Some(mut launch) = self.queue.waiting.pop_front() else {
            self.queue_timer.stop();
            return;
        };
        let Some(index) = self.index_of(&launch.account) else {
            self.advance();
            return;
        };
        if let Target::With { user, place } = launch.target {
            launch.target = match self.live.iter().find(|live| live.user == user) {
                Some(leader) => Target::Server {
                    place: leader.place,
                    server: leader.server.clone(),
                },
                None => Target::Game { place },
            };
        }

        let name = self.data.accounts[index].name().to_string();
        match &launch.target {
            Target::Link(_) => {}
            Target::Player(player) => self.toast(&format!("Checking if {name} can join {}…", player.name)),
            _ => self.toast(&format!("Starting Roblox as {name}…")),
        }
        self.open_helper(launch, name);
    }

    fn check_queue_later(&self) {
        self.queue_timer.start(TimerMode::SingleShot, Duration::from_secs(2), || {
            with(|app| app.advance());
        });
    }

    fn open_helper(&mut self, launch: Launch, name: String) {
        let Some(window) = self.ui.upgrade().and_then(|ui| window::handle(&ui)) else {
            return;
        };
        self.queue.number += 1;
        self.queue.step = Step::Opening;
        self.queue.since = clock::now();
        self.queue.current = Some(launch.clone());
        let number = self.queue.number;

        let script = launch.target.script();
        let account = launch.account.clone();
        let handlers = Handlers {
            launch: Box::new(move |uri| {
                later(move |app| app.helper_launched(number, uri));
            }),
            loaded: Box::new(move |user| {
                let script = script.clone();
                let account = account.clone();
                later(move |app| app.helper_loaded(number, &account, user, script));
            }),
            said: Box::new(move |text| {
                later(move |app| app.helper_said(number, &text));
            }),
        };

        let page = launch.target.page();
        browser::create(window, &self.folder, &launch.account, handlers, move |browser| {
            later(move |app| match browser {
                Ok(browser) if app.queue.number == number => {
                    browser.show(false);
                    browser.open(&page);
                    app.helper = Some(browser);
                }
                Ok(_) => {}
                Err(_) => app.helper_failed(number, "Roster could not start its browser. Install the Microsoft Edge WebView2 runtime."),
            });
        });

        Timer::single_shot(Duration::from_secs(LAUNCH_LIMIT as u64), move || {
            with(|app| app.helper_failed(number, &format!("Roblox did not start for {name}. Try again, or press Play on the Roblox tab.")));
        });
    }

    fn helper_loaded(&mut self, number: u32, account: &str, user: Option<User>, script: Option<String>) {
        if self.queue.number != number || self.queue.step != Step::Opening {
            return;
        }
        let Some(user) = user else {
            let index = self.index_of(account);
            let name = index.map(|index| self.data.accounts[index].name().to_string()).unwrap_or_default();
            self.queue.waiting.clear();
            self.helper_failed(number, &format!("{name} is signed out. Sign in here, then try again."));
            if let Some(index) = index {
                self.ui(|state| state.set_web(true));
                self.select(index);
            }
            return;
        };
        let page = links::parse(&user.page).filter(|page| page.place != 0);
        self.signed_in(account, user);
        if let Some(page) = &page {
            self.found_place(account, page.place);
        }
        let play = page.filter(|page| !page.private).and_then(|page| Target::Link(page).script());
        if let (Some(helper), Some(script)) = (&self.helper, script.or(play)) {
            helper.run(&script);
        }
    }

    fn helper_said(&mut self, number: u32, text: &str) {
        let refusal = match self.queue.current.as_ref().map(|launch| &launch.target) {
            Some(Target::Player(player)) => player.refusal(text),
            _ => None,
        };
        if let Some(refusal) = refusal {
            self.helper_failed(number, &refusal);
        }
    }

    fn helper_launched(&mut self, number: u32, uri: String) {
        if self.queue.number != number || self.queue.step != Step::Opening {
            return;
        }
        if let Some(Launch { account, target: Target::Player(player) }) = self.queue.current.clone() {
            self.close_game(&account);
            let _ = self.api.send(Ask::Avatar(player.user_id));
            self.toast(&format!("Joining {}…", player.name));
            self.data.add_player(player);
            self.save();
            self.render_players();
        }
        self.helper = None;
        self.close_join();
        if !window::open_link(&uri) {
            self.helper_failed(number, "Windows could not open Roblox. Check that Roblox is installed.");
            return;
        }
        if let Some(Launch { account, target }) = self.queue.current.clone() {
            self.private.retain(|private| private.account != account);
            if let Target::Link(link) = target
                && link.private
            {
                self.private.push(PrivateGame { account, link, game: 0 });
            }
        }
        self.queue.step = Step::Joining;
        self.queue.since = clock::now();
        self.check_queue_later();
    }

    fn helper_failed(&mut self, number: u32, text: &str) {
        if self.queue.number != number || self.queue.step != Step::Opening {
            return;
        }
        self.helper = None;
        self.close_join();
        let account = self.queue.current.as_ref().map(|launch| launch.account.clone());
        if let Some(drop) = self.drops.iter_mut().find(|drop| Some(&drop.account) == account.as_ref()) {
            drop.tried = false;
        }
        self.queue.finish();
        self.toast(text);
        self.render_sessions();
        self.advance();
    }

    fn signed_in(&mut self, account: &str, user: User) {
        let id = user.id.parse().unwrap_or(0);
        let Some(index) = self.index_of(account) else {
            return;
        };
        let known = &mut self.data.accounts[index];
        if id == 0 || (known.user_id == id && known.username == user.name) {
            return;
        }
        known.user_id = id;
        known.username = user.name;
        let _ = self.api.send(Ask::Avatar(id));
        self.save();
        self.render();
    }

    fn open_tab(&mut self, web: bool) {
        self.ui(|state| state.set_web(web));
        if !web {
            self.close_tab();
            return;
        }
        let Some(id) = self.account().map(|account| account.id.clone()) else {
            return;
        };
        if self.tab.as_ref().is_some_and(|(open, _)| *open == id) || self.tab_opening.as_ref() == Some(&id) {
            return;
        }
        let Some(window) = self.ui.upgrade().and_then(|ui| window::handle(&ui)) else {
            return;
        };
        self.close_tab();
        self.tab_opening = Some(id.clone());
        self.ui(|state| state.set_web_status("Opening Roblox…".into()));

        let account = id.clone();
        let handlers = Handlers {
            launch: Box::new(|uri| {
                later(move |app| app.tab_launched(&uri));
            }),
            loaded: Box::new(move |user| {
                let account = account.clone();
                later(move |app| {
                    if let Some(user) = user {
                        app.signed_in(&account, user);
                    }
                });
            }),
            said: Box::new(|_| {}),
        };
        browser::create(window, &self.folder, &id.clone(), handlers, move |browser| {
            later(move |app| {
                if app.tab_opening.as_ref() != Some(&id) {
                    return;
                }
                app.tab_opening = None;
                match browser {
                    Ok(browser) => {
                        browser.place(app.tab_area);
                        browser.open(HOME_PAGE);
                        let mut free = true;
                        app.ui(|state| free = state.get_dialog() == Dialog::None);
                        browser.show(free);
                        app.tab = Some((id, browser));
                    }
                    Err(_) => app.ui(|state| state.set_web_status("Install the Microsoft Edge WebView2 runtime to use this tab.".into())),
                }
            });
        });
    }

    fn tab_launched(&mut self, uri: &str) {
        if !self.lock.is_held() {
            self.show_blocked(Vec::new());
            return;
        }
        if let Some(live) = self.live_of(self.current) {
            sessions::stop(live.process);
        }
        let account = self.account().map(|account| account.id.clone()).unwrap_or_default();
        self.private.retain(|private| private.account != account);
        if let Some(drop) = self.drops.iter().find(|drop| drop.account == account && !drop.closed) {
            sessions::stop(drop.live.process);
        }
        if window::open_link(uri) {
            self.toast(&format!("Starting Roblox as {}…", self.name()));
        } else {
            self.toast("Windows could not open Roblox. Check that Roblox is installed.");
        }
    }

    fn close_tab(&mut self) {
        self.tab = None;
        self.tab_opening = None;
    }

    fn move_tab(&mut self, x: f32, y: f32, width: f32, height: f32) {
        let scale = self.scale();
        self.tab_area = RECT {
            left: (x * scale).round() as i32,
            top: (y * scale).round() as i32,
            right: ((x + width) * scale).round() as i32,
            bottom: ((y + height) * scale).round() as i32,
        };
        if let Some((_, tab)) = &self.tab {
            tab.place(self.tab_area);
        }
    }
}

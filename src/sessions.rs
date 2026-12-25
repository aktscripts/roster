use crate::clock;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{FILE_NOTIFY_CHANGE_FILE_NAME, FindFirstChangeNotificationW, FindNextChangeNotification};
use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
use windows::Win32::System::Threading::{GetProcessTimes, INFINITE, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess, WaitForMultipleObjects, WaitForSingleObject};
use windows::core::HSTRING;

const PROCESS: &str = "RobloxPlayerBeta.exe";
const POLL: u32 = 1000;
const MOST_HANDLES: usize = 64;
const START_WINDOW: i64 = 15;
const LEAVE_WINDOW: i64 = 10;
const RETURN_WINDOW: i64 = 5;

static STOPPED: Mutex<Vec<u32>> = Mutex::new(Vec::new());

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Live {
    pub process: u32,
    pub user: u64,
    pub game: u64,
    pub place: u64,
    pub server: String,
    pub started: i64,
}

pub enum Event {
    Changed(Vec<Live>),
    Ended(Live, i64),
    Lost { live: Live, closed: bool },
}

#[derive(Default)]
struct Log {
    path: PathBuf,
    position: u64,
    partial: String,
    live: Option<Live>,
    leaving: i64,
    lost: Option<(Live, i64)>,
}

impl Log {
    fn read(&mut self, process: u32) -> Vec<(Live, i64)> {
        let first = self.position == 0;
        let mut text = String::new();
        if let Ok(mut file) = File::open(&self.path) {
            let mut bytes = Vec::new();
            if file.seek(SeekFrom::Start(self.position)).is_ok() && file.read_to_end(&mut bytes).is_ok() {
                self.position += bytes.len() as u64;
                text = String::from_utf8_lossy(&bytes).into_owned();
            }
        }

        self.partial.push_str(&text);
        let Some(end) = self.partial.rfind('\n') else {
            return Vec::new();
        };
        let lines = self.partial[..end].to_string();
        self.partial.drain(..=end);

        let mut ended = Vec::new();
        for line in lines.lines() {
            self.line(line, process, &mut ended);
        }
        if first {
            self.lost = None;
        }
        ended
    }

    fn line(&mut self, line: &str, process: u32, ended: &mut Vec<(Live, i64)>) {
        if let Some((_, rest)) = line.split_once("! Joining game '") {
            self.finish(line, ended);
            self.lost = None;
            let server = rest.split('\'').next().unwrap_or("").to_string();
            self.live = Some(Live {
                process,
                server,
                place: number(rest, "place "),
                started: clock::parse(line).unwrap_or_else(clock::now),
                ..Live::default()
            });
        } else if line.contains("Report game_join_loadtime:") {
            if let Some(live) = &mut self.live {
                live.user = number(line, "userid:");
                live.game = number(line, "universeid:");
            }
        } else if line.contains("leaveUGCGameInternal") {
            self.leaving = time(line);
            self.lost = None;
            self.finish(line, ended);
        } else if line.contains("doTeleport:") {
            self.leaving = time(line);
        } else if line.contains("Time to disconnect replication data") {
            let live = self.live.clone().filter(|live| live.user != 0);
            if let Some(live) = live
                && time(line) - self.leaving > LEAVE_WINDOW
            {
                self.lost = Some((live, time(line)));
            }
            self.finish(line, ended);
        }
    }

    fn take_lost(&mut self, now: i64) -> Option<Live> {
        self.lost.take_if(|(_, since)| now - *since >= RETURN_WINDOW).map(|(live, _)| live)
    }

    fn finish(&mut self, line: &str, ended: &mut Vec<(Live, i64)>) {
        if let Some(live) = self.live.take()
            && live.user != 0
        {
            ended.push((live, time(line)));
        }
    }
}

fn time(line: &str) -> i64 {
    clock::parse(line).unwrap_or_else(clock::now)
}

fn number(text: &str, name: &str) -> u64 {
    let Some((_, rest)) = text.split_once(name) else {
        return 0;
    };
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().unwrap_or(0)
}

pub fn processes() -> Vec<u32> {
    let mut found = Vec::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return found;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let end = entry.szExeFile.iter().position(|letter| *letter == 0).unwrap_or(0);
            if String::from_utf16_lossy(&entry.szExeFile[..end]).eq_ignore_ascii_case(PROCESS) {
                found.push(entry.th32ProcessID);
            }
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    found
}

fn start_time(process: u32) -> Option<i64> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
        let mut created = FILETIME::default();
        let mut other = [FILETIME::default(); 3];
        let [exit, kernel, user] = &mut other;
        let result = GetProcessTimes(handle, &mut created, exit, kernel, user);
        let _ = CloseHandle(handle);
        result.ok()?;
        let ticks = ((created.dwHighDateTime as i64) << 32) | created.dwLowDateTime as i64;
        Some(ticks / 10_000_000 - 11_644_473_600)
    }
}

pub fn stop(process: u32) {
    if !processes().contains(&process) {
        return;
    }
    if let Ok(mut stopped) = STOPPED.lock() {
        stopped.push(process);
    }
    unsafe {
        if let Ok(handle) = OpenProcess(PROCESS_TERMINATE, false, process) {
            let _ = TerminateProcess(handle, 0);
            let _ = CloseHandle(handle);
        }
    }
}

fn was_stopped(process: u32) -> bool {
    STOPPED.lock().is_ok_and(|mut stopped| {
        let before = stopped.len();
        stopped.retain(|other| *other != process);
        stopped.len() < before
    })
}

fn log_time(path: &Path) -> Option<i64> {
    let name = path.file_name()?.to_str()?;
    if !name.contains("_Player_") || name.contains("CrashHandler") {
        return None;
    }
    clock::parse(name.split('_').nth(1)?)
}

fn find_log(folder: &Path, started: i64, taken: &HashMap<u32, Log>) -> Option<PathBuf> {
    fs::read_dir(folder)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| !taken.values().any(|log| log.path == *path))
        .filter_map(|path| Some((log_time(&path)? - started, path)))
        .filter(|(gap, _)| (-2..=START_WINDOW).contains(gap))
        .min_by_key(|(gap, _)| gap.abs())
        .map(|(_, path)| path)
}

fn open_change_handle(folder: &Path) -> HANDLE {
    let folder = HSTRING::from(folder.as_os_str());
    unsafe { FindFirstChangeNotificationW(&folder, false, FILE_NOTIFY_CHANGE_FILE_NAME).unwrap_or(INVALID_HANDLE_VALUE) }
}

fn watched(process: u32) -> Option<HANDLE> {
    unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok() }
}

fn has_closed(handle: HANDLE) -> bool {
    unsafe { WaitForSingleObject(handle, 0) == WAIT_OBJECT_0 }
}

struct Watcher {
    folder: PathBuf,
    running: HashMap<u32, HANDLE>,
    logs: HashMap<u32, Log>,
}

impl Watcher {
    fn find_processes(&mut self) {
        for process in processes() {
            if self.running.contains_key(&process) {
                continue;
            }
            if let Some(handle) = watched(process) {
                self.running.insert(process, handle);
            }
        }
        for process in self.running.keys() {
            if self.logs.contains_key(process) {
                continue;
            }
            let path = start_time(*process).and_then(|started| find_log(&self.folder, started, &self.logs));
            if let Some(path) = path {
                self.logs.insert(*process, Log { path, ..Log::default() });
            }
        }
    }

    fn read_logs(&mut self) -> (Vec<(Live, i64)>, Vec<(Live, bool)>) {
        let mut ended = Vec::new();
        let mut lost = Vec::new();
        for (process, log) in &mut self.logs {
            ended.extend(log.read(*process));
            lost.extend(log.take_lost(clock::now()).map(|live| (live, false)));
        }

        let closed: Vec<u32> = self.running.iter().filter(|(_, handle)| has_closed(**handle)).map(|(process, _)| *process).collect();
        for process in closed {
            if let Some(handle) = self.running.remove(&process) {
                unsafe {
                    let _ = CloseHandle(handle);
                }
            }
            let stopped = was_stopped(process);
            let Some(mut log) = self.logs.remove(&process) else {
                continue;
            };
            ended.extend(log.read(process));
            let mut gone = log.lost.take().map(|(live, _)| live);
            if let Some(live) = log.live.filter(|live| live.user != 0) {
                ended.push((live.clone(), clock::now()));
                gone = Some(live);
            }
            if !stopped {
                lost.extend(gone.map(|live| (live, true)));
            }
        }
        (ended, lost)
    }

    fn live(&self) -> Vec<Live> {
        let mut live: Vec<Live> = self.logs.values().filter_map(|log| log.live.clone()).filter(|live| live.user != 0).collect();
        live.sort_by_key(|live| (live.started, live.process));
        live
    }
}

pub fn watch(folder: PathBuf, send: impl Fn(Event) + Send + 'static) {
    thread::spawn(move || {
        let mut change = open_change_handle(&folder);
        while change == INVALID_HANDLE_VALUE {
            thread::sleep(Duration::from_secs(5));
            change = open_change_handle(&folder);
        }

        let mut watcher = Watcher {
            folder,
            running: HashMap::new(),
            logs: HashMap::new(),
        };
        let mut last = Vec::new();
        watcher.find_processes();

        loop {
            let (ended, lost) = watcher.read_logs();
            for (live, end) in ended {
                send(Event::Ended(live, end));
            }
            for (live, closed) in lost {
                send(Event::Lost { live, closed });
            }
            let live = watcher.live();
            if live != last {
                last = live.clone();
                send(Event::Changed(live));
            }

            let mut handles = vec![change];
            handles.extend(watcher.running.values().take(MOST_HANDLES - 1));
            let wait = if watcher.running.is_empty() { INFINITE } else { POLL };
            let woken = unsafe { WaitForMultipleObjects(&handles, false, wait) };
            if woken == WAIT_OBJECT_0 {
                unsafe {
                    let _ = FindNextChangeNotification(change);
                }
                thread::sleep(Duration::from_millis(300));
                watcher.find_processes();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const JOIN: &str = "2026-12-23T21:32:36.793Z,1.7,1138,6 [FLog::Output] ! Joining game 'abc-1' place 127 at 1.2.3.4";
    const LOADED: &str = "2026-12-23T21:32:36.793Z,1.7,1138,6 [FLog::GameJoinLoadTime] Report game_join_loadtime: placeid:127, join_time:0.89, universeid:10774, referral_page:RequestGame, sid:x, clienttime:1.2, userid:42, ";
    const LEFT: &str = "2026-12-23T21:42:36.000Z,601,5394,6 [FLog::SingleSurfaceApp] leaveUGCGameInternal";
    const CLOSED: &str = "2026-12-23T21:42:36.100Z,601,5394,7 [FLog::Network] Time to disconnect replication data: 0.05";
    const TELEPORT: &str = "2026-12-23T21:42:35.900Z,601,5394,6,Info [FLog::UgcExperienceController] UgcExperienceController: doTeleport: url ";
    const REJOIN: &str = "2026-12-23T21:42:38.000Z,603,1138,6 [FLog::Output] ! Joining game 'abc-2' place 127 at 1.2.3.4";

    fn lost_after(lines: &[&str]) -> Option<Live> {
        let mut log = Log::default();
        for line in lines {
            log.line(line, 7, &mut Vec::new());
        }
        log.take_lost(clock::now())
    }

    #[test]
    fn notices_a_dropped_connection() {
        let live = lost_after(&[JOIN, LOADED, CLOSED]).unwrap();
        assert_eq!((live.process, live.user, live.server.as_str()), (7, 42, "abc-1"));
    }

    #[test]
    fn leaving_and_teleporting_are_not_drops() {
        assert_eq!(lost_after(&[JOIN, LOADED, LEFT, CLOSED]), None);
        assert_eq!(lost_after(&[JOIN, LOADED, TELEPORT, CLOSED]), None);
        assert_eq!(lost_after(&[JOIN, LOADED, CLOSED, REJOIN]), None);
        assert_eq!(lost_after(&[JOIN, LOADED, CLOSED, LEFT]), None);
        assert_eq!(lost_after(&[JOIN, CLOSED]), None);
    }

    #[test]
    fn waits_before_calling_it_a_drop() {
        let mut log = Log::default();
        for line in [JOIN, LOADED, CLOSED] {
            log.line(line, 7, &mut Vec::new());
        }
        let closed = clock::parse(CLOSED).unwrap();
        assert_eq!(log.take_lost(closed + 1), None);
        assert!(log.take_lost(closed + RETURN_WINDOW).is_some());
        assert_eq!(log.take_lost(closed + RETURN_WINDOW), None);
    }

    #[test]
    fn follows_a_game_from_join_to_leave() {
        let mut log = Log::default();
        let mut ended = Vec::new();
        log.line(JOIN, 7, &mut ended);
        assert_eq!(log.live.as_ref().unwrap().user, 0);
        log.line(LOADED, 7, &mut ended);
        let live = log.live.clone().unwrap();
        assert_eq!((live.process, live.user, live.game, live.place, live.server.as_str()), (7, 42, 10774, 127, "abc-1"));
        log.line(LEFT, 7, &mut ended);
        log.line(CLOSED, 7, &mut ended);
        assert!(log.live.is_none());
        assert_eq!(ended.len(), 1);
        assert_eq!(ended[0].1 - ended[0].0.started, 600);
    }

    #[test]
    fn a_teleport_ends_the_first_game() {
        let mut log = Log::default();
        let mut ended = Vec::new();
        for line in [JOIN, LOADED, JOIN, LOADED] {
            log.line(line, 7, &mut ended);
        }
        assert_eq!(ended.len(), 1);
        assert!(log.live.is_some());
    }

    #[test]
    fn ignores_crash_handler_logs() {
        assert!(log_time(Path::new("0.751.0.7511602_20261223T213302Z_Player_F73B2_CrashHandler_last.log")).is_none());
        assert_eq!(log_time(Path::new("0.751.0.7511602_20261223T213235Z_Player_CF254_last.log")), Some(1_798_061_555));
    }

    fn stamp(time: i64) -> String {
        let day = time - time % 86_400;
        let seconds = time % 86_400;
        for year in 2020..2100 {
            for date in 0..372 {
                let (month, date) = (date / 31 + 1, date % 31 + 1);
                if clock::from_parts(year, month, date, 0, 0, 0) == day {
                    return format!("{year}{month:02}{date:02}T{:02}{:02}{:02}Z", seconds / 3600, seconds / 60 % 60, seconds % 60);
                }
            }
        }
        String::new()
    }

    static TURN: Mutex<()> = Mutex::new(());

    fn play(name: &str, close: impl Fn(&mut std::process::Child)) -> Vec<Event> {
        let _turn = TURN.lock();
        let folder = std::env::temp_dir().join(format!("roster-test-{name}-{}", std::process::id()));
        let logs = folder.join("logs");
        fs::create_dir_all(&logs).unwrap();
        let program = folder.join(PROCESS);
        fs::copy("C:/Windows/System32/PING.EXE", &program).unwrap();

        let (send, events) = std::sync::mpsc::channel();
        watch(logs.clone(), move |event| {
            let _ = send.send(event);
        });
        thread::sleep(Duration::from_millis(200));

        let mut game = std::process::Command::new(&program).args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        let started = start_time(game.id()).unwrap();
        let name = format!("0.1_{}_Player_A1_last.log", stamp(started));
        fs::write(logs.join(name), format!("{JOIN}\n{LOADED}\n")).unwrap();

        let mut seen = vec![events.recv_timeout(Duration::from_secs(5)).unwrap()];
        close(&mut game);
        let _ = game.wait();
        while !matches!(seen.last(), Some(Event::Changed(live)) if live.is_empty()) {
            seen.push(events.recv_timeout(Duration::from_secs(5)).unwrap());
        }
        let _ = fs::remove_dir_all(&folder);
        seen
    }

    #[test]
    fn notices_a_game_open_and_close() {
        let seen = play("stop", |game| stop(game.id()));
        assert!(matches!(&seen[0], Event::Changed(live) if live.len() == 1 && live[0].user == 42));
        assert!(matches!(&seen[1], Event::Ended(live, _) if live.user == 42));
        assert!(matches!(&seen[2], Event::Changed(_)));
    }

    #[test]
    fn notices_a_crash() {
        let seen = play("crash", |game| game.kill().unwrap());
        assert!(seen.iter().any(|event| matches!(event, Event::Lost { live, closed: true } if live.user == 42)));
    }
}

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};
use windows::Win32::Media::Audio::{DEVICE_STATE_ACTIVE, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, eRender};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
use windows::core::Interface;

const TICK: Duration = Duration::from_millis(250);
const SCAN: Duration = Duration::from_secs(1);
const STOP_LIMIT: Duration = Duration::from_secs(2);

#[derive(Clone, Default)]
pub struct Wanted {
    pub games: Vec<(u32, bool)>,
    pub quiet: bool,
}

enum Order {
    Set(Wanted),
    Stop(Sender<()>),
}

pub struct Sound {
    orders: Sender<Order>,
}

impl Sound {
    pub fn start() -> Self {
        let (orders, received) = mpsc::channel();
        thread::spawn(move || run(received));
        Sound { orders }
    }

    pub fn set(&self, wanted: Wanted) {
        let _ = self.orders.send(Order::Set(wanted));
    }

    // Windows remembers a muted app after it closes, so every game is unmuted before Roster quits.
    pub fn stop(&self) {
        let (done, finished) = mpsc::channel();
        if self.orders.send(Order::Stop(done)).is_ok() {
            let _ = finished.recv_timeout(STOP_LIMIT);
        }
    }
}

struct Session {
    id: String,
    process: u32,
    volume: ISimpleAudioVolume,
}

impl Session {
    fn mute(&self, mute: bool) -> bool {
        unsafe { self.volume.GetMute().is_ok_and(|now| now.as_bool() == mute) || self.volume.SetMute(mute, std::ptr::null()).is_ok() }
    }
}

fn sessions() -> windows::core::Result<Vec<Session>> {
    let mut found = Vec::new();
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let devices = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        for device in 0..devices.GetCount()? {
            let Ok(manager) = devices.Item(device).and_then(|device| device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)) else {
                continue;
            };
            let list = manager.GetSessionEnumerator()?;
            for index in 0..list.GetCount()? {
                let Ok(control) = list.GetSession(index).and_then(|session| session.cast::<IAudioSessionControl2>()) else {
                    continue;
                };
                let (Ok(process), Ok(name), Ok(volume)) = (control.GetProcessId(), control.GetSessionInstanceIdentifier(), control.cast()) else {
                    continue;
                };
                let id = name.to_string().unwrap_or_default();
                CoTaskMemFree(Some(name.0 as *const _));
                found.push(Session { id, process, volume });
            }
        }
    }
    Ok(found)
}

fn foreground() -> u32 {
    let mut process = 0;
    unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut process));
    }
    process
}

fn choose_front(games: &[(u32, bool)], front: u32, foreground: u32) -> u32 {
    let playing = |process: u32| games.iter().any(|(game, _)| *game == process);
    if playing(foreground) {
        foreground
    } else if playing(front) {
        front
    } else {
        games.last().map(|(game, _)| *game).unwrap_or(0)
    }
}

fn targets(wanted: &Wanted, front: u32) -> HashMap<u32, bool> {
    wanted.games.iter().map(|(game, muted)| (*game, *muted || (wanted.quiet && *game != front))).collect()
}

#[derive(Default)]
struct Mixer {
    wanted: Wanted,
    front: u32,
    targets: HashMap<u32, bool>,
    applied: HashMap<String, bool>,
    scanned: Option<Instant>,
}

impl Mixer {
    fn update(&mut self) {
        if self.wanted.quiet {
            self.front = choose_front(&self.wanted.games, self.front, foreground());
        }
        let targets = targets(&self.wanted, self.front);
        let recent = self.scanned.is_some_and(|scanned| scanned.elapsed() < SCAN);
        if targets == self.targets && recent {
            return;
        }
        self.targets = targets;
        self.scanned = Some(Instant::now());

        // Each sound is set once per change, so the Windows volume mixer still works by hand.
        let Ok(sessions) = sessions() else {
            return;
        };
        self.applied.retain(|id, _| sessions.iter().any(|session| session.id == *id));
        for session in sessions {
            if let Some(mute) = self.targets.get(&session.process)
                && self.applied.get(&session.id) != Some(mute)
                && session.mute(*mute)
            {
                self.applied.insert(session.id, *mute);
            }
        }
    }

    fn release(&mut self) {
        for session in sessions().unwrap_or_default() {
            if self.applied.get(&session.id) == Some(&true) {
                session.mute(false);
            }
        }
    }
}

fn run(orders: Receiver<Order>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let mut mixer = Mixer::default();
    loop {
        let order = if mixer.wanted.games.is_empty() { orders.recv().map_err(|_| RecvTimeoutError::Disconnected) } else { orders.recv_timeout(TICK) };
        match order {
            Ok(Order::Set(wanted)) => mixer.wanted = wanted,
            Ok(Order::Stop(done)) => {
                mixer.release();
                let _ = done.send(());
                return;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        mixer.update();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAMES: [(u32, bool); 3] = [(1, false), (2, true), (3, false)];

    #[test]
    fn mutes_only_the_chosen_accounts() {
        let wanted = Wanted { games: GAMES.to_vec(), quiet: false };
        assert_eq!(targets(&wanted, 0), HashMap::from(GAMES));
    }

    #[test]
    fn quiet_leaves_one_game_audible() {
        let wanted = Wanted { games: GAMES.to_vec(), quiet: true };
        assert_eq!(targets(&wanted, 1), HashMap::from([(1, false), (2, true), (3, true)]));
        assert_eq!(targets(&wanted, 2), HashMap::from([(1, true), (2, true), (3, true)]));
    }

    #[test]
    fn keeps_the_last_game_when_another_app_is_in_front() {
        assert_eq!(choose_front(&GAMES, 1, 3), 3);
        assert_eq!(choose_front(&GAMES, 1, 99), 1);
        assert_eq!(choose_front(&GAMES, 50, 99), 3);
        assert_eq!(choose_front(&[], 1, 99), 0);
    }
}

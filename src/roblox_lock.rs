use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;
use windows::core::{PCWSTR, w};

const NAMES: [PCWSTR; 2] = [w!("ROBLOX_singletonMutex"), w!("ROBLOX_singletonEvent")];

pub struct RobloxLock {
    held: Vec<HANDLE>,
}

impl RobloxLock {
    pub fn new() -> Self {
        RobloxLock { held: Vec::new() }
    }

    pub fn is_held(&self) -> bool {
        self.held.len() == NAMES.len()
    }

    pub fn try_hold(&mut self) -> bool {
        if self.is_held() {
            return true;
        }
        for name in NAMES {
            match create(name) {
                Some(handle) => self.held.push(handle),
                None => {
                    self.release();
                    return false;
                }
            }
        }
        true
    }

    fn release(&mut self) {
        for handle in self.held.drain(..) {
            unsafe {
                let _ = CloseHandle(handle);
            }
        }
    }
}

pub fn create(name: PCWSTR) -> Option<HANDLE> {
    unsafe {
        let handle = CreateMutexW(None, true, name).ok()?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(handle);
            return None;
        }
        Some(handle)
    }
}

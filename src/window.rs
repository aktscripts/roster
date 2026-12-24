use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::ComponentHandle;
use std::path::PathBuf;
use windows::Win32::Foundation::{CloseHandle, HWND, WAIT_OBJECT_0};
use windows::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute};
use windows::Win32::System::Threading::{CreateEventW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent, WaitForSingleObject};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, SW_SHOWNORMAL, SetForegroundWindow};
use windows::core::{HSTRING, PCWSTR, w};

const SHOW_EVENT: PCWSTR = w!("RosterShow");

pub fn handle<T: ComponentHandle>(ui: &T) -> Option<HWND> {
    let handle = ui.window().window_handle();
    let handle = handle.window_handle().ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(window) => Some(HWND(window.hwnd.get() as *mut _)),
        _ => None,
    }
}

pub fn round_corners(window: HWND) {
    let corner = DWMWCP_ROUND;
    unsafe {
        let _ = DwmSetWindowAttribute(window, DWMWA_WINDOW_CORNER_PREFERENCE, &corner as *const _ as *const _, size_of_val(&corner) as u32);
    }
}

pub fn bring_forward(window: HWND) {
    unsafe {
        let _ = SetForegroundWindow(window);
    }
}

pub fn show_other_copy() {
    unsafe {
        if let Ok(event) = OpenEventW(EVENT_MODIFY_STATE, false, SHOW_EVENT) {
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            let _ = SetEvent(event);
            let _ = CloseHandle(event);
        }
    }
}

pub fn when_opened_again(action: impl Fn() + Send + 'static) {
    std::thread::spawn(move || unsafe {
        let Ok(event) = CreateEventW(None, false, false, SHOW_EVENT) else {
            return;
        };
        while WaitForSingleObject(event, INFINITE) == WAIT_OBJECT_0 {
            action();
        }
    });
}

pub fn open_roblox(uri: &str) -> bool {
    let result = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(uri), None, None, SW_SHOWNORMAL) };
    result.0 as usize > 32
}

pub fn choose_picture(window: HWND, chosen: impl FnOnce(PathBuf) + Send + 'static) {
    let window = window.0 as usize;
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let file = ask_for_picture(HWND(window as *mut _));
        unsafe {
            CoUninitialize();
        }
        if let Ok(file) = file {
            chosen(file);
        }
    });
}

fn ask_for_picture(window: HWND) -> windows::core::Result<PathBuf> {
    let pictures = COMDLG_FILTERSPEC {
        pszName: w!("Pictures"),
        pszSpec: w!("*.png;*.jpg;*.jpeg"),
    };
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetFileTypes(&[pictures])?;
        dialog.SetTitle(w!("Choose an app icon"))?;
        dialog.Show(Some(window))?;
        let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let file = PathBuf::from(name.to_string()?);
        CoTaskMemFree(Some(name.0 as *const _));
        Ok(file)
    }
}

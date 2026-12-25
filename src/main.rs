#![windows_subsystem = "windows"]

mod api;
mod app;
mod art;
mod browser;
mod clock;
mod launcher;
mod links;
mod notify;
mod roblox_lock;
mod sessions;
mod sound;
mod store;
mod updater;
mod window;

slint::include_modules!();

use slint::CloseRequestResponse;
use std::path::PathBuf;
use std::time::Duration;
use windows::core::w;

fn data_folder() -> PathBuf {
    let mut arguments = std::env::args_os().skip(1);
    if arguments.next().is_some_and(|name| name == "--data")
        && let Some(folder) = arguments.next()
    {
        return PathBuf::from(folder);
    }
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_default();
    base.join("Roster")
}

fn main() -> Result<(), slint::PlatformError> {
    let folder = data_folder();
    let own_data = std::env::args_os().len() > 1;
    let copy = if own_data { None } else { roblox_lock::create(w!("RosterApp")) };
    if !own_data && copy.is_none() {
        window::show_other_copy();
        return Ok(());
    }
    if let Err(error) = std::fs::create_dir_all(&folder) {
        return Err(format!("Could not create {}: {error}", folder.display()).into());
    }

    slint::BackendSelector::new().backend_name("winit".into()).renderer_name("software".into()).select()?;

    let ui = AppWindow::new()?;
    let tray = Tray::new()?;
    window_actions(&ui, &tray);
    app::start(&ui, &tray, folder);
    ui.show()?;

    finish_window(ui.as_weak());
    slint::run_event_loop_until_quit()?;
    app::stop();
    Ok(())
}

fn finish_window(weak: slint::Weak<AppWindow>) {
    slint::Timer::single_shot(Duration::from_millis(30), move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        match window::handle(&ui) {
            Some(window) => {
                window::round_corners(window);
                app::show_icon();
            }
            None => finish_window(weak),
        }
    });
}

fn open(ui: &AppWindow) {
    let _ = ui.show();
    ui.window().set_minimized(false);
    app::shown();
    if let Some(window) = window::handle(ui) {
        window::bring_forward(window);
    }
}

fn close(ui: &AppWindow) {
    if app::keeps_running() {
        app::hidden();
        let _ = ui.hide();
    } else {
        let _ = slint::quit_event_loop();
    }
}

fn window_actions(ui: &AppWindow, tray: &Tray) {
    let state = ui.global::<State>();

    let weak = ui.as_weak();
    state.on_minimize(move || {
        if let Some(ui) = weak.upgrade() {
            ui.window().set_minimized(true);
        }
    });

    let weak = ui.as_weak();
    state.on_maximize(move || {
        if let Some(ui) = weak.upgrade() {
            ui.window().set_maximized(!ui.window().is_maximized());
        }
    });

    let weak = ui.as_weak();
    state.on_close(move || {
        if let Some(ui) = weak.upgrade() {
            close(&ui);
        }
    });

    let weak = ui.as_weak();
    ui.window().on_close_requested(move || {
        if let Some(ui) = weak.upgrade() {
            close(&ui);
        }
        CloseRequestResponse::KeepWindowShown
    });

    let weak = ui.as_weak();
    tray.on_open(move || {
        if let Some(ui) = weak.upgrade() {
            open(&ui);
        }
    });

    let weak = ui.as_weak();
    window::when_opened_again(move || {
        let _ = weak.upgrade_in_event_loop(|ui| open(&ui));
    });

    let weak = ui.as_weak();
    tray.on_check(move || {
        if let Some(ui) = weak.upgrade() {
            open(&ui);
            app::show_updates();
        }
    });

    tray.on_quit(|| {
        let _ = slint::quit_event_loop();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::platform::software_renderer::MinimalSoftwareWindow;
    use slint::platform::{Clipboard, Key, Platform, PointerEventButton, WindowAdapter, WindowEvent};
    use slint::{LogicalPosition, ModelRc, SharedString, VecModel};
    use std::cell::RefCell;
    use std::rc::Rc;

    const INVITE: &str = "https://ropro.io/invite/ABC123";

    struct TestPlatform(Rc<MinimalSoftwareWindow>);

    impl Platform for TestPlatform {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
            Ok(self.0.clone())
        }

        fn clipboard_text(&self, _: Clipboard) -> Option<String> {
            Some(INVITE.into())
        }
    }

    fn open_window() -> AppWindow {
        let window = MinimalSoftwareWindow::new(Default::default());
        slint::platform::set_platform(Box::new(TestPlatform(window))).unwrap();
        let ui = AppWindow::new().unwrap();
        ui.show().unwrap();
        ui.window().set_size(slint::PhysicalSize::new(1280, 832));
        ui.window().dispatch_event(WindowEvent::WindowActiveChanged(true));
        ui.global::<State>().set_has_account(true);
        ui
    }

    fn click(ui: &AppWindow, x: f32, y: f32) {
        let position = LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        ui.window().dispatch_event(WindowEvent::PointerPressed { position, button });
        ui.window().dispatch_event(WindowEvent::PointerReleased { position, button });
    }

    fn press(ui: &AppWindow, text: impl Into<SharedString>) {
        let text = text.into();
        ui.window().dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        ui.window().dispatch_event(WindowEvent::KeyReleased { text });
    }

    fn press_with(ui: &AppWindow, modifier: Key, text: &str) {
        let held: SharedString = modifier.into();
        ui.window().dispatch_event(WindowEvent::KeyPressed { text: held.clone() });
        press(ui, text);
        ui.window().dispatch_event(WindowEvent::KeyReleased { text: held });
    }

    #[test]
    fn keyboard_shortcuts_work() {
        let ui = open_window();
        let log: Rc<RefCell<Vec<String>>> = Rc::default();
        let state = ui.global::<State>();
        state.set_accounts(ModelRc::new(VecModel::from(vec![AccountRow::default(); 3])));
        let seen = log.clone();
        state.on_switch_account(move |index| seen.borrow_mut().push(format!("switch {index}")));
        let seen = log.clone();
        state.on_search(move |text| seen.borrow_mut().push(format!("search {text}")));
        let seen = log.clone();
        state.on_search_enter(move || seen.borrow_mut().push("enter".into()));
        let seen = log.clone();
        state.on_close_dialog(move || seen.borrow_mut().push("close".into()));

        press_with(&ui, Key::Alt, "2");
        press_with(&ui, Key::Control, "k");
        press(&ui, "t");
        press(&ui, "r");
        press(&ui, Key::Return);
        press_with(&ui, Key::Alt, "3");
        state.set_dialog(Dialog::Settings);
        press_with(&ui, Key::Alt, "1");
        press(&ui, Key::Escape);

        assert_eq!(*log.borrow(), ["switch 1", "search t", "search tr", "enter", "search ", "switch 2", "close"]);
    }

    #[test]
    fn pasted_links_open_at_once() {
        let ui = open_window();
        let log: Rc<RefCell<Vec<String>>> = Rc::default();
        let seen = log.clone();
        ui.global::<State>().on_open_link(move |text| seen.borrow_mut().push(text.into()));

        click(&ui, 880.0, 82.0);
        for letter in "roblox.com/games/12".chars() {
            press(&ui, letter);
        }
        assert!(log.borrow().is_empty());
        press(&ui, Key::Return);
        press_with(&ui, Key::Control, "v");
        press_with(&ui, Key::Control, "v");
        assert_eq!(*log.borrow(), ["roblox.com/games/12", INVITE, INVITE]);
    }
}

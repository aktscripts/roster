use serde::Deserialize;
use std::path::Path;
use std::rc::Rc;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::Win32::Foundation::{E_POINTER, HWND, RECT};
use windows::core::{HSTRING, Interface, PWSTR, Result};

const READ_USER: &str = "(() => { const user = document.querySelector('meta[name=\"user-data\"]'); return user ? { id: user.dataset.userid, name: user.dataset.name, page: location.href } : null; })()";

#[derive(Clone, Debug, Deserialize)]
pub struct User {
    pub id: String,
    pub name: String,
    pub page: String,
}

pub struct Browser {
    controller: ICoreWebView2Controller,
    page: ICoreWebView2,
}

pub struct Handlers {
    pub launch: Box<dyn Fn(String)>,
    pub loaded: Box<dyn Fn(Option<User>)>,
    pub said: Box<dyn Fn(String)>,
}

impl Browser {
    pub fn place(&self, area: RECT) {
        unsafe {
            let _ = self.controller.SetBounds(area);
        }
    }

    pub fn show(&self, visible: bool) {
        unsafe {
            let _ = self.controller.SetIsVisible(visible);
        }
    }

    pub fn open(&self, url: &str) {
        unsafe {
            let _ = self.page.Navigate(&HSTRING::from(url));
        }
    }

    pub fn run(&self, script: &str) {
        unsafe {
            let done = ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(())));
            let _ = self.page.ExecuteScript(&HSTRING::from(script), &done);
        }
    }

    pub fn delete_profile(&self) -> Result<()> {
        unsafe {
            let profile = self.page.cast::<ICoreWebView2_13>()?.Profile()?;
            profile.cast::<ICoreWebView2Profile8>()?.Delete()
        }
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        unsafe {
            let _ = self.controller.Close();
        }
    }
}

pub fn create(window: HWND, folder: &Path, profile: &str, handlers: Handlers, ready: impl FnOnce(Result<Browser>) + 'static) {
    let folder = HSTRING::from(folder.join("browser").as_os_str());
    let profile = HSTRING::from(profile);
    let ready = Rc::new(std::cell::Cell::new(Some(ready)));
    let answer = {
        let ready = ready.clone();
        move |result: Result<Browser>| {
            if let Some(ready) = ready.take() {
                ready(result);
            }
        }
    };

    let failed = answer.clone();
    let environment_ready = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |error, environment| {
        let result = error.and_then(|_| environment.ok_or_else(|| E_POINTER.into()));
        match result {
            Ok(environment) => {
                let done = answer.clone();
                if let Err(error) = create_controller(window, &environment, &profile, handlers, done.clone()) {
                    done(Err(error));
                }
            }
            Err(error) => answer(Err(error)),
        }
        Ok(())
    }));

    let result = unsafe {
        let options: ICoreWebView2EnvironmentOptions = CoreWebView2EnvironmentOptions::default().into();
        CreateCoreWebView2EnvironmentWithOptions(None, &folder, &options, &environment_ready)
    };
    if let Err(error) = result {
        failed(Err(error));
    }
}

fn create_controller(window: HWND, environment: &ICoreWebView2Environment, profile: &HSTRING, handlers: Handlers, answer: impl Fn(Result<Browser>) + 'static) -> Result<()> {
    unsafe {
        let environment = environment.cast::<ICoreWebView2Environment10>()?;
        let options = environment.CreateCoreWebView2ControllerOptions()?;
        options.SetProfileName(profile)?;

        let done = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |error, controller| {
            let result = error
                .and_then(|_| controller.ok_or_else(|| E_POINTER.into()))
                .and_then(|controller| connect(controller, handlers));
            answer(result);
            Ok(())
        }));
        environment.CreateCoreWebView2ControllerWithOptions(window, &options, &done)
    }
}

fn connect(controller: ICoreWebView2Controller, handlers: Handlers) -> Result<Browser> {
    unsafe {
        let page = controller.CoreWebView2()?;
        let mut token = 0;
        let Handlers { launch, loaded, said } = handlers;
        let loaded = Rc::new(loaded);

        let on_launch = LaunchingExternalUriSchemeEventHandler::create(Box::new(move |_, event| {
            let Some(event) = event else { return Ok(()) };
            let mut uri = PWSTR::null();
            event.Uri(&mut uri)?;
            let uri = take_pwstr(uri);
            if uri.to_ascii_lowercase().starts_with("roblox-player:") {
                event.SetCancel(true)?;
                launch(uri);
            }
            Ok(())
        }));
        page.cast::<ICoreWebView2_18>()?.add_LaunchingExternalUriScheme(&on_launch, &mut token)?;

        let on_loaded = NavigationCompletedEventHandler::create(Box::new(move |page, _| {
            let Some(page) = page else { return Ok(()) };
            let loaded = loaded.clone();
            let done = ExecuteScriptCompletedHandler::create(Box::new(move |_, answer| {
                loaded(serde_json::from_str::<Option<User>>(&answer).unwrap_or(None));
                Ok(())
            }));
            page.ExecuteScript(&HSTRING::from(READ_USER), &done)
        }));
        page.add_NavigationCompleted(&on_loaded, &mut token)?;

        let on_said = WebMessageReceivedEventHandler::create(Box::new(move |_, event| {
            let Some(event) = event else { return Ok(()) };
            let mut text = PWSTR::null();
            if event.TryGetWebMessageAsString(&mut text).is_ok() {
                said(take_pwstr(text));
            }
            Ok(())
        }));
        page.add_WebMessageReceived(&on_said, &mut token)?;

        let on_window = NewWindowRequestedEventHandler::create(Box::new(|page, event| {
            if let (Some(page), Some(event)) = (page, event) {
                let mut uri = PWSTR::null();
                event.Uri(&mut uri)?;
                let uri = take_pwstr(uri);
                if uri.starts_with("https://www.roblox.com/") {
                    event.SetHandled(true)?;
                    page.Navigate(&HSTRING::from(uri))?;
                }
            }
            Ok(())
        }));
        page.add_NewWindowRequested(&on_window, &mut token)?;

        Ok(Browser { controller, page })
    }
}

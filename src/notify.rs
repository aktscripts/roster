use std::path::Path;
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{NotificationSetting, ToastActivatedEventArgs, ToastNotification, ToastNotificationManager};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW};
use windows::core::{HSTRING, IInspectable, Interface, Result, h};

const REJOIN: &str = "rejoin";
const PICTURE: &[u8] = include_bytes!("../ui/icons/roster.png");

fn app() -> &'static HSTRING {
    h!("aktscripts.Roster")
}

pub struct Notice(ToastNotification);

impl Notice {
    pub fn hide(&self) {
        if let Ok(notifier) = ToastNotificationManager::CreateToastNotifierWithId(app()) {
            let _ = notifier.Hide(&self.0);
        }
    }
}

fn set(name: &str, value: &str) {
    let key = HSTRING::from(format!("Software\\Classes\\AppUserModelId\\{}", app()));
    let text: Vec<u16> = value.encode_utf16().chain([0]).collect();
    unsafe {
        let _ = RegSetKeyValueW(HKEY_CURRENT_USER, &key, &HSTRING::from(name), REG_SZ.0, Some(text.as_ptr().cast()), size_of_val(text.as_slice()) as u32);
    }
}

pub fn register(folder: &Path) {
    let own = folder.join("icon.png");
    let picture = if own.exists() { own } else { folder.join("roster.png") };
    if !picture.exists() {
        let _ = std::fs::write(&picture, PICTURE);
    }
    set("DisplayName", "Roster");
    set("IconUri", &picture.to_string_lossy());
    if let Ok(history) = ToastNotificationManager::History() {
        let _ = history.ClearWithId(app());
    }
}

pub fn allowed() -> bool {
    let setting = ToastNotificationManager::CreateToastNotifierWithId(app()).and_then(|notifier| notifier.Setting());
    setting.is_ok_and(|setting| setting == NotificationSetting::Enabled)
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn layout(title: &str, text: &str, picture: &Path) -> String {
    let image = if picture.exists() {
        format!(r#"<image placement="appLogoOverride" hint-crop="circle" src="{}"/>"#, escape(&picture.to_string_lossy()))
    } else {
        String::new()
    };
    format!(
        r#"<toast launch="open"><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text>{image}</binding></visual><actions><action content="Rejoin" arguments="{REJOIN}"/></actions></toast>"#,
        escape(title),
        escape(text)
    )
}

pub fn show(title: &str, text: &str, picture: &Path, clicked: impl Fn(bool) + Send + 'static) -> Result<Notice> {
    let document = XmlDocument::new()?;
    document.LoadXml(&HSTRING::from(layout(title, text, picture)))?;
    let toast = ToastNotification::CreateToastNotification(&document)?;
    toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(move |_, details| {
        let pressed = details.ok()?.cast::<ToastActivatedEventArgs>()?.Arguments()?;
        clicked(pressed == REJOIN);
        Ok(())
    }))?;
    ToastNotificationManager::CreateToastNotifierWithId(app())?.Show(&toast)?;
    Ok(Notice(toast))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_cannot_break_the_layout() {
        let text = layout("<b> & \"me\"", "a < b", Path::new("missing.png"));
        assert!(text.contains("<text>&lt;b&gt; &amp; &quot;me&quot;</text><text>a &lt; b</text></binding>"));
        assert!(XmlDocument::new().unwrap().LoadXml(&HSTRING::from(text)).is_ok());
    }
}

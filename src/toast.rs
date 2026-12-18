const ID: &str = "com.ohmynotes.app";

pub fn show(title: &str, body: &str) -> windows::core::Result<()> {
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
    use windows::core::HSTRING;
    register();
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
    let doc = XmlDocument::new()?;
    doc.LoadXml(&HSTRING::from(format!("<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual></toast>", esc(title), esc(body))))?;
    let toast = ToastNotification::CreateToastNotification(&doc)?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(ID))?.Show(&toast)
}

fn register() {
    static DONE: std::sync::Once = std::sync::Once::new();
    DONE.call_once(|| {
        let icon = crate::store::Store::settings_dir().join("toast-icon.png");
        if !icon.exists() { let _ = std::fs::create_dir_all(icon.parent().unwrap()); let _ = std::fs::write(&icon, include_bytes!("../assets/branding/app-icon.png")); }
        let r = windows_registry::CURRENT_USER.create(format!(r"Software\Classes\AppUserModelId\{ID}")).and_then(|k| {
            k.set_string("DisplayName", "Oh My Notes")?;
            k.set_string("IconUri", icon.to_string_lossy().as_ref())
        });
        if let Err(e) = r { crate::logging::write(&format!("toast: register: {e}")) }
    });
}

//! What the web view may not do. Mail is shown inside it, and neither mail nor the
//! interface plays or records anything, so sound, video, camera and microphone are off.

/// Switch off every media feature of the window's web view.
#[cfg(target_os = "linux")]
pub fn deny_media(window: &tauri::WebviewWindow) {
    use webkit2gtk::{SettingsExt, WebViewExt};
    let applied = window.with_webview(|webview| {
        let view = webview.inner();
        view.set_is_muted(true);
        let Some(settings) = WebViewExt::settings(&view) else { return };
        settings.set_enable_media(false);
        settings.set_enable_webaudio(false);
        settings.set_enable_media_stream(false);
        settings.set_enable_mediasource(false);
        settings.set_enable_media_capabilities(false);
        settings.set_enable_encrypted_media(false);
        settings.set_enable_webrtc(false);
    });
    if let Err(e) = applied {
        eprintln!("Could not switch off sound and video in the window: {e}");
    }
}

#[cfg(not(target_os = "linux"))]
pub fn deny_media(_window: &tauri::WebviewWindow) {}

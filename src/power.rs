//! Économie de mémoire des webviews cachées (API WebView2, Windows uniquement).
//!
//! Trois niveaux, du plus léger au plus fort :
//! 1. `lower_memory` : le moteur vide ses caches, la page continue de tourner ;
//! 2. `suspend` : la page est gelée (scripts, minuteurs), elle reprend où elle en était ;
//! 3. destruction de la webview (faite par l'appelant) : toute la mémoire est rendue.
//!
//! Une version trop ancienne du moteur renvoie une erreur : on l'ignore, la page reste
//! simplement au niveau normal.

use wry::WebView;

#[cfg(all(windows, feature = "native"))]
mod imp {
    use super::WebView;
    use serde_json::{json, Value};
    use webview2_com::{Microsoft::Web::WebView2::Win32::*, TrySuspendCompletedHandler};
    use windows::core::{Interface, BOOL};
    use wry::{MemoryUsageLevel, WebViewExtWindows};

    pub fn lower_memory(view: &WebView) {
        let _ = view.set_memory_usage_level(MemoryUsageLevel::Low);
    }

    /// Gèle la page. La webview doit être cachée. Le moteur refuse de lui-même dans certains
    /// cas (page en cours d'utilisation) : ce n'est pas une erreur.
    pub fn suspend(view: &WebView) {
        // SAFETY : appels COM sur le thread principal, celui qui a créé la webview.
        let result = unsafe {
            view.webview()
                .cast::<ICoreWebView2_3>()
                .and_then(|v| v.TrySuspend(&TrySuspendCompletedHandler::create(Box::new(|_, _| Ok(())))))
        };
        if let Err(err) = result {
            eprintln!("Suspension impossible : {err}");
        }
    }

    pub fn wake(view: &WebView) {
        // SAFETY : voir `suspend`.
        unsafe {
            if let Ok(v) = view.webview().cast::<ICoreWebView2_3>() {
                let _ = v.Resume();
            }
        }
        let _ = view.set_memory_usage_level(MemoryUsageLevel::Normal);
    }

    /// État réel de la page, demandé au moteur (page « Diagnostic mémoire »).
    pub fn status(view: &WebView) -> Value {
        let (mut visible, mut suspended) = (BOOL::default(), BOOL::default());
        let mut level = COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL::default();
        let mut browser_pid = 0u32;
        // SAFETY : voir `suspend`.
        unsafe {
            let webview = view.webview();
            let visible = view.controller().IsVisible(&mut visible).ok().map(|_| visible.as_bool());
            let suspended =
                webview.cast::<ICoreWebView2_3>().and_then(|v| v.IsSuspended(&mut suspended)).ok().map(|_| suspended.as_bool());
            let low = webview
                .cast::<ICoreWebView2_19>()
                .and_then(|v| v.MemoryUsageTargetLevel(&mut level))
                .ok()
                .map(|_| level == COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW);
            let browser_pid = webview.BrowserProcessId(&mut browser_pid).ok().map(|_| browser_pid);
            json!({
                "visible": visible, "suspended": suspended, "low": low,
                "audio": is_playing_audio(view), "browserPid": browser_pid,
            })
        }
    }

    pub fn is_playing_audio(view: &WebView) -> bool {
        let mut playing = BOOL::default();
        // SAFETY : voir `suspend`.
        unsafe {
            view.webview()
                .cast::<ICoreWebView2_8>()
                .and_then(|v| v.IsDocumentPlayingAudio(&mut playing))
                .is_ok()
                && playing.as_bool()
        }
    }
}

#[cfg(not(all(windows, feature = "native")))]
mod imp {
    use super::WebView;
    pub fn lower_memory(_: &WebView) {}
    pub fn suspend(_: &WebView) {}
    pub fn wake(_: &WebView) {}
    pub fn status(_: &WebView) -> serde_json::Value {
        serde_json::json!({})
    }
    pub fn is_playing_audio(_: &WebView) -> bool {
        false
    }
}

pub use imp::{is_playing_audio, lower_memory, status, suspend, wake};

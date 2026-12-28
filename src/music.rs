//! Gestionnaire du lecteur musical, indépendant des fenêtres de navigation.
//!
//! Il possède LA webview musicale (une seule pour tout Nyx) :
//! - panneau ouvert : elle est posée dans la fenêtre Nyx concernée ;
//! - panneau fermé, ou plus aucune fenêtre : elle est « garée » dans une fenêtre hôte
//!   invisible, où la musique continue. Rien n'est rechargé (`SetParent` de Windows).
//!
//! Elle n'est détruite que par `shutdown` (commande Quitter).
//!
//! Hors Windows, wry ne sait pas déplacer une webview d'une fenêtre à l'autre : garée, elle
//! reste dans sa fenêtre, hors de la vue. Si cette fenêtre est détruite alors que d'autres
//! restent ouvertes, le lecteur est recréé à la même adresse à la prochaine ouverture.

use crate::{logical_rect, power, UserEvent};
use tao::event_loop::EventLoopWindowTarget;
use tao::window::Window;
use wry::{Rect, WebView};

pub struct MusicManager {
    // La webview est déclarée AVANT l'hôte : Rust détruit les champs dans cet ordre,
    // et la page doit disparaître avant la fenêtre qui la contient.
    view: Option<WebView>,
    /// Fenêtre invisible qui garde la webview en vie (Windows).
    host: Option<Window>,
    /// Fenêtre Nyx qui contient la webview (`None` = la fenêtre hôte).
    container: Option<u32>,
    /// Titre de la page (morceau en cours sur la plupart des services).
    pub title: String,
    /// Adresse à rouvrir si la webview a dû être détruite (hors Windows).
    last_url: Option<String>,
}

impl MusicManager {
    pub fn new(target: &EventLoopWindowTarget<UserEvent>) -> Self {
        Self { view: None, host: create_host(target), container: None, title: String::new(), last_url: None }
    }

    pub fn view(&self) -> Option<&WebView> {
        self.view.as_ref()
    }

    /// Adresse à charger quand il faut créer la webview.
    pub fn start_url(&self, service: &str) -> String {
        self.last_url.clone().unwrap_or_else(|| service.to_string())
    }

    /// Confie au gestionnaire la webview créée dans la fenêtre `key`.
    pub fn adopt(&mut self, view: WebView, key: u32) {
        debug_assert!(self.view.is_none(), "un seul lecteur musical à la fois");
        self.view = Some(view);
        self.container = Some(key);
        self.last_url = None;
    }

    /// Pose la webview existante dans la fenêtre `key`. Faux s'il faut d'abord la créer.
    pub fn attach(&mut self, key: u32, window: &Window, bounds: Rect) -> bool {
        let Some(view) = &self.view else { return false };
        if self.container != Some(key) {
            if !move_to(view, window) {
                self.discard();
                return false;
            }
            self.container = Some(key);
        }
        let _ = view.set_bounds(bounds);
        if cfg!(windows) {
            power::wake(view);
            let _ = view.set_visible(true);
        }
        true
    }

    /// Replace la webview si elle est dans la fenêtre `key` (fenêtre redimensionnée…).
    pub fn set_bounds(&self, key: u32, bounds: Rect) {
        if self.container == Some(key)
            && let Some(view) = &self.view
        {
            let _ = view.set_bounds(bounds);
        }
    }

    /// Panneau fermé dans la fenêtre `key` : la webview retourne dans l'hôte invisible.
    /// Cachée, la page est ralentie par le moteur comme un onglet en arrière-plan
    /// (sauf le son) ; avant, elle était dessinée hors de l'écran à pleine vitesse.
    pub fn park(&mut self, key: u32) {
        if self.container != Some(key) {
            return;
        }
        let Some(view) = &self.view else { return };
        if cfg!(windows) {
            let _ = view.set_visible(false);
            // Le moteur vide ses caches (images, code…) ; la page n'est pas gelée, le son continue
            power::lower_memory(view);
            if self.host.as_ref().is_some_and(|host| move_to(view, host)) {
                self.container = None;
            }
        } else {
            let _ = view.set_bounds(logical_rect(-10_000.0, 0.0, 400.0, 600.0));
        }
    }

    /// À appeler AVANT de détruire la fenêtre `key` : détruire une fenêtre Windows détruit
    /// aussi tout ce qu'elle contient.
    pub fn leave_window(&mut self, key: u32) {
        self.park(key);
        if self.container == Some(key) {
            self.discard();
        }
    }

    /// Change de service (Spotify, Deezer…) dans la même webview.
    pub fn load(&mut self, url: &str) {
        self.last_url = None;
        if let Some(view) = &self.view {
            let _ = view.load_url(url);
        }
    }

    /// Commande Quitter : arrête le son et libère la webview, puis la fenêtre hôte.
    pub fn shutdown(&mut self) {
        self.view = None;
        self.container = None;
        self.host = None;
    }

    /// Webview impossible à déplacer : on garde seulement son adresse.
    fn discard(&mut self) {
        self.last_url = self.view.take().and_then(|v| v.url().ok());
        self.container = None;
    }
}

/// Fenêtre hôte : jamais affichée, absente de la barre des tâches.
fn create_host(target: &EventLoopWindowTarget<UserEvent>) -> Option<Window> {
    #[cfg(windows)]
    {
        use tao::platform::windows::WindowBuilderExtWindows;
        tao::window::WindowBuilder::new()
            .with_title("Nyx — Musique")
            .with_visible(false)
            .with_decorations(false)
            .with_skip_taskbar(true)
            .build(target)
            .map_err(|err| eprintln!("Fenêtre hôte de la musique : {err}"))
            .ok()
    }
    #[cfg(not(windows))]
    {
        let _ = target;
        None
    }
}

/// Déplace la webview dans une autre fenêtre sans recharger la page (Windows).
fn move_to(view: &WebView, window: &Window) -> bool {
    #[cfg(windows)]
    {
        use tao::platform::windows::WindowExtWindows;
        use wry::WebViewExtWindows;
        view.reparent(window.hwnd()).is_ok()
    }
    #[cfg(not(windows))]
    {
        let _ = (view, window);
        false
    }
}

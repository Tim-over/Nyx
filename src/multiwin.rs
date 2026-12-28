//! Plusieurs fenêtres Nyx (glisser un onglet hors de la fenêtre = nouvelle fenêtre).
//!
//! Principe : `Browser` contient les champs de la fenêtre « courante » (window, ui, tabs…).
//! Les autres fenêtres attendent dans `others`, chacune dans un `WinSlot`. Quand un
//! événement concerne une autre fenêtre, on ÉCHANGE ses champs avec ceux de la fenêtre
//! courante (`focus_win`) avant de le traiter. Ainsi tout le reste du code continue de
//! fonctionner avec `self.tabs`, `self.window`… sans savoir qu'il y a plusieurs fenêtres.

use crate::config::{SavedTab, WindowState};
use crate::{devtools, engine::Engine, full_bounds, make_icon, window_theme, with_frameless, Browser, Tab, UserEvent, THEMES_JS, UI_HTML};
use serde_json::Value;
use std::collections::HashMap;
use tao::dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize};
use tao::event_loop::EventLoopWindowTarget;
use tao::window::{Window, WindowBuilder};
use wry::{http::Request, WebView};

/// Champs propres à une fenêtre (mêmes noms que dans `Browser`).
pub struct WinSlot {
    pub key: u32,
    // Webviews déclarées avant la fenêtre : Rust détruit les champs dans cet ordre
    pub ui: WebView,
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub panel: Option<String>,
    pub panel_views: HashMap<String, WebView>,
    pub panel_titles: HashMap<String, String>,
    pub dock: Option<devtools::Dock>,
    pub fullscreen: bool,
    pub minimized: bool,
    pub infobar: Option<Value>,
    pub window_state: Option<WindowState>,
    pub window: Window,
}

/// Où placer une nouvelle fenêtre.
pub enum Placement {
    /// Position/taille enregistrées (restauration de session).
    Saved(WindowState),
    /// Au point où l'onglet a été lâché (coordonnées écran logiques).
    At(f64, f64),
    /// Décalée par rapport à la fenêtre courante (Ctrl+N).
    Cascade,
}

/// Crée une fenêtre Nyx et son interface. `key` identifie la fenêtre dans les messages.
#[allow(clippy::too_many_arguments)]
pub fn create_window(
    target: &EventLoopWindowTarget<UserEvent>,
    proxy: &tao::event_loop::EventLoopProxy<UserEvent>,
    engine: &mut Engine,
    key: u32,
    accent: &str,
    theme: &str,
    placement: Option<&Placement>,
    cascade_from: Option<&Window>,
) -> Option<(Window, WebView)> {
    let mut builder = WindowBuilder::new()
        .with_title("Nyx")
        .with_inner_size(LogicalSize::new(1280.0, 800.0))
        .with_min_inner_size(LogicalSize::new(640.0, 400.0))
        .with_window_icon(make_icon(accent))
        .with_theme(Some(window_theme(theme)));
    match placement {
        Some(Placement::Saved(ws)) => {
            builder = builder
                .with_inner_size(PhysicalSize::new(ws.width.max(640), ws.height.max(400)))
                .with_position(PhysicalPosition::new(ws.x, ws.y))
                .with_maximized(ws.maximized);
        }
        Some(Placement::At(x, y)) => {
            // Le haut de la nouvelle fenêtre sous le curseur, comme dans Chrome/Opera
            builder = builder.with_inner_size(LogicalSize::new(1100.0, 720.0)).with_position(LogicalPosition::new(x - 160.0, y - 18.0));
        }
        Some(Placement::Cascade) => {
            if let Some(from) = cascade_from
                && let Ok(pos) = from.outer_position()
            {
                let offset = (36.0 * from.scale_factor()) as i32;
                builder = builder.with_inner_size(from.inner_size()).with_position(PhysicalPosition::new(pos.x + offset, pos.y + offset));
            }
        }
        None => {}
    }
    let window = with_frameless(builder).build(target).ok()?;

    // Interface (onglets, barre d'outils…) : ses messages portent le numéro de la fenêtre
    let ui_proxy = proxy.clone();
    let result = engine
        .builder()
        .with_html(UI_HTML.replace("/*NYX_THEMES*/", THEMES_JS))
        .with_bounds(full_bounds(&window))
        .with_ipc_handler(move |req: Request<String>| {
            let _ = ui_proxy.send_event(UserEvent::Ui(key, req.into_body()));
        })
        .with_devtools(cfg!(debug_assertions))
        .build_as_child(&window);
    match result {
        Ok(ui) => {
            engine.remember(&ui);
            Some((window, ui))
        }
        Err(err) => {
            eprintln!("Erreur de création de l'interface : {err}");
            engine.forget();
            None
        }
    }
}

impl Browser {
    /// Échange les champs de la fenêtre courante avec ceux d'une fenêtre en attente.
    fn swap_slot(&mut self, slot: &mut WinSlot) {
        std::mem::swap(&mut self.win_key, &mut slot.key);
        std::mem::swap(&mut self.window, &mut slot.window);
        std::mem::swap(&mut self.ui, &mut slot.ui);
        std::mem::swap(&mut self.tabs, &mut slot.tabs);
        std::mem::swap(&mut self.active, &mut slot.active);
        std::mem::swap(&mut self.panel, &mut slot.panel);
        std::mem::swap(&mut self.panel_views, &mut slot.panel_views);
        std::mem::swap(&mut self.panel_titles, &mut slot.panel_titles);
        std::mem::swap(&mut self.dock, &mut slot.dock);
        std::mem::swap(&mut self.fullscreen, &mut slot.fullscreen);
        std::mem::swap(&mut self.minimized, &mut slot.minimized);
        std::mem::swap(&mut self.infobar, &mut slot.infobar);
        std::mem::swap(&mut self.window_state, &mut slot.window_state);
    }

    /// Rend courante la fenêtre `key` (sans effet si elle l'est déjà). Faux si elle n'existe plus.
    pub fn focus_win(&mut self, key: u32) -> bool {
        if key == self.win_key {
            return true;
        }
        let Some(index) = self.others.iter().position(|s| s.key == key) else { return false };
        let mut slot = self.others.remove(index);
        self.swap_slot(&mut slot);
        self.others.push(slot); // contient maintenant l'ancienne fenêtre courante
        true
    }

    /// Rend courante la fenêtre qui contient l'onglet `tab_id`.
    pub fn focus_tab_owner(&mut self, tab_id: u32) -> bool {
        if self.tabs.iter().any(|t| t.id == tab_id) {
            return true;
        }
        let key = self.others.iter().find(|s| s.tabs.iter().any(|t| t.id == tab_id)).map(|s| s.key);
        key.is_some_and(|k| self.focus_win(k))
    }

    /// Rend courante la fenêtre dont l'identifiant système est `id`.
    pub fn focus_window_id(&mut self, id: tao::window::WindowId) -> bool {
        if self.window.id() == id {
            return true;
        }
        let key = self.others.iter().find(|s| s.window.id() == id).map(|s| s.key);
        key.is_some_and(|k| self.focus_win(k))
    }

    /// Ouvre une nouvelle fenêtre (qui devient la fenêtre courante) avec les onglets donnés.
    pub fn open_window(&mut self, target: &EventLoopWindowTarget<UserEvent>, placement: Placement, tabs: Vec<Tab>) -> bool {
        let key = self.next_win_key;
        let cfg = self.current_config();
        let Some((window, ui)) = create_window(
            target, &self.proxy, &mut self.engine, key, &cfg.accent_color, &cfg.theme, Some(&placement), Some(&self.window),
        ) else {
            return false;
        };
        self.next_win_key += 1;
        let window_state = match &placement {
            Placement::Saved(ws) => Some(ws.clone()),
            _ => None,
        };
        let mut slot = WinSlot {
            key,
            window,
            ui,
            tabs: Vec::new(),
            active: 0,
            panel: None,
            panel_views: HashMap::new(),
            panel_titles: HashMap::new(),
            dock: None,
            fullscreen: false,
            minimized: false,
            infobar: None,
            window_state,
        };
        // La nouvelle fenêtre devient courante ; l'ancienne part dans `others`
        self.swap_slot(&mut slot);
        self.others.push(slot);

        for tab in tabs {
            self.adopt_tab(tab);
        }
        if self.tabs.is_empty() {
            self.new_tab(None, false);
        } else {
            self.select(self.tabs.len() - 1);
        }
        self.window.set_focus();
        true
    }

    /// Accueille un onglet venu d'une autre fenêtre. Sous Windows, la page est déplacée
    /// telle quelle (vidéo, défilement, formulaires conservés) ; ailleurs, elle est rechargée.
    fn adopt_tab(&mut self, mut tab: Tab) {
        if let Some(view) = tab.view.take() {
            #[cfg(windows)]
            {
                use tao::platform::windows::WindowExtWindows;
                use wry::WebViewExtWindows;
                if view.reparent(self.window.hwnd()).is_ok() {
                    let _ = view.set_bounds(self.content_bounds());
                    tab.view = Some(view);
                }
            }
            #[cfg(not(windows))]
            drop(view); // sera recréée dans cette fenêtre à la sélection
        }
        self.tabs.push(tab);
    }

    /// Détache un onglet dans une nouvelle fenêtre, au point où il a été lâché.
    pub fn detach_tab(&mut self, target: &EventLoopWindowTarget<UserEvent>, tab_id: u32, at: Option<(f64, f64)>) {
        if !self.focus_tab_owner(tab_id) {
            return;
        }
        // Seul onglet de sa fenêtre : la déplacer suffit (rien à détacher)
        if self.tabs.len() <= 1 {
            if let Some((x, y)) = at {
                self.window.set_outer_position(LogicalPosition::new(x - 160.0, y - 18.0));
            }
            return;
        }
        let Some(index) = self.index_of(tab_id) else { return };
        let tab = self.tabs.remove(index);
        if let Some(view) = &tab.view {
            let _ = view.set_visible(true);
        }
        // La fenêtre d'origine sélectionne un autre onglet
        self.active = self.active.min(self.tabs.len() - 1);
        let keep = self.active;
        self.select(keep);
        let placement = at.map_or(Placement::Cascade, |(x, y)| Placement::At(x, y));
        self.open_window(target, placement, vec![tab]);
    }

    /// Ferme la fenêtre courante. Si c'était la dernière, Nyx passe en arrière-plan
    /// (la musique continue) ; l'arrêt complet passe uniquement par la commande « quit ».
    pub fn close_current_window(&mut self) {
        if self.others.is_empty() {
            self.enter_background();
            return;
        }
        self.close_popups();
        // Ses onglets restent rouvrables avec Ctrl+Maj+T
        for tab in &self.tabs {
            if !tab.incognito && !crate::is_internal(&tab.url) {
                self.closed.push(tab.url.clone());
            }
        }
        // Une autre fenêtre prend la place ; la fermée est détruite à la fin du bloc
        self.music.leave_window(self.win_key);
        self.panel = None;
        self.unload_closed_panels(); // retient leurs adresses
        let Some(mut slot) = self.others.pop() else { return };
        self.swap_slot(&mut slot);
        drop(slot);
        self.save_session();
    }

    /// Onglets et position de chaque fenêtre secondaire (pour la session).
    pub fn other_windows_session(&self) -> Vec<crate::config::WinSession> {
        self.others
            .iter()
            .map(|s| {
                let mut tabs = Vec::new();
                let mut active = 0;
                for (i, t) in s.tabs.iter().enumerate() {
                    if t.incognito || crate::is_internal(&t.url) {
                        continue;
                    }
                    if i == s.active {
                        active = tabs.len();
                    }
                    tabs.push(SavedTab { url: t.url.clone(), title: t.title.clone() });
                }
                crate::config::WinSession { tabs, active, window: s.window_state.clone() }
            })
            .filter(|w| !w.tabs.is_empty())
            .collect()
    }
}

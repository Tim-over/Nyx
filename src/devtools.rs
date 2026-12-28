//! Outils de développement ancrés à droite de la page, comme dans Chrome (Windows).
//!
//! WebView2 ne sait ouvrir les DevTools que dans une fenêtre séparée. Pour les ancrer,
//! on fait comme Chrome en interne :
//! 1. le moteur des onglets démarre avec un port de débogage local (127.0.0.1 uniquement) ;
//! 2. on demande à ce port la liste des pages ouvertes (/json/list) pour trouver l'onglet ;
//! 3. on affiche l'interface DevTools du moteur (/devtools/inspector.html) dans un panneau
//!    à droite, connectée à cet onglet.
//!
//! Sécurité : le port n'écoute que sur la machine (127.0.0.1) et n'est ouvert que si
//! l'option est activée dans les réglages.

use crate::{logical_rect, Browser};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::time::Duration;
use wry::{Rect, WebView, WebViewBuilder};

/// Hauteur de l'en-tête du panneau (dessiné par l'interface).
pub const DOCK_HEADER: f64 = 30.0;
/// Poignée de redimensionnement à gauche du panneau.
pub const DOCK_HANDLE: f64 = 6.0;

/// Panneau DevTools ouvert, relié à un onglet.
pub struct Dock {
    pub view: WebView,
    pub tab_id: u32,
}

/// Choisit un port libre pour le débogage (Windows uniquement, si l'option est active).
pub fn pick_port(enabled: bool) -> Option<u16> {
    // Version de développement uniquement : port imposé pour tester avec un faux serveur
    #[cfg(debug_assertions)]
    if let Some(port) = std::env::var("NYX_TEST_DEVTOOLS_PORT").ok().and_then(|p| p.parse().ok()) {
        return Some(port);
    }
    if !cfg!(windows) || !enabled {
        return None;
    }
    (9333..9400).find(|port| TcpListener::bind(("127.0.0.1", *port)).is_ok())
}

/// Liste des pages ouvertes dans le moteur (requête HTTP locale minimale).
fn list_targets(port: u16) -> Option<Vec<Value>> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(400)).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let request = format!("GET /json/list HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).ok()?;
    let mut response = String::new();
    stream.read_to_string(&mut response).ok()?;
    let body = response.split_once("\r\n\r\n")?.1;
    serde_json::from_str(body).ok()
}

impl Browser {
    /// Largeur du panneau DevTools (0 s'il est fermé).
    pub fn dock_width(&self) -> f64 {
        if self.dock.is_some() { self.current_config().devtools_width + DOCK_HANDLE } else { 0.0 }
    }

    pub fn dock_bounds(&self) -> Rect {
        let size = self.window_logical_size();
        let width = self.current_config().devtools_width;
        let top = self.top_height() + DOCK_HEADER;
        let border = self.resize_border();
        logical_rect(size.width - width - border, top, width, size.height - top - border)
    }

    /// F12 : ouvre/ferme le panneau ancré, ou la fenêtre séparée si l'ancrage est indisponible.
    pub fn toggle_devtools(&mut self) {
        if self.dock.is_some() {
            self.close_dock();
            return;
        }
        if (self.engine.devtools_port().is_none() || !self.open_dock_for_active())
            && let Some(v) = self.active_view() {
                v.open_devtools();
            }
    }

    /// Ouvre le panneau pour l'onglet actif. Renvoie faux si l'onglet est introuvable.
    fn open_dock_for_active(&mut self) -> bool {
        let Some(port) = self.engine.devtools_port() else { return false };
        let Some(tab) = self.tabs.get(self.active) else { return false };
        let (tab_id, url, title) = (tab.id, tab.url.clone(), tab.title.clone());

        // On cherche la page de l'onglet dans la liste (même adresse ; même titre si doublon)
        let Some(targets) = list_targets(port) else {
            self.notify("Outils de développement : moteur injoignable, ouverture dans une fenêtre");
            return false;
        };
        let pages: Vec<&Value> = targets.iter().filter(|t| t["type"] == "page" && t["url"] == url.as_str()).collect();
        let Some(target) = pages.iter().find(|t| t["title"] == title.as_str()).or(pages.first()) else {
            return false;
        };
        let Some(id) = target["id"].as_str() else { return false };
        let frontend = match target["devtoolsFrontendUrl"].as_str() {
            Some(path) if path.starts_with('/') => format!("http://127.0.0.1:{port}{path}"),
            _ => format!("http://127.0.0.1:{port}/devtools/inspector.html?ws=127.0.0.1:{port}/devtools/page/{id}"),
        };

        let host = crate::host_of(&url);
        match &self.dock {
            // Déjà ouvert : on le relie au nouvel onglet
            Some(dock) => {
                let _ = dock.view.load_url(&frontend);
            }
            None => {
                // Le panneau prend sa place : on recalcule d'abord la zone des pages
                let width = self.current_config().devtools_width;
                let result = WebViewBuilder::new()
                    .with_url(&frontend)
                    .with_bounds(logical_rect(-10_000.0, 0.0, width, 400.0))
                    .with_devtools(true)
                    .build_as_child(&self.window);
                match result {
                    Ok(view) => self.dock = Some(Dock { view, tab_id }),
                    Err(err) => {
                        eprintln!("Panneau DevTools : {err}");
                        return false;
                    }
                }
            }
        }
        if let Some(dock) = &mut self.dock {
            dock.tab_id = tab_id;
        }
        self.layout();
        self.eval_ui("setDevtools", &json!({ "open": true, "host": host, "width": self.current_config().devtools_width }));
        true
    }

    pub fn close_dock(&mut self) {
        if self.dock.take().is_some() {
            self.layout();
            self.eval_ui("setDevtools", &json!({ "open": false }));
        }
    }

    /// Changement d'onglet : le panneau suit l'onglet actif.
    pub fn dock_follow_active(&mut self) {
        let active_id = self.tabs.get(self.active).map(|t| t.id);
        if self.dock.as_ref().is_some_and(|d| Some(d.tab_id) != active_id) && !self.open_dock_for_active() {
            self.close_dock();
        }
    }

    /// Poignée glissée : nouvelle largeur (bornée).
    pub fn resize_dock(&mut self, width: f64) {
        let max = (self.window_logical_size().width - 360.0).max(300.0);
        if let Ok(mut cfg) = self.config.lock() {
            cfg.devtools_width = width.clamp(280.0, max);
        }
        self.layout();
    }
}

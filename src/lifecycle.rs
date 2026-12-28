//! Vie de l'application : fermer la dernière fenêtre n'est PAS quitter.
//!
//! - Dernière fenêtre fermée -> `enter_background` : la fenêtre est cachée, les pages des
//!   onglets et des panneaux sont détruites, la musique continue, le processus reste actif.
//! - Nyx relancé (instance unique) -> `reveal` : la fenêtre réapparaît avec ses onglets.
//! - Commande Quitter -> `shutdown` : tout est sauvegardé, détruit, puis le processus s'arrête.

use crate::{is_web_panel, power, Browser, Rest, Tab};
use serde_json::{json, Value};

impl Browser {
    /// Cache la dernière fenêtre et libère tout sauf la musique.
    pub fn enter_background(&mut self) {
        if self.background {
            return;
        }
        self.set_fullscreen(false);
        self.close_popups();
        self.player = None;
        self.close_dock();
        self.save_all();

        self.panel = None;
        self.music.park(self.win_key);
        self.popup_request = None;
        self.downloads_request = None;
        self.detach_request = None;
        self.new_window_request = false;

        self.window.set_visible(false);
        if cfg!(windows) {
            let _ = self.ui.set_visible(false); // condition pour pouvoir la geler
            power::lower_memory(&self.ui);
            power::suspend(&self.ui);
        }
        self.background = true;
        self.release_background_views();
    }

    /// Détruit les pages des onglets et des panneaux (rappelé par `tick` en arrière-plan).
    /// Tant qu'un téléchargement est en cours, on attend : détruire sa page le couperait.
    pub fn release_background_views(&mut self) {
        if self.has_active_downloads() {
            return;
        }
        let active_id = self.tabs.get(self.active).map(|t| t.id);
        // Un onglet privé ne survit pas à la fermeture de sa fenêtre
        self.tabs.retain(|t| !t.incognito);
        self.tabs.iter_mut().for_each(Tab::unload);
        self.active = active_id.and_then(|id| self.index_of(id)).unwrap_or(0);
        self.unload_closed_panels();
    }

    /// Fenêtre réduite ou restaurée : le moteur garde les surfaces graphiques d'une page tant
    /// qu'on la déclare visible. On la cache donc avec sa fenêtre (le son continue, comme dans
    /// Chrome) et on la réaffiche telle quelle au retour. Windows uniquement.
    pub fn update_minimized(&mut self) {
        let minimized = self.window.is_minimized();
        if !cfg!(windows) || self.background || minimized == self.minimized {
            return;
        }
        self.minimized = minimized;
        let mut views = vec![&self.ui];
        views.extend(self.panel_views.values());
        views.extend(self.dock.as_ref().map(|d| &d.view));
        if self.panel.as_deref() == Some("music") {
            views.extend(self.music.view());
        }
        for view in views {
            let _ = view.set_visible(!minimized);
        }
        if let Some(tab) = self.tabs.get_mut(self.active) {
            if minimized { tab.rest() } else { tab.wake() }
        }
    }

    /// Affiche Nyx (nouveau lancement, lien cliqué dans une autre appli), avec `url` en plus.
    pub fn reveal(&mut self, url: Option<String>) {
        let mut url = url;
        if self.background {
            self.background = false;
            if !self.current_config().restore_session {
                self.tabs.clear();
                self.active = 0;
            }
            self.minimized = false;
            self.window.set_visible(true);
            if cfg!(windows) {
                power::wake(&self.ui);
                let _ = self.ui.set_visible(true);
            }
            // L'interface n'a rien reçu pendant ce temps : on lui renvoie tout
            self.eval_ui("closePanel", &Value::Null);
            self.push_all();
            self.layout();
            if self.tabs.is_empty() {
                self.new_tab(url.take(), false);
            } else {
                self.select(self.active.min(self.tabs.len() - 1));
            }
        }
        if self.window.is_minimized() {
            self.window.set_minimized(false);
        }
        self.window.set_visible(true);
        self.window.set_focus();
        if let Some(url) = url {
            self.new_tab(Some(url), false);
        }
    }

    /// État complet pour une interface qui vient de démarrer ou de se réveiller.
    pub fn push_all(&self) {
        self.push_downloads();
        self.eval_ui("setMaximized", &json!(self.window.is_maximized()));
        self.push_config();
        self.sync_ui();
        self.eval_ui("setInfobar", self.infobar.as_ref().unwrap_or(&Value::Null));
        for (id, title) in &self.panel_titles {
            self.eval_ui("setPanelTitle", &json!({ "id": id, "title": title }));
        }
        if !self.music.title.is_empty() {
            self.eval_ui("setPanelTitle", &json!({ "id": "music", "title": self.music.title }));
        }
    }

    pub fn has_active_downloads(&self) -> bool {
        self.downloads.iter().any(|d| d.is_active())
    }

    /// Détruit les panneaux web fermés de toutes les fenêtres, en retenant leur adresse
    /// pour les rouvrir au même endroit (la conversation en cours, par exemple).
    pub fn unload_closed_panels(&mut self) {
        let keep_closed = self.has_active_downloads();
        let slots = self.others.iter_mut().map(|s| (&s.panel, &mut s.panel_views));
        for (open, views) in std::iter::once((&self.panel, &mut self.panel_views)).chain(slots) {
            let urls = &mut self.panel_urls;
            views.retain(|id, view| {
                if open.as_ref() == Some(id) {
                    return true;
                }
                if keep_closed {
                    // Ce panneau télécharge peut-être un fichier : caché, détruit plus tard
                    let _ = view.set_visible(false);
                    return true;
                }
                if let Ok(url) = view.url()
                    && url.starts_with("http")
                {
                    urls.insert(id.clone(), url);
                }
                false
            });
        }
    }

    /// Ouvre le panneau `name` dans la fenêtre courante (`None` = ferme le panneau).
    pub fn open_panel(&mut self, name: Option<String>) {
        self.panel = name;
        if self.panel.as_deref() != Some("music") {
            self.music.park(self.win_key);
        }
        self.unload_closed_panels();
        match self.panel.clone() {
            Some(id) if id == "music" => self.show_music(),
            Some(id) if is_web_panel(&id) => self.ensure_panel_view(&id),
            _ => {}
        }
        if let Some(view) = self.open_panel_view() {
            let _ = view.focus();
        }
        self.layout();
        if self.panel.is_some() {
            self.push_lists();
        }
    }

    /// Affiche LE lecteur musical dans la fenêtre courante, en le reprenant à une autre au besoin.
    pub fn show_music(&mut self) {
        let here = self.win_key;
        let elsewhere = self.others.iter().find(|s| s.panel.as_deref() == Some("music")).map(|s| s.key);
        if let Some(key) = elsewhere
            && self.focus_win(key)
        {
            self.panel = None;
            self.music.park(key);
            self.eval_ui("closePanel", &Value::Null);
            self.layout();
            self.focus_win(here);
        }
        let bounds = self.panel_view_bounds("music");
        if self.music.attach(here, &self.window, bounds) {
            return;
        }
        let url = self.music.start_url(&self.current_config().music_service);
        if let Some(view) = self.build_panel_view("music", &url, bounds) {
            self.music.adopt(view, here);
        }
    }

    /// Commande Quitter (ou arrêt de Windows) : sauvegarde, puis détruit chaque webview
    /// une seule fois, avant la fenêtre qui la contient.
    pub fn shutdown(mut self) {
        self.save_all();
        self.music.shutdown(); // coupe le son en premier
        self.player = None;
        self.downloads_popup = None;
        self.popup = None;
        self.dock = None;
        self.panel_views.clear();
        self.tabs.clear();
        self.others.clear();
        #[cfg(all(windows, feature = "native"))]
        {
            // Opération -> gestionnaire -> liste -> opération : boucle de références COM à couper
            let operations = std::mem::take(&mut *self.download_ops.borrow_mut());
            drop(operations);
        }
        // Restent l'interface, la fenêtre puis le moteur : détruits ici, dans cet ordre
    }
}

impl Tab {
    /// Détruit la page (toute sa mémoire est rendue) ; l'onglet reste, en veille.
    pub fn unload(&mut self) {
        self.view = None;
        self.loading = false;
        self.pip = false;
        self.rest = Rest::Awake;
    }

    /// Onglet qu'on vient de quitter : sa page est cachée et son cache réduit.
    pub fn rest(&mut self) {
        self.last_active = std::time::Instant::now();
        if let Some(view) = &self.view {
            let _ = view.set_visible(false);
            if self.rest == Rest::Awake && !self.is_busy() {
                power::lower_memory(view);
                self.rest = Rest::Low;
            }
        }
    }

    /// Onglet affiché.
    pub fn wake(&mut self) {
        self.last_active = std::time::Instant::now();
        if let Some(view) = &self.view {
            if self.rest != Rest::Awake {
                power::wake(view);
                self.rest = Rest::Awake;
            }
            let _ = view.set_visible(true);
        }
    }

    /// Page à ne pas geler ni détruire : elle joue du son, ou est en image dans l'image.
    fn is_busy(&self) -> bool {
        self.pip || self.view.as_ref().is_some_and(power::is_playing_audio)
    }
}

/// Met progressivement au repos les onglets inactifs d'une fenêtre : cache réduit, puis page
/// gelée au tiers du délai choisi, puis détruite à la fin du délai. Vrai si un onglet a été détruit.
pub fn rest_idle_tabs(tabs: &mut [Tab], active: usize, limit: std::time::Duration, keep: Option<u32>) -> bool {
    let mut changed = false;
    for (i, tab) in tabs.iter_mut().enumerate() {
        if i == active || Some(tab.id) == keep || tab.view.is_none() {
            continue;
        }
        if tab.is_busy() {
            tab.last_active = std::time::Instant::now(); // le délai repart à la fin du son
            continue;
        }
        let idle = tab.last_active.elapsed();
        // Jamais un onglet privé : sa page contient tout son état
        if idle > limit && !tab.incognito {
            tab.unload();
            changed = true;
        } else if let Some(view) = &tab.view {
            if tab.rest == Rest::Awake {
                power::lower_memory(view);
                tab.rest = Rest::Low;
            }
            if idle > limit / 3 && tab.rest == Rest::Low {
                power::suspend(view);
                tab.rest = Rest::Suspended;
            }
        }
    }
    changed
}

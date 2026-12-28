//! Menus clic droit et fenêtre « Ajouter / Modifier », dans de petites fenêtres flottantes.
//!
//! Pourquoi des fenêtres et pas du HTML dans l'interface ? Les pages web sont des
//! fenêtres posées PAR-DESSUS l'interface : un menu en HTML serait caché derrière elles.
//! Une fenêtre flottante passe au-dessus de tout (même principe que les téléchargements).

use crate::config::{self, Shortcut};
use crate::{full_bounds, is_internal, make_icon, with_frameless, Browser, UserEvent, THEMES_JS};
use serde_json::{json, Value};
use tao::dpi::{LogicalSize, PhysicalPosition};
use tao::event_loop::EventLoopWindowTarget;
use tao::window::{Window, WindowBuilder};
use wry::{http::Request, WebView};

const POPUP_HTML: &str = include_str!("ui/popup.html");
const MENU_WIDTH: f64 = 270.0;
/// GTK (Linux) impose 200 px minimum aux fenêtres : en dessous, la page n'est pas dessinée.
const MENU_MIN_HEIGHT: f64 = if cfg!(target_os = "linux") { 200.0 } else { 0.0 };
const FORM_SIZE: (f64, f64) = (380.0, 330.0);

/// Fenêtre flottante ouverte (un seul à la fois).
pub struct Popup {
    // Webview avant fenêtre : Rust détruit les champs dans l'ordre de déclaration
    pub view: WebView,
    pub window: Window,
    /// Sur quoi porte le menu / formulaire (ex. {"target":"sidebar","index":2}).
    pub context: Value,
}

/// Demande d'ouverture, traitée dans la boucle d'événements (qui seule peut créer une fenêtre).
pub struct PopupRequest {
    /// "menu" ou "form"
    kind: &'static str,
    /// Position dans la fenêtre principale (pixels logiques). `None` = centré.
    at: Option<(f64, f64)>,
    content: Value,
    context: Value,
}

/// Élément de menu : (identifiant, texte, icône, rouge ?)
type Item = (&'static str, &'static str, &'static str, bool);
const SEPARATOR: Item = ("", "", "", false);

impl Browser {
    // ------------------------------------------------------------------
    // Ouverture
    // ------------------------------------------------------------------

    /// Clic droit dans l'interface : construit le menu adapté à l'élément visé.
    pub fn request_context_menu(&mut self, msg: &Value) {
        let target = msg["target"].as_str().unwrap_or_default();
        let at = (msg["x"].as_f64().unwrap_or(0.0), msg["y"].as_f64().unwrap_or(0.0));
        let items: Vec<Item> = match target {
            "sidebar" => vec![
                ("open", "Ouvrir", "open", false),
                ("open_tab", "Ouvrir dans un nouvel onglet", "tab", false),
                SEPARATOR,
                ("edit", "Modifier…", "edit", false),
                ("delete", "Supprimer", "delete", true),
                SEPARATOR,
                ("add", "Ajouter un raccourci…", "add", false),
            ],
            "panel" => vec![
                ("open_panel", "Ouvrir le panneau", "panel", false),
                ("open_tab", "Ouvrir dans un onglet", "tab", false),
                SEPARATOR,
                ("edit", "Modifier…", "edit", false),
                ("delete", "Supprimer", "delete", true),
                SEPARATOR,
                ("add", "Ajouter un panneau web…", "add", false),
            ],
            "bookmark" => vec![
                ("open", "Ouvrir", "open", false),
                ("open_tab", "Ouvrir dans un nouvel onglet", "tab", false),
                SEPARATOR,
                ("edit", "Modifier…", "edit", false),
                ("delete", "Supprimer des favoris", "delete", true),
            ],
            "tab" => vec![
                ("reload", "Recharger", "reload", false),
                ("duplicate", "Dupliquer", "copy", false),
                ("bookmark", "Ajouter aux favoris", "add", false),
                ("detach", "Déplacer dans une nouvelle fenêtre", "open", false),
                SEPARATOR,
                ("close", "Fermer", "close", false),
                ("close_others", "Fermer les autres onglets", "close", true),
            ],
            "sidebar_empty" => vec![
                ("add", "Ajouter un raccourci…", "add", false),
                ("add_panel", "Ajouter un panneau web…", "panel", false),
            ],
            _ => return,
        };
        let items: Vec<Value> = items
            .iter()
            .map(|(id, label, icon, danger)| {
                if id.is_empty() {
                    json!({ "sep": true })
                } else {
                    json!({ "id": id, "label": label, "icon": icon, "danger": danger })
                }
            })
            .collect();
        let context = json!({ "target": target, "index": msg["index"], "id": msg["id"] });
        self.popup_request = Some(PopupRequest { kind: "menu", at: Some(at), content: json!({ "items": items }), context });
    }

    /// Fenêtre « Ajouter / Modifier » (centrée sur la fenêtre principale).
    pub fn request_form(&mut self, context: Value) {
        let target = context["target"].as_str().unwrap_or_default();
        let index = context["index"].as_u64().map(|i| i as usize);
        let cfg = self.current_config();
        let existing: Option<Shortcut> = match (target, index) {
            ("sidebar", Some(i)) => cfg.sidebar.get(i).cloned(),
            ("panel", Some(i)) => cfg.web_panels.get(i).cloned(),
            ("bookmark", Some(i)) => self.bookmarks.get(i).cloned(),
            _ => None,
        };
        let adding = existing.is_none();
        let title = match (target, adding) {
            ("sidebar", true) => "Ajouter à la barre latérale",
            ("panel", true) => "Ajouter un panneau web",
            ("sidebar", false) => "Modifier le raccourci",
            ("panel", false) => "Modifier le panneau web",
            _ => "Modifier le favori",
        };
        let shortcut = existing.unwrap_or(Shortcut { name: String::new(), url: String::new() });
        let content = json!({ "form": {
            "mode": if adding { "add" } else { "edit" },
            "title": title,
            "name": shortcut.name,
            "url": shortcut.url,
            // En ajout depuis la barre latérale : choix raccourci / panneau web
            "chooseKind": adding,
            "kind": if target == "panel" { "panel" } else { "shortcut" },
        }});
        self.popup_request = Some(PopupRequest { kind: "form", at: None, content, context });
    }

    /// Crée la fenêtre flottante demandée (appelé depuis la boucle d'événements).
    pub fn open_popup(&mut self, target: &EventLoopWindowTarget<UserEvent>, request: PopupRequest) {
        self.close_popups();
        let scale = self.window.scale_factor();
        let origin = self.window.inner_position().unwrap_or_default();
        let window_size = self.window_logical_size();

        // Taille : menu = hauteur selon le nombre de lignes ; formulaire = taille fixe
        let (w, h) = if request.kind == "menu" {
            let items = request.content["items"].as_array().cloned().unwrap_or_default();
            let height: f64 = items.iter().map(|i| if i["sep"].as_bool().unwrap_or(false) { 9.0 } else { 32.0 }).sum();
            (MENU_WIDTH, (height + 10.0).max(MENU_MIN_HEIGHT))
        } else {
            FORM_SIZE
        };
        // Position : au curseur (sans sortir de la fenêtre) ou centrée
        let (x, y) = match request.at {
            Some((x, y)) => (x.min(window_size.width - w - 4.0).max(0.0), y.min(window_size.height - h - 4.0).max(0.0)),
            None => ((window_size.width - w) / 2.0, (window_size.height - h) / 3.0),
        };

        let builder = WindowBuilder::new()
            .with_title("Nyx")
            .with_inner_size(LogicalSize::new(w, h))
            .with_position(PhysicalPosition::new(origin.x + (x * scale) as i32, origin.y + (y * scale) as i32))
            // Windows : invisible jusqu'au premier dessin (pas de flash blanc)
            .with_visible(!cfg!(windows))
            .with_resizable(false)
            .with_always_on_top(true)
            .with_window_icon(make_icon(&self.current_config().accent_color));
        let builder = with_frameless(builder);
        #[cfg(windows)]
        let builder = {
            use tao::platform::windows::WindowBuilderExtWindows;
            builder.with_skip_taskbar(true)
        };
        let Ok(window) = builder.build(target) else { return };

        let cfg = self.current_config();
        let mut data = request.content;
        data["kind"] = json!(request.kind);
        data["theme"] = json!(cfg.theme);
        data["accent"] = json!(cfg.accent_color);
        let html = POPUP_HTML
            .replace("/*NYX_THEMES*/", THEMES_JS)
            .replace("/*NYX_POPUP*/null", &data.to_string());
        let background = if crate::is_light_theme(&cfg.theme) { (250, 250, 252, 255) } else { (26, 26, 37, 255) };
        let proxy = self.proxy.clone();
        let result = self
            .engine
            .builder()
            .with_html(html)
            .with_background_color(background)
            .with_bounds(full_bounds(&window))
            .with_ipc_handler(move |req: Request<String>| {
                let _ = proxy.send_event(UserEvent::PopupUi(req.into_body()));
            })
            .build_as_child(&window);
        match result {
            Ok(view) => self.popup = Some(Popup { window, view, context: request.context }),
            Err(err) => {
                eprintln!("Erreur de la fenêtre flottante : {err}");
                self.engine.forget();
            }
        }
    }

    pub fn close_popup(&mut self) {
        self.popup = None;
    }

    // ------------------------------------------------------------------
    // Réponses de la fenêtre flottante
    // ------------------------------------------------------------------

    pub fn handle_popup_command(&mut self, msg: &Value) {
        let Some(context) = self.popup.as_ref().map(|p| p.context.clone()) else { return };
        match msg["cmd"].as_str().unwrap_or_default() {
            "shown" => {
                if let Some(p) = &self.popup {
                    p.window.set_visible(true);
                    p.window.set_focus();
                    let _ = p.view.focus();
                }
            }
            "close" => self.close_popup(),
            "select" => {
                self.close_popup();
                self.menu_action(&context, msg["id"].as_str().unwrap_or_default());
            }
            "save" => {
                self.close_popup();
                let shortcut = Shortcut {
                    name: msg["name"].as_str().unwrap_or_default().trim().to_string(),
                    url: msg["url"].as_str().unwrap_or_default().trim().to_string(),
                };
                if shortcut.url.starts_with("http://") || shortcut.url.starts_with("https://") {
                    self.save_shortcut(&context, msg["kind"].as_str().unwrap_or("shortcut"), shortcut);
                }
            }
            _ => {}
        }
    }

    /// Action choisie dans un menu.
    fn menu_action(&mut self, context: &Value, action: &str) {
        let target = context["target"].as_str().unwrap_or_default();
        let index = context["index"].as_u64().map(|i| i as usize);
        let cfg = self.current_config();
        let url = match (target, index) {
            ("sidebar", Some(i)) => cfg.sidebar.get(i).map(|s| s.url.clone()),
            ("panel", Some(i)) => cfg.web_panels.get(i).map(|s| s.url.clone()),
            ("bookmark", Some(i)) => self.bookmarks.get(i).map(|s| s.url.clone()),
            _ => None,
        };

        match action {
            "open" if target == "sidebar" => {
                if let Some(url) = url {
                    self.open_shortcut(&url);
                }
            }
            "open" => {
                if let Some(url) = url {
                    self.navigate(url);
                }
            }
            "open_tab" => {
                if let Some(url) = url {
                    self.new_tab(Some(url), false);
                }
            }
            "open_panel" => {
                if let Some(i) = index {
                    let _ = self.ui.evaluate_script(&format!("nyx.togglePanel('web-{i}')"));
                }
            }
            "edit" => self.request_form(context.clone()),
            "add" => {
                let kind = if target == "panel" { "panel" } else { "sidebar" };
                self.request_form(json!({ "target": kind }));
            }
            "add_panel" => self.request_form(json!({ "target": "panel" })),
            "delete" => self.delete_shortcut(target, index),
            // --- Onglets ---
            "detach" => self.detach_request = context["id"].as_u64().map(|id| id as u32),
            "reload" | "duplicate" | "close" | "close_others" | "bookmark" => {
                let id = context["id"].as_u64().unwrap_or(0) as u32;
                self.tab_action(id, action);
            }
            _ => {}
        }
    }

    fn tab_action(&mut self, id: u32, action: &str) {
        let Some(index) = self.index_of(id) else { return };
        match action {
            "reload" => {
                if let Some(v) = &self.tabs[index].view {
                    let _ = v.reload();
                }
            }
            "duplicate" => {
                let (url, incognito) = (self.tabs[index].url.clone(), self.tabs[index].incognito);
                self.new_tab(Some(url), incognito);
            }
            "bookmark" => {
                let tab = &self.tabs[index];
                if !is_internal(&tab.url) && !self.bookmarks.iter().any(|b| b.url == tab.url) {
                    self.bookmarks.push(Shortcut { name: tab.title.clone(), url: tab.url.clone() });
                    config::save("bookmarks.json", &self.bookmarks);
                    self.notify("Ajouté aux favoris");
                    self.sync_ui();
                }
            }
            "close" => self.close_tab(index),
            "close_others" => {
                self.tabs.retain(|t| t.id == id);
                self.active = 0;
                self.select(0);
            }
            _ => {}
        }
    }

    /// Enregistre un ajout ou une modification.
    fn save_shortcut(&mut self, context: &Value, kind: &str, shortcut: Shortcut) {
        let target = context["target"].as_str().unwrap_or_default();
        let index = context["index"].as_u64().map(|i| i as usize);

        if target == "bookmark" {
            if let Some(b) = index.and_then(|i| self.bookmarks.get_mut(i)) {
                *b = shortcut;
                config::save("bookmarks.json", &self.bookmarks);
                self.push_lists();
                self.sync_ui();
            }
            return;
        }

        let mut changed_panel = None;
        if let Ok(mut cfg) = self.config.lock() {
            match (target, index) {
                ("sidebar", Some(i)) if i < cfg.sidebar.len() => cfg.sidebar[i] = shortcut.clone(),
                ("panel", Some(i)) if i < cfg.web_panels.len() => {
                    cfg.web_panels[i] = shortcut.clone();
                    changed_panel = Some(i);
                }
                // Ajout : le type choisi dans la fenêtre décide de la liste
                _ if kind == "panel" => cfg.web_panels.push(shortcut.clone()),
                _ => cfg.sidebar.push(shortcut.clone()),
            }
            config::save("config.json", &*cfg);
        }
        // Panneau modifié : sa page sera rechargée avec la nouvelle adresse
        if let Some(i) = changed_panel {
            let id = format!("web-{i}");
            self.panel_views.remove(&id);
            self.panel_titles.remove(&id);
            self.panel_urls.remove(&id);
            if self.panel.as_deref() == Some(id.as_str()) {
                self.ensure_panel_view(&id);
                self.layout();
            }
        }
        self.push_config();
        self.notify(&format!("« {} » enregistré", shortcut.name));
    }

    fn delete_shortcut(&mut self, target: &str, index: Option<usize>) {
        let Some(i) = index else { return };
        let removed = match target {
            "bookmark" if i < self.bookmarks.len() => {
                let b = self.bookmarks.remove(i);
                config::save("bookmarks.json", &self.bookmarks);
                self.push_lists();
                self.sync_ui();
                Some(b.name)
            }
            "sidebar" | "panel" => {
                let Ok(mut cfg) = self.config.lock() else { return };
                let list = if target == "sidebar" { &mut cfg.sidebar } else { &mut cfg.web_panels };
                let name = (i < list.len()).then(|| list.remove(i).name);
                config::save("config.json", &*cfg);
                name
            }
            _ => None,
        };
        if target == "panel" {
            // Les numéros des panneaux suivants changent : on repart de zéro pour eux.
            self.panel_views.retain(|id, _| !id.starts_with("web-"));
            self.panel_titles.retain(|id, _| !id.starts_with("web-"));
            self.panel_urls.clear();
            if self.panel.as_deref().is_some_and(|p| p.starts_with("web-")) {
                let _ = self.ui.evaluate_script("nyx.togglePanel(null)");
            }
        }
        self.push_config();
        if let Some(name) = removed {
            self.notify(&format!("« {name} » supprimé"));
        }
    }
}

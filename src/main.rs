//! Nyx — navigateur léger écrit en Rust.
//!
//! Architecture :
//! - une fenêtre native (tao) ;
//! - une webview « interface » (HTML/CSS/JS) qui dessine les onglets,
//!   la barre d'adresse, la barre latérale et les panneaux ;
//! - une webview par onglet, posée par-dessus la zone de contenu ;
//! - UNE webview « musique » pour tout Nyx (music.rs), qui survit aux panneaux et aux fenêtres ;
//! - une webview par panneau web OUVERT (détruite à la fermeture du panneau) ;
//! - une petite fenêtre « mini-lecteur » toujours au premier plan pour les vidéos en pop-up.
//!
//! Le moteur de rendu est celui du système : WebView2 (Chromium) sous Windows,
//! WebKit sous macOS/Linux. Le binaire reste donc très petit.
//!
//! Les webviews parlent au Rust via `window.ipc.postMessage(json)` ;
//! le Rust parle à l'interface via `evaluate_script`.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")] // pas de console en release

mod adblock;
mod config;
mod devtools;
mod diagnostics;
mod downloads;
mod engine;
mod instance;
mod lifecycle;
mod menus;
mod multiwin;
mod music;
mod power;
mod updater;
#[cfg(all(windows, feature = "native"))]
mod netblock;
#[cfg(all(windows, feature = "native"))]
mod wintrack;

use config::{Config, HistoryEntry, SavedTab, Session, Shortcut, WindowState};
use serde_json::{json, Value};
use std::borrow::Cow;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tao::{
    dpi::{LogicalPosition, LogicalSize, PhysicalPosition},
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoop, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget},
    window::{Icon, ResizeDirection, Window, WindowBuilder},
};
use wry::{
    http::{header::CONTENT_TYPE, Request, Response},
    BackgroundThrottlingPolicy, NewWindowResponse, PageLoadEvent, Rect, WebView, WebViewBuilder,
};

// ---- Dimensions de l'interface (en pixels logiques) ----
const TOP_BAR_HEIGHT: f64 = 84.0; // barre d'onglets + barre d'outils
const BOOKMARKS_BAR_HEIGHT: f64 = 30.0; // barre de favoris (si affichée)
const INFOBAR_HEIGHT: f64 = 38.0; // barre d'information (« mise à jour prête »…)
const SIDEBAR_WIDTH: f64 = 56.0; // barre latérale gauche
const LIST_PANEL_WIDTH: f64 = 340.0; // panneaux favoris, historique, réglages
const WEB_PANEL_WIDTH: f64 = 440.0; // panneaux web (musique, Finance, Claude, ChatGPT…)
const PANEL_HEADER_HEIGHT: f64 = 52.0; // en-tête des panneaux
const PANEL_HANDLE: f64 = 6.0; // poignée de redimensionnement au bord droit du panneau
/// Bordure de redimensionnement de la fenêtre (sans barre de titre Windows, ce sont
/// ces quelques pixels de l'interface qui servent à tirer les bords). 0 si agrandie.
const RESIZE_BORDER: f64 = 5.0;
const PLAYER_SIZE: (f64, f64) = (480.0, 270.0); // mini-lecteur 16:9

/// Fréquence des tâches de fond (sauvegarde de session, mise en veille des onglets).
const TICK: Duration = Duration::from_secs(5);

// ---- Fichiers de l'interface, intégrés dans l'exécutable ----
const UI_HTML: &str = include_str!("ui/ui.html");
const HOME_HTML: &str = include_str!("ui/home.html");
const MEMORY_HTML: &str = include_str!("ui/memory.html");
const THEMES_JS: &str = include_str!("ui/themes.js");
const TAB_SCRIPT: &str = include_str!("ui/tab.js");
const PLAYER_SCRIPT: &str = include_str!("ui/player.js");
const DOWNLOADS_HTML: &str = include_str!("ui/downloads.html");

/// Taille de la fenêtre déroulante des téléchargements.
const DOWNLOADS_POPUP_SIZE: (f64, f64) = (380.0, 470.0);

/// Vrai quand WebView2 donne la progression exacte des téléchargements (Windows).
const NATIVE_DOWNLOADS: bool = cfg!(all(windows, feature = "native"));

/// Thèmes clairs (les autres sont sombres) — doit correspondre à themes.js.
const LIGHT_THEMES: &[&str] = &["clair", "sable"];

/// Schéma des pages internes (page d'accueil, fond d'écran).
const SCHEME: &str = "nyx";

/// URL réelle d'une page interne. WebView2 expose les protocoles personnalisés
/// sous la forme http://<schéma>.localhost/, les autres moteurs en <schéma>://localhost/.
fn internal_url(page: &str) -> String {
    if cfg!(windows) {
        format!("http://{SCHEME}.localhost/{page}")
    } else {
        format!("{SCHEME}://localhost/{page}")
    }
}

fn is_internal(url: &str) -> bool {
    url.starts_with(&internal_url(""))
}

/// Événements envoyés à la boucle principale depuis les callbacks et les threads.
enum UserEvent {
    /// Message JSON venant de l'interface d'une fenêtre (numéro de fenêtre, message).
    Ui(u32, String),
    /// Événement concernant un onglet précis.
    Tab(u32, TabEvent),
    /// Message JSON venant du mini-lecteur.
    Player(String),
    /// Moment de lecture renvoyé par le mini-lecteur (pour reprendre dans l'onglet).
    PlayerTime(f64),
    /// Titre de la page d'un panneau web (fenêtre, panneau, titre).
    PanelTitle(u32, String, String),
    /// Titre de la page du lecteur musical (il n'appartient à aucune fenêtre).
    MusicTitle(String),
    /// Lien « nouvelle fenêtre » ouvert depuis un panneau ou le lecteur musical.
    PanelLink(String),
    /// URL envoyée par un second lancement de Nyx ("" = afficher la fenêtre).
    External(String),
    /// Téléchargements : début, progression, fin.
    Download(DownloadEvent),
    /// Message JSON venant de la fenêtre déroulante des téléchargements.
    DownloadsUi(String),
    /// Message JSON venant d'un menu clic droit ou de la fenêtre « Ajouter / Modifier ».
    PopupUi(String),
    /// Relevé demandé par la page « Diagnostic mémoire » (onglet, mesures).
    MemoryReport(u32, Value),
    /// Résultat d'une vérification de mise à jour.
    Update(updater::UpdateEvent),
}

/// Événements de téléchargement (envoyés par wry ou, sous Windows, par wintrack.rs).
#[cfg_attr(not(all(windows, feature = "native")), allow(dead_code))]
enum DownloadEvent {
    Started { id: u64, url: String, path: PathBuf, total: u64 },
    Progress { id: u64, received: u64, total: u64 },
    Finished { id: u64, ok: bool, path: Option<PathBuf> },
    /// Fin signalée par wry, qui ne connaît que l'URL (hors Windows).
    FinishedUrl { url: String, ok: bool, path: Option<PathBuf> },
}

enum TabEvent {
    Title(String),
    Loading(bool, String),
    OpenInNewTab(String),
    Ipc(String),
}

/// Un onglet. `view` vaut `None` quand l'onglet est en veille (mémoire libérée).
struct Tab {
    id: u32,
    view: Option<WebView>,
    title: String,
    url: String,
    loading: bool,
    incognito: bool,
    zoom: f64,
    /// Dernier moment où l'onglet a été affiché (ou a joué du son).
    last_active: Instant,
    /// Vidéo de cet onglet affichée en « image dans l'image » : page à ne pas geler.
    pip: bool,
    rest: Rest,
}

/// Niveau de repos de la page d'un onglet caché (voir power.rs).
#[derive(Clone, Copy, PartialEq)]
enum Rest {
    Awake,
    Low,
    Suspended,
}

/// Fenêtre flottante qui affiche une vidéo par-dessus les autres applications.
struct MiniPlayer {
    // Webview avant fenêtre : Rust détruit les champs dans l'ordre de déclaration
    view: WebView,
    window: Window,
    /// Onglet d'où vient la vidéo.
    source_tab: u32,
    /// Ouvert automatiquement en quittant l'onglet => revient seul quand on y retourne.
    auto: bool,
}

/// Fenêtre déroulante « Téléchargements », sous le bouton de la barre d'outils.
struct DownloadsPopup {
    view: WebView,
    window: Window,
}

/// État global du navigateur (vit sur le thread principal).
struct Browser {
    /// Numéro de la fenêtre courante (les autres attendent dans `others`, voir multiwin.rs).
    win_key: u32,
    others: Vec<multiwin::WinSlot>,
    next_win_key: u32,
    // L'interface est déclarée avant sa fenêtre : elle est détruite en premier
    ui: WebView,
    window: Window,
    proxy: EventLoopProxy<UserEvent>,
    /// Partagé avec le gestionnaire du protocole interne (autre thread).
    config: Arc<Mutex<Config>>,
    bookmarks: Vec<Shortcut>,
    history: Vec<HistoryEntry>,
    tabs: Vec<Tab>,
    active: usize,
    next_id: u32,
    /// Panneau ouvert : "bookmarks", "history", "settings", "music", "web-0"… ou rien.
    panel: Option<String>,
    /// Webview du panneau web ouvert (détruite à sa fermeture). La musique est à part, dans `music`.
    panel_views: HashMap<String, WebView>,
    panel_titles: HashMap<String, String>,
    /// Dernière adresse de chaque panneau web fermé, pour le rouvrir au même endroit.
    panel_urls: HashMap<String, String>,
    /// Lecteur musical, commun à toutes les fenêtres.
    music: music::MusicManager,
    /// Plus aucune fenêtre affichée : seule la musique tourne (voir lifecycle.rs).
    background: bool,
    player: Option<MiniPlayer>,
    /// Onglets fermés récemment (pour Ctrl+Maj+T).
    closed: Vec<String>,
    /// Dernière session écrite sur le disque (évite les écritures inutiles).
    saved_session: Session,
    /// Taille/position « normale » de la fenêtre (hors maximisé).
    window_state: Option<WindowState>,
    next_tick: Instant,
    /// Téléchargements (le plus récent en premier).
    downloads: Vec<downloads::Download>,
    downloads_popup: Option<DownloadsPopup>,
    /// Fermeture récente de la fenêtre déroulante (évite qu'un clic sur le bouton la rouvre aussitôt).
    downloads_closed_at: Option<Instant>,
    /// Demande d'ouverture de la fenêtre déroulante (position du bouton), traitée dans la boucle.
    downloads_request: Option<(f64, f64, f64, f64)>,
    /// Téléchargements terminés que l'utilisateur n'a pas encore vus.
    downloads_unseen: usize,
    #[cfg(all(windows, feature = "native"))]
    download_ops: wintrack::Operations,
    /// Menu clic droit ou fenêtre « Ajouter / Modifier » ouverte.
    popup: Option<menus::Popup>,
    popup_request: Option<menus::PopupRequest>,
    /// Onglet à déplacer dans une nouvelle fenêtre (menu clic droit), traité dans la boucle.
    detach_request: Option<u32>,
    /// Nouvelle fenêtre demandée (Ctrl+N), traitée dans la boucle.
    new_window_request: bool,
    /// Historique modifié depuis la dernière écriture sur le disque.
    history_dirty: bool,
    /// Nyx doit se fermer (ex. : l'installateur de mise à jour vient d'être lancé).
    quit_requested: bool,
    /// Outils de développement ancrés à droite (Windows).
    dock: Option<devtools::Dock>,
    /// Une vidéo (ou une page) est en plein écran : la page couvre tout l'écran.
    fullscreen: bool,
    /// Fenêtre réduite dans la barre des tâches : ses pages sont cachées.
    minimized: bool,
    /// Barre d'information affichée sous la barre d'outils (texte + bouton), ou rien.
    infobar: Option<Value>,
    /// Installateur téléchargé quand Nyx ne peut pas se remplacer lui-même.
    pending_release: Option<updater::Release>,
    /// Moteur partagé, en dernier : il doit survivre à toutes les webviews.
    engine: engine::Engine,
}

fn main() {
    // URL passées en argument (lien cliqué, fichier ouvert avec Nyx…)
    let args: Vec<String> = std::env::args().skip(1).filter_map(|a| instance::arg_to_url(&a)).collect();

    // Nyx est déjà ouvert ? On lui transmet les URL et on s'arrête là.
    if instance::forward_to_running(&args) {
        return;
    }
    updater::cleanup_old_version();

    let event_loop: EventLoop<UserEvent> = EventLoopBuilder::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let config: Config = config::load_config();
    let session = config::load_session();

    // Fenêtre principale, à la taille et à la place de la dernière fois.
    let placement = session.window.clone().map(multiwin::Placement::Saved);
    // Les données du moteur (cookies, cache…) vont dans %APPDATA%\Nyx\profile.
    // Port de débogage fixé au démarrage : le moteur ne peut pas changer ses options en cours de route.
    let mut engine =
        engine::Engine::new(config::data_dir().join("profile"), &config);
    let (window, ui) = multiwin::create_window(
        &event_loop, &proxy, &mut engine, 0, &config.accent_color, &config.theme, placement.as_ref(), None,
    )
    .expect("impossible de créer la fenêtre");

    // Écoute des lancements suivants (instance unique).
    let ext_proxy = proxy.clone();
    instance::listen(move |url| {
        let _ = ext_proxy.send_event(UserEvent::External(url));
    });

    let mut browser = Browser {
        win_key: 0,
        others: Vec::new(),
        next_win_key: 1,
        window,
        ui,
        proxy,
        config: Arc::new(Mutex::new(config.clone())),
        bookmarks: config::load("bookmarks.json"),
        history: config::load("history.json"),
        tabs: Vec::new(),
        active: 0,
        next_id: 1,
        panel: None,
        panel_views: HashMap::new(),
        panel_titles: HashMap::new(),
        panel_urls: HashMap::new(),
        music: music::MusicManager::new(&event_loop),
        background: false,
        player: None,
        closed: Vec::new(),
        saved_session: session.clone(),
        window_state: session.window.clone(),
        next_tick: Instant::now() + TICK,
        downloads: downloads::load(),
        downloads_popup: None,
        downloads_closed_at: None,
        downloads_request: None,
        downloads_unseen: 0,
        #[cfg(all(windows, feature = "native"))]
        download_ops: Default::default(),
        popup: None,
        popup_request: None,
        detach_request: None,
        new_window_request: false,
        history_dirty: false,
        quit_requested: false,
        dock: None,
        fullscreen: false,
        minimized: false,
        infobar: None,
        pending_release: None,
        engine,
    };

    // Restauration des onglets : ils sont recréés en veille, seul l'onglet actif se charge.
    if config.restore_session && !session.tabs.is_empty() {
        for tab in &session.tabs {
            browser.new_tab_sleeping(tab);
        }
        browser.select(session.active.min(browser.tabs.len() - 1));
    }
    for url in args {
        browser.new_tab(Some(url), false);
    }
    if browser.tabs.is_empty() {
        browser.new_tab(None, false);
    }
    // Fenêtres supplémentaires de la dernière session (onglets détachés)
    if config.restore_session {
        for win in &session.windows {
            let tabs: Vec<Tab> = win.tabs.iter().map(|t| browser.sleeping_tab(t)).collect();
            let placement = win.window.clone().map_or(multiwin::Placement::Cascade, multiwin::Placement::Saved);
            if browser.open_window(&event_loop, placement, tabs) {
                browser.select(win.active.min(browser.tabs.len().saturating_sub(1)));
            }
        }
        browser.focus_win(0);
    }
    // Mise à jour : vérification discrète en arrière-plan
    if config.auto_update {
        updater::check_in_background(config.update_repo.clone(), browser.proxy.clone(), false);
    }

    let mut running = Some(browser);
    event_loop.run(move |event, target, control_flow| {
        // Fin de la boucle (Quitter, mise à jour, arrêt de Windows) : `run` termine ensuite le
        // processus sans rien détruire, il faut donc libérer les webviews ici.
        if matches!(event, Event::LoopDestroyed) {
            if let Some(browser) = running.take() {
                browser.shutdown();
            }
            return;
        }
        let Some(browser) = running.as_mut() else { return };

        // Tâches de fond à intervalle fixe (même si des événements arrivent sans arrêt).
        let now = Instant::now();
        if now >= browser.next_tick {
            browser.tick();
            browser.next_tick = now + TICK;
        }
        *control_flow = ControlFlow::WaitUntil(browser.next_tick);

        // Les fenêtres flottantes demandées pendant le traitement d'un message sont créées
        // à la fin de celui-ci (seule la boucle peut créer des fenêtres).
        let is_user_event = matches!(event, Event::UserEvent(_));

        match event {
            Event::WindowEvent { window_id, event, .. } => {
                // Menu clic droit / fenêtre « Ajouter / Modifier »
                if browser.popup.as_ref().is_some_and(|p| p.window.id() == window_id) {
                    if matches!(event, WindowEvent::CloseRequested) {
                        browser.close_popup();
                    }
                    return;
                }
                // Fenêtre déroulante des téléchargements.
                // Attention : on n'utilise PAS Focused(false) pour la fermer. Sous Windows, quand la
                // page web à l'intérieur prend le focus, la fenêtre qui la contient reçoit
                // « focus perdu » : elle se fermait aussitôt ouverte. C'est la page elle-même
                // qui signale quand on clique ailleurs (voir downloads.html).
                if browser.downloads_popup.as_ref().is_some_and(|p| p.window.id() == window_id) {
                    if matches!(event, WindowEvent::CloseRequested) {
                        browser.close_downloads_popup();
                    }
                    return;
                }
                // Événements du mini-lecteur
                if browser.player.as_ref().is_some_and(|p| p.window.id() == window_id) {
                    match event {
                        WindowEvent::CloseRequested => browser.player = None,
                        WindowEvent::Resized(_) => {
                            if let Some(p) = &browser.player {
                                let _ = p.view.set_bounds(full_bounds(&p.window));
                            }
                        }
                        _ => {}
                    }
                    return;
                }
                // Une des fenêtres Nyx : on la rend courante avant de traiter l'événement
                if !browser.focus_window_id(window_id) {
                    return;
                }
                match event {
                    // Croix, Alt+F4 : ferme la fenêtre, ne quitte jamais Nyx
                    WindowEvent::CloseRequested => browser.close_current_window(),
                    WindowEvent::Resized(_) | WindowEvent::Moved(_) => {
                        // Les fenêtres flottantes ne suivraient pas : on les ferme.
                        browser.close_popups();
                        browser.remember_window();
                        // Fenêtre réduite : rien à placer, mais des surfaces graphiques à rendre
                        browser.update_minimized();
                        if browser.minimized {
                            return;
                        }
                        browser.layout();
                        // Icône agrandir/restaurer et bordures de redimensionnement
                        browser.eval_ui("setMaximized", &json!(browser.window.is_maximized()));
                    }
                    _ => {}
                }
            }
            Event::UserEvent(UserEvent::Ui(key, msg)) => {
                // Fenêtre cachée : seuls des clics en retard peuvent encore arriver
                if browser.background || !browser.focus_win(key) {
                    return;
                }
                if let Ok(value) = serde_json::from_str::<Value>(&msg) {
                    // Onglet lâché hors de la fenêtre : nouvelle fenêtre (besoin de `target`)
                    if value["cmd"] == "tab_detach" {
                        let at = value["x"].as_f64().zip(value["y"].as_f64());
                        browser.detach_tab(target, value["id"].as_u64().unwrap_or(0) as u32, at);
                    } else if browser.handle_command(&value) {
                        browser.save_all();
                        *control_flow = ControlFlow::Exit;
                    }
                }
                if let Some(rect) = browser.downloads_request.take() {
                    browser.open_downloads_popup(target, rect);
                }
            }
            Event::UserEvent(UserEvent::Download(ev)) => browser.handle_download(ev),
            Event::UserEvent(UserEvent::PopupUi(msg)) => {
                if let Ok(value) = serde_json::from_str::<Value>(&msg) {
                    browser.handle_popup_command(&value);
                }
            }
            Event::UserEvent(UserEvent::DownloadsUi(msg)) => {
                if let Ok(value) = serde_json::from_str::<Value>(&msg) {
                    browser.handle_downloads_command(&value);
                }
            }
            Event::UserEvent(UserEvent::Tab(id, ev)) => {
                // En arrière-plan, il ne reste que des messages en retard de pages détruites
                if !browser.background && browser.focus_tab_owner(id) {
                    browser.handle_tab_event(id, ev, target);
                }
            }
            Event::UserEvent(UserEvent::Player(msg)) => {
                let cmd = serde_json::from_str::<Value>(&msg).ok().and_then(|v| v["cmd"].as_str().map(String::from));
                if let Some(player) = &browser.player {
                    match cmd.as_deref() {
                        // Glisser la vidéo = déplacer la fenêtre
                        Some("drag") => {
                            let _ = player.window.drag_window();
                        }
                        // Bords/coins de la vidéo = redimensionner
                        Some(dir) if dir.starts_with("resize-") => {
                            if let Some(direction) = resize_direction(&dir["resize-".len()..]) {
                                let _ = player.window.drag_resize_window(direction);
                            }
                        }
                        Some("popin") => browser.popin(),
                        Some("close_player") => browser.player = None,
                        _ => {}
                    }
                }
            }
            Event::UserEvent(UserEvent::PlayerTime(time)) => browser.finish_popin(time),
            Event::UserEvent(UserEvent::PanelTitle(key, id, title)) => {
                if !browser.focus_win(key) {
                    return;
                }
                browser.eval_ui("setPanelTitle", &json!({ "id": id, "title": title }));
                browser.panel_titles.insert(id, title);
            }
            Event::UserEvent(UserEvent::MusicTitle(title)) => browser.set_music_title(title),
            Event::UserEvent(UserEvent::PanelLink(url)) => {
                // Sans fenêtre affichée, une page ne doit pas pouvoir rouvrir Nyx toute seule
                if !browser.background {
                    browser.open_external(url);
                }
            }
            Event::UserEvent(UserEvent::External(url)) => browser.open_external(url),
            Event::UserEvent(UserEvent::MemoryReport(tab_id, report)) => {
                if browser.focus_tab_owner(tab_id)
                    && let Some(index) = browser.index_of(tab_id)
                    && is_internal(&browser.tabs[index].url)
                    && let Some(view) = &browser.tabs[index].view
                {
                    let _ = view.evaluate_script(&format!("window.nyxMemory && nyxMemory({report})"));
                }
            }
            Event::UserEvent(UserEvent::Update(update)) => browser.handle_update(update),
            _ => {}
        }

        if is_user_event && let Some(request) = browser.popup_request.take() {
            browser.open_popup(target, request);
        }
        if is_user_event && let Some(tab_id) = browser.detach_request.take() {
            browser.detach_tab(target, tab_id, None);
        }
        if browser.quit_requested {
            *control_flow = ControlFlow::Exit;
            return;
        }
        if is_user_event && std::mem::take(&mut browser.new_window_request) {
            browser.open_window(target, multiwin::Placement::Cascade, Vec::new());
        }
    });
}

impl Browser {
    // ------------------------------------------------------------------
    // Disposition
    // ------------------------------------------------------------------

    /// Hauteur de l'interface au-dessus des pages (avec ou sans barre de favoris).
    fn top_height(&self) -> f64 {
        TOP_BAR_HEIGHT
            + if self.current_config().show_bookmarks_bar { BOOKMARKS_BAR_HEIGHT } else { 0.0 }
            + if self.infobar.is_some() { INFOBAR_HEIGHT } else { 0.0 }
    }

    /// Largeur du panneau ouvert (0 si aucun).
    fn panel_width(&self) -> f64 {
        self.panel.as_deref().map_or(0.0, |id| self.width_of_panel(id))
    }

    fn width_of_panel(&self, id: &str) -> f64 {
        let default = if is_web_panel(id) { WEB_PANEL_WIDTH } else { LIST_PANEL_WIDTH };
        self.current_config().panel_widths.get(id).copied().unwrap_or(default)
    }

    fn window_logical_size(&self) -> LogicalSize<f64> {
        self.window.inner_size().to_logical::<f64>(self.window.scale_factor())
    }

    /// Zone occupée par le contenu des onglets.
    fn content_bounds(&self) -> Rect {
        let size = self.window_logical_size();
        let left = SIDEBAR_WIDTH + self.panel_width();
        let top = self.top_height();
        let border = self.resize_border();
        let right = self.dock_width();
        logical_rect(left, top, size.width - left - border - right, size.height - top - border)
    }

    /// Bordure laissée libre à droite et en bas pour redimensionner (0 si agrandie).
    fn resize_border(&self) -> f64 {
        if self.window.is_maximized() || self.fullscreen { 0.0 } else { RESIZE_BORDER }
    }

    /// Zone d'un panneau web (hors de la fenêtre si ce panneau n'est pas ouvert).
    fn panel_view_bounds(&self, id: &str) -> Rect {
        let size = self.window_logical_size();
        let top = self.top_height() + PANEL_HEADER_HEIGHT;
        let x = if self.panel.as_deref() == Some(id) { SIDEBAR_WIDTH } else { -10_000.0 };
        logical_rect(x, top, self.width_of_panel(id) - PANEL_HANDLE, size.height - top - self.resize_border())
    }

    /// Recalcule la place de chaque webview (après redimensionnement ou ouverture d'un panneau).
    fn layout(&self) {
        let _ = self.ui.set_bounds(full_bounds(&self.window));
        // Plein écran : l'onglet actif prend toute la fenêtre, le reste part hors de la vue
        if self.fullscreen {
            let hidden = logical_rect(-10_000.0, 0.0, 400.0, 300.0);
            for (i, tab) in self.tabs.iter().enumerate() {
                if let Some(view) = &tab.view {
                    let _ = view.set_bounds(if i == self.active { full_bounds(&self.window) } else { hidden });
                }
            }
            for view in self.panel_views.values() {
                let _ = view.set_bounds(hidden);
            }
            self.music.set_bounds(self.win_key, hidden);
            if let Some(dock) = &self.dock {
                let _ = dock.view.set_bounds(hidden);
            }
            return;
        }
        let bounds = self.content_bounds();
        for tab in &self.tabs {
            if let Some(view) = &tab.view {
                let _ = view.set_bounds(bounds);
            }
        }
        for (id, view) in &self.panel_views {
            let _ = view.set_bounds(self.panel_view_bounds(id));
        }
        if self.panel.as_deref() == Some("music") {
            self.music.set_bounds(self.win_key, self.panel_view_bounds("music"));
        }
        if let Some(dock) = &self.dock {
            let _ = dock.view.set_bounds(self.dock_bounds());
        }
    }

    /// Mémorise la taille/position normale de la fenêtre (pas quand elle est réduite).
    fn remember_window(&mut self) {
        if self.window.is_minimized() {
            return;
        }
        let maximized = self.window.is_maximized();
        if maximized {
            // On garde la taille « normale » précédente pour la prochaine ouverture.
            if let Some(ws) = &mut self.window_state {
                ws.maximized = true;
            }
            return;
        }
        let Ok(pos) = self.window.outer_position() else { return };
        let size = self.window.inner_size();
        self.window_state = Some(WindowState { x: pos.x, y: pos.y, width: size.width, height: size.height, maximized: false });
    }

    // ------------------------------------------------------------------
    // Gestion des onglets
    // ------------------------------------------------------------------

    fn current_config(&self) -> Config {
        self.config.lock().map(|c| c.clone()).unwrap_or_default()
    }

    /// Construit la webview d'un onglet avec tous ses gestionnaires.
    fn build_view(&mut self, id: u32, url: &str, incognito: bool) -> Option<WebView> {
        let cfg = self.current_config();
        let rules = adblock::blocked_rules(&cfg.extra_blocked_domains);
        let bounds = self.content_bounds();

        let p_title = self.proxy.clone();
        let p_load = self.proxy.clone();
        let p_new = self.proxy.clone();
        let p_ipc = self.proxy.clone();
        let p_dl = self.proxy.clone();
        let nav_rules = rules.clone();
        let shared_cfg = Arc::clone(&self.config);

        // Options transmises au script des onglets
        let tab_options = json!({ "popoutButton": cfg.video_popout_button, "accent": cfg.accent_color });

        let needs_protocol = self.engine.needs_protocol(SCHEME);

        let mut builder = self
            .engine
            .builder()
            .with_url(url)
            .with_bounds(bounds)
            .with_incognito(incognito)
            .with_devtools(true)
            .with_hotkeys_zoom(true)
            .with_initialization_script(format!("window.__NYX = {tab_options};\n{TAB_SCRIPT}"))
            .with_document_title_changed_handler(move |title| {
                let _ = p_title.send_event(UserEvent::Tab(id, TabEvent::Title(title)));
            })
            .with_on_page_load_handler(move |event, url| {
                let loading = matches!(event, PageLoadEvent::Started);
                let _ = p_load.send_event(UserEvent::Tab(id, TabEvent::Loading(loading, url)));
            })
            // Les liens « nouvelle fenêtre » s'ouvrent dans un nouvel onglet.
            .with_new_window_req_handler(move |url, _features| {
                let _ = p_new.send_event(UserEvent::Tab(id, TabEvent::OpenInNewTab(url)));
                NewWindowResponse::Deny
            })
            .with_navigation_handler(move |url| !adblock::is_blocked(&url, &nav_rules))
            .with_ipc_handler(move |req: Request<String>| {
                let _ = p_ipc.send_event(UserEvent::Tab(id, TabEvent::Ipc(req.into_body())));
            })
            ;
        builder = with_download_handlers(builder, p_dl);

        if needs_protocol {
            // Pages internes, générées à chaque visite avec la config actuelle.
            builder = builder.with_custom_protocol(SCHEME.into(), move |_id, req| serve_internal(&req, &shared_cfg));
        }
        builder = with_blocker_script(builder, &cfg);
        builder = with_web_theme(builder, &cfg.theme);

        match builder.build_as_child(&self.window) {
            Ok(view) => {
                self.engine.remember(&view);
                self.install_network_blocker(&view, &cfg);
                self.install_native_features(&view, incognito);
                Some(view)
            }
            Err(err) => {
                eprintln!("Erreur de création d'onglet : {err}");
                self.engine.forget();
                None
            }
        }
    }

    /// Ouvre un onglet actif. `url = None` => page d'accueil.
    fn new_tab(&mut self, url: Option<String>, incognito: bool) {
        let url = url.unwrap_or_else(|| internal_url("home"));
        let id = self.next_id;
        self.next_id += 1;
        let view = self.build_view(id, &url, incognito);
        self.tabs.push(Tab {
            id,
            view,
            title: if incognito { "Navigation privée".into() } else { "Nouvel onglet".into() },
            url,
            loading: true,
            incognito,
            zoom: 1.0,
            last_active: Instant::now(),
            pip: false,
            rest: Rest::Awake,
        });
        self.select(self.tabs.len() - 1);
    }

    /// Ajoute un onglet en veille (chargé seulement quand on le sélectionne).
    fn new_tab_sleeping(&mut self, saved: &SavedTab) {
        let tab = self.sleeping_tab(saved);
        self.tabs.push(tab);
    }

    /// Crée un onglet en veille (sans page chargée) à partir d'un onglet sauvegardé.
    fn sleeping_tab(&mut self, saved: &SavedTab) -> Tab {
        let id = self.next_id;
        self.next_id += 1;
        Tab {
            id,
            view: None,
            title: if saved.title.is_empty() { display_url(&saved.url) } else { saved.title.clone() },
            url: saved.url.clone(),
            loading: false,
            incognito: false,
            zoom: 1.0,
            last_active: Instant::now(),
            pip: false,
            rest: Rest::Awake,
        }
    }

    /// Active l'onglet `index` : affiche sa webview, cache les autres, le réveille si besoin.
    fn select(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        let previous = self.active;
        if self.fullscreen && previous != index {
            // On quitte le plein écran de l'onglet précédent
            if let Some(v) = self.tabs.get(previous).and_then(|t| t.view.as_ref()) {
                let _ = v.evaluate_script("document.fullscreenElement && document.exitFullscreen()");
            }
            self.set_fullscreen(false);
        }

        // Pop-up automatique : la vidéo de l'onglet qu'on quitte part dans le mini-lecteur.
        if previous != index
            && self.current_config().auto_popout
            && let Some(view) = self.tabs.get(previous).and_then(|t| t.view.as_ref())
        {
            let _ = view.evaluate_script("window.__nyxAutoPopout && window.__nyxAutoPopout()");
        }

        self.active = index;
        if self.tabs[index].view.is_none() {
            let (id, url, incognito, zoom) = {
                let t = &self.tabs[index];
                (t.id, t.url.clone(), t.incognito, t.zoom)
            };
            let view = self.build_view(id, &url, incognito);
            if let Some(v) = &view {
                let _ = v.zoom(zoom);
            }
            self.tabs[index].view = view;
        }
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            if i == index {
                tab.wake();
            } else if i == previous {
                tab.rest();
            } else if let Some(view) = &tab.view {
                let _ = view.set_visible(false);
            }
        }
        let tab = &mut self.tabs[index];
        if let Some(view) = &tab.view {
            let _ = view.focus();
        }
        let tab_id = tab.id;
        let title = tab.title.clone();
        self.window.set_title(&format!("{title} — Nyx"));

        // Les outils de développement ancrés suivent l'onglet actif
        if self.dock.is_some() {
            self.dock_follow_active();
        }

        // Retour sur l'onglet d'une vidéo partie automatiquement : on la ramène.
        if self.player.as_ref().is_some_and(|p| p.auto && p.source_tab == tab_id) {
            self.popin();
        }
        self.sync_ui();
    }

    fn close_tab(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        let tab = self.tabs.remove(index);
        if !tab.incognito && !is_internal(&tab.url) {
            self.closed.push(tab.url);
        }
        // `tab.view` est détruite ici => la mémoire de la page est libérée.
        if self.tabs.is_empty() {
            self.new_tab(None, false);
            return;
        }
        let next = if index <= self.active { self.active.saturating_sub(1) } else { self.active };
        self.active = next.min(self.tabs.len() - 1);
        self.select(self.active);
    }

    fn index_of(&self, id: u32) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    fn active_view(&self) -> Option<&WebView> {
        self.tabs.get(self.active).and_then(|t| t.view.as_ref())
    }

    /// Tâches de fond : veille des onglets, sauvegarde de la session.
    fn tick(&mut self) {
        self.poll_download_sizes();
        if self.background {
            self.release_background_views();
        } else {
            self.sleep_idle_tabs();
            self.unload_closed_panels(); // ceux qu'un téléchargement avait retenus
        }
        self.save_session();
        // L'historique survit lui aussi à un plantage (avant : écrit seulement à la fermeture)
        if std::mem::take(&mut self.history_dirty) {
            config::save("history.json", &self.history);
        }
    }

    /// Met en veille les onglets inactifs de TOUTES les fenêtres (économie de RAM).
    fn sleep_idle_tabs(&mut self) {
        let minutes = self.current_config().tab_sleep_minutes;
        // Détruire une page coupe son téléchargement : on attend la fin
        if minutes == 0 || self.has_active_downloads() {
            return;
        }
        let limit = Duration::from_secs(minutes * 60);
        // L'onglet d'où vient la vidéo du mini-lecteur reste chargé
        let keep = self.player.as_ref().map(|p| p.source_tab);
        let mut changed = lifecycle::rest_idle_tabs(&mut self.tabs, self.active, limit, keep);
        for other in &mut self.others {
            changed |= lifecycle::rest_idle_tabs(&mut other.tabs, other.active, limit, keep);
        }
        if changed {
            self.sync_ui();
        }
    }

    // ------------------------------------------------------------------
    // Navigation
    // ------------------------------------------------------------------

    /// Transforme le texte de la barre d'adresse en URL (adresse ou recherche).
    fn resolve_input(&self, text: &str) -> String {
        let text = text.trim();
        let looks_like_url = text.contains("://")
            || text.starts_with("localhost")
            || (text.contains('.') && !text.contains(' '));
        if looks_like_url {
            if text.contains("://") { text.to_string() } else { format!("https://{text}") }
        } else {
            self.current_config().search_engine.replace("%s", &url_encode(text))
        }
    }

    fn navigate(&mut self, url: String) {
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.url = url.clone();
            if let Some(view) = &tab.view {
                let _ = view.load_url(&url);
                let _ = view.focus();
            }
        }
        self.sync_ui();
    }

    /// Ouvre un raccourci de la barre latérale : réutilise un onglet du même site s'il existe.
    fn open_shortcut(&mut self, url: &str) {
        let host = host_of(url);
        if let Some(index) = self.tabs.iter().position(|t| !host.is_empty() && host_of(&t.url) == host) {
            self.select(index);
        } else {
            self.new_tab(Some(url.to_string()), false);
        }
    }

    /// URL reçue d'un autre lancement de Nyx (raccourci, lien cliqué dans une autre appli).
    fn open_external(&mut self, url: String) {
        self.reveal(Some(url).filter(|u| !u.is_empty()));
    }

    fn set_zoom(&mut self, delta: f64) {
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.zoom = if delta == 0.0 { 1.0 } else { (tab.zoom + delta).clamp(0.3, 3.0) };
            if let Some(view) = &tab.view {
                let _ = view.zoom(tab.zoom);
            }
        }
        self.sync_ui();
    }

    fn toggle_bookmark(&mut self) {
        let Some(tab) = self.tabs.get(self.active) else { return };
        if is_internal(&tab.url) {
            return;
        }
        if let Some(pos) = self.bookmarks.iter().position(|b| b.url == tab.url) {
            self.bookmarks.remove(pos);
        } else {
            self.bookmarks.push(Shortcut { name: tab.title.clone(), url: tab.url.clone() });
        }
        config::save("bookmarks.json", &self.bookmarks);
        self.sync_ui();
    }

    // ------------------------------------------------------------------
    // Mini-lecteur vidéo (pop-up)
    // ------------------------------------------------------------------

    /// Ouvre la vidéo de `url` dans une petite fenêtre toujours au premier plan.
    fn open_player(&mut self, target: &EventLoopWindowTarget<UserEvent>, source_tab: u32, url: &str, time: f64, auto: bool) {
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return;
        }
        self.player = None; // un seul mini-lecteur à la fois

        // Coin inférieur droit de l'écran courant
        let (w, h) = PLAYER_SIZE;
        let mut builder = WindowBuilder::new()
            .with_title("Nyx — Mini-lecteur")
            .with_inner_size(LogicalSize::new(w, h))
            .with_min_inner_size(LogicalSize::new(240.0, 135.0))
            .with_always_on_top(true)
            // Comme dans Opera : pas de barre de titre, uniquement la vidéo.
            // Déplacement et redimensionnement se font depuis la page (voir player.js).
            .with_window_icon(make_icon(&self.current_config().accent_color));
        builder = with_frameless(builder);
        if let Some(monitor) = self.window.current_monitor() {
            let scale = monitor.scale_factor();
            let origin = monitor.position();
            let size = monitor.size();
            let x = origin.x + size.width as i32 - ((w + 32.0) * scale) as i32;
            let y = origin.y + size.height as i32 - ((h + 96.0) * scale) as i32;
            builder = builder.with_position(PhysicalPosition::new(x, y));
        }
        let Ok(window) = builder.build(target) else { return };

        let p_ipc = self.proxy.clone();
        let p_new = self.proxy.clone();
        let cfg = self.current_config();
        let theme = cfg.theme.clone();
        let mut view_builder = self
            .engine
            .builder()
            .with_url(url)
            .with_bounds(full_bounds(&window))
            .with_background_throttling(BackgroundThrottlingPolicy::Disabled)
            .with_initialization_script(format!("window.__NYX_START = {time};\n{PLAYER_SCRIPT}"))
            .with_ipc_handler(move |req: Request<String>| {
                let _ = p_ipc.send_event(UserEvent::Player(req.into_body()));
            })
            .with_new_window_req_handler(move |url, _| {
                let _ = p_new.send_event(UserEvent::External(url));
                NewWindowResponse::Deny
            });
        // Le bloqueur est aussi actif ici (sinon une pub YouTube se relancerait).
        view_builder = with_blocker_script(view_builder, &cfg);
        view_builder = with_web_theme(view_builder, &theme);

        match view_builder.build_as_child(&window) {
            Ok(view) => {
                self.engine.remember(&view);
                self.install_network_blocker(&view, &cfg);
                self.player = Some(MiniPlayer { window, view, source_tab, auto });
            }
            Err(err) => {
                eprintln!("Erreur du mini-lecteur : {err}");
                self.engine.forget();
            }
        }
    }

    /// Demande au mini-lecteur où en est la vidéo, puis la ramène dans son onglet.
    fn popin(&mut self) {
        let Some(player) = &self.player else { return };
        let proxy = self.proxy.clone();
        let asked = player.view.evaluate_script_with_callback(
            "window.__nyxCurrentTime ? window.__nyxCurrentTime() : 0",
            move |result| {
                let time = result.trim_matches('"').parse::<f64>().unwrap_or(0.0);
                let _ = proxy.send_event(UserEvent::PlayerTime(time));
            },
        );
        if asked.is_err() {
            self.finish_popin(0.0);
        }
    }

    fn finish_popin(&mut self, time: f64) {
        let Some(player) = self.player.take() else { return }; // ferme la fenêtre
        self.focus_tab_owner(player.source_tab);
        if let Some(index) = self.index_of(player.source_tab) {
            if index != self.active {
                self.select(index);
            }
            if let Some(view) = &self.tabs[index].view {
                let _ = view.evaluate_script(&format!("window.__nyxResume && window.__nyxResume({time})"));
            }
        }
        self.window.set_focus();
    }

    // ------------------------------------------------------------------
    // Musique
    // ------------------------------------------------------------------

    /// URL d'origine d'un panneau web ("music" ou "web-<n>").
    fn panel_url(&self, id: &str) -> Option<String> {
        let cfg = self.current_config();
        if id == "music" {
            return Some(cfg.music_service);
        }
        let index: usize = id.strip_prefix("web-")?.parse().ok()?;
        cfg.web_panels.get(index).map(|p| p.url.clone())
    }

    /// Crée la webview du panneau `id`, à l'adresse où on l'avait laissé.
    fn ensure_panel_view(&mut self, id: &str) {
        if let Some(view) = self.panel_views.get(id) {
            let _ = view.set_visible(true); // gardé caché pendant un téléchargement
            return;
        }
        let Some(url) = self.panel_urls.get(id).cloned().or_else(|| self.panel_url(id)) else { return };
        if let Some(view) = self.build_panel_view(id, &url, self.panel_view_bounds(id)) {
            self.panel_views.insert(id.to_string(), view);
        }
    }

    /// Construit la webview d'un panneau web ou du lecteur musical (`id` = "music").
    fn build_panel_view(&mut self, id: &str, url: &str, bounds: Rect) -> Option<WebView> {
        let cfg = self.current_config();
        let p_title = self.proxy.clone();
        let p_new = self.proxy.clone();
        let title_id = id.to_string();
        let win_key = self.win_key;
        let is_music = id == "music";
        let mut builder = self
            .engine
            .builder()
            .with_url(url)
            .with_bounds(bounds)
            .with_document_title_changed_handler(move |title| {
                let _ = p_title.send_event(if is_music {
                    UserEvent::MusicTitle(title)
                } else {
                    UserEvent::PanelTitle(win_key, title_id.clone(), title)
                });
            })
            // Liens « nouvelle fenêtre » : dans un onglet de Nyx
            .with_new_window_req_handler(move |url, _| {
                let _ = p_new.send_event(UserEvent::PanelLink(url));
                NewWindowResponse::Deny
            });
        if is_music {
            // Utile à WebKit (macOS), qui coupe sinon les pages cachées ; sans effet sous Windows,
            // où une page cachée qui joue du son n'est pas interrompue.
            builder = builder.with_background_throttling(BackgroundThrottlingPolicy::Disabled);
        }
        builder = with_download_handlers(builder, self.proxy.clone());
        builder = with_blocker_script(builder, &cfg);
        builder = with_web_theme(builder, &cfg.theme);
        match builder.build_as_child(&self.window) {
            Ok(view) => {
                self.engine.remember(&view);
                self.install_network_blocker(&view, &cfg);
                self.install_download_tracker(&view);
                Some(view)
            }
            Err(err) => {
                eprintln!("Erreur du panneau {id} : {err}");
                self.engine.forget();
                None
            }
        }
    }

    /// Webview du panneau ouvert dans la fenêtre courante (musique comprise).
    fn open_panel_view(&self) -> Option<&WebView> {
        match self.panel.as_deref()? {
            "music" => self.music.view(),
            id => self.panel_views.get(id),
        }
    }

    /// Nouveau titre du lecteur : affiché par toutes les fenêtres (info-bulle, en-tête).
    fn set_music_title(&mut self, title: String) {
        let data = json!({ "id": "music", "title": title });
        self.music.title = title;
        self.eval_ui("setPanelTitle", &data);
        for other in &self.others {
            let _ = other.ui.evaluate_script(&format!("nyx.setPanelTitle({data})"));
        }
    }

    fn set_music_service(&mut self, url: String) {
        if !url.starts_with("https://") {
            return;
        }
        if let Ok(mut cfg) = self.config.lock() {
            cfg.music_service = url.clone();
            config::save("config.json", &*cfg);
        }
        self.music.load(&url); // sinon, chargé à la prochaine ouverture du panneau
    }

    // ------------------------------------------------------------------
    // Bloqueur (appliqué à toutes les webviews : onglets, panneaux, mini-lecteur)
    // ------------------------------------------------------------------

    /// Active le blocage réseau (Windows) sur une webview créée. Toujours actif.
    fn install_network_blocker(&self, view: &WebView, cfg: &Config) {
        #[cfg(all(windows, feature = "native"))]
        netblock::install(view, &adblock::blocked_rules(&cfg.extra_blocked_domains));
        #[cfg(not(all(windows, feature = "native")))]
        let _ = (view, cfg); // ailleurs, seul le script de page agit
    }

    // ------------------------------------------------------------------
    // Téléchargements
    // ------------------------------------------------------------------

    /// Windows : branche le suivi précis des téléchargements sur une webview,
    /// et active le gestionnaire de mots de passe / la saisie automatique.
    fn install_download_tracker(&self, view: &WebView) {
        self.install_native_features(view, false);
    }

    /// Fonctions natives de WebView2 (Windows). `incognito` : jamais d'enregistrement de mot de passe.
    fn install_native_features(&self, view: &WebView, incognito: bool) {
        #[cfg(all(windows, feature = "native"))]
        {
            wintrack::install(view, self.proxy.clone(), std::rc::Rc::clone(&self.download_ops));
            wintrack::enable_autofill(view, self.current_config().save_passwords && !incognito);
        }
        #[cfg(not(all(windows, feature = "native")))]
        let _ = incognito;
        #[cfg(not(all(windows, feature = "native")))]
        let _ = view;
    }

    fn download_mut(&mut self, id: u64) -> Option<&mut downloads::Download> {
        self.downloads.iter_mut().find(|d| d.id == id)
    }

    fn handle_download(&mut self, event: DownloadEvent) {
        match event {
            DownloadEvent::Started { id, url, path, total } => {
                self.downloads.insert(0, downloads::Download::new(id, url, &path, total));
                let name = self.downloads[0].name.clone();
                self.notify(&format!("Téléchargement : {name}"));
                downloads::save(&self.downloads);
            }
            DownloadEvent::Progress { id, received, total } => {
                if let Some(d) = self.download_mut(id) {
                    d.received = received;
                    if total > 0 {
                        d.total = total;
                    }
                }
            }
            DownloadEvent::Finished { id, ok, path } => self.finish_download(id, ok, path),
            DownloadEvent::FinishedUrl { url, ok, path } => {
                // Sans identifiant : le plus récent téléchargement actif de cette URL
                let id = self.downloads.iter().find(|d| d.url == url && d.is_active()).map(|d| d.id);
                if let Some(id) = id {
                    self.finish_download(id, ok, path);
                }
            }
        }
        self.push_downloads();
    }

    fn finish_download(&mut self, id: u64, ok: bool, path: Option<PathBuf>) {
        use downloads::State;
        let Some(d) = self.download_mut(id) else { return };
        if d.state == State::Cancelled {
            return; // annulé par l'utilisateur : on garde cet état
        }
        d.state = if ok { State::Done } else { State::Failed };
        if let Some(path) = path {
            d.path = path.to_string_lossy().into_owned();
            if let Some(name) = path.file_name() {
                d.name = name.to_string_lossy().into_owned();
            }
        }
        if ok {
            d.received = d.total.max(downloads::bytes_on_disk(&d.path).unwrap_or(d.received));
            d.total = d.received;
        }
        let message = if ok { format!("Téléchargé : {}", d.name) } else { format!("Échec du téléchargement : {}", d.name) };
        if ok && self.downloads_popup.is_none() {
            self.downloads_unseen += 1;
        }
        downloads::save(&self.downloads);
        self.notify(&message);
    }

    /// Hors Windows, le moteur ne donne pas la progression : on regarde la taille sur le disque.
    fn poll_download_sizes(&mut self) {
        if NATIVE_DOWNLOADS {
            return;
        }
        let mut changed = false;
        for d in self.downloads.iter_mut().filter(|d| d.state == downloads::State::Progress) {
            if let Some(size) = downloads::bytes_on_disk(&d.path)
                && size != d.received
            {
                d.received = size;
                changed = true;
            }
        }
        if changed {
            self.push_downloads();
        }
    }

    /// Résumé pour le bouton de la barre d'outils + liste complète pour la fenêtre déroulante.
    fn push_downloads(&self) {
        let active: Vec<_> = self.downloads.iter().filter(|d| d.is_active()).collect();
        let (received, total) = active
            .iter()
            .filter(|d| d.total > 0)
            .fold((0u64, 0u64), |(r, t), d| (r + d.received, t + d.total));
        self.eval_ui(
            "setDownloads",
            &json!({
                "active": active.len(),
                "progress": if total > 0 { received as f64 / total as f64 } else { -1.0 },
                "unseen": self.downloads_unseen,
                "any": !self.downloads.is_empty(),
            }),
        );
        if let Some(popup) = &self.downloads_popup {
            let cfg = self.current_config();
            let data = json!({
                "list": self.downloads,
                "theme": cfg.theme,
                "accent": cfg.accent_color,
                "native": NATIVE_DOWNLOADS,
            });
            let _ = popup.view.evaluate_script(&format!("nyxDownloads.render({data})"));
        }
    }

    /// Ouvre la fenêtre déroulante sous le bouton (rect = position du bouton dans la fenêtre).
    fn open_downloads_popup(&mut self, target: &EventLoopWindowTarget<UserEvent>, rect: (f64, f64, f64, f64)) {
        let (bx, by, bw, bh) = rect;
        let (w, h) = DOWNLOADS_POPUP_SIZE;
        let scale = self.window.scale_factor();
        let origin = self.window.inner_position().unwrap_or_default();
        // Aligné sur le bord droit du bouton, juste en dessous
        let x = origin.x + ((bx + bw - w).max(0.0) * scale) as i32;
        let y = origin.y + ((by + bh + 6.0) * scale) as i32;

        // Windows : invisible tant que la page n'est pas prête (pas de flash blanc).
        // Linux : le moteur exige une fenêtre visible pour y créer la page.
        let builder = WindowBuilder::new()
            .with_title("Téléchargements")
            .with_inner_size(LogicalSize::new(w, h))
            .with_position(PhysicalPosition::new(x, y))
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

        let proxy = self.proxy.clone();
        let html = DOWNLOADS_HTML.replace("/*NYX_THEMES*/", THEMES_JS);
        // Fond de la couleur du thème pendant le chargement (au lieu du blanc par défaut)
        let background = if is_light_theme(&self.current_config().theme) { (250, 250, 252, 255) } else { (26, 26, 37, 255) };
        let result = self
            .engine
            .builder()
            .with_html(html)
            .with_background_color(background)
            .with_bounds(full_bounds(&window))
            .with_ipc_handler(move |req: Request<String>| {
                let _ = proxy.send_event(UserEvent::DownloadsUi(req.into_body()));
            })
            .build_as_child(&window);
        match result {
            Ok(view) => {
                // La page se signale prête (« shown ») : on affiche la fenêtre à ce moment-là.
                self.downloads_popup = Some(DownloadsPopup { window, view });
                self.downloads_unseen = 0;
            }
            Err(err) => {
                eprintln!("Erreur de la fenêtre des téléchargements : {err}");
                self.engine.forget();
            }
        }
    }

    // ------------------------------------------------------------------
    // Mises à jour
    // ------------------------------------------------------------------

    fn handle_update(&mut self, event: updater::UpdateEvent) {
        use updater::UpdateEvent;
        match event {
            UpdateEvent::UpToDate { manual } => {
                if manual {
                    self.notify(&format!("Nyx est à jour (version {})", updater::CURRENT_VERSION));
                }
            }
            // Nouvelle version : on PROPOSE, rien n'est téléchargé sans clic
            UpdateEvent::Available(release) => {
                let version = release.version.clone();
                self.pending_release = Some(release);
                self.set_infobar(Some(json!({
                    "text": format!("Nyx {version} est disponible. L'installateur s'ouvrira et vos onglets seront conservés."),
                    "action": "update_install",
                    "label": "Installer la mise à jour",
                })));
            }
            // Installateur téléchargé et vérifié : on le lance, puis Nyx se ferme
            UpdateEvent::Downloaded { path } => {
                self.save_all();
                if updater::run_setup(&path) {
                    self.quit_requested = true;
                } else {
                    self.set_infobar(None);
                    self.notify(&format!("Lancez l'installateur vous-même : {}", path.display()));
                }
            }
            UpdateEvent::DevBuild { version } => {
                self.notify(&format!("Version {version} disponible sur GitHub (version de développement : pas de mise à jour auto)"));
            }
            UpdateEvent::Failed { message, manual } => {
                eprintln!("Mise à jour : {message}");
                if manual {
                    self.notify(&format!("Mise à jour : {message}"));
                }
            }
        }
    }

    /// Affiche (ou retire) la barre d'information sous la barre d'outils.
    fn set_infobar(&mut self, info: Option<Value>) {
        self.infobar = info;
        self.eval_ui("setInfobar", self.infobar.as_ref().unwrap_or(&Value::Null));
        self.layout();
    }

    /// Plein écran réel : la fenêtre couvre l'écran et la page couvre la fenêtre.
    fn set_fullscreen(&mut self, on: bool) {
        if on == self.fullscreen {
            return;
        }
        self.fullscreen = on;
        self.close_popups();
        self.window.set_fullscreen(if on { Some(tao::window::Fullscreen::Borderless(None)) } else { None });
        self.layout();
        if let Some(v) = self.active_view() {
            let _ = v.focus();
        }
    }

    /// Ferme toutes les fenêtres flottantes (téléchargements, menu, formulaire).
    fn close_popups(&mut self) {
        self.close_downloads_popup();
        self.close_popup();
    }

    fn close_downloads_popup(&mut self) {
        if self.downloads_popup.take().is_some() {
            self.downloads_closed_at = Some(Instant::now());
        }
    }

    /// Commandes venant de la fenêtre déroulante.
    fn handle_downloads_command(&mut self, msg: &Value) {
        use downloads::State;
        let id = msg["id"].as_u64().unwrap_or(0);
        let path = self.downloads.iter().find(|d| d.id == id).map(|d| d.path.clone());
        match msg["cmd"].as_str().unwrap_or_default() {
            // La page est dessinée : on montre la fenêtre et on lui donne le focus
            "shown" => {
                if let Some(popup) = &self.downloads_popup {
                    popup.window.set_visible(true);
                    popup.window.set_focus();
                    let _ = popup.view.focus();
                }
                self.push_downloads();
            }
            // Envoyé chaque seconde tant que la fenêtre est affichée
            "ready" => {
                self.poll_download_sizes();
                self.push_downloads();
            }
            "open" => {
                if let Some(path) = path.filter(|p| std::path::Path::new(p).exists()) {
                    open_with_system(&path);
                    self.close_downloads_popup();
                } else {
                    self.notify("Fichier introuvable (déplacé ou supprimé ?)");
                }
            }
            "folder" => {
                if let Some(path) = path {
                    downloads::show_in_folder(&path);
                    self.close_downloads_popup();
                }
            }
            "open_dir" => {
                if let Some(dir) = dirs::download_dir() {
                    open_with_system(&dir.to_string_lossy());
                }
                self.close_downloads_popup();
            }
            action @ ("pause" | "resume" | "cancel") => {
                #[cfg(all(windows, feature = "native"))]
                let done = wintrack::control(&self.download_ops, id, action);
                #[cfg(not(all(windows, feature = "native")))]
                let done = false;
                if done && let Some(d) = self.download_mut(id) {
                    d.state = match action {
                        "pause" => State::Paused,
                        "resume" => State::Progress,
                        _ => State::Cancelled,
                    };
                }
                downloads::save(&self.downloads);
                self.push_downloads();
            }
            "retry" => {
                if let Some(url) = self.downloads.iter().find(|d| d.id == id).map(|d| d.url.clone()) {
                    self.downloads.retain(|d| d.id != id);
                    self.close_downloads_popup();
                    self.new_tab(Some(url), false);
                }
            }
            "remove" => {
                self.downloads.retain(|d| d.id != id || d.is_active());
                downloads::save(&self.downloads);
                self.push_downloads();
            }
            "clear" => {
                self.downloads.retain(|d| d.is_active());
                downloads::save(&self.downloads);
                self.push_downloads();
            }
            "close" => self.close_downloads_popup(),
            _ => {}
        }
    }

    // ------------------------------------------------------------------
    // Commandes (interface + raccourcis clavier)
    // ------------------------------------------------------------------

    /// Exécute une commande. Renvoie `true` s'il faut quitter l'application.
    fn handle_command(&mut self, msg: &Value) -> bool {
        let cmd = msg["cmd"].as_str().unwrap_or_default();
        let str_arg = |key: &str| msg[key].as_str().unwrap_or_default().to_string();
        let id_arg = || msg["id"].as_u64().unwrap_or(0) as u32;

        match cmd {
            "ready" => self.push_all(),
            "navigate" => {
                let url = self.resolve_input(&str_arg("text"));
                self.navigate(url);
            }
            "open" => {
                let url = str_arg("url");
                if msg["newTab"].as_bool().unwrap_or(false) {
                    self.new_tab(Some(url), false);
                } else {
                    self.navigate(url);
                }
            }
            "shortcut" => self.open_shortcut(&str_arg("url")),
            "back" => {
                if let Some(v) = self.active_view() {
                    let _ = v.go_back();
                }
            }
            "forward" => {
                if let Some(v) = self.active_view() {
                    let _ = v.go_forward();
                }
            }
            "reload" => {
                if let Some(v) = self.active_view() {
                    let _ = v.reload();
                }
            }
            "home" => self.navigate(internal_url("home")),
            "new_tab" => self.new_tab(None, false),
            "new_window" => self.new_window_request = true,
            "new_private_tab" => self.new_tab(None, true),
            "close_tab" => {
                let index = if msg["id"].is_null() { Some(self.active) } else { self.index_of(id_arg()) };
                if let Some(i) = index {
                    self.close_tab(i);
                }
            }
            "reopen_tab" => {
                if let Some(url) = self.closed.pop() {
                    self.new_tab(Some(url), false);
                }
            }
            "select_tab" => {
                if let Some(i) = self.index_of(id_arg()) {
                    self.select(i);
                }
            }
            "next_tab" => self.select((self.active + 1) % self.tabs.len()),
            "prev_tab" => self.select((self.active + self.tabs.len() - 1) % self.tabs.len()),
            "select_index" => {
                // Ctrl+1..8 = onglet n, Ctrl+9 = dernier onglet
                let n = msg["index"].as_u64().unwrap_or(1) as usize;
                let i = if n >= 9 { self.tabs.len() - 1 } else { n.saturating_sub(1) };
                self.select(i.min(self.tabs.len() - 1));
            }
            "move_tab" => {
                // Glisser-déposer d'un onglet dans la barre
                let (Some(from), to) = (self.index_of(id_arg()), msg["to"].as_u64().unwrap_or(0) as usize) else {
                    return false;
                };
                let to = to.min(self.tabs.len() - 1);
                let active_id = self.tabs[self.active].id;
                let tab = self.tabs.remove(from);
                self.tabs.insert(to, tab);
                self.active = self.index_of(active_id).unwrap_or(0);
                self.sync_ui();
            }
            "panel" => {
                self.open_panel(msg["name"].as_str().map(String::from));
            }
            "panel_resize" => {
                // Glisser la poignée du panneau : nouvelle largeur (bornée)
                let (Some(id), Some(width)) = (self.panel.clone(), msg["width"].as_f64()) else { return false };
                let max = (self.window_logical_size().width - SIDEBAR_WIDTH - 320.0).max(260.0);
                if let Ok(mut cfg) = self.config.lock() {
                    cfg.panel_widths.insert(id, width.clamp(260.0, max));
                }
                self.layout();
            }
            "panel_resize_end" => {
                if let Ok(cfg) = self.config.lock() {
                    config::save("config.json", &*cfg);
                }
                self.push_config();
            }
            // Clic n'importe où dans Nyx : ferme menus et fenêtres flottantes
            "downloads_close" => self.close_popups(),
            "context_menu" => self.request_context_menu(msg),
            "sidebar_add" => self.request_form(json!({ "target": "sidebar" })),
            "downloads_toggle" => {
                // Le clic sur le bouton fait perdre le focus à la fenêtre ouverte (qui se ferme) :
                // on ne la rouvre pas dans la foulée.
                let just_closed = self.downloads_closed_at.is_some_and(|t| t.elapsed() < Duration::from_millis(400));
                if self.downloads_popup.is_some() {
                    self.close_downloads_popup();
                } else if !just_closed {
                    let r = &msg["rect"];
                    let f = |k: &str| r[k].as_f64().unwrap_or(0.0);
                    self.downloads_request = Some((f("x"), f("y"), f("w"), f("h")));
                }
            }
            "toggle_music" => {
                let _ = self.ui.evaluate_script("nyx.togglePanel('music')");
            }
            "downloads_shortcut" => {
                // Ctrl+J : l'interface connaît la position du bouton et renvoie « downloads_toggle »
                let _ = self.ui.evaluate_script("nyx.toggleDownloads()");
            }
            "open_bookmarks" => {
                let _ = self.ui.evaluate_script("nyx.togglePanel('bookmarks')");
            }
            "music_service" => self.set_music_service(str_arg("url")),
            "panel_in_tab" => {
                if let Some(id) = self.panel.clone() {
                    let url = self.open_panel_view().and_then(|v| v.url().ok()).or_else(|| self.panel_url(&id));
                    if let Some(url) = url {
                        self.new_tab(Some(url), false);
                    }
                }
            }
            "panel_reload" => {
                if let Some(view) = self.open_panel_view() {
                    let _ = view.reload();
                }
            }
            "panel_home" => {
                if let Some(id) = self.panel.clone()
                    && let (Some(view), Some(url)) = (self.open_panel_view(), self.panel_url(&id))
                {
                    let _ = view.load_url(&url);
                }
            }
            "shield_info" => self.notify("Bloqueur de pubs toujours actif : onglets, musique, panneaux et mini-lecteur"),
            "toggle_bookmarks_bar" => {
                if let Ok(mut cfg) = self.config.lock() {
                    cfg.show_bookmarks_bar = !cfg.show_bookmarks_bar;
                    config::save("config.json", &*cfg);
                }
                self.push_config();
                self.layout();
            }
            "popout_active" => {
                // Le script de l'onglet trouve la vidéo et renvoie une commande « popout ».
                if let Some(v) = self.active_view() {
                    let _ = v.evaluate_script(
                        "if (!(window.__nyxPopout && window.__nyxPopout())) window.ipc.postMessage(JSON.stringify({cmd:'no_video'}))",
                    );
                }
            }
            "suggest_request" => {
                // Favoris d'abord, puis l'historique (du plus récent au plus ancien), sans doublons
                let mut seen = std::collections::HashSet::new();
                let mut list = Vec::new();
                for b in &self.bookmarks {
                    if seen.insert(b.url.clone()) {
                        list.push(json!({ "url": b.url, "title": b.name, "bookmark": true }));
                    }
                }
                for h in &self.history {
                    if list.len() >= 400 {
                        break;
                    }
                    if seen.insert(h.url.clone()) {
                        list.push(json!({ "url": h.url, "title": h.title }));
                    }
                }
                self.eval_ui("setSuggestions", &json!(list));
            }
            "focus_address" => {
                let _ = self.ui.focus();
                let _ = self.ui.evaluate_script("nyx.focusAddress()");
            }
            "bookmark" => self.toggle_bookmark(),
            "remove_bookmark" => {
                let url = str_arg("url");
                self.bookmarks.retain(|b| b.url != url);
                config::save("bookmarks.json", &self.bookmarks);
                self.push_lists();
                self.sync_ui();
            }
            "remove_history" => {
                // Une seule visite (adresse + heure)
                let url = str_arg("url");
                let time = msg["time"].as_u64().unwrap_or(0);
                self.history.retain(|h| !(h.url == url && h.time == time));
                config::save("history.json", &self.history);
                self.push_lists();
            }
            "clear_history" => {
                self.history.clear();
                config::save("history.json", &self.history);
                self.push_lists();
            }
            "clear_data" => {
                if let Some(v) = self.active_view() {
                    let _ = v.clear_all_browsing_data();
                }
                self.notify("Cookies et cache effacés");
            }
            "zoom" => self.set_zoom(msg["delta"].as_f64().unwrap_or(0.0)),
            "devtools" => self.toggle_devtools(),
            "devtools_close" => self.close_dock(),
            "devtools_detach" => {
                self.close_dock();
                if let Some(v) = self.active_view() {
                    v.open_devtools();
                }
            }
            "devtools_resize" => self.resize_dock(msg["width"].as_f64().unwrap_or(480.0)),
            "devtools_resize_end" => {
                if let Ok(cfg) = self.config.lock() {
                    config::save("config.json", &*cfg);
                }
            }
            "print" => {
                if let Some(v) = self.active_view() {
                    let _ = v.print();
                }
            }
            "save_settings" => {
                if let Ok(new_cfg) = serde_json::from_value::<Config>(msg["config"].clone()) {
                    config::save("config.json", &new_cfg);
                    self.window.set_theme(Some(window_theme(&new_cfg.theme)));
                    let panel_list = |cfg: &Config| cfg.web_panels.iter().map(|p| p.url.clone()).collect::<Vec<_>>();
                    let panels_changed = panel_list(&self.current_config()) != panel_list(&new_cfg);
                    if let Ok(mut cfg) = self.config.lock() {
                        *cfg = new_cfg;
                    }
                    self.layout();
                    // Le panneau web ouvert est recréé avec les nouveaux réglages (thème, bloqueur…).
                    // Liste modifiée : les numéros ont pu changer, on oublie aussi les adresses.
                    self.panel_views.clear();
                    if panels_changed {
                        self.panel_urls.clear();
                        self.panel_titles.clear();
                    }
                    if self.panel.as_deref().is_some_and(|id| id.starts_with("web-")) {
                        if let Some(id) = self.panel.clone() {
                            self.ensure_panel_view(&id);
                        }
                        self.layout();
                    }
                    self.push_config();
                    // Les pages d'accueil ouvertes se redessinent avec le nouveau thème.
                    for tab in self.tabs.iter().filter(|t| is_internal(&t.url)) {
                        if let Some(view) = &tab.view {
                            let _ = view.reload();
                        }
                    }
                    self.notify("Réglages enregistrés (certains s'appliquent aux nouveaux onglets)");
                }
            }
            "memory_page" => self.new_tab(Some(internal_url("memory")), false),
            "open_data_folder" => open_with_system(&config::data_dir().to_string_lossy()),
            "default_browser" => {
                if cfg!(windows) {
                    open_with_system("ms-settings:defaultapps");
                    self.notify("Choisissez Nyx comme navigateur web (après l'installation avec install.ps1)");
                }
            }
            // Boutons et barre de titre dessinés par Nyx
            "win_drag" => {
                let _ = self.window.drag_window();
            }
            "win_minimize" => self.window.set_minimized(true),
            "win_maximize" => self.window.set_maximized(!self.window.is_maximized()),
            // Croix : ferme CETTE fenêtre. Si c'était la dernière, Nyx reste en arrière-plan
            "win_close" => self.close_current_window(),
            "win_resize" => {
                if !self.window.is_maximized()
                    && let Some(direction) = resize_direction(&str_arg("edge"))
                {
                    let _ = self.window.drag_resize_window(direction);
                }
            }
            "update_check" => {
                self.notify("Recherche de mise à jour…");
                updater::check_in_background(self.current_config().update_repo, self.proxy.clone(), true);
            }
            "update_install" => {
                // Clic sur « Installer la mise à jour » : téléchargement de l'installateur
                if let Some(release) = self.pending_release.take() {
                    self.set_infobar(Some(json!({ "text": format!("Téléchargement de Nyx {}…", release.version) })));
                    updater::download_in_background(release, self.proxy.clone());
                }
            }
            "infobar_close" => self.set_infobar(None),
            // Bouton Quitter : seul chemin de l'interface vers l'arrêt complet
            "quit" => return true,
            _ => {}
        }
        false
    }

    fn handle_tab_event(&mut self, id: u32, event: TabEvent, target: &EventLoopWindowTarget<UserEvent>) {
        let Some(index) = self.index_of(id) else { return };
        match event {
            TabEvent::Title(title) => {
                let tab = &mut self.tabs[index];
                if !title.trim().is_empty() {
                    tab.title = title;
                }
                if !tab.incognito && !is_internal(&tab.url) {
                    config::push_history(&mut self.history, &tab.title, &tab.url);
                    self.history_dirty = true;
                }
            }
            TabEvent::Loading(loading, url) => {
                let tab = &mut self.tabs[index];
                tab.loading = loading;
                if loading {
                    tab.pip = false; // la vidéo flottante disparaît avec l'ancienne page
                }
                tab.url = url;
                // Page sans <title> : on affiche le nom du site plutôt que « Nouvel onglet ».
                if !loading && tab.title == "Nouvel onglet" && !is_internal(&tab.url) {
                    tab.title = display_url(&tab.url);
                }
                if !loading && !tab.incognito && !is_internal(&tab.url) {
                    config::push_history(&mut self.history, &tab.title, &tab.url);
                    self.history_dirty = true;
                }
            }
            TabEvent::OpenInNewTab(url) => {
                let incognito = self.tabs[index].incognito;
                self.new_tab(Some(url), incognito);
                return;
            }
            TabEvent::Ipc(body) => {
                let Ok(value) = serde_json::from_str::<Value>(&body) else { return };
                let cmd = value["cmd"].as_str().unwrap_or_default();
                match cmd {
                    "popout" => {
                        let url = value["url"].as_str().unwrap_or_default().to_string();
                        let time = value["time"].as_f64().unwrap_or(0.0).max(0.0);
                        let auto = value["auto"].as_bool().unwrap_or(false);
                        self.open_player(target, id, &url, time, auto);
                    }
                    "pip" => self.tabs[index].pip = value["on"].as_bool().unwrap_or(false),
                    // Seulement depuis la page interne : un site n'a pas à connaître les autres pages
                    "memory_report" if is_internal(&self.tabs[index].url) => self.request_memory_report(id),
                    "no_video" => self.notify("Aucune vidéo trouvée sur cette page"),
                    "speed_dial_save" => {
                        // Uniquement depuis la page d'accueil de Nyx : un site web ne doit pas
                        // pouvoir modifier les tuiles.
                        if !is_internal(&self.tabs[index].url) {
                            return;
                        }
                        let Ok(list) = serde_json::from_value::<Vec<Shortcut>>(value["list"].clone()) else { return };
                        let list: Vec<Shortcut> = list
                            .into_iter()
                            .filter(|s| s.url.starts_with("http://") || s.url.starts_with("https://"))
                            .take(60)
                            .collect();
                        if let Ok(mut cfg) = self.config.lock() {
                            cfg.speed_dial = list;
                            config::save("config.json", &*cfg);
                        }
                        self.push_config();
                    }
                    "fullscreen" => {
                        // Une vidéo passe en plein écran (ou en sort) dans l'onglet actif
                        if index == self.active {
                            self.set_fullscreen(value["on"].as_bool().unwrap_or(false));
                        }
                    }
                    "url_changed" => {
                        // Changement d'adresse sans rechargement (YouTube, Twitch…)
                        let url = value["url"].as_str().unwrap_or_default().to_string();
                        if !(url.starts_with("http://") || url.starts_with("https://")) {
                            return;
                        }
                        let tab = &mut self.tabs[index];
                        tab.url = url;
                        if let Some(title) = value["title"].as_str().filter(|t| !t.trim().is_empty()) {
                            tab.title = title.to_string();
                        }
                        if !tab.incognito {
                            config::push_history(&mut self.history, &tab.title, &tab.url);
                    self.history_dirty = true;
                        }
                        self.sync_ui();
                    }
                    _ => {
                        // Les pages n'ont droit qu'aux commandes clavier inoffensives.
                        let allowed = [
                            "new_tab", "new_private_tab", "close_tab", "reopen_tab", "next_tab", "prev_tab",
                            "select_index", "focus_address", "bookmark", "zoom", "devtools", "reload", "back",
                            "forward", "home", "toggle_music", "toggle_bookmarks_bar", "open_bookmarks", "downloads_close",
                            "downloads_shortcut", "new_window",
                        ];
                        // On ignore tout `id` venant d'une page web : elle n'agit que sur elle-même.
                        if allowed.contains(&cmd) && value.get("id").is_none() {
                            self.handle_command(&value);
                        }
                    }
                }
                return;
            }
        }
        if index == self.active {
            let title = self.tabs[index].title.clone();
            self.window.set_title(&format!("{title} — Nyx"));
        }
        self.sync_ui();
    }

    // ------------------------------------------------------------------
    // Synchronisation Rust -> interface
    // ------------------------------------------------------------------

    fn eval_ui(&self, function: &str, data: &Value) {
        // Interface gelée : `reveal` lui renverra tout l'état d'un coup
        if self.background {
            return;
        }
        let _ = self.ui.evaluate_script(&format!("nyx.{function}({data})"));
    }

    /// Envoie l'état des onglets et de la barre d'adresse à l'interface.
    fn sync_ui(&self) {
        self.eval_ui("update", &self.window_state_json(&self.tabs, self.active));
        // Les autres fenêtres suivent : favoris modifiés, onglets mis en veille
        for other in &self.others {
            let data = self.window_state_json(&other.tabs, other.active);
            let _ = other.ui.evaluate_script(&format!("nyx.update({data})"));
        }
    }

    fn window_state_json(&self, tabs: &[Tab], active: usize) -> Value {
        let list: Vec<Value> = tabs
            .iter()
            .map(|t| {
                json!({
                    "id": t.id,
                    "title": t.title,
                    "host": host_of(&t.url),
                    "loading": t.loading,
                    "incognito": t.incognito,
                    "sleeping": t.view.is_none(),
                })
            })
            .collect();
        let current = tabs.get(active);
        let url = current.map(|t| t.url.clone()).unwrap_or_default();
        json!({
            "tabs": list,
            "activeId": current.map(|t| t.id),
            "url": if is_internal(&url) { String::new() } else { url.clone() },
            "bookmarked": self.bookmarks.iter().any(|b| b.url == url),
            "zoom": current.map(|t| t.zoom).unwrap_or(1.0),
            "incognito": current.map(|t| t.incognito).unwrap_or(false),
            "shield": !is_internal(&url),
            "bookmarks": self.bookmarks,
        })
    }

    /// Envoie les réglages à l'interface de TOUTES les fenêtres.
    fn push_config(&self) {
        let data = json!({ "config": self.current_config(), "dataDir": config::data_dir(), "version": updater::CURRENT_VERSION });
        self.eval_ui("setConfig", &data);
        for other in &self.others {
            let _ = other.ui.evaluate_script(&format!("nyx.setConfig({data})"));
        }
    }

    /// Favoris + historique pour les panneaux.
    fn push_lists(&self) {
        self.eval_ui("setLists", &json!({ "bookmarks": self.bookmarks, "history": self.history }));
    }

    fn notify(&self, text: &str) {
        self.eval_ui("toast", &json!(text));
    }

    // ------------------------------------------------------------------
    // Sauvegarde
    // ------------------------------------------------------------------

    /// Photo de la session actuelle (onglets non privés, hors pages internes).
    fn current_session(&self) -> Session {
        let mut tabs = Vec::new();
        let mut active = 0;
        for (i, t) in self.tabs.iter().enumerate() {
            if t.incognito || is_internal(&t.url) {
                continue;
            }
            if i == self.active {
                active = tabs.len();
            }
            tabs.push(SavedTab { url: t.url.clone(), title: t.title.clone() });
        }
        Session { tabs, active, window: self.window_state.clone(), windows: self.other_windows_session() }
    }

    /// Écrit la session si elle a changé : les onglets survivent même à un crash ou une coupure.
    fn save_session(&mut self) {
        let session = self.current_session();
        if session != self.saved_session {
            config::save("session.json", &session);
            self.saved_session = session;
        }
    }

    fn save_all(&mut self) {
        self.remember_window();
        self.save_session();
        config::save("history.json", &self.history);
        config::save("bookmarks.json", &self.bookmarks);
    }
}

// ----------------------------------------------------------------------
// Fonctions utilitaires
// ----------------------------------------------------------------------

/// Téléchargements : fichier rangé dans « Téléchargements » sans écraser l'existant.
/// Sous Windows (option native), la progression vient de wintrack.rs ; ailleurs, de wry.
fn with_download_handlers(builder: WebViewBuilder<'_>, proxy: EventLoopProxy<UserEvent>) -> WebViewBuilder<'_> {
    let p_start = proxy.clone();
    builder
        .with_download_started_handler(move |url, path| {
            // Dossier Téléchargements de l'utilisateur, sinon <dossier personnel>/Downloads
            let dir = dirs::download_dir().or_else(|| dirs::home_dir().map(|h| h.join("Downloads")));
            if let Some(dir) = dir {
                let _ = std::fs::create_dir_all(&dir);
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| file_name_from_url(&url));
                *path = unique_path(dir.join(name));
            }
            if !NATIVE_DOWNLOADS {
                let event = DownloadEvent::Started { id: downloads::next_id(), url, path: path.clone(), total: 0 };
                let _ = p_start.send_event(UserEvent::Download(event));
            }
            true
        })
        .with_download_completed_handler(move |url, path, ok| {
            if !NATIVE_DOWNLOADS {
                let _ = proxy.send_event(UserEvent::Download(DownloadEvent::FinishedUrl { url, ok, path }));
            }
        })
}

/// Fenêtre sans barre de titre. Sous Windows on garde l'ombre et les coins arrondis
/// de Windows 11, pour que la fenêtre ait l'air native.
fn with_frameless(builder: WindowBuilder) -> WindowBuilder {
    let builder = builder.with_decorations(false);
    #[cfg(windows)]
    {
        use tao::platform::windows::WindowBuilderExtWindows;
        builder.with_undecorated_shadow(true)
    }
    #[cfg(not(windows))]
    builder
}

/// Bord saisi à la souris (fenêtre ou mini-lecteur) -> sens de redimensionnement.
fn resize_direction(edge: &str) -> Option<ResizeDirection> {
    Some(match edge {
        "n" => ResizeDirection::North,
        "s" => ResizeDirection::South,
        "e" => ResizeDirection::East,
        "w" => ResizeDirection::West,
        "ne" => ResizeDirection::NorthEast,
        "nw" => ResizeDirection::NorthWest,
        "se" => ResizeDirection::SouthEast,
        "sw" => ResizeDirection::SouthWest,
        _ => return None,
    })
}

/// Ajoute le script anti-pub à une webview en construction.
fn with_blocker_script<'a>(builder: WebViewBuilder<'a>, cfg: &Config) -> WebViewBuilder<'a> {
    let rules = adblock::blocked_rules(&cfg.extra_blocked_domains);
    // `false` = injecté aussi dans les cadres intégrés (iframes de pub, lecteurs embarqués)
    builder.with_initialization_script_for_main_only(adblock::page_script(&rules), false)
}

/// Panneau qui affiche un site web (par opposition aux listes favoris/historique/réglages).
fn is_web_panel(id: &str) -> bool {
    id == "music" || id.starts_with("web-")
}

fn is_light_theme(theme: &str) -> bool {
    LIGHT_THEMES.contains(&theme) || theme == "light"
}

fn window_theme(theme: &str) -> tao::window::Theme {
    if is_light_theme(theme) { tao::window::Theme::Light } else { tao::window::Theme::Dark }
}

/// Indique au moteur si les pages doivent préférer un style sombre ou clair (Windows).
fn with_web_theme<'a>(builder: WebViewBuilder<'a>, theme: &str) -> WebViewBuilder<'a> {
    #[cfg(windows)]
    {
        use wry::WebViewBuilderExtWindows;
        builder.with_theme(if is_light_theme(theme) { wry::Theme::Light } else { wry::Theme::Dark })
    }
    #[cfg(not(windows))]
    {
        let _ = theme;
        builder
    }
}

/// Sert les pages internes : /home (page d'accueil) et /wallpaper (image de fond locale).
fn serve_internal(req: &Request<Vec<u8>>, config: &Arc<Mutex<Config>>) -> Response<Cow<'static, [u8]>> {
    let path = req.uri().path().trim_matches('/');
    let cfg = config.lock().map(|c| c.clone()).unwrap_or_default();
    let page = |html: &str| {
        html.replace("/*NYX_THEMES*/", THEMES_JS)
            .replace("/*NYX_CONFIG*/null", &serde_json::to_string(&cfg).unwrap_or_else(|_| "null".into()))
            .into_bytes()
    };
    let (mime, body): (&str, Vec<u8>) = match path {
        "" | "home" => ("text/html; charset=utf-8", page(HOME_HTML)),
        "memory" => ("text/html; charset=utf-8", page(MEMORY_HTML)),
        // Seul le fichier choisi dans les réglages est servi, jamais un chemin venant de la page.
        "wallpaper" => match std::fs::read(&cfg.wallpaper) {
            Ok(bytes) => (image_mime(&cfg.wallpaper), bytes),
            Err(_) => ("text/plain", Vec::new()),
        },
        _ => ("text/html; charset=utf-8", b"<h1>404</h1>".to_vec()),
    };
    Response::builder()
        .header(CONTENT_TYPE, mime)
        .body(Cow::Owned(body))
        .expect("réponse HTTP valide")
}

fn image_mime(path: &str) -> &'static str {
    let lower = path.to_lowercase();
    if lower.ends_with(".png") {
        "image/png"
    } else if lower.ends_with(".gif") {
        "image/gif"
    } else if lower.ends_with(".webp") {
        "image/webp"
    } else {
        "image/jpeg"
    }
}

fn logical_rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect {
        position: LogicalPosition::new(x, y).into(),
        size: LogicalSize::new(width.max(1.0), height.max(1.0)).into(),
    }
}

fn full_bounds(window: &Window) -> Rect {
    let size = window.inner_size().to_logical::<f64>(window.scale_factor());
    logical_rect(0.0, 0.0, size.width, size.height)
}

fn host_of(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string()))
        .unwrap_or_default()
}

fn display_url(url: &str) -> String {
    let host = host_of(url);
    if host.is_empty() { url.to_string() } else { host }
}

/// Encodage d'une requête de recherche pour l'URL.
fn url_encode(text: &str) -> String {
    url::form_urlencoded::byte_serialize(text.as_bytes()).collect()
}

fn file_name_from_url(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.path_segments().and_then(|mut s| s.next_back().map(str::to_string)))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "telechargement".into())
}

/// Évite d'écraser un fichier existant : "photo.png" -> "photo (1).png".
fn unique_path(path: PathBuf) -> PathBuf {
    if !path.exists() {
        return path;
    }
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    (1..)
        .map(|n| path.with_file_name(format!("{stem} ({n}){ext}")))
        .find(|p| !p.exists())
        .unwrap_or(path)
}

/// Ouvre un dossier ou une page système (Paramètres Windows…) avec le programme par défaut.
fn open_with_system(target: &str) {
    let result = if cfg!(windows) {
        std::process::Command::new("explorer").arg(target).spawn()
    } else if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg(target).spawn()
    } else {
        std::process::Command::new("xdg-open").arg(target).spawn()
    };
    if let Err(err) = result {
        eprintln!("Impossible d'ouvrir {target} : {err}");
    }
}

/// Icône de fenêtre générée en code : un losange de la couleur d'accent.
fn make_icon(accent: &str) -> Option<Icon> {
    let hex = accent.trim_start_matches('#');
    let channel = |i: usize| u8::from_str_radix(hex.get(i..i + 2).unwrap_or("ff"), 16).unwrap_or(255);
    let (r, g, b) = (channel(0), channel(2), channel(4));
    const SIZE: i32 = 32;
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            // Distance « Manhattan » au centre => forme de losange
            let d = (x - SIZE / 2).abs() + (y - SIZE / 2).abs();
            let alpha = if d < 14 { 255 } else { 0 };
            let inner = d < 6; // petit cœur sombre
            rgba.extend_from_slice(&if inner { [20, 20, 28, alpha] } else { [r, g, b, alpha] });
        }
    }
    Icon::from_rgba(rgba, SIZE as u32, SIZE as u32).ok()
}

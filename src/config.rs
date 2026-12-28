//! Persistance : paramètres, favoris, historique et session.
//! Tout est stocké en JSON lisible (donc modifiable à la main) dans :
//!   Windows : %APPDATA%\Nyx\
//!   Linux   : ~/.config/Nyx/

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

/// Version actuelle du format des réglages.
pub const CONFIG_VERSION: u32 = 2;

/// Nombre maximum d'entrées gardées dans l'historique.
const HISTORY_LIMIT: usize = 1000;

/// Un raccourci (barre latérale ou numérotation rapide de la page d'accueil).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Shortcut {
    pub name: String,
    pub url: String,
}

/// Paramètres de l'utilisateur, modifiables depuis le panneau « Réglages »
/// ou directement dans config.json.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// URL de recherche, %s est remplacé par la requête.
    pub search_engine: String,
    /// Couleur d'accent de l'interface (format CSS).
    pub accent_color: String,
    /// Identifiant du thème (voir src/ui/themes.js).
    pub theme: String,
    /// Fond d'écran de la page d'accueil : URL https:// ou chemin d'une image sur le PC.
    pub wallpaper: String,
    /// Afficher le bouton « Pop-up » au survol des vidéos.
    pub video_popout_button: bool,
    /// Passer automatiquement la vidéo en pop-up quand on change d'onglet.
    pub auto_popout: bool,
    /// Service de musique du panneau Musique.
    pub music_service: String,
    /// Domaines bloqués en plus de la liste intégrée.
    pub extra_blocked_domains: Vec<String>,
    /// Afficher la barre de favoris sous la barre d'adresse.
    pub show_bookmarks_bar: bool,
    /// Outils de développement ancrés à droite (Windows ; ouvre un port de débogage local).
    /// DÉSACTIVÉ par défaut : un port de débogage ouvert est une technique de vol de cookies
    /// que les antivirus surveillent (Windows Defender a mis Nyx en quarantaine à cause de ça).
    pub devtools_docked: bool,
    /// Version du format des réglages (sert aux migrations).
    /// Absente d'un ancien fichier => 0 (et non la version actuelle), pour que la migration ait lieu.
    #[serde(default)]
    pub config_version: u32,
    /// Largeur du panneau des outils de développement.
    pub devtools_width: f64,
    /// PC à deux cartes graphiques : dessiner avec la carte dédiée. Les images des pages vont dans
    /// sa mémoire au lieu de la RAM, mais la batterie se vide plus vite. Prend effet au démarrage.
    pub dedicated_gpu: bool,
    /// Vérifier les mises à jour sur GitHub au lancement.
    pub auto_update: bool,
    /// Proposer d'enregistrer les mots de passe et les remplir automatiquement (Windows).
    pub save_passwords: bool,
    /// Dépôt GitHub où sont publiées les versions (Utilisateur/Projet).
    pub update_repo: String,
    /// Panneaux web de la barre latérale (restent ouverts en arrière-plan).
    pub web_panels: Vec<Shortcut>,
    /// Largeur de chaque panneau, ajustable à la souris (identifiant -> pixels).
    pub panel_widths: std::collections::HashMap<String, f64>,
    /// Rouvrir les onglets de la dernière session au démarrage.
    pub restore_session: bool,
    /// Minutes d'inactivité avant de mettre un onglet en veille (0 = jamais).
    pub tab_sleep_minutes: u64,
    /// Raccourcis de la barre latérale.
    pub sidebar: Vec<Shortcut>,
    /// Tuiles de la page d'accueil.
    pub speed_dial: Vec<Shortcut>,
}

impl Default for Config {
    fn default() -> Self {
        let sc = |name: &str, url: &str| Shortcut { name: name.into(), url: url.into() };
        Self {
            search_engine: "https://duckduckgo.com/?q=%s".into(),
            accent_color: "#ff2e63".into(),
            theme: "nuit".into(),
            wallpaper: String::new(),
            video_popout_button: true,
            auto_popout: false,
            music_service: "https://open.spotify.com".into(),
            extra_blocked_domains: Vec::new(),
            show_bookmarks_bar: true,
            devtools_docked: false,
            config_version: CONFIG_VERSION,
            devtools_width: 480.0,
            dedicated_gpu: false,
            auto_update: true,
            save_passwords: true,
            update_repo: "Tim-over/Nyx".into(),
            web_panels: vec![
                sc("Google Finance", "https://www.google.com/finance/"),
                sc("Claude", "https://claude.ai/new"),
                sc("ChatGPT", "https://chatgpt.com/"),
            ],
            panel_widths: Default::default(),
            restore_session: true,
            tab_sleep_minutes: 15,
            sidebar: vec![
                sc("Twitch", "https://www.twitch.tv"),
                sc("YouTube", "https://www.youtube.com"),
                sc("Discord", "https://discord.com/app"),
                sc("GitHub", "https://github.com"),
            ],
            speed_dial: vec![
                sc("YouTube", "https://www.youtube.com"),
                sc("Twitch", "https://www.twitch.tv"),
                sc("GitHub", "https://github.com"),
                sc("Wikipédia", "https://fr.wikipedia.org"),
                sc("Reddit", "https://www.reddit.com"),
                sc("Claude", "https://claude.ai"),
                sc("Gmail", "https://mail.google.com"),
                sc("Maps", "https://www.google.com/maps"),
            ],
        }
    }
}

/// Charge les réglages et applique les migrations nécessaires (une seule fois).
pub fn load_config() -> Config {
    let mut cfg: Config = load("config.json");
    if cfg.config_version < 2 {
        // v2 : port de débogage coupé (déclenchait l'antivirus) ; réactivable dans les réglages
        cfg.devtools_docked = false;
        cfg.config_version = CONFIG_VERSION;
        save("config.json", &cfg);
    }
    cfg
}

/// Entrée d'historique.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub title: String,
    pub url: String,
    /// Horodatage Unix en secondes.
    pub time: u64,
}

/// Onglet sauvegardé dans la session.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SavedTab {
    pub url: String,
    pub title: String,
}

/// Position et taille de la fenêtre (pixels physiques).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct WindowState {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
}

/// Session : onglets ouverts + onglet actif + état de la fenêtre principale,
/// et les fenêtres supplémentaires (onglets détachés).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Session {
    pub tabs: Vec<SavedTab>,
    pub active: usize,
    pub window: Option<WindowState>,
    pub windows: Vec<WinSession>,
}

/// Une fenêtre supplémentaire dans la session.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct WinSession {
    pub tabs: Vec<SavedTab>,
    pub active: usize,
    pub window: Option<WindowState>,
}

/// Charge la session, en acceptant aussi l'ancien format (simple liste d'URL).
pub fn load_session() -> Session {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum SessionFile {
        Current(Session),
        Legacy(Vec<String>),
    }
    let text = fs::read_to_string(data_dir().join("session.json")).unwrap_or_default();
    match serde_json::from_str::<SessionFile>(&text) {
        Ok(SessionFile::Current(s)) => s,
        Ok(SessionFile::Legacy(urls)) => Session {
            tabs: urls.into_iter().map(|url| SavedTab { title: url.clone(), url }).collect(),
            ..Default::default()
        },
        Err(_) => Session::default(),
    }
}

/// Dossier de données de l'application (créé si besoin).
pub fn data_dir() -> PathBuf {
    let dir = dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("Nyx");
    let _ = fs::create_dir_all(&dir);
    dir
}

/// Lit un fichier JSON ; renvoie la valeur par défaut s'il manque ou est invalide.
pub fn load<T: DeserializeOwned + Default>(file: &str) -> T {
    fs::read_to_string(data_dir().join(file))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Écrit un fichier JSON (indenté pour rester lisible à la main).
pub fn save<T: Serialize>(file: &str, value: &T) {
    if let Ok(text) = serde_json::to_string_pretty(value) {
        // On écrit dans un fichier temporaire puis on renomme :
        // un crash pendant l'écriture ne corrompt pas l'ancien fichier.
        let path = data_dir().join(file);
        let tmp = path.with_extension("tmp");
        if fs::write(&tmp, text).is_ok() {
            let _ = fs::rename(tmp, path);
        }
    }
}

/// Ajoute une visite à l'historique en évitant les doublons consécutifs.
pub fn push_history(history: &mut Vec<HistoryEntry>, title: &str, url: &str) {
    if let Some(last) = history.first_mut()
        && last.url == url {
            last.title = title.to_string();
            return;
        }
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // Les entrées les plus récentes sont en tête de liste.
    history.insert(0, HistoryEntry { title: title.into(), url: url.into(), time });
    history.truncate(HISTORY_LIMIT);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_config_is_migrated() {
        // Fichier d'une ancienne version : pas de config_version, port de débogage activé
        let old: Config = serde_json::from_str(r#"{"devtools_docked": true, "theme": "neon"}"#).unwrap();
        assert_eq!(old.config_version, 0, "un ancien fichier doit être vu comme version 0");
        assert!(old.devtools_docked);
        assert_eq!(old.theme, "neon");
        // Réglages neufs : déjà à jour, port coupé
        let fresh = Config::default();
        assert_eq!(fresh.config_version, CONFIG_VERSION);
        assert!(!fresh.devtools_docked);
    }
}


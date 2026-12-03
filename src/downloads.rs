//! Liste des téléchargements (affichée dans la fenêtre déroulante « Téléchargements »).
//! Sauvegardée dans downloads.json pour garder l'historique entre deux lancements.

use crate::config;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// Nombre maximum de téléchargements gardés dans la liste.
const LIMIT: usize = 200;

/// Identifiants uniques, utilisables depuis n'importe quel callback.
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

pub fn next_id() -> u64 {
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

/// État d'un téléchargement.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Progress,
    Paused,
    Done,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Download {
    pub id: u64,
    pub url: String,
    /// Nom affiché (nom du fichier).
    pub name: String,
    /// Chemin complet du fichier sur le disque.
    pub path: String,
    pub state: State,
    /// Octets reçus / total (0 = taille inconnue).
    pub received: u64,
    pub total: u64,
    /// Début du téléchargement (horodatage Unix, secondes).
    pub time: u64,
}

impl Download {
    pub fn new(id: u64, url: String, path: &Path, total: u64) -> Self {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "fichier".into());
        Self {
            id,
            url,
            name,
            path: path.to_string_lossy().into_owned(),
            state: State::Progress,
            received: 0,
            total,
            time: now(),
        }
    }

    pub fn is_active(&self) -> bool {
        matches!(self.state, State::Progress | State::Paused)
    }
}

/// Charge l'historique. Un téléchargement resté « en cours » a été coupé par la fermeture.
pub fn load() -> Vec<Download> {
    let mut list: Vec<Download> = config::load("downloads.json");
    for d in &mut list {
        if d.is_active() {
            d.state = State::Failed;
        }
    }
    list
}

pub fn save(list: &[Download]) {
    config::save("downloads.json", &list.iter().take(LIMIT).collect::<Vec<_>>());
}

/// Taille actuelle du fichier en cours d'écriture (les moteurs écrivent parfois
/// dans un fichier temporaire à côté). Sert quand le moteur ne donne pas la progression.
/// On prend la plus grande taille trouvée : le fichier final existe parfois déjà, vide.
pub fn bytes_on_disk(path: &str) -> Option<u64> {
    ["", ".crdownload", ".part", ".download", ".wkdownload"]
        .iter()
        .filter_map(|suffix| std::fs::metadata(format!("{path}{suffix}")).ok())
        .map(|m| m.len())
        .max()
}

/// Ouvre le dossier qui contient le fichier, avec le fichier sélectionné (Windows).
pub fn show_in_folder(path: &str) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // raw_arg : Explorer veut exactement /select,"C:\chemin\fichier"
        let _ = std::process::Command::new("explorer")
            .raw_arg(format!("/select,\"{path}\""))
            .spawn();
    }
    #[cfg(not(windows))]
    {
        let dir = Path::new(path).parent().map(|p| p.to_path_buf()).unwrap_or_default();
        let program = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
        let _ = std::process::Command::new(program).arg(dir).spawn();
    }
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

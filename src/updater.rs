//! Mise à jour automatique depuis GitHub.
//!
//! Fonctionnement :
//! 1. à chaque push, la GitHub Action (.github/workflows/release.yml) compile Nyx et publie
//!    une « Release » contenant Nyx.exe, son empreinte Nyx.exe.sha256 et l'installateur ;
//! 2. au lancement, Nyx demande à l'API GitHub la dernière Release ;
//! 3. si elle est plus récente : téléchargement, vérification de l'empreinte SHA-256,
//!    puis remplacement de l'exécutable ;
//! 4. Nyx propose de redémarrer (sinon la nouvelle version sera là au prochain lancement).
//!
//! Remplacer un .exe en cours d'exécution : Windows interdit de l'écraser, mais autorise
//! de le RENOMMER. On renomme donc Nyx.exe -> Nyx.old.exe (supprimé au lancement suivant),
//! puis on met le nouveau fichier à la place de Nyx.exe.

use crate::UserEvent;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;
use tao::event_loop::EventLoopProxy;

/// Version de cet exécutable (lue dans Cargo.toml à la compilation).
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Chemin de l'exécutable, mémorisé AU DÉMARRAGE. Indispensable : une fois le fichier
/// renommé en Nyx.old.exe, le système répond que Nyx s'appelle « Nyx.old.exe », et on
/// relancerait l'ancienne version au lieu de la nouvelle.
static EXE_PATH: OnceLock<PathBuf> = OnceLock::new();

/// À appeler tout au début de main().
pub fn init() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = EXE_PATH.set(exe);
    }
}

fn exe_path() -> Option<PathBuf> {
    EXE_PATH.get().cloned().or_else(|| std::env::current_exe().ok())
}

/// Taille maximale acceptée pour un téléchargement (sécurité).
const MAX_DOWNLOAD: u64 = 200 * 1024 * 1024;

/// Résultat d'une vérification, envoyé à la boucle principale.
pub enum UpdateEvent {
    /// Déjà la dernière version (`manual` = vérification demandée par l'utilisateur).
    UpToDate { manual: bool },
    /// Nouvel exécutable en place : redémarrer pour l'utiliser.
    Ready { version: String },
    /// Pas le droit de remplacer le fichier (installation « pour tous ») : installateur prêt.
    SetupReady { version: String, path: PathBuf },
    /// Lancé depuis le dossier de compilation (cargo run) : on ne remplace rien.
    DevBuild { version: String },
    Failed { message: String, manual: bool },
}

/// Lance la vérification dans un thread (ne bloque jamais l'interface).
pub fn check_in_background(repo: String, proxy: EventLoopProxy<UserEvent>, manual: bool) {
    std::thread::spawn(move || {
        if !manual {
            // Laisser Nyx finir de démarrer avant d'utiliser le réseau
            std::thread::sleep(Duration::from_secs(4));
        }
        let event = check(&repo, manual).unwrap_or_else(|message| UpdateEvent::Failed { message, manual });
        let _ = proxy.send_event(UserEvent::Update(event));
    });
}

/// Supprime l'ancien exécutable laissé par la mise à jour précédente.
pub fn cleanup_old_version() {
    if let Some(exe) = exe_path() {
        // Sécurité : jamais supprimer le fichier en cours d'exécution lui-même
        if exe == old_path(&exe) {
            return;
        }
        let _ = std::fs::remove_file(old_path(&exe));
        let _ = std::fs::remove_file(new_path(&exe));
    }
}

/// Relance Nyx (la nouvelle version) ; l'appelant doit ensuite quitter.
pub fn restart() -> bool {
    exe_path().is_some_and(|exe| std::process::Command::new(exe).arg("--updated").spawn().is_ok())
}

/// Lance l'installateur téléchargé (installation silencieuse, qui ferme et relance Nyx).
pub fn run_setup(path: &Path) -> bool {
    std::process::Command::new(path)
        .args(["/SILENT", "/SUPPRESSMSGBOXES", "/CLOSEAPPLICATIONS", "/NORESTART"])
        .spawn()
        .is_ok()
}

// ----------------------------------------------------------------------
// Vérification et installation
// ----------------------------------------------------------------------

fn check(repo: &str, manual: bool) -> Result<UpdateEvent, String> {
    let agent = agent();
    let release = latest_release(&agent, repo)?;
    let Some(release) = release else {
        // Aucune Release publiée pour l'instant
        return Ok(UpdateEvent::UpToDate { manual });
    };
    let tag = release["tag_name"].as_str().unwrap_or_default();
    let version = tag.trim_start_matches('v').to_string();
    if !is_newer(&version, CURRENT_VERSION) {
        return Ok(UpdateEvent::UpToDate { manual });
    }

    let exe = exe_path().ok_or("chemin de Nyx introuvable")?;
    // Mise à jour déjà faite pendant cette session (fichier renommé) : rien à refaire
    if old_path(&exe).exists() && std::env::current_exe().is_ok_and(|current| current != exe) {
        return Ok(UpdateEvent::Ready { version });
    }
    if is_dev_build(&exe) {
        return Ok(UpdateEvent::DevBuild { version });
    }

    // Fichiers de la Release
    let assets = release["assets"].as_array().cloned().unwrap_or_default();
    let url_of = |name: &str| {
        assets
            .iter()
            .find(|a| a["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(name)))
            .and_then(|a| a["browser_download_url"].as_str().map(String::from))
    };
    let exe_url = url_of("Nyx.exe").ok_or("la Release ne contient pas Nyx.exe")?;
    let sha_url = url_of("Nyx.exe.sha256").ok_or("la Release ne contient pas Nyx.exe.sha256")?;

    // Téléchargement + vérification de l'empreinte
    let bytes = download(&agent, &exe_url)?;
    let expected = download_text(&agent, &sha_url)?;
    verify_sha256(&bytes, &expected)?;

    match replace_executable(&exe, &bytes) {
        Ok(()) => Ok(UpdateEvent::Ready { version }),
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
            // Installé dans Program Files : on passe par l'installateur (qui demandera l'autorisation)
            let setup_name = format!("Nyx-Setup-{version}.exe");
            let setup_url = url_of(&setup_name).ok_or("pas le droit de modifier Nyx et pas d'installateur dans la Release")?;
            let setup = download(&agent, &setup_url)?;
            if let Some(sha) = url_of(&format!("{setup_name}.sha256")) {
                verify_sha256(&setup, &download_text(&agent, &sha)?)?;
            }
            let path = std::env::temp_dir().join(&setup_name);
            std::fs::write(&path, setup).map_err(|e| format!("écriture de l'installateur : {e}"))?;
            Ok(UpdateEvent::SetupReady { version, path })
        }
        Err(err) => Err(format!("remplacement de Nyx impossible : {err}")),
    }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(120)))
        .build()
        .into()
}

/// Adresse de l'API GitHub (remplaçable en version de développement, pour les tests).
fn api_base() -> String {
    #[cfg(debug_assertions)]
    if let Ok(url) = std::env::var("NYX_TEST_UPDATE_API") {
        return url;
    }
    "https://api.github.com".into()
}

/// Dernière Release du dépôt (`None` s'il n'y en a aucune).
fn latest_release(agent: &ureq::Agent, repo: &str) -> Result<Option<Value>, String> {
    if !repo.contains('/') || repo.contains("..") || repo.contains(' ') {
        return Err(format!("nom de dépôt invalide : « {repo} » (format attendu : Utilisateur/Projet)"));
    }
    let url = format!("{}/repos/{repo}/releases/latest", api_base());
    let result = agent
        .get(&url)
        .header("User-Agent", "Nyx-Updater")
        .header("Accept", "application/vnd.github+json")
        .call();
    match result {
        Ok(mut response) => {
            let text = response.body_mut().read_to_string().map_err(|e| format!("réponse GitHub illisible : {e}"))?;
            serde_json::from_str(&text).map(Some).map_err(|e| format!("réponse GitHub invalide : {e}"))
        }
        // 404 : dépôt sans Release (ou dépôt privé, invisible sans connexion)
        Err(ureq::Error::StatusCode(404)) => Ok(None),
        Err(ureq::Error::StatusCode(403)) => Err("GitHub limite les vérifications (réessayez dans une heure)".into()),
        Err(err) => Err(format!("GitHub injoignable : {err}")),
    }
}

fn download(agent: &ureq::Agent, url: &str) -> Result<Vec<u8>, String> {
    let mut response = agent
        .get(url)
        .header("User-Agent", "Nyx-Updater")
        .call()
        .map_err(|e| format!("téléchargement impossible : {e}"))?;
    response
        .body_mut()
        .with_config()
        .limit(MAX_DOWNLOAD)
        .read_to_vec()
        .map_err(|e| format!("téléchargement interrompu : {e}"))
}

fn download_text(agent: &ureq::Agent, url: &str) -> Result<String, String> {
    String::from_utf8(download(agent, url)?).map_err(|_| "fichier d'empreinte invalide".into())
}

/// Compare l'empreinte SHA-256 du fichier avec celle publiée (« <hex> » ou « <hex>  Nyx.exe »).
fn verify_sha256(bytes: &[u8], expected: &str) -> Result<(), String> {
    let expected = expected.split_whitespace().next().unwrap_or_default().to_lowercase();
    let actual: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
    if expected.len() == 64 && actual == expected {
        Ok(())
    } else {
        Err("le fichier téléchargé est corrompu (empreinte SHA-256 différente) : mise à jour annulée".into())
    }
}

/// Met le nouvel exécutable à la place de l'actuel (voir l'explication en haut du fichier).
fn replace_executable(exe: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let new = new_path(exe);
    let old = old_path(exe);
    std::fs::write(&new, bytes)?;
    // Mêmes droits que l'ancien fichier (droit d'exécution sous Linux/macOS)
    if let Ok(meta) = std::fs::metadata(exe) {
        let _ = std::fs::set_permissions(&new, meta.permissions());
    }
    let _ = std::fs::remove_file(&old);
    if let Err(err) = std::fs::rename(exe, &old) {
        let _ = std::fs::remove_file(&new);
        return Err(err);
    }
    if let Err(err) = std::fs::rename(&new, exe) {
        // Retour en arrière : on remet l'ancien fichier
        let _ = std::fs::rename(&old, exe);
        let _ = std::fs::remove_file(&new);
        return Err(err);
    }
    Ok(())
}

fn old_path(exe: &Path) -> PathBuf {
    exe.with_file_name("Nyx.old.exe")
}

fn new_path(exe: &Path) -> PathBuf {
    exe.with_file_name("Nyx.new.exe")
}

/// Lancé depuis target\debug ou target\release (développement) ?
fn is_dev_build(exe: &Path) -> bool {
    exe.components().any(|c| c.as_os_str() == "target")
}

/// « 0.10.2 » est-elle plus récente que « 0.9.9 » ? (comparaison nombre par nombre)
pub fn is_newer(candidate: &str, current: &str) -> bool {
    let parse = |v: &str| -> Vec<u64> {
        v.split(['.', '-', '+']).take(3).map(|p| p.parse().unwrap_or(0)).collect()
    };
    parse(candidate) > parse(current)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_comparison_is_numeric() {
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(is_newer("0.6.2", "0.6.1"));
        assert!(is_newer("1.0.0", "0.99.99"));
        assert!(!is_newer("0.6.1", "0.6.1"));
        assert!(!is_newer("0.5.9", "0.6.0"));
    }

    #[test]
    fn sha256_check() {
        // Empreinte connue de « abc »
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(verify_sha256(b"abc", &format!("{abc}  Nyx.exe\n")).is_ok());
        assert!(verify_sha256(b"abd", abc).is_err());
        assert!(verify_sha256(b"abc", "").is_err());
    }

    #[test]
    fn replace_swaps_files() {
        let dir = std::env::temp_dir().join(format!("nyx-update-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("Nyx.exe");
        std::fs::write(&exe, b"ancienne").unwrap();
        replace_executable(&exe, b"nouvelle").unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"nouvelle");
        assert_eq!(std::fs::read(old_path(&exe)).unwrap(), b"ancienne");
        std::fs::remove_dir_all(dir).unwrap();
    }
}

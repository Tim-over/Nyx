//! Mise à jour depuis GitHub.
//!
//! Fonctionnement :
//! 1. à chaque push, la GitHub Action (.github/workflows/release.yml) compile Nyx et publie
//!    une « Release » avec l'installateur Nyx-Setup-x.y.z.exe et son empreinte SHA-256 ;
//! 2. au lancement, Nyx demande simplement à l'API GitHub quelle est la dernière version
//!    (aucun téléchargement) et, si elle est plus récente, affiche « Installer la mise à jour » ;
//! 3. SEULEMENT si l'utilisateur clique : téléchargement de l'installateur, vérification de
//!    l'empreinte, lancement de l'installateur (l'assistant habituel), puis Nyx se ferme.
//!
//! Pourquoi pas de remplacement automatique du .exe ? Un programme qui télécharge un
//! exécutable puis se renomme lui-même ressemble, pour un antivirus, à un virus « dropper ».
//! Passer par l'installateur, à la demande, est la méthode normale (VS Code, Discord…).

use crate::UserEvent;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tao::event_loop::EventLoopProxy;

/// Version de cet exécutable (lue dans Cargo.toml à la compilation).
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Taille maximale acceptée pour l'installateur (sécurité).
const MAX_DOWNLOAD: u64 = 200 * 1024 * 1024;

/// Une version publiée plus récente que celle-ci.
#[derive(Clone, Debug)]
pub struct Release {
    pub version: String,
    setup_url: String,
    sha_url: String,
}

/// Résultats envoyés à la boucle principale.
pub enum UpdateEvent {
    /// Déjà la dernière version (`manual` = vérification demandée par l'utilisateur).
    UpToDate { manual: bool },
    /// Nouvelle version disponible (rien n'est encore téléchargé).
    Available(Release),
    /// Lancé depuis le dossier de compilation (cargo run) : on ne propose pas d'installer.
    DevBuild { version: String },
    /// Installateur téléchargé et vérifié : prêt à être lancé.
    Downloaded { path: PathBuf },
    Failed { message: String, manual: bool },
}

/// Vérifie la dernière version dans un thread (ne bloque jamais l'interface).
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

/// Télécharge et vérifie l'installateur (après le clic de l'utilisateur).
pub fn download_in_background(release: Release, proxy: EventLoopProxy<UserEvent>) {
    std::thread::spawn(move || {
        let event = download_setup(&release)
            .map(|path| UpdateEvent::Downloaded { path })
            .unwrap_or_else(|message| UpdateEvent::Failed { message, manual: true });
        let _ = proxy.send_event(UserEvent::Update(event));
    });
}

/// Lance l'installateur (assistant normal, visible). L'appelant ferme ensuite Nyx.
pub fn run_setup(path: &Path) -> bool {
    std::process::Command::new(path).spawn().is_ok()
}

/// Supprime les restes des anciennes versions de l'updater (0.7 / 0.8 se renommaient).
pub fn cleanup_old_version() {
    if let Ok(exe) = std::env::current_exe() {
        for leftover in ["Nyx.old.exe", "Nyx.new.exe"] {
            let path = exe.with_file_name(leftover);
            if path != exe {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

// ----------------------------------------------------------------------
// Vérification et téléchargement
// ----------------------------------------------------------------------

fn check(repo: &str, manual: bool) -> Result<UpdateEvent, String> {
    let Some(release) = latest_release(&agent(), repo)? else {
        return Ok(UpdateEvent::UpToDate { manual }); // aucune Release publiée
    };
    let version = release["tag_name"].as_str().unwrap_or_default().trim_start_matches('v').to_string();
    if !is_newer(&version, CURRENT_VERSION) {
        return Ok(UpdateEvent::UpToDate { manual });
    }
    if std::env::current_exe().is_ok_and(|exe| is_dev_build(&exe)) {
        return Ok(UpdateEvent::DevBuild { version });
    }
    let assets = release["assets"].as_array().cloned().unwrap_or_default();
    let url_of = |name: &str| {
        assets
            .iter()
            .find(|a| a["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(name)))
            .and_then(|a| a["browser_download_url"].as_str().map(String::from))
    };
    let setup_name = format!("Nyx-Setup-{version}.exe");
    let setup_url = url_of(&setup_name).ok_or("la Release ne contient pas l'installateur")?;
    let sha_url = url_of(&format!("{setup_name}.sha256")).ok_or("la Release ne contient pas l'empreinte de l'installateur")?;
    Ok(UpdateEvent::Available(Release { version, setup_url, sha_url }))
}

fn download_setup(release: &Release) -> Result<PathBuf, String> {
    // Seules les adresses de GitHub sont acceptées (sauf en version de développement, pour les tests)
    if !cfg!(debug_assertions) && ![&release.setup_url, &release.sha_url].iter().all(|u| u.starts_with("https://github.com/")) {
        return Err("adresse de téléchargement inattendue : mise à jour annulée".into());
    }
    let agent = agent();
    let bytes = download(&agent, &release.setup_url)?;
    let expected = String::from_utf8(download(&agent, &release.sha_url)?).map_err(|_| "empreinte illisible")?;
    verify_sha256(&bytes, &expected)?;
    // Dans le dossier Téléchargements : un endroit visible et normal pour un installateur
    let dir = dirs::download_dir().unwrap_or_else(std::env::temp_dir);
    let path = dir.join(format!("Nyx-Setup-{}.exe", release.version));
    std::fs::write(&path, bytes).map_err(|e| format!("écriture de l'installateur : {e}"))?;
    Ok(path)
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

/// Compare l'empreinte SHA-256 du fichier avec celle publiée (« <hex> » ou « <hex>  nom »).
fn verify_sha256(bytes: &[u8], expected: &str) -> Result<(), String> {
    let expected = expected.split_whitespace().next().unwrap_or_default().to_lowercase();
    let actual: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
    if expected.len() == 64 && actual == expected {
        Ok(())
    } else {
        Err("l'installateur téléchargé est corrompu (empreinte SHA-256 différente) : mise à jour annulée".into())
    }
}

/// Lancé depuis target\debug ou target\release (développement) ?
fn is_dev_build(exe: &Path) -> bool {
    exe.components().any(|c| c.as_os_str() == "target")
}

/// « 0.10.2 » est-elle plus récente que « 0.9.9 » ? (comparaison nombre par nombre)
pub fn is_newer(candidate: &str, current: &str) -> bool {
    let parse = |v: &str| -> Vec<u64> { v.split(['.', '-', '+']).take(3).map(|p| p.parse().unwrap_or(0)).collect() };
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
        assert!(verify_sha256(b"abc", &format!("{abc}  Nyx-Setup.exe\n")).is_ok());
        assert!(verify_sha256(b"abd", abc).is_err());
        assert!(verify_sha256(b"abc", "").is_err());
    }
}

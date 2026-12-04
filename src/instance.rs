//! Instance unique : si Nyx est déjà ouvert, un nouveau lancement (raccourci, lien
//! cliqué dans une autre appli…) envoie ses adresses à la fenêtre existante puis se ferme.
//!
//! Communication par un « tube nommé » Windows (socket locale sous Linux/macOS) :
//! - contrairement à une prise réseau (TCP), il n'est JAMAIS joignable depuis le réseau
//!   et n'ouvre aucun port ; c'est le mécanisme standard de Windows pour ce besoin ;
//! - son nom contient l'utilisateur : chaque session Windows a le sien ;
//! - seules des adresses web / fichiers sont acceptées, rien d'autre n'est exécuté.
//!
//! (Les versions ≤ 0.8 écoutaient sur 127.0.0.1:47613 : Windows Defender a pris ce
//! « programme qui écoute et exécute ce qu'il reçoit » pour une porte dérobée.)

use interprocess::local_socket::{prelude::*, GenericNamespaced, ListenerOptions, Name, Stream};
use std::io::{BufRead, BufReader, Write};

/// Réponse attendue pour s'assurer qu'on parle bien à Nyx.
const HANDSHAKE: &str = "NYX-OK";
/// Ligne qui marque la fin de la liste d'adresses.
const END: &str = "NYX-END";
/// Nombre maximum d'adresses acceptées par message.
const MAX_URLS: usize = 50;

/// Nom du tube, propre à l'utilisateur Windows.
fn pipe_name() -> std::io::Result<Name<'static>> {
    let user = std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default();
    let safe_user: String = user.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    format!("nyx-browser-{safe_user}.sock").to_ns_name::<GenericNamespaced>().map(|n| n.into_owned())
}

/// Tente de transmettre les adresses à une instance déjà ouverte.
/// Renvoie `true` si c'est fait (le nouveau processus doit alors quitter).
pub fn forward_to_running(urls: &[String]) -> bool {
    let Ok(name) = pipe_name() else { return false };
    let Ok(stream) = Stream::connect(name) else { return false }; // personne n'écoute
    let mut reader = BufReader::new(stream);
    // Une ligne par adresse (aucune = « juste afficher la fenêtre »), puis la ligne de fin
    let mut payload = urls.iter().take(MAX_URLS).map(|u| format!("{u}\n")).collect::<String>();
    payload.push_str(END);
    payload.push('\n');
    if reader.get_mut().write_all(payload.as_bytes()).is_err() {
        return false;
    }
    let mut reply = String::new();
    reader.read_line(&mut reply).is_ok() && reply.trim() == HANDSHAKE
}

/// Démarre l'écoute dans un thread. `on_open` reçoit chaque adresse ("" = afficher la fenêtre).
pub fn listen(on_open: impl Fn(String) + Send + 'static) {
    let Ok(name) = pipe_name() else { return };
    // try_overwrite : remplace un reste éventuel laissé par un plantage (Linux)
    let Ok(listener) = ListenerOptions::new().name(name).try_overwrite(true).create_sync() else { return };
    std::thread::spawn(move || {
        for stream in listener.incoming().filter_map(Result::ok) {
            let mut reader = BufReader::new(stream);
            let mut urls = Vec::new();
            let mut line = String::new();
            // Lecture jusqu'à la ligne de fin (limitée en nombre et en longueur)
            while urls.len() <= MAX_URLS {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) if line.trim() == END => break,
                    Ok(_) if line.len() < 8192 => urls.push(line.trim().to_string()),
                    Ok(_) => {} // ligne trop longue : ignorée
                }
            }
            let _ = reader.get_mut().write_all(format!("{HANDSHAKE}\n").as_bytes());

            // Seules des adresses web ou de fichiers sont acceptées
            let valid: Vec<String> = urls.into_iter().filter(|u| is_openable(u)).collect();
            if valid.is_empty() {
                on_open(String::new());
            }
            for url in valid {
                on_open(url);
            }
        }
    });
}

/// Adresse qu'on accepte d'ouvrir dans un onglet.
fn is_openable(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://") || url.starts_with("file:///")
}

/// Convertit un argument de ligne de commande en URL ouvrable (ou rien).
pub fn arg_to_url(arg: &str) -> Option<String> {
    let arg = arg.trim().trim_matches('"');
    if is_openable(arg) {
        return Some(arg.to_string());
    }
    // Fichier local (ex : double-clic sur un .html ou un .pdf associé à Nyx)
    let path = std::path::Path::new(arg);
    if path.is_file() {
        let absolute = std::fs::canonicalize(path).ok()?;
        return url::Url::from_file_path(strip_verbatim(&absolute)).ok().map(String::from);
    }
    None
}

/// Windows renvoie des chemins « \\?\C:\... » que les URL file:// n'acceptent pas.
fn strip_verbatim(path: &std::path::Path) -> std::path::PathBuf {
    let text = path.to_string_lossy();
    std::path::PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_and_file_urls_are_accepted() {
        assert!(is_openable("https://example.com"));
        assert!(is_openable("file:///C:/page.html"));
        assert!(!is_openable("javascript:alert(1)"));
        assert!(!is_openable("cmd.exe /c calc"));
        assert!(!is_openable("nyx://localhost/home"));
    }
}

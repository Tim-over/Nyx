//! Instance unique : si Nyx est déjà ouvert, un nouveau lancement (raccourci, lien
//! cliqué dans une autre appli…) envoie ses URL à la fenêtre existante puis se ferme.
//!
//! Communication par une socket TCP locale (127.0.0.1 uniquement, jamais le réseau).

use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::time::Duration;

/// Port local réservé à Nyx.
const PORT: u16 = 47613;
/// Réponse attendue pour s'assurer qu'on parle bien à Nyx et pas à un autre programme.
const HANDSHAKE: &str = "NYX-OK";

fn address() -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], PORT))
}

/// Tente de transmettre les URL à une instance déjà ouverte.
/// Renvoie `true` si c'est fait (le nouveau processus doit alors quitter).
pub fn forward_to_running(urls: &[String]) -> bool {
    let Ok(mut stream) = TcpStream::connect_timeout(&address(), Duration::from_millis(300)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(800)));
    // Une ligne par URL ; une ligne vide = « juste afficher la fenêtre ».
    let payload = if urls.is_empty() { "\n".to_string() } else { urls.join("\n") + "\n" };
    if stream.write_all(payload.as_bytes()).is_err() || stream.shutdown(std::net::Shutdown::Write).is_err() {
        return false;
    }
    let mut reply = String::new();
    BufReader::new(stream).read_line(&mut reply).is_ok() && reply.trim() == HANDSHAKE
}

/// Démarre l'écoute dans un thread. `on_open` reçoit chaque URL ("" = afficher la fenêtre).
pub fn listen(on_open: impl Fn(String) + Send + 'static) {
    let Ok(listener) = TcpListener::bind(address()) else { return };
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let Ok(clone) = stream.try_clone() else { continue };
            let lines: Vec<String> = BufReader::new(clone).lines().map_while(Result::ok).take(50).collect();
            let _ = stream.write_all(format!("{HANDSHAKE}\n").as_bytes());
            if lines.iter().all(|l| l.trim().is_empty()) {
                on_open(String::new());
            }
            for line in lines.into_iter().filter(|l| !l.trim().is_empty()) {
                on_open(line.trim().to_string());
            }
        }
    });
}

/// Après une mise à jour, la nouvelle version attend que l'ancienne soit fermée
/// (sinon elle croirait qu'un Nyx tourne déjà et lui passerait la main).
pub fn wait_until_free(timeout: Duration) {
    let start = std::time::Instant::now();
    while start.elapsed() < timeout {
        if TcpListener::bind(address()).is_ok() {
            return; // le port est libre : l'ancienne version est fermée
        }
        std::thread::sleep(Duration::from_millis(150));
    }
}

/// Convertit un argument de ligne de commande en URL ouvrable (ou rien).
pub fn arg_to_url(arg: &str) -> Option<String> {
    let arg = arg.trim().trim_matches('"');
    if arg.starts_with("http://") || arg.starts_with("https://") || arg.starts_with("file:///") {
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

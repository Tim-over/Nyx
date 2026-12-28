//! Moteur web partagé par toutes les webviews de Nyx.
//!
//! Sous Windows, chaque « environnement » WebView2 qui a son propre dossier de données lance
//! son propre groupe de processus (navigateur + GPU + réseau). Avant, l'interface et les
//! fenêtres flottantes utilisaient un second dossier (créé par défaut à côté de Nyx.exe),
//! donc un second groupe complet. Tout passe maintenant par UN seul environnement.

use crate::config::Config;
use crate::devtools;
use std::path::PathBuf;
use wry::{WebContext, WebView, WebViewBuilder};
#[cfg(windows)]
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment;

pub struct Engine {
    context: WebContext,
    devtools_port: Option<u16>,
    #[cfg_attr(not(windows), allow(dead_code))]
    browser_args: String,
    /// Environnement créé par la première webview, réutilisé par toutes les suivantes.
    #[cfg(windows)]
    environment: Option<ICoreWebView2Environment>,
}

impl Engine {
    pub fn new(profile_dir: PathBuf, cfg: &Config) -> Self {
        let devtools_port = devtools::pick_port(cfg.devtools_docked);
        Self {
            context: WebContext::new(Some(profile_dir)),
            devtools_port,
            browser_args: browser_args(cfg, devtools_port),
            #[cfg(windows)]
            environment: None,
        }
    }

    pub fn devtools_port(&self) -> Option<u16> {
        self.devtools_port
    }

    /// Sous Linux, un protocole ne peut être déclaré qu'une fois par profil (il sert ensuite
    /// à tous les onglets) ; sous Windows, chaque webview doit le déclarer.
    pub fn needs_protocol(&self, scheme: &str) -> bool {
        !self.context.is_custom_protocol_registered(scheme)
    }

    /// Webview en construction, reliée au moteur partagé.
    ///
    /// Les options du moteur doivent être IDENTIQUES pour toutes les webviews d'un même dossier
    /// de données, sinon WebView2 refuse de les créer. La lecture automatique est une de ces
    /// options : elle est donc activée ici, pour tout le monde.
    pub fn builder(&mut self) -> WebViewBuilder<'_> {
        #[cfg(windows)]
        let environment = self.environment.clone();
        let builder = WebViewBuilder::new_with_web_context(&mut self.context).with_autoplay(true);
        #[cfg(windows)]
        {
            use wry::WebViewBuilderExtWindows;
            let builder = builder.with_additional_browser_args(self.browser_args.clone());
            match environment {
                Some(env) => builder.with_environment(env),
                None => builder,
            }
        }
        #[cfg(not(windows))]
        builder
    }

    /// Mémorise l'environnement d'une webview créée, pour les suivantes.
    pub fn remember(&mut self, view: &WebView) {
        #[cfg(windows)]
        if self.environment.is_none() {
            use wry::WebViewExtWindows;
            self.environment = Some(view.environment());
        }
        #[cfg(not(windows))]
        let _ = view;
    }

    /// Oublie l'environnement après un échec de création (moteur planté ou mis à jour) :
    /// la prochaine webview en créera un neuf.
    pub fn forget(&mut self) {
        #[cfg(windows)]
        {
            self.environment = None;
        }
    }
}

/// Options de Chromium : celles que wry met par défaut, plus celles des réglages.
fn browser_args(cfg: &Config, devtools_port: Option<u16>) -> String {
    let mut args = String::from(
        "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --autoplay-policy=no-user-gesture-required",
    );
    if cfg.dedicated_gpu {
        // Chromium choisit sinon la puce intégrée, dont la « mémoire vidéo » est prise sur la RAM
        args.push_str(" --force_high_performance_gpu");
    }
    if let Some(port) = devtools_port {
        args.push_str(&format!(" --remote-debugging-port={port}"));
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_args_match_wry() {
        assert_eq!(
            browser_args(&Config::default(), None),
            "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --autoplay-policy=no-user-gesture-required"
        );
    }

    #[test]
    fn options_are_appended() {
        let cfg = Config { dedicated_gpu: true, ..Default::default() };
        assert!(browser_args(&cfg, Some(9333)).ends_with(" --force_high_performance_gpu --remote-debugging-port=9333"));
    }
}

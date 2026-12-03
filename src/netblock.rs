//! Blocage au niveau réseau sous Windows (WebView2).
//!
//! WebView2 permet d'intercepter chaque requête qui correspond à un filtre
//! (`*://*.doubleclick.net/*`…). On ne déclare que les filtres des règles bloquées :
//! les autres requêtes ne passent jamais par ici, donc aucun ralentissement.
//! Une requête bloquée reçoit une réponse 403 vide, sans jamais quitter le PC.
//!
//! Le code reprend l'API exacte que wry utilise pour ses protocoles personnalisés.

use crate::adblock;
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::core::{HSTRING, PWSTR};
use wry::{WebView, WebViewExtWindows};

/// Active le blocage réseau sur une webview (pour toute sa durée de vie, rechargements compris).
pub fn install(view: &WebView, rules: &[String]) {
    // SAFETY : appels COM sur le thread principal, celui qui a créé la webview.
    if let Err(err) = unsafe { try_install(view, rules) } {
        eprintln!("Blocage réseau indisponible : {err}");
    }
}

unsafe fn try_install(view: &WebView, rules: &[String]) -> windows::core::Result<()> {
    unsafe {
        let webview: ICoreWebView2 = view.webview();
        let env: ICoreWebView2Environment = view.environment();

        for pattern in adblock::network_patterns(rules) {
            webview.AddWebResourceRequestedFilter(&HSTRING::from(pattern), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?;
        }

        let rules = rules.to_vec();
        let mut token: i64 = 0;
        webview.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else {
                    return Ok(());
                };
                // Adresse de la requête
                let request = args.Request()?;
                let uri = {
                    let mut uri = PWSTR::null();
                    request.Uri(&mut uri)?;
                    take_pwstr(uri)
                };
                if !adblock::is_blocked(&uri, &rules) {
                    return Ok(()); // ex. : pages internes nyx:// gérées par wry
                }
                let response = env.CreateWebResourceResponse(
                    None,
                    403,
                    &HSTRING::from("Blocked by Nyx"),
                    &HSTRING::from(""),
                )?;
                args.SetResponse(&response)?;
                Ok(())
            })),
            &mut token,
        )?;
    }
    Ok(())
}

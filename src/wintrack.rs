//! Suivi précis des téléchargements sous Windows (WebView2) : progression en direct,
//! pause, reprise et annulation. Les appels reprennent ceux que wry utilise pour ses
//! propres gestionnaires de téléchargement.
//!
//! wry fixe déjà le chemin du fichier et masque la fenêtre de téléchargement d'Edge ;
//! ce module ajoute un second gestionnaire qui envoie les événements à Nyx.

use crate::{DownloadEvent, UserEvent};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use tao::event_loop::EventLoopProxy;
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::core::{Interface, PWSTR};
use wry::{WebView, WebViewExtWindows};

/// Téléchargements en cours (identifiant -> opération WebView2), pour pause/reprise/annulation.
pub type Operations = Rc<RefCell<HashMap<u64, ICoreWebView2DownloadOperation>>>;

pub fn install(view: &WebView, proxy: EventLoopProxy<UserEvent>, ops: Operations) {
    // SAFETY : appels COM sur le thread principal, celui qui a créé la webview.
    if let Err(err) = unsafe { try_install(view, proxy, ops) } {
        eprintln!("Suivi des téléchargements indisponible : {err}");
    }
}

unsafe fn try_install(view: &WebView, proxy: EventLoopProxy<UserEvent>, ops: Operations) -> windows::core::Result<()> {
    unsafe {
        let webview4: ICoreWebView2_4 = view.webview().cast()?;
        let mut token: i64 = 0;
        webview4.add_DownloadStarting(
            &DownloadStartingEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else {
                    return Ok(());
                };
                // Téléchargement refusé par un autre gestionnaire : rien à suivre
                let mut cancelled = windows::core::BOOL::default();
                args.Cancel(&mut cancelled)?;
                if cancelled.as_bool() {
                    return Ok(());
                }
                let operation = args.DownloadOperation()?;
                let id = crate::downloads::next_id();

                let url = {
                    let mut uri = PWSTR::null();
                    operation.Uri(&mut uri)?;
                    take_pwstr(uri)
                };
                let path = {
                    let mut path = PWSTR::null();
                    args.ResultFilePath(&mut path)?;
                    PathBuf::from(take_pwstr(path))
                };
                let mut total: i64 = 0;
                let _ = operation.TotalBytesToReceive(&mut total);
                let _ = proxy.send_event(UserEvent::Download(DownloadEvent::Started {
                    id,
                    url,
                    path,
                    total: total.max(0) as u64,
                }));

                // Progression
                let p_progress = proxy.clone();
                operation.add_BytesReceivedChanged(
                    &BytesReceivedChangedEventHandler::create(Box::new(move |op, _| {
                        let Some(op) = op else {
                            return Ok(());
                        };
                        let (mut received, mut total) = (0i64, 0i64);
                        op.BytesReceived(&mut received)?;
                        let _ = op.TotalBytesToReceive(&mut total);
                        let _ = p_progress.send_event(UserEvent::Download(DownloadEvent::Progress {
                            id,
                            received: received.max(0) as u64,
                            total: total.max(0) as u64,
                        }));
                        Ok(())
                    })),
                    &mut 0i64,
                )?;

                // Fin (terminé, échoué ou annulé)
                let p_state = proxy.clone();
                let ops_state = Rc::clone(&ops);
                operation.add_StateChanged(
                    &StateChangedEventHandler::create(Box::new(move |op, _| {
                        let Some(op) = op else {
                            return Ok(());
                        };
                        let mut state = COREWEBVIEW2_DOWNLOAD_STATE::default();
                        op.State(&mut state)?;
                        if state == COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS {
                            return Ok(());
                        }
                        ops_state.borrow_mut().remove(&id);
                        let ok = state == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED;
                        let path = if ok {
                            let mut path = PWSTR::null();
                            op.ResultFilePath(&mut path)?;
                            Some(PathBuf::from(take_pwstr(path)))
                        } else {
                            None
                        };
                        let _ = p_state.send_event(UserEvent::Download(DownloadEvent::Finished { id, ok, path }));
                        Ok(())
                    })),
                    &mut 0i64,
                )?;

                ops.borrow_mut().insert(id, operation);
                Ok(())
            })),
            &mut token,
        )?;
    }
    Ok(())
}

/// Pause / reprise / annulation d'un téléchargement en cours.
pub fn control(ops: &Operations, id: u64, action: &str) -> bool {
    let Some(op) = ops.borrow().get(&id).cloned() else { return false };
    // SAFETY : appels COM sur le thread principal.
    unsafe {
        match action {
            "pause" => op.Pause().is_ok(),
            "resume" => {
                let mut can = windows::core::BOOL::default();
                op.CanResume(&mut can).is_ok() && can.as_bool() && op.Resume().is_ok()
            }
            "cancel" => op.Cancel().is_ok(),
            _ => false,
        }
    }
}

/// Gestionnaire de mots de passe et saisie automatique intégrés à WebView2 (ceux de Chromium) :
/// - proposition d'enregistrer le mot de passe après une connexion, puis remplissage automatique ;
/// - suggestions dans les champs déjà remplis (recherches, adresses, noms…).
///
/// Les mots de passe sont stockés CHIFFRÉS par le moteur dans le profil de Nyx
/// (%APPDATA%\Nyx\profile), avec la protection de données de Windows liée à votre session.
pub fn enable_autofill(view: &WebView, save_passwords: bool) {
    // SAFETY : appels COM sur le thread principal, celui qui a créé la webview.
    if let Err(err) = unsafe { try_enable_autofill(view, save_passwords) } {
        eprintln!("Saisie automatique indisponible : {err}");
    }
}

unsafe fn try_enable_autofill(view: &WebView, save_passwords: bool) -> windows::core::Result<()> {
    unsafe {
        let settings: ICoreWebView2Settings4 = view.webview().Settings()?.cast()?;
        settings.SetIsPasswordAutosaveEnabled(save_passwords)?;
        settings.SetIsGeneralAutofillEnabled(true)?;
    }
    Ok(())
}


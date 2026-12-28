//! Page « Diagnostic mémoire » (Réglages) : mesure chaque processus du moteur et dit quelles
//! pages il contient. Rien n'est mesuré tant que cette page n'est pas affichée.
//!
//! Les chiffres viennent de Windows (« plage de travail privée », la colonne Mémoire du
//! Gestionnaire des tâches) et l'état des pages vient de WebView2 lui-même, pas de ce que
//! Nyx croit avoir demandé.

use crate::{host_of, power, Browser};
use serde_json::{json, Value};
use wry::WebView;

impl Browser {
    /// Lance un relevé ; le résultat arrive plus tard par `UserEvent::MemoryReport`.
    pub fn request_memory_report(&self, tab_id: u32) {
        let views = self.list_views();
        #[cfg(all(windows, feature = "native"))]
        if let Some(view) = self.index_of(tab_id).and_then(|i| self.tabs[i].view.as_ref())
            && let Err(err) = native::collect(view, views, tab_id, self.proxy.clone())
        {
            eprintln!("Diagnostic mémoire : {err}");
        }
        #[cfg(not(all(windows, feature = "native")))]
        let _ = self.proxy.send_event(crate::UserEvent::MemoryReport(tab_id, json!({ "views": views })));
    }

    /// Toutes les webviews existantes, avec leur état réel.
    fn list_views(&self) -> Vec<Value> {
        let mut list = Vec::new();
        let mut add = |kind: &str, window: Option<u32>, view: &WebView| {
            let host = view.url().map(|u| host_of(&u)).unwrap_or_default();
            let mut entry = json!({ "kind": kind, "window": window, "host": host });
            if let (Some(entry), Value::Object(status)) = (entry.as_object_mut(), power::status(view)) {
                entry.extend(status);
            }
            list.push(entry);
        };
        let current = (self.win_key, &self.ui, &self.tabs, &self.panel_views, &self.dock);
        let others = self.others.iter().map(|s| (s.key, &s.ui, &s.tabs, &s.panel_views, &s.dock));
        for (key, ui, tabs, panels, dock) in std::iter::once(current).chain(others) {
            add("Interface", Some(key), ui);
            tabs.iter().filter_map(|t| t.view.as_ref()).for_each(|v| add("Onglet", Some(key), v));
            panels.values().for_each(|v| add("Panneau", Some(key), v));
            if let Some(dock) = dock {
                add("Outils de développement", Some(key), &dock.view);
            }
        }
        if let Some(view) = self.music.view() {
            add("Musique", None, view);
        }
        if let Some(player) = &self.player {
            add("Mini-lecteur", None, &player.view);
        }
        list
    }
}

#[cfg(all(windows, feature = "native"))]
mod native {
    use crate::{host_of, UserEvent};
    use serde_json::{json, Value};
    use tao::event_loop::EventLoopProxy;
    use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
    use windows::core::{Interface, Result, BOOL, PWSTR};
    use windows::Win32::Foundation::{CloseHandle, FILETIME};
    use windows::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
    };
    use windows::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    use wry::{WebView, WebViewExtWindows};

    pub fn collect(view: &WebView, views: Vec<Value>, tab_id: u32, proxy: EventLoopProxy<UserEvent>) -> Result<()> {
        // SAFETY : appels COM sur le thread principal, celui qui a créé la webview.
        unsafe {
            let env = view.environment();
            let mut folder = PWSTR::null();
            env.cast::<ICoreWebView2Environment7>()?.UserDataFolder(&mut folder)?;
            let folder = take_pwstr(folder);
            env.cast::<ICoreWebView2Environment13>()?.GetProcessExtendedInfos(
                &GetProcessExtendedInfosCompletedHandler::create(Box::new(move |result, infos| {
                    result?;
                    let mut processes = vec![measure(std::process::id(), "nyx", Vec::new())];
                    if let Some(infos) = infos {
                        let mut count = 0;
                        infos.Count(&mut count)?;
                        for i in 0..count {
                            processes.push(describe(&infos.GetValueAtIndex(i)?)?);
                        }
                    }
                    let report = json!({ "views": views, "processes": processes, "dataFolder": folder });
                    let _ = proxy.send_event(UserEvent::MemoryReport(tab_id, report));
                    Ok(())
                })),
            )
        }
    }

    unsafe fn describe(info: &ICoreWebView2ProcessExtendedInfo) -> Result<Value> {
        unsafe {
            let process = info.ProcessInfo()?;
            let (mut pid, mut kind) = (0i32, COREWEBVIEW2_PROCESS_KIND::default());
            process.ProcessId(&mut pid)?;
            process.Kind(&mut kind)?;
            let name = match kind {
                COREWEBVIEW2_PROCESS_KIND_BROWSER => "browser",
                COREWEBVIEW2_PROCESS_KIND_GPU => "gpu",
                COREWEBVIEW2_PROCESS_KIND_RENDERER => "renderer",
                COREWEBVIEW2_PROCESS_KIND_UTILITY => "utility",
                _ => "other",
            };
            // Pages (et cadres intégrés) dessinées par ce processus
            let mut hosts: Vec<String> = Vec::new();
            if kind == COREWEBVIEW2_PROCESS_KIND_RENDERER {
                let frames = info.AssociatedFrameInfos()?.GetIterator()?;
                let mut has_current = BOOL::default();
                frames.HasCurrent(&mut has_current)?;
                while has_current.as_bool() {
                    let mut source = PWSTR::null();
                    frames.GetCurrent()?.Source(&mut source)?;
                    let host = host_of(&take_pwstr(source));
                    let host = if host.is_empty() { "interface de Nyx".to_string() } else { host };
                    if !hosts.contains(&host) {
                        hosts.push(host);
                    }
                    frames.MoveNext(&mut has_current)?;
                }
            }
            Ok(measure(pid as u32, name, hosts))
        }
    }

    /// Mémoire et temps processeur d'un processus (`null` si Windows refuse de répondre).
    fn measure(pid: u32, kind: &str, hosts: Vec<String>) -> Value {
        let mut entry = json!({ "pid": pid, "kind": kind, "hosts": hosts });
        // SAFETY : les structures vivent pendant les appels et `cb` donne leur taille exacte.
        unsafe {
            let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return entry };
            let mut memory = PROCESS_MEMORY_COUNTERS_EX2 {
                cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
                ..Default::default()
            };
            let size = memory.cb;
            let counters = (&raw mut memory).cast::<PROCESS_MEMORY_COUNTERS>();
            if GetProcessMemoryInfo(process, counters, size).is_ok() {
                entry["private"] = json!(memory.PrivateWorkingSetSize);
                entry["workingSet"] = json!(memory.WorkingSetSize);
                entry["commit"] = json!(memory.PrivateUsage);
            }
            let (mut created, mut exited) = (FILETIME::default(), FILETIME::default());
            let (mut kernel, mut user) = (FILETIME::default(), FILETIME::default());
            if GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user).is_ok() {
                let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
                entry["cpuMs"] = json!((ticks(kernel) + ticks(user)) / 10_000);
            }
            let _ = CloseHandle(process);
        }
        entry
    }
}

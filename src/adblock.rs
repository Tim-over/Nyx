//! Bloqueur de publicités et de traqueurs, TOUJOURS actif dans TOUT le navigateur
//! (onglets, panneau musique, panneaux web, mini-lecteur), à chaque chargement et
//! rechargement, dans la page et dans ses cadres intégrés.
//!
//! Trois niveaux :
//! 1. Réseau (Windows) : chaque requête vers une règle bloquée est refusée par WebView2
//!    avant de partir (voir netblock.rs) — images, scripts, vidéos, tout.
//! 2. Page : un script injecté coupe fetch/XHR/scripts/iframes vers ces règles,
//!    masque les emplacements publicitaires et retire les pubs de YouTube.
//! 3. Navigation : les pages/popups publicitaires sont refusées.
//!
//! Une règle est un domaine (`doubleclick.net`, sous-domaines inclus) ou un domaine
//! suivi d'un début de chemin (`www.youtube.com/pagead/`).

/// Règles intégrées.
const BUILTIN_RULES: &[&str] = &[
    // Régies et traqueurs courants
    "doubleclick.net",
    "googlesyndication.com",
    "googleadservices.com",
    "google-analytics.com",
    "googletagservices.com",
    "googletagmanager.com",
    "adservice.google.com",
    "adservice.google.fr",
    "amazon-adsystem.com",
    "adnxs.com",
    "adsrvr.org",
    "criteo.com",
    "criteo.net",
    "taboola.com",
    "outbrain.com",
    "scorecardresearch.com",
    "quantserve.com",
    "moatads.com",
    "pubmatic.com",
    "rubiconproject.com",
    "openx.net",
    "smartadserver.com",
    "hotjar.com",
    "mixpanel.com",
    "ads-twitter.com",
    "ads.linkedin.com",
    "adcolony.com",
    "popads.net",
    "propellerads.com",
    "zedo.com",
    "yieldmo.com",
    "media.net",
    "teads.tv",
    "3lift.com",
    "sharethrough.com",
    "casalemedia.com",
    "bidswitch.net",
    "connect.facebook.net",
    // YouTube : requêtes de pub et de statistiques de pub
    "www.youtube.com/pagead/",
    "www.youtube.com/api/stats/ads",
    "www.youtube.com/ptracking",
    "www.youtube.com/get_midroll_info",
    // Spotify Web : appels de pub (l'audio des pubs peut quand même passer)
    "spclient.wg.spotify.com/ads/",
    "spclient.wg.spotify.com/ad-logic/",
    // Twitch : statistiques publicitaires
    "spade.twitch.tv",
    "countess.twitch.tv",
];

/// Sélecteurs CSS d'emplacements publicitaires à masquer.
const COSMETIC_CSS: &str = "ins.adsbygoogle,[id^='google_ads'],[id^='div-gpt-ad'],\
[class*='ad-banner'],[class*='adsbox'],[data-ad-slot],iframe[src*='doubleclick'],\
.taboola,.OUTBRAIN,\
ytd-ad-slot-renderer,ytd-in-feed-ad-layout-renderer,ytd-banner-promo-renderer,\
ytd-promoted-sparkles-web-renderer,ytd-player-legacy-desktop-watch-ads-renderer,\
#player-ads,#masthead-ad,.ytp-ad-overlay-container,.ytp-ad-image-overlay,\
ytmusic-mealbar-promo-renderer,ytd-enforcement-message-view-model,\
tp-yt-paper-dialog:has(ytd-enforcement-message-view-model),\
tp-yt-iron-overlay-backdrop{display:none!important}";

/// Règles effectives (intégrées + ajoutées par l'utilisateur), en minuscules.
pub fn blocked_rules(extra: &[String]) -> Vec<String> {
    BUILTIN_RULES
        .iter()
        .map(|d| d.to_string())
        .chain(extra.iter().map(|d| clean_rule(d)))
        .filter(|d| !d.is_empty())
        .collect()
}

/// Nettoie une règle saisie par l'utilisateur (« https://ads.site.com/ » -> « ads.site.com »).
fn clean_rule(rule: &str) -> String {
    let rule = rule.trim().to_lowercase();
    let rule = rule.split("://").last().unwrap_or_default();
    rule.trim_end_matches('*').trim_end_matches('/').to_string()
}

/// Sépare une règle en (domaine, début de chemin éventuel).
fn split_rule(rule: &str) -> (&str, Option<&str>) {
    match rule.find('/') {
        Some(i) => (&rule[..i], Some(&rule[i..])),
        None => (rule, None),
    }
}

/// Vrai si `host` est le domaine de la règle ou un de ses sous-domaines.
fn host_matches(host: &str, domain: &str) -> bool {
    host == domain || host.ends_with(&format!(".{domain}"))
}

/// Vrai si l'URL est visée par une règle.
pub fn is_blocked(url: &str, rules: &[String]) -> bool {
    let Ok(parsed) = url::Url::parse(url) else { return false };
    let Some(host) = parsed.host_str() else { return false };
    let path = parsed.path();
    rules.iter().any(|rule| {
        let (domain, prefix) = split_rule(rule);
        host_matches(host, domain) && prefix.is_none_or(|p| path.starts_with(p))
    })
}

/// Motifs WebView2 (filtres réseau) correspondant aux règles.
#[cfg_attr(not(all(windows, feature = "native")), allow(dead_code))]
pub fn network_patterns(rules: &[String]) -> Vec<String> {
    let mut patterns = Vec::new();
    for rule in rules {
        let (domain, prefix) = split_rule(rule);
        let path = prefix.unwrap_or("/");
        patterns.push(format!("*://{domain}{path}*"));
        patterns.push(format!("*://*.{domain}{path}*"));
    }
    patterns
}

/// Script injecté dans chaque page (et chaque cadre), à chaque chargement.
///
/// Points importants :
/// - il démarre AVANT que la page existe (`document.documentElement` peut être vide) :
///   on n'accède au DOM qu'une fois qu'il est prêt ;
/// - chaque partie est isolée dans un try/catch : une erreur n'arrête pas les autres ;
/// - les fonctions remplacées passent par des `Proxy`, qui gardent l'apparence des
///   fonctions natives (certains sites vérifient qu'on ne les a pas modifiées).
pub fn page_script(rules: &[String]) -> String {
    let rules_json = serde_json::to_string(rules).unwrap_or_else(|_| "[]".into());
    format!(
        r#"(() => {{
  if (window.__nyxBlocker) return; // déjà installé dans ce document
  window.__nyxBlocker = true;
  const rules = {rules_json};
  const matchHost = (h, d) => h === d || h.endsWith('.' + d);
  const safe = (fn) => {{ try {{ fn(); }} catch (e) {{ console.debug('[Nyx] bloqueur :', e); }} }};

  // Teste si une URL (relative ou absolue) est visée par une règle
  const isBlocked = (u) => {{
    try {{
      const url = new URL(String(u), location.href);
      return rules.some(r => {{
        const i = r.indexOf('/');
        const domain = i < 0 ? r : r.slice(0, i);
        return matchHost(url.hostname, domain) && (i < 0 || url.pathname.startsWith(r.slice(i)));
      }});
    }} catch (e) {{ return false; }}
  }};

  // --- 1. Requêtes : fetch, XMLHttpRequest, sendBeacon ---
  safe(() => {{
    window.fetch = new Proxy(window.fetch, {{
      apply(target, self, args) {{
        const input = args[0];
        const u = typeof input === 'string' ? input : (input && input.url);
        if (u && isBlocked(u)) return Promise.reject(new TypeError('Nyx: blocked'));
        return Reflect.apply(target, self, args);
      }},
    }});
    const xhr = XMLHttpRequest.prototype;
    xhr.open = new Proxy(xhr.open, {{
      apply(target, self, args) {{ self.__nyxBlocked = isBlocked(args[1]); return Reflect.apply(target, self, args); }},
    }});
    xhr.send = new Proxy(xhr.send, {{
      apply(target, self, args) {{ return self.__nyxBlocked ? undefined : Reflect.apply(target, self, args); }},
    }});
    if (navigator.sendBeacon) {{
      navigator.sendBeacon = new Proxy(navigator.sendBeacon, {{
        apply: (t, self, args) => isBlocked(args[0]) ? true : Reflect.apply(t, self, args),
      }});
    }}
  }});

  // --- 2. Éléments ajoutés (scripts, images, iframes) + masquage cosmétique ---
  // On observe `document` (toujours présent) et pas <html> (absent au tout début).
  safe(() => {{
    const style = document.createElement('style');
    style.textContent = "{COSMETIC_CSS}";
    const ensureStyle = () => {{
      const parent = document.head || document.documentElement;
      if (parent && !style.isConnected) parent.appendChild(style);
    }};
    const clean = (node) => {{
      if (node.nodeType !== 1) return;
      const src = node.src || (node.getAttribute && node.getAttribute('src'));
      if (src && /^(SCRIPT|IFRAME|IMG)$/.test(node.tagName) && isBlocked(src)) node.remove();
    }};
    new MutationObserver(muts => {{
      ensureStyle();
      for (const m of muts) m.addedNodes.forEach(clean);
    }}).observe(document, {{ childList: true, subtree: true }});
    ensureStyle();
    document.addEventListener('DOMContentLoaded', ensureStyle);
  }});

  // --- 3. YouTube / YouTube Music ---
  if (!/(^|\.)youtube\.com$/.test(location.hostname)) return;

  // 3a. Retirer les pubs des données du lecteur, à n'importe quelle profondeur
  //     (YouTube les met parfois dans un tableau : [{{ playerResponse: {{ adPlacements… }} }}]).
  const AD_KEYS = ['adPlacements', 'playerAds', 'adSlots', 'adBreakHeartbeatParams', 'adBreakParams'];
  const prune = (obj, depth = 0) => {{
    if (!obj || typeof obj !== 'object' || depth > 6) return obj;
    if (Array.isArray(obj)) {{ for (const item of obj) prune(item, depth + 1); return obj; }}
    for (const k of AD_KEYS) if (k in obj) delete obj[k];
    for (const k of ['playerResponse', 'response', 'playerConfig', 'args']) if (obj[k]) prune(obj[k], depth + 1);
    return obj;
  }};
  safe(() => {{
    JSON.parse = new Proxy(JSON.parse, {{
      apply: (target, self, args) => prune(Reflect.apply(target, self, args)),
    }});
    Response.prototype.json = new Proxy(Response.prototype.json, {{
      apply: (target, self, args) => Reflect.apply(target, self, args).then(prune),
    }});
  }});
  // Données intégrées à la page (« var ytInitialPlayerResponse = … »)
  for (const name of ['ytInitialPlayerResponse', 'ytInitialData']) {{
    safe(() => {{
      let value;
      Object.defineProperty(window, name, {{
        configurable: true,
        get: () => value,
        set: (v) => {{ value = prune(v); }},
      }});
    }});
  }}

  // 3b. Message « les bloqueurs de pub ne sont pas autorisés ».
  // Le masquer ne suffit pas : YouTube le croit toujours affiché et VERROUILLE le défilement
  // de la page (elle remonte dès qu'on descend). On le ferme donc vraiment, puis on relance la
  // vidéo, une seule fois : fermé, il n'est plus « opened », la pause de l'utilisateur est respectée.
  const POPUPS = 'tp-yt-paper-dialog, tp-yt-iron-dropdown';
  const closeEnforcement = () => {{
    for (const message of document.querySelectorAll('ytd-enforcement-message-view-model')) {{
      const popup = message.closest(POPUPS);
      if (!popup || !popup.opened) continue;
      popup.close();
      setTimeout(() => {{
        const v = document.querySelector('.html5-video-player video');
        if (v && v.paused) v.play().catch(() => {{}});
      }}, 300);
    }}
  }};
  // Même verrou avec toute autre fenêtre ouverte mais invisible : on la ferme dès que
  // l'utilisateur essaie de défiler.
  let lastWheel = 0;
  window.addEventListener('wheel', () => {{
    if (Date.now() - lastWheel < 500) return;
    lastWheel = Date.now();
    safe(() => {{
      closeEnforcement();
      for (const popup of document.querySelectorAll(POPUPS)) {{
        if (popup.opened && popup.getClientRects().length === 0) popup.close();
      }}
    }});
  }}, {{ capture: true, passive: true }});

  // 3c. Filet de sécurité : si une pub passe quand même, on la coupe et on la saute.
  setInterval(() => safe(() => {{
    closeEnforcement();
    const player = document.querySelector('#movie_player, .html5-video-player');
    if (!player) return;
    const adShowing = player.classList.contains('ad-showing') || player.classList.contains('ad-interrupting');
    const v = player.querySelector('video');
    if (adShowing && v) {{
      if (!v.__nyxAd) {{ v.__nyxAd = {{ muted: v.muted }}; }} // mémorise le son d'avant la pub
      v.muted = true;
      v.playbackRate = 16;
      if (isFinite(v.duration) && v.duration > 0) v.currentTime = v.duration - 0.05;
    }} else if (v && v.__nyxAd) {{
      // La pub est finie : vitesse et son d'origine
      v.playbackRate = 1;
      v.muted = v.__nyxAd.muted;
      v.__nyxAd = null;
    }}
    document.querySelectorAll(
      '.ytp-skip-ad-button, .ytp-ad-skip-button, .ytp-ad-skip-button-modern, .ytp-ad-skip-button-container button'
    ).forEach(b => b.click());
  }}), 250);
}})();"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_subdomains_only_on_dot_boundary() {
        let r = blocked_rules(&[]);
        assert!(is_blocked("https://stats.g.doubleclick.net/x", &r));
        assert!(is_blocked("https://criteo.com/", &r));
        assert!(!is_blocked("https://notcriteo.com/", &r));
        assert!(!is_blocked("https://www.youtube.com/watch?v=abc", &r));
    }

    #[test]
    fn path_rules_only_match_their_prefix() {
        let r = blocked_rules(&[]);
        assert!(is_blocked("https://www.youtube.com/pagead/viewthroughconversion/1", &r));
        assert!(!is_blocked("https://www.youtube.com/results?q=x", &r));
        assert!(is_blocked("https://spclient.wg.spotify.com/ads/v1/x", &r));
    }

    #[test]
    fn user_rules_are_cleaned() {
        let r = blocked_rules(&["  https://Ads.Example.com/* ".into()]);
        assert!(is_blocked("https://ads.example.com/banner.png", &r));
    }

    #[test]
    fn network_patterns_cover_domain_and_path() {
        let p = network_patterns(&["ads.com".into(), "yt.com/pagead/".into()]);
        assert!(p.contains(&"*://ads.com/*".to_string()));
        assert!(p.contains(&"*://*.yt.com/pagead/*".to_string()));
    }
}

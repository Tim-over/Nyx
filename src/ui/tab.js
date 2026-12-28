// Script injecté dans chaque onglet :
//  1. transmet les raccourcis clavier au navigateur (la page a le focus, pas l'interface) ;
//  2. ajoute le bouton « Pop-up » au survol des vidéos ;
//  3. expose des fonctions appelées par Nyx (pop-up auto, reprise de la vidéo).
// `window.__NYX` (options) est défini par Rust juste avant ce script.
(() => {
  if (window.top !== window) return; // uniquement le cadre principal
  const opts = window.__NYX || {};
  const send = (msg) => window.ipc && window.ipc.postMessage(JSON.stringify(msg));

  // ---------- Vidéos ----------
  // La « vidéo principale » = la plus grande vidéo visible de la page.
  const mainVideo = () => {
    let best = null, bestArea = 0;
    for (const v of document.querySelectorAll('video')) {
      const r = v.getBoundingClientRect();
      const area = r.width * r.height;
      if (area > bestArea && r.width > 120 && v.readyState > 0) { best = v; bestArea = area; }
    }
    return best;
  };

  // Mini-lecteur de secours de Nyx : la page est rechargée dans une petite fenêtre.
  const nyxWindow = (video, auto) => {
    send({ cmd: 'popout', url: location.href, time: video.currentTime || 0, auto });
    video.pause();
  };

  // Vidéo en pop-up. D'abord le mode « image dans l'image » de Chromium (celui d'Opera) :
  // une fenêtre flottante qui ne contient QUE la vidéo, sans rechargement ni pub.
  // S'il n'est pas disponible, on utilise le mini-lecteur de Nyx.
  // Renvoie tout de suite vrai/faux (vidéo trouvée ou non).
  const popout = (video, auto = false) => {
    video = video || mainVideo();
    if (!video) return false;
    if (document.pictureInPictureElement === video) {
      document.exitPictureInPicture().catch(() => {});
      return true;
    }
    const native = document.pictureInPictureEnabled && !video.disablePictureInPicture;
    if (!native) {
      nyxWindow(video, auto);
      return true;
    }
    // Certains sites interdisent l'image dans l'image : on retire l'interdiction.
    video.removeAttribute('disablepictureinpicture');
    video.requestPictureInPicture().catch(() => nyxWindow(video, auto));
    return true;
  };
  window.__nyxPopout = popout;

  // Appelé quand on quitte l'onglet (option « pop-up automatique »)
  window.__nyxAutoPopout = () => {
    const v = mainVideo();
    if (v && !v.paused && !v.muted && v.duration > 30) popout(v, true);
  };

  // Appelé au retour de la vidéo dans l'onglet : reprend au bon moment.
  window.__nyxResume = (time) => {
    const v = mainVideo();
    if (!v) return;
    if (time > 0) v.currentTime = time;
    v.play().catch(() => {});
  };

  // Bouton flottant au survol d'une vidéo (dans un Shadow DOM pour ne pas subir le CSS du site)
  if (opts.popoutButton) {
    // Construit avec l'API DOM (pas d'innerHTML) : YouTube impose les « Trusted Types »,
    // qui interdisent d'insérer du HTML sous forme de texte.
    const host = document.createElement('nyx-popout');
    const shadow = host.attachShadow({ mode: 'closed' });
    const style = document.createElement('style');
    style.textContent = `
      button { position: fixed; z-index: 2147483647; display: none; align-items: center; gap: 6px;
        padding: 6px 11px; border: 0; white-space: nowrap; border-radius: 16px; cursor: pointer;
        background: rgba(15,15,22,.82); color: #fff; font: 600 12px "Segoe UI", sans-serif;
        box-shadow: 0 2px 10px rgba(0,0,0,.4); }
      button:hover { background: ${opts.accent || '#ff2e63'}; }
      svg { width: 14px; height: 14px; fill: none; stroke: currentColor; stroke-width: 2; }`;
    const NS = 'http://www.w3.org/2000/svg';
    const svg = document.createElementNS(NS, 'svg');
    svg.setAttribute('viewBox', '0 0 24 24');
    for (const [x, y, w, h, fill] of [[2, 4, 20, 16, 'none'], [12, 12, 8, 6, 'currentColor']]) {
      const r = document.createElementNS(NS, 'rect');
      for (const [k, v] of Object.entries({ x, y, width: w, height: h, rx: fill === 'none' ? 2 : 1, fill })) r.setAttribute(k, v);
      svg.appendChild(r);
    }
    const button = document.createElement('button');
    button.title = 'Regarder dans une fenêtre flottante (Alt+P)';
    button.append(svg, 'Pop-up');
    shadow.append(style, button);
    const btn = button;
    let target = null, pending = false;

    btn.addEventListener('click', (e) => { e.stopPropagation(); popout(target); btn.style.display = 'none'; });

    // Les sites couvrent souvent la vidéo d'un calque : on teste donc la position de la souris
    // par rapport au rectangle de chaque vidéo plutôt que l'élément survolé.
    document.addEventListener('mousemove', (e) => {
      if (pending) return;
      pending = true;
      requestAnimationFrame(() => {
        pending = false;
        if (!host.isConnected && document.documentElement) document.documentElement.appendChild(host);
        target = null;
        for (const v of document.querySelectorAll('video')) {
          const r = v.getBoundingClientRect();
          if (r.width > 200 && r.height > 110 && e.clientX >= r.left && e.clientX <= r.right && e.clientY >= r.top && e.clientY <= r.bottom) {
            target = v;
            btn.style.top = (r.top + 12) + 'px';
            // Reste dans la fenêtre même si la vidéo dépasse à droite
            btn.style.left = Math.max(r.left + 8, Math.min(r.right, window.innerWidth) - 100) + 'px';
            break;
          }
        }
        btn.style.display = target && !document.fullscreenElement ? 'flex' : 'none';
      });
    }, { passive: true });
  }

  // ---------- Raccourcis clavier ----------
  window.addEventListener('keydown', (e) => {
    const ctrl = e.ctrlKey || e.metaKey;
    const k = e.key.toLowerCase();
    let msg = null;

    if (ctrl && e.shiftKey && k === 't') msg = { cmd: 'reopen_tab' };
    else if (ctrl && e.shiftKey && k === 'n') msg = { cmd: 'new_private_tab' };
    else if (ctrl && e.shiftKey && k === 'm') msg = { cmd: 'toggle_music' };
    else if (ctrl && e.shiftKey && k === 'b') msg = { cmd: 'toggle_bookmarks_bar' };
    else if (ctrl && e.shiftKey && k === 'o') msg = { cmd: 'open_bookmarks' };
    else if (ctrl && k === 'j') msg = { cmd: 'downloads_shortcut' };
    else if (ctrl && k === 't') msg = { cmd: 'new_tab' };
    else if (ctrl && k === 'n') msg = { cmd: 'new_window' };
    else if (ctrl && k === 'w') msg = { cmd: 'close_tab' };
    else if (ctrl && (k === 'l' || k === 'k')) msg = { cmd: 'focus_address' };
    else if (ctrl && k === 'd') msg = { cmd: 'bookmark' };
    else if (ctrl && k === 'tab') msg = { cmd: e.shiftKey ? 'prev_tab' : 'next_tab' };
    else if (ctrl && /^[1-9]$/.test(k)) msg = { cmd: 'select_index', index: Number(k) };
    else if (ctrl && (k === '=' || k === '+')) msg = { cmd: 'zoom', delta: 0.1 };
    else if (ctrl && k === '-') msg = { cmd: 'zoom', delta: -0.1 };
    else if (ctrl && k === '0') msg = { cmd: 'zoom', delta: 0 };
    else if (k === 'f5' || (ctrl && k === 'r')) msg = { cmd: 'reload' };
    else if (k === 'f12') msg = { cmd: 'devtools' };
    else if (e.altKey && k === 'arrowleft') msg = { cmd: 'back' };
    else if (e.altKey && k === 'arrowright') msg = { cmd: 'forward' };
    else if (e.altKey && k === 'home') msg = { cmd: 'home' };
    else if (e.altKey && k === 'p') { e.preventDefault(); popout(); return; }

    if (msg) {
      e.preventDefault();
      e.stopPropagation();
      send(msg);
    }
  }, true);

  // Les sites « une seule page » (YouTube, Twitch…) changent d'adresse sans recharger :
  // on prévient Nyx pour que la barre d'adresse, l'historique et les favoris suivent.
  let lastUrl = location.href;
  const checkUrl = () => {
    if (location.href !== lastUrl) {
      lastUrl = location.href;
      send({ cmd: 'url_changed', url: lastUrl, title: document.title });
    }
  };
  // Le moteur signale lui-même le changement ; sinon (ancien moteur), vérification régulière
  if (window.navigation && 'oncurrententrychange' in window.navigation) {
    window.navigation.addEventListener('currententrychange', checkUrl);
  } else {
    setInterval(checkUrl, 700);
  }

  // Vidéo flottante (image dans l'image) : Nyx ne doit pas mettre cet onglet en veille
  document.addEventListener('enterpictureinpicture', () => send({ cmd: 'pip', on: true }), true);
  document.addEventListener('leavepictureinpicture', () => send({ cmd: 'pip', on: false }), true);

  // Plein écran (vidéo YouTube, Twitch…) : Nyx doit passer la fenêtre en plein écran,
  // sinon la vidéo ne remplit que la zone de la page.
  const onFullscreen = () => send({ cmd: 'fullscreen', on: !!(document.fullscreenElement || document.webkitFullscreenElement) });
  document.addEventListener('fullscreenchange', onFullscreen);
  document.addEventListener('webkitfullscreenchange', onFullscreen);

  // Un clic dans la page ferme la fenêtre déroulante des téléchargements si elle est ouverte
  window.addEventListener('mousedown', () => send({ cmd: 'downloads_close' }), true);

  // Boutons « précédent / suivant » de la souris
  window.addEventListener('mouseup', (e) => {
    if (e.button === 3) send({ cmd: 'back' });
    if (e.button === 4) send({ cmd: 'forward' });
  });
})();

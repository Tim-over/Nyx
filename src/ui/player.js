// Script du mini-lecteur flottant (fenêtre sans bordure).
// La page d'origine est rechargée dans la petite fenêtre, puis :
//  - tout est masqué sauf la vidéo principale, qui remplit la fenêtre ;
//  - des commandes apparaissent au survol : déplacer, revenir dans l'onglet, fermer,
//    lecture/pause, barre de progression, son ;
//  - les bords servent à redimensionner la fenêtre.
// `window.__NYX_START` (seconde de reprise) est défini par Rust juste avant ce script.
(() => {
  if (window.top !== window) return;
  const start = window.__NYX_START || 0;
  const send = (msg) => window.ipc && window.ipc.postMessage(JSON.stringify(msg));
  let video = null;
  let seeked = false;

  // ---------- 1. Ne garder que la vidéo ----------
  const pageCss = document.createElement('style');
  pageCss.textContent = `
    html, body { background: #000 !important; overflow: hidden !important; }
    body * { visibility: hidden !important; }
    /* Les ancêtres de la vidéo ne doivent pas « enfermer » sa position fixe */
    .nyx-anc { transform: none !important; filter: none !important; contain: none !important;
      will-change: auto !important; perspective: none !important; clip-path: none !important;
      backdrop-filter: none !important; }
    .nyx-hide { display: none !important; }
    video.nyx-mini { visibility: visible !important; position: fixed !important; inset: 0 !important;
      width: 100vw !important; height: 100vh !important; max-width: none !important; max-height: none !important;
      margin: 0 !important; transform: none !important; z-index: 2147483646 !important;
      object-fit: contain !important; background: #000 !important; }`;

  const mainVideo = () => {
    let best = null, area = 0;
    for (const v of document.querySelectorAll('video')) {
      const a = (v.videoWidth || v.clientWidth) * (v.videoHeight || v.clientHeight);
      if (v.readyState > 0 && a >= area) { best = v; area = a; }
    }
    return best;
  };

  // Retire de l'affichage tout ce qui n'est pas sur le chemin de la vidéo
  // (en-tête, commentaires, suggestions, superpositions du lecteur du site…).
  // Refait régulièrement car les sites ajoutent des éléments après coup.
  const hideOthers = () => {
    for (let e = video; e && e.parentElement && e !== document.body; e = e.parentElement) {
      for (const sib of e.parentElement.children) {
        if (sib !== e && sib !== host && !sib.classList.contains('nyx-hide') && !/^(SCRIPT|STYLE|LINK)$/.test(sib.tagName)) {
          sib.classList.add('nyx-hide');
        }
      }
    }
    // Éléments posés directement sous <html> (bannières, popups de cookies…)
    for (const sib of document.documentElement.children) {
      if (sib !== document.body && sib !== document.head && sib !== host) sib.classList.add('nyx-hide');
    }
  };

  const isolate = () => {
    if (!document.body) return;
    if (!pageCss.isConnected) (document.head || document.documentElement).appendChild(pageCss);
    if (!host.isConnected) document.documentElement.appendChild(host);
    const best = mainVideo();
    if (!best) return;
    if (best !== video) {
      document.querySelectorAll('.nyx-mini').forEach(v => v.classList.remove('nyx-mini'));
      document.querySelectorAll('.nyx-anc').forEach(e => e.classList.remove('nyx-anc'));
      document.querySelectorAll('.nyx-hide').forEach(e => e.classList.remove('nyx-hide'));
      video = best;
      video.classList.add('nyx-mini');
      for (let e = video.parentElement; e && e !== document.documentElement; e = e.parentElement) e.classList.add('nyx-anc');
      video.addEventListener('timeupdate', refresh);
      video.addEventListener('play', refresh);
      video.addEventListener('pause', refresh);
      video.addEventListener('volumechange', refresh);
    }
    video.controls = false;
    hideOthers();
    if (!seeked && video.readyState > 0) {
      seeked = true;
      if (start > 2 && Math.abs(video.currentTime - start) > 3) video.currentTime = start;
      video.play().catch(() => {});
    }
  };

  // ---------- 2. Commandes au survol (Shadow DOM : le CSS du site ne les touche pas) ----------
  // Tout est construit avec l'API DOM (pas d'innerHTML) : YouTube impose les
  // « Trusted Types », qui interdisent d'insérer du HTML sous forme de texte.
  const host = document.createElement('nyx-player-ui');
  const ui = host.attachShadow({ mode: 'closed' });

  // Petit utilitaire : el('div', { id: 'x', class: 'y' }, enfant1, enfant2…)
  const el = (tag, attrs = {}, ...children) => {
    const node = document.createElement(tag);
    for (const [k, v] of Object.entries(attrs)) node.setAttribute(k, v);
    node.append(...children);
    return node;
  };
  // Icône SVG à partir de tracés (attribut « d »)
  const NS = 'http://www.w3.org/2000/svg';
  const icon = (...paths) => {
    const svg = document.createElementNS(NS, 'svg');
    svg.setAttribute('viewBox', '0 0 24 24');
    for (const d of paths) {
      const p = document.createElementNS(NS, 'path');
      p.setAttribute('d', d);
      svg.appendChild(p);
    }
    return svg;
  };
  const ICON_PLAY = ['M7 4v16l13-8z'];
  const ICON_PAUSE = ['M6 4h4v16H6zM14 4h4v16h-4z'];
  const ICON_SOUND = ['M11 5 6 9H2v6h4l5 4z', 'M15.5 8.5a5 5 0 0 1 0 7'];
  const ICON_MUTED = ['M11 5 6 9H2v6h4l5 4z', 'm22 9-6 6M16 9l6 6'];
  const setIcon = (button, paths) => button.replaceChildren(icon(...paths));

  const style = document.createElement('style');
  style.textContent = `
    :host { all: initial; }
    #layer { position: fixed; inset: 0; z-index: 2147483647; font: 12px "Segoe UI", system-ui, sans-serif; color: #fff;
      opacity: 0; transition: opacity .18s; }
    #layer.show { opacity: 1; }
    #move { position: absolute; inset: 0; cursor: grab; }
    .bar { position: absolute; left: 0; right: 0; display: flex; align-items: center; gap: 6px; padding: 8px 10px; }
    #top { top: 0; background: linear-gradient(rgba(0,0,0,.65), transparent); justify-content: flex-end; pointer-events: none; }
    #bottom { bottom: 0; background: linear-gradient(transparent, rgba(0,0,0,.7)); }
    button { pointer-events: auto; border: 0; background: rgba(20,20,28,.7); color: #fff; width: 28px; height: 28px;
      border-radius: 50%; cursor: pointer; display: grid; place-items: center; padding: 0; }
    button:hover { background: rgba(255,255,255,.25); }
    svg { width: 15px; height: 15px; fill: none; stroke: currentColor; stroke-width: 2.2; stroke-linecap: round; stroke-linejoin: round; }
    #play { position: absolute; left: 50%; top: 50%; width: 52px; height: 52px; transform: translate(-50%, -50%); }
    #play svg { width: 22px; height: 22px; fill: currentColor; stroke: none; }
    #progress { flex: 1; height: 4px; accent-color: #fff; cursor: pointer; }
    #time { min-width: 78px; text-align: right; font-variant-numeric: tabular-nums; text-shadow: 0 1px 3px #000; }
    .edge { position: absolute; }
    .n, .s { left: 8px; right: 8px; height: 6px; cursor: ns-resize; }
    .e, .w { top: 8px; bottom: 8px; width: 6px; cursor: ew-resize; }
    .n { top: 0; } .s { bottom: 0; } .e { right: 0; } .w { left: 0; }
    .ne, .nw, .se, .sw { width: 12px; height: 12px; }
    .ne { top: 0; right: 0; cursor: nesw-resize; } .sw { bottom: 0; left: 0; cursor: nesw-resize; }
    .nw { top: 0; left: 0; cursor: nwse-resize; } .se { bottom: 0; right: 0; cursor: nwse-resize; }
  `;
  const backBtn = el('button', { id: 'back', title: "Revenir dans l'onglet" }, icon('M9 14 4 9l5-5', 'M4 9h11a5 5 0 0 1 0 10h-3'));
  const closeBtn = el('button', { id: 'close', title: 'Fermer (Échap)' }, icon('M18 6 6 18M6 6l12 12'));
  const playBtn = el('button', { id: 'play', title: 'Lecture / pause (Espace)' });
  const muteBtn = el('button', { id: 'mute', title: 'Couper le son' });
  const progress = el('input', { type: 'range', id: 'progress', min: '0', max: '1000', value: '0', 'aria-label': 'Position' });
  const time = el('span', { id: 'time' }, '0:00');
  const move = el('div', { id: 'move' });
  const edges = ['n', 's', 'e', 'w', 'ne', 'nw', 'se', 'sw'].map(d => el('div', { class: 'edge ' + d, 'data-edge': d }));
  const layer = el('div', { id: 'layer' },
    move,
    el('div', { class: 'bar', id: 'top' }, backBtn, closeBtn),
    playBtn,
    el('div', { class: 'bar', id: 'bottom' }, muteBtn, progress, time),
    ...edges);
  ui.append(style, layer);

  const $ = (sel) => ui.querySelector(sel);
  const fmt = (t) => {
    if (!isFinite(t)) return 'direct';
    t = Math.floor(t);
    const h = Math.floor(t / 3600), m = Math.floor(t / 60) % 60, s = String(t % 60).padStart(2, '0');
    return h ? `${h}:${String(m).padStart(2, '0')}:${s}` : `${m}:${s}`;
  };
  let dragging = false;

  // Met à jour les commandes selon l'état de la vidéo
  function refresh() {
    if (!video) return;
    setIcon(playBtn, video.paused ? ICON_PLAY : ICON_PAUSE);
    setIcon(muteBtn, video.muted || video.volume === 0 ? ICON_MUTED : ICON_SOUND);
    const live = !isFinite(video.duration);
    $('#progress').style.visibility = live ? 'hidden' : 'visible';
    if (!dragging && !live) $('#progress').value = video.duration ? (video.currentTime / video.duration) * 1000 : 0;
    $('#time').textContent = live ? 'En direct' : `${fmt(video.currentTime)} / ${fmt(video.duration)}`;
  }

  // Affichage des commandes : au mouvement de la souris, masquées après 2 s
  let hideTimer;
  const show = () => {
    $('#layer').classList.add('show');
    clearTimeout(hideTimer);
    hideTimer = setTimeout(() => $('#layer').classList.remove('show'), 2000);
  };
  document.addEventListener('mousemove', show, true);
  document.addEventListener('mouseleave', () => $('#layer').classList.remove('show'));

  // Déplacer la fenêtre en glissant la vidéo ; redimensionner par les bords
  $('#move').addEventListener('mousedown', (e) => { if (e.button === 0) send({ cmd: 'drag' }); });
  $('#move').addEventListener('dblclick', () => video && (video.paused ? video.play() : video.pause()));
  ui.querySelectorAll('[data-edge]').forEach(el =>
    el.addEventListener('mousedown', (e) => { if (e.button === 0) { e.stopPropagation(); send({ cmd: 'resize-' + el.dataset.edge }); } }));

  $('#play').onclick = () => video && (video.paused ? video.play() : video.pause());
  $('#mute').onclick = () => { if (video) video.muted = !video.muted; };
  $('#back').onclick = () => send({ cmd: 'popin' });
  $('#close').onclick = () => send({ cmd: 'close_player' });
  $('#progress').addEventListener('input', () => { dragging = true; });
  $('#progress').addEventListener('change', (e) => {
    dragging = false;
    if (video && isFinite(video.duration)) video.currentTime = (e.target.value / 1000) * video.duration;
  });

  // Raccourcis clavier
  window.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') send({ cmd: 'close_player' });
    if (!video) return;
    if (e.key === ' ' || e.key === 'k') { e.preventDefault(); video.paused ? video.play() : video.pause(); }
    else if (e.key === 'ArrowRight') { e.preventDefault(); video.currentTime += 5; }
    else if (e.key === 'ArrowLeft') { e.preventDefault(); video.currentTime -= 5; }
    else if (e.key === 'm') video.muted = !video.muted;
    e.stopPropagation();
  }, true);

  // Les sites chargent leur lecteur en différé : on vérifie régulièrement.
  setInterval(() => { isolate(); refresh(); }, 600);
  document.addEventListener('DOMContentLoaded', isolate);

  // Nyx récupère le moment de lecture pour reprendre dans l'onglet
  window.__nyxCurrentTime = () => (video ? video.currentTime : 0);
})();

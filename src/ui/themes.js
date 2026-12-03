// Thèmes intégrés, partagés par l'interface et la page d'accueil.
// Pour créer votre thème : copiez un bloc, changez l'id, le nom et les couleurs.
//   bg    : fond principal       bg2 : barres / panneaux    bg3 : survol
//   text  : texte                muted : texte secondaire   border : bordures
//   accent: couleur d'accent par défaut (modifiable dans les réglages)
const NYX_THEMES = [
  { id: 'nuit',    name: 'Nuit',        dark: true,  bg: '#12121a', bg2: '#1a1a25', bg3: '#242432', text: '#e8e8f0', muted: '#8a8aa0', border: '#2c2c3c', accent: '#ff2e63' },
  { id: 'oled',    name: 'Noir OLED',   dark: true,  bg: '#000000', bg2: '#0a0a0c', bg3: '#18181c', text: '#f2f2f2', muted: '#7d7d86', border: '#1f1f24', accent: '#ff3b3b' },
  { id: 'neon',    name: 'Néon',        dark: true,  bg: '#0d0620', bg2: '#160b31', bg3: '#241347', text: '#efe6ff', muted: '#9c8cc4', border: '#2f1a5c', accent: '#00f0ff' },
  { id: 'lave',    name: 'Lave',        dark: true,  bg: '#160c0a', bg2: '#211210', bg3: '#331b16', text: '#fbe9e4', muted: '#b08a80', border: '#3d211b', accent: '#ff6a00' },
  { id: 'ocean',   name: 'Océan',       dark: true,  bg: '#07131f', bg2: '#0c1d2e', bg3: '#132b42', text: '#e2f1ff', muted: '#7f9bb6', border: '#18324c', accent: '#2ea8ff' },
  { id: 'foret',   name: 'Forêt',       dark: true,  bg: '#0b1410', bg2: '#111e18', bg3: '#1a2c23', text: '#e4f5ea', muted: '#86a693', border: '#20362b', accent: '#2ee59d' },
  { id: 'sakura',  name: 'Sakura',      dark: true,  bg: '#1b1018', bg2: '#251621', bg3: '#36202f', text: '#ffeaf6', muted: '#bf93ad', border: '#43283a', accent: '#ff7ac6' },
  { id: 'synth',   name: 'Synthwave',   dark: true,  bg: '#1a0b2e', bg2: '#241040', bg3: '#341a58', text: '#fff0fb', muted: '#b28dc9', border: '#40206b', accent: '#ff2bd6' },
  { id: 'clair',   name: 'Clair',       dark: false, bg: '#eceef3', bg2: '#ffffff', bg3: '#e2e5ec', text: '#1b1b24', muted: '#6b6b80', border: '#d4d7e0', accent: '#4d7cff' },
  { id: 'sable',   name: 'Sable',       dark: false, bg: '#efe8dc', bg2: '#faf6ef', bg3: '#e6dccb', text: '#2b241b', muted: '#7d6f5c', border: '#dacdb8', accent: '#d9822b' },
];

// Applique un thème (couleurs CSS) ; `accent` remplace la couleur d'accent du thème.
function nyxApplyTheme(themeId, accent) {
  const t = NYX_THEMES.find(x => x.id === themeId) || NYX_THEMES[0];
  const root = document.documentElement.style;
  for (const k of ['bg', 'bg2', 'bg3', 'text', 'muted', 'border']) {
    root.setProperty('--' + (k === 'bg2' ? 'bg-2' : k === 'bg3' ? 'bg-3' : k), t[k]);
  }
  root.setProperty('--card', t.bg2);
  root.setProperty('--accent', accent || t.accent);
  document.documentElement.classList.toggle('light', !t.dark);
  // Listes déroulantes, cases à cocher et barres de défilement natives assorties au thème
  document.documentElement.style.colorScheme = t.dark ? 'dark' : 'light';
  return t;
}

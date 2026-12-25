// Exécuté dans la petite fenêtre d'une extension, avant ses scripts. Pour Chromium, nos onglets n'ont
// pas de fenêtre : `tabs.query` les ignore, alors que `tabs.get` les connaît. Les numéros se
// suivent, donc on retrouve l'onglet affiché en remontant depuis le nôtre : c'est le dernier utilisé.
(() => {
  const PORTEE = 2000;
  if (location.protocol !== "chrome-extension:") return;
  // Chromium ajoute `chrome.tabs` après nous. Un observateur passe avant le premier script.
  const observateur = new MutationObserver(() => {
    observateur.disconnect();
    if (globalThis.chrome?.tabs) completer(chrome.tabs);
  });
  observateur.observe(document, { childList: true, subtree: true });

  const completer = (tabs) => {
    const { query, get, getCurrent, create } = tabs;
    const trouver = async () => {
      const moi = await getCurrent.call(tabs);
      if (!moi) return [];
      const numeros = Array.from({ length: PORTEE }, (_, i) => moi.id - 1 - i);
      const lus = await Promise.all(numeros.map((n) => get.call(tabs, n).catch(() => null)));
      const nos = lus.filter((o) => o?.windowId === -1).sort((a, b) => b.lastAccessed - a.lastAccessed);
      return nos.map((o, i) => ({ ...o, active: i === 0, highlighted: i === 0, selected: i === 0, index: i }));
    };
    let onglets;
    const remplacer = (objet, nom, fonction) =>
      Object.defineProperty(objet, nom, {
        configurable: true,
        writable: true,
        value: (...args) => {
          const suite = typeof args.at(-1) === "function" ? args.pop() : null;
          const promesse = fonction(...args);
          if (!suite) return promesse;
          promesse.then(suite);
        },
      });
    remplacer(tabs, "query", async (filtre = {}) => {
      const { active, currentWindow, lastFocusedWindow, windowId, highlighted, ...reste } = filtre;
      if (Object.keys(reste).length) return query.call(tabs, filtre);
      const tous = await (onglets ??= trouver());
      const voulu = active ?? highlighted;
      return tous.filter((o) => voulu === undefined || o.active === voulu);
    });
    remplacer(tabs, "create", async ({ url } = {}) => {
      if (url) open(new URL(url, location.origin));
      return { id: -1, index: 0, windowId: -1, url };
    });
    const fenetre = async () => ({ id: -1, focused: true, type: "normal", state: "normal", incognito: false, alwaysOnTop: false });
    if (chrome.windows) for (const nom of ["getCurrent", "getLastFocused"]) remplacer(chrome.windows, nom, fenetre);
  };
})()

// Fond quadrillé qui s'allume autour de la souris. La couleur vient de la variable CSS --grille.
// Toute modification change l'empreinte : la console du navigateur donne la nouvelle, à mettre dans pages.rs.
function organicGrid(el, {CS = 36, RGB = '74,222,128'} = {}) {
  if (!matchMedia('(hover:hover)').matches || matchMedia('(prefers-reduced-motion:reduce)').matches) return () => {};
  const cv = el.querySelector('canvas'), cells = new Map();
  let cx, raf = 0, last = null;
  const size = () => {
    const r = el.getBoundingClientRect(), d = devicePixelRatio || 1;
    cv.width = Math.max(1, r.width * d); cv.height = Math.max(1, r.height * d);
    cx = cv.getContext('2d'); cx.setTransform(d, 0, 0, d, 0, 0);
  };
  const level = (o, now) => { const t = (now - o.t0) / o.life; return t < 0 || t >= 1 ? 0 : o.a * (1 - t) * (1 - t); };
  const lit = (col, row, a, delay = 0) => {
    const now = performance.now(), k = col + ',' + row, o = cells.get(k);
    if (o && level(o, now) >= a) return;
    cells.set(k, {col, row, a, t0: now + delay, life: 800 + Math.random() * 1000, ph: Math.random() * 6.28});
    if (!raf) raf = requestAnimationFrame(frame);
  };
  function frame() {
    raf = 0; if (!el.isConnected) { cells.clear(); return; }
    const d = devicePixelRatio || 1, now = performance.now();
    cx.clearRect(0, 0, cv.width / d, cv.height / d);
    cells.forEach((o, k) => {
      const t = (now - o.t0) / o.life; if (t < 0) return;
      if (t >= 1) { cells.delete(k); return; }
      const a = o.a * (1 - t) * (1 - t) * (0.82 + 0.18 * Math.sin(now / 85 + o.ph)), x = o.col * CS, y = o.row * CS;
      cx.fillStyle = `rgba(${RGB},${a * .17})`; cx.fillRect(x + 1, y + 1, CS - 2, CS - 2);
      cx.strokeStyle = `rgba(${RGB},${a * .4})`; cx.lineWidth = 1; cx.strokeRect(x + .5, y + .5, CS - 1, CS - 1);
    });
    if (cells.size) raf = requestAnimationFrame(frame);
  }
  const move = e => {
    const r = el.getBoundingClientRect(), x = e.clientX - r.left, y = e.clientY - r.top;
    if (y < 0 || y > r.height || x < 0 || x > r.width) { last = null; return; }
    const col = Math.floor(x / CS), row = Math.floor(y / CS);
    if (last && last.col === col && last.row === row) return;
    const dx = last ? col - last.col : 0, dy = last ? row - last.row : 0; last = {col, row};
    const sx = dx > 0 ? 1 : dx < 0 ? -1 : (Math.random() < .5 ? 1 : -1), sy = dy > 0 ? 1 : dy < 0 ? -1 : (Math.random() < .5 ? 1 : -1);
    lit(col, row, .5);
    const n = 2 + Math.floor(Math.random() * 4), mode = Math.random(), horiz = Math.random() < .5;
    for (let i = 1; i <= n; i++) {
      const a = .62 * (1 - (i - 1) / (n + 1)); let c = col - sx * i, rr = row - sy * i;
      if (mode < .28) { if (horiz) rr = row; else c = col; }
      lit(c, rr, a, i * 45);
      if (mode > .8) lit(col + sx * i, row + sy * i, a * .45, i * 30);
    }
    for (let j = 0; j < 3; j++) if (Math.random() < .6) lit(col + Math.round((Math.random() - .5) * 7), row + Math.round((Math.random() - .5) * 7), .16 + Math.random() * .22, Math.random() * 260);
  };
  size(); addEventListener('resize', size); document.addEventListener('mousemove', move);
  return () => { removeEventListener('resize', size); document.removeEventListener('mousemove', move); cancelAnimationFrame(raf); cells.clear(); };
}
const grille = document.querySelector('.grille');
organicGrid(grille, {RGB: getComputedStyle(grille).getPropertyValue('--grille')});

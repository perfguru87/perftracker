/* The guide: its contents, the buttons of the code, and the charts. All numbers in the charts are examples, not real results */
(function() {
  'use strict';
  const $ = (tag, attrs = {}, text = '') => { const e = document.createElement(tag); Object.entries(attrs).forEach(([k, v]) => e.setAttribute(k, v)); e.textContent = text; return e; };
  const esc = s => String(s).replace(/[&<>"]/g, c => ({'&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;'}[c]));
  const num = v => v === null || v === undefined ? '–' : v.toLocaleString('en-US', {maximumFractionDigits: 2});
  const text = document.getElementById('text');

  /* ===== The contents: the parts, their chapters, and the sections of the chapter that is open ===== */
  const toc = document.getElementById('toc'), box = toc.parentElement, narrow = window.matchMedia('(max-width: 900px)'), heads = [];
  text.querySelectorAll('section').forEach(part => {
    const chapters = $('div', {class: 'gd-part'});
    let list = null, main = null;
    toc.append($('b', {}, part.dataset.part), chapters);
    part.querySelectorAll('h2, h3').forEach(h => {
      const a = $('a', {href: `#${h.id}`}, h.textContent);
      if (h.tagName === 'H2') { list = $('div', {class: 'gd-sub', hidden: ''}); main = a; chapters.append(a, list); } else list.append(a);
      heads.push({h, a, main, list});
    });
    // One section is not a list: the menu shows only its chapter
    heads.filter(x => x.a !== x.main && x.list.children.length < 2).forEach(x => { x.a.remove(); x.a = x.main; });
  });
  let now = null;
  function follow() {
    const at = Math.min(150, window.innerHeight / 3), end = window.innerHeight + window.scrollY >= document.documentElement.scrollHeight - 2;
    const next = end && window.scrollY > 0 ? heads[heads.length - 1] : heads.filter(x => x.h.getBoundingClientRect().top <= at).pop() || heads[0];
    if (next === now) return;
    now = next;
    heads.forEach(x => { x.a.classList.toggle('on', x.a === now.main); if (x.a === now.a) x.a.setAttribute('aria-current', 'true'); else x.a.removeAttribute('aria-current'); x.list.hidden = x.list !== now.list; });
    if (narrow.matches) return;
    const r = now.a.getBoundingClientRect(), b = box.getBoundingClientRect();
    if (r.top < b.top + 40 || r.bottom > b.bottom - 40) box.scrollTop += r.top - b.top - b.height / 3;
  }
  const fold = () => { box.open = !narrow.matches; };
  narrow.addEventListener('change', fold);
  toc.addEventListener('click', ev => { if (narrow.matches && ev.target.closest('a')) box.open = false; });
  window.addEventListener('scroll', follow, {passive: true});

  /* ===== The code ===== */
  text.querySelectorAll('pre').forEach(pre => {
    const code = pre.textContent, lang = pre.dataset.lang, wrap = $('div', {class: 'code'});
    if (lang === 'python' || lang === 'toml') pre.innerHTML = code.replace(/("""[\s\S]*?"""|"[^"\n]*"|'[^'\n]*')|(#[^\n]*)|[&<>]/g, (m, s, c) => s ? `<q>${esc(s)}</q>` : c ? `<i>${esc(c)}</i>` : esc(m));
    pre.tabIndex = 0;
    pre.replaceWith(wrap); wrap.append(pre);
    if (lang === 'text') return;
    const button = $('button', {type: 'button'}, 'Copy');
    button.addEventListener('click', async () => {
      try { await navigator.clipboard.writeText(code); button.textContent = 'Copied'; } catch (e) {     // it works only with https or on localhost
        const r = document.createRange(); r.selectNodeContents(pre); const s = window.getSelection(); s.removeAllRanges(); s.addRange(r); button.textContent = document.execCommand('copy') ? 'Copied' : 'Press Ctrl+C';
      }
      setTimeout(() => { button.textContent = 'Copy'; }, 2000);
    });
    wrap.append(button);
  });

  /* ===== The charts ===== */
  // Their data is tutorial/charts.json. 'make tutorial' draws the same charts as the pictures of tutorial/README.md
  const COLORS = {blue: 'var(--c3)', green: 'var(--c2)', orange: 'var(--c1)', grey: 'var(--bs)'};
  const CHARTS = JSON.parse(document.getElementById('chart-data').textContent);
  Object.values(CHARTS).forEach(c => c.series.forEach(s => { s.color = COLORS[s.color]; }));

  function ticks(top) {
    const raw = top / 4, pow = 10 ** Math.floor(Math.log10(raw)), step = [1, 2, 2.5, 5, 10].map(s => s * pow).find(s => s >= raw * .999), ret = [];
    for (let v = 0; v <= top * 1.0001 + step * .999; v += step) ret.push(+v.toPrecision(6));
    return ret;
  }
  const short = v => v >= 1e6 ? `${+(v / 1e6).toFixed(1)}M` : v >= 10000 ? `${+(v / 1e3).toFixed(1)}K` : num(v);
  const tip = document.getElementById('gtip');

  function draw(figure, c) {
    const svg = figure.querySelector('svg:not(.k1)'), w = Math.max(200, svg.parentElement.clientWidth - 28), h = c.h || 220, n = c.x.length;
    const ys = ticks(c.top || Math.max(...c.series.flatMap(s => s.data))), top = ys[ys.length - 1];
    const L = Math.max(...ys.map(y => short(y).length)) * 7 + 10, T = c.marks || c.spans ? 24 : 8, B = 36, R = c.keys ? 26 : 10, iw = w - L - R, ih = h - T - B;
    const px = i => L + (c.bars ? (i + .5) * iw / n : i * iw / (n - 1)), py = v => T + ih - v / top * ih;
    let o = '';
    ys.forEach(y => { o += `<line x1="${L}" x2="${L + iw}" y1="${py(y)}" y2="${py(y)}" stroke="var(--ln)"/><text x="${L - 6}" y="${py(y) + 4}" text-anchor="end">${short(y)}</text>`; });
    const every = Math.ceil(n * 42 / iw), first = (n - 1) % every;
    c.x.forEach((x, i) => { if (i % every === first) o += `<text x="${px(i)}" y="${T + ih + 16}" text-anchor="middle">${short(x)}</text>`; });
    o += `<text x="${L + iw}" y="${T + ih + 32}" text-anchor="end">${esc(c.xname)}</text>`;
    if (c.spans) c.spans.forEach(s => {
      o += `<rect x="${px(s.from)}" y="${T}" width="${px(s.to) - px(s.from) - 2}" height="${ih}" fill="${s.bad ? 'var(--wo)' : 'var(--mu)'}" opacity="${s.bad ? .13 : .07}"/><text class="say" x="${(px(s.from) + px(s.to)) / 2}" y="${T - 8}" text-anchor="middle" style="font-size:${w < 480 ? 10 : 12}px">${esc(s.text)}</text>`;
    });
    if (c.zone) {
      const z = c.zone, half = iw / (n - 1) / 2, up = z.step ? c.x.flatMap((_, i) => [[Math.max(L, px(i) - half), py(z.hi[i])], [Math.min(L + iw, px(i) + half), py(z.hi[i])]]) : c.x.map((_, i) => [px(i), py(z.hi[i])]);
      const p = up.map(q => q.join()).join(' ');
      o += `<polygon points="${L},${py(0)} ${p} ${L + iw},${py(0)}" fill="var(--be)" opacity=".13"/><polyline points="${p}" fill="none" stroke="var(--be)" stroke-width="1" stroke-dasharray="4 3"/>`;
    }
    const isOut = (s, i) => c.zone && s === c.series[0] && s.data[i] > c.zone.hi[i];
    c.series.forEach(s => {
      if (c.bars) return s.data.forEach((v, i) => { const y = py(v), bw = iw / n - 2, r = Math.min(4, bw / 2, T + ih - y); o += `<path d="M${px(i) - bw / 2} ${T + ih}V${y + r}q0 ${-r} ${r} ${-r}h${bw - 2 * r}q${r} 0 ${r} ${r}V${T + ih}z" fill="${s.color}"/>`; });
      o += `<polyline points="${s.data.map((v, i) => `${px(i)},${py(v)}`).join(' ')}" fill="none" stroke="${s.color}" stroke-width="2" stroke-linejoin="round" ${s.dash ? 'stroke-dasharray="6 4"' : ''}/>`;
      if (!s.dash) s.data.forEach((v, i) => { const bad = isOut(s, i); o += `<circle cx="${px(i)}" cy="${py(v)}" r="${bad ? 5 : 3.5}" fill="${bad && !c.calm ? 'var(--wo)' : s.color}" stroke="var(--pn)" stroke-width="1.5"/>${bad ? `<circle cx="${px(i)}" cy="${py(v)}" r="8" fill="none" stroke="${c.calm ? 'var(--no)' : 'var(--wo)'}" stroke-width="1.5"/>` : ''}`; });
    });
    (c.marks || []).forEach(m => { const x = c.bars ? px(m.at) + iw / n / 2 - 1 : px(m.at); o += `<line x1="${x}" x2="${x}" y1="${T - 4}" y2="${T + ih}" stroke="var(--ink)" stroke-dasharray="3 3"/><text class="say" x="${x}" y="${T - 9}" text-anchor="middle">${esc(m.text)}</text>`; });
    if (c.keys) [[2, L + 14, py(ys[ys.length - 2]) + 14], [3, L + 14, T + ih - 14], [4, px(4), py(8)], [5, px(10) - 22, py(29)]].forEach(([k, x, y]) => { o += `<circle cx="${x}" cy="${y}" r="10" fill="var(--ink)"/><text x="${x}" y="${y + 4}" text-anchor="middle" style="fill:#fff;font-weight:600">${k}</text>`; });
    o += `<line class="cross" y1="${T}" y2="${T + ih}" stroke="var(--mu)" visibility="hidden"/>`;
    svg.setAttribute('viewBox', `0 0 ${w} ${h}`); svg.setAttribute('height', h); svg.innerHTML = o;

    const cross = svg.querySelector('.cross');
    svg.onpointermove = ev => {
      const r = svg.getBoundingClientRect(), at = (ev.clientX - r.left) * w / r.width, i = Math.max(0, Math.min(n - 1, c.bars ? Math.floor((at - L) / iw * n) : Math.round((at - L) / iw * (n - 1))));
      if (!c.bars) { cross.setAttribute('x1', px(i)); cross.setAttribute('x2', px(i)); cross.setAttribute('visibility', 'visible'); }
      const rows = c.series.map(s => `${esc(s.name)}: <b>${num(s.data[i])}</b>${c.bars ? '' : ` ${esc(c.unit)}`}`);
      if (c.diff) { const d = (c.series[1].data[i] / c.series[0].data[i] - 1) * 100; rows.push(`Difference: <b>${d > 0 ? '+' : ''}${d.toFixed(0)}%</b>`); }
      if (c.zone) rows.push(`Expected: at most ${num(c.zone.hi[i])}`);
      tip.innerHTML = `${num(c.x[i])} ${esc(c.xname)}<br>${rows.join('<br>')}`; tip.hidden = false;
      tip.style.left = `${Math.min(ev.clientX + 14, window.innerWidth - tip.offsetWidth - 8)}px`; tip.style.top = `${Math.max(8, ev.clientY - tip.offsetHeight - 12)}px`;
    };
    svg.onpointerleave = () => { tip.hidden = true; cross.setAttribute('visibility', 'hidden'); };
  }

  const figures = [...text.querySelectorAll('figure[data-chart]')].map(figure => {
    const c = CHARTS[figure.dataset.chart], key = c.keys ? '<span class="keys" aria-hidden="true"></span>' : '';
    const legend = [...(c.series.length > 1 ? c.series.map(s => `<span style="--k:${s.color}">${esc(s.name)}</span>`) : []), ...(c.zone ? ['<span class="z" style="--k:var(--be)">Expected zone</span>'] : [])];
    figure.innerHTML = `<div class="ch-h"><b>${esc(c.title)}</b><small>Example</small>${key}${c.bars || c.spans ? '' : c.less ? '<span class="down" role="img" aria-label="Lower is better">↓</span>' : '<span class="up" role="img" aria-label="Higher is better">↑</span>'}</div>
      <div class="ch-u">${esc(c.unit)}</div>${legend.length ? `<div class="ch-l">${legend.join('')}</div>` : ''}<svg role="img" aria-label="${esc(`${c.title}. ${c.say}`)}"></svg><figcaption>${esc(c.say)}</figcaption>
      <details><summary>Show the numbers</summary><table><tr><th>${esc(c.xname)}</th>${c.series.map(s => `<th>${esc(s.name)}</th>`).join('')}</tr>${c.x.map((x, i) => `<tr><td>${num(x)}</td>${c.series.map(s => `<td>${num(s.data[i])}</td>`).join('')}</tr>`).join('')}</table></details>`;
    if (c.keys) figure.querySelector('.keys').outerHTML = '<svg class="k1" viewBox="0 0 20 20" aria-hidden="true"><circle cx="10" cy="10" r="10" fill="var(--ink)"/><text x="10" y="14" text-anchor="middle" style="fill:#fff;font-weight:600">1</text></svg>';
    return [figure, c];
  });
  const redraw = () => figures.forEach(([f, c]) => { const w = f.clientWidth; if (w && c.w !== w) { c.w = w; draw(f, c); } });
  const jump = () => { const h = location.hash.length > 1 && document.getElementById(decodeURIComponent(location.hash.slice(1))); if (h) h.scrollIntoView(); };
  fold(); redraw(); jump(); follow();        // the page has its height only after the charts are drawn
  window.addEventListener('resize', () => { redraw(); follow(); });
})();

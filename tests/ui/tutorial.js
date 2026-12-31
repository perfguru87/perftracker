// Makes the parts of tutorial/ that are not written by hand: the pictures of the charts, and in README.md the contents and what is
// next to each chart. The charts are drawn by static/js/pt_guide.js, as on the site. 'make tutorial' runs it
import {readFileSync, writeFileSync} from 'node:fs';
import {fileURLToPath} from 'node:url';
import {JSDOM, VirtualConsole} from 'jsdom';

const file = path => new URL(`../../${path}`, import.meta.url);
export const read = path => readFileSync(file(path), 'utf8');
const esc = s => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
const FONT = 'system-ui, -apple-system, &quot;Segoe UI&quot;, sans-serif';

/* ===== README.md as the page that pt_guide.js expects. The server makes the real one, see guide.rs ===== */
const ID = /^<!-- id: ([\w-]+) -->$/, HEADING = /^(#{1,3}) (.*)$/;
const plain = md => md.replace(/[*`]/g, '');
/** The address of a heading on GitHub, it is made from its title. guide.rs has the same */
export function slugs() {
  const seen = {};
  return title => {
    const slug = title.toLowerCase().replace(/[^\p{L}\p{N}_ -]/gu, '').replace(/ /g, '-'), n = seen[slug] = (seen[slug] ?? -1) + 1;
    return n ? `${slug}-${n}` : slug;
  };
}
export function sections(md) {
  const parts = [], slug = slugs();
  let code = false, id = null;
  for (const line of md.split('\n')) {
    if (line.startsWith('```')) code = !code;
    const part = !code && /^<!-- part: (.*) -->$/.exec(line), head = !code && HEADING.exec(line);
    if (part) parts.push({name: part[1], heads: []});
    if (head) {
      const link = slug(head[2]);
      if (head[1] !== '#') parts.at(-1).heads.push({level: head[1].length, id, link, text: head[2]});
    }
    id = ID.exec(line)?.[1];
  }
  return parts;
}
export const CHARTS = /<!-- charts( two| three)?: ([\w -]+) -->\n[\s\S]*?<!-- \/charts -->/g;
export const groups = md => [...md.matchAll(CHARTS)].map(m => ({size: (m[1] || '').trim(), names: m[2].split(' ')}));

/** Runs pt_guide.js. `width` is how wide each chart is: there is no layout in jsdom */
export function open(md, width = {}) {
  const heads = sections(md).map(p => `<section data-part="${esc(p.name)}">${p.heads.map(h => `<h${h.level} id="${h.id}">${esc(plain(h.text))}</h${h.level}>`).join('')}</section>`).join('');
  const figures = groups(md).flatMap(g => g.names).map(name => `<figure data-chart="${name}"></figure>`).join('');
  const code = [...md.matchAll(/^```(\w+).*\n([\s\S]*?)\n```$/gm)].map(m => `<pre data-lang="${m[1]}">${esc(m[2])}</pre>`).join('');
  const html = `<details><nav id="toc"></nav></details><main id="text">${heads}${figures}${code}</main><div id="gtip" hidden></div><script type="application/json" id="chart-data">${read('tutorial/charts.json')}</script>`;
  const errors = [], virtualConsole = new VirtualConsole().on('jsdomError', e => errors.push(e));
  const {window} = new JSDOM(html, {runScripts: 'outside-only', url: 'http://pt/1/guide/', virtualConsole});
  window.matchMedia = () => ({matches: false, addEventListener() {}});
  Object.defineProperty(window.Element.prototype, 'clientWidth', {get() { return width[this.dataset.chart] || 0; }});
  window.eval(read('static/js/pt_guide.js'));
  return {doc: window.document, window, errors, all: s => [...window.document.querySelectorAll(s)]};
}

/* ===== The pictures ===== */
const colors = Object.fromEntries([...read('static/css/pt_new.css').matchAll(/(--[\w-]+): (#\w+);/g)].map(m => [m[1], m[2]]));
const color = s => s.replace(/var\((--[\w-]+)\)/g, (_, name) => { if (!colors[name]) throw new Error(`No color ${name}`); return colors[name]; });
/** The card of a chart has its own background, so it is readable in the light and in the dark theme of GitHub */
const card = (w, h, label, body) => color(`<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}" role="img" aria-label="${esc(label)}">
<style>text {font: 12px ${FONT}; fill: var(--mu)} .say {fill: var(--ink); font-weight: 600} .t {font-size: 14px; font-weight: 700; fill: var(--ink)}</style>
<rect x=".5" y=".5" width="${w - 1}" height="${h - 1}" rx="8" fill="var(--pn)" stroke="var(--ln)"/>
${body}
</svg>
`).replace(/&quot;Segoe UI&quot;/, "'Segoe UI'");
const long = (s, size = 12.5) => s.length * size * .56;         // about how wide a text is

function picture(figure, w) {
  const text = s => figure.querySelector(s)?.textContent, svg = figure.querySelector('svg:not(.k1)'), title = text('.ch-h b');
  const up = figure.querySelector('.up'), down = figure.querySelector('.down'), one = figure.querySelector('.k1');
  svg.querySelector('.cross').remove();
  let right = w - 14, o = `<text class="t" x="14" y="24">${esc(title)}</text>`;
  if (up || down) { o += `<text x="${right}" y="24" text-anchor="end" style="font-size:14px;font-weight:700;fill:${up ? 'var(--be)' : '#7a2fa0'}">${up ? '↑' : '↓'}</text>`; right -= 18; }
  if (one) { o += `<circle cx="${right - 10}" cy="19" r="10" fill="var(--ink)"/><text x="${right - 10}" y="23" text-anchor="middle" style="fill:#fff;font-weight:600">1</text>`; right -= 28; }
  o += `<text x="${right}" y="24" text-anchor="end">Example</text><text x="14" y="42" style="font-size:12.5px">${esc(text('.ch-u'))}</text>`;
  if (14 + long(title, 14) > right - 50) throw new Error(`The title of the chart is too long: ${title}`);
  let y = 50, x = 14;
  for (const item of figure.querySelectorAll('.ch-l span')) {
    const zone = item.classList.contains('z'), key = item.style.getPropertyValue('--k');
    o += `<rect x="${x}" y="${zone ? 52 : 55}" width="14" height="${zone ? 10 : 3}" rx="2" fill="${key}"${zone ? ' opacity=".3"' : ''}/><text x="${x + 20}" y="61" style="font-size:12.5px;fill:var(--ink)">${esc(item.textContent)}</text>`;
    x += 34 + long(item.textContent); y = 70;
  }
  if (x > w) throw new Error(`The legend of the chart is too long: ${title}`);
  const h = +svg.getAttribute('height');
  return card(w, y + h + 12, svg.getAttribute('aria-label'), `${o}\n<svg x="14" y="${y}" width="${w - 28}" height="${h}" viewBox="${svg.getAttribute('viewBox')}" overflow="visible">${svg.innerHTML}</svg>`);
}

/** The rounds of the fillers and probes: on the site they are the HTML in README.md, here they are a picture of it */
function rounds(md) {
  const box = new JSDOM(/<div class="rounds"[\s\S]*?\n<\/div>/.exec(md)[0]).window.document.querySelector('.rounds'), w = 760, cw = (w - 24) / 3;
  const o = [...box.children].map((round, i) => {
    const x = i * (cw + 12), volume = round.querySelector('i'), items = [...round.querySelectorAll('span')], y = 40 + items.length * 34;
    const part = parseFloat(volume.style.getPropertyValue('--w')) / 100, bw = cw - 24;
    return `<rect x="${x + .5}" y=".5" width="${cw - 1}" height="${y + 43}" rx="8" fill="var(--pn)" stroke="var(--ln)"/><text class="say" x="${x + 12}" y="25" style="font-size:13.5px">${esc(round.querySelector('b').textContent)}</text>`
      + items.map((s, k) => `<rect x="${x + 12}" y="${36 + k * 34}" width="${bw}" height="28" rx="4" fill="${s.className === 'f' ? 'var(--c3)' : 'var(--c2)'}" opacity=".14"/><text x="${x + 20}" y="${54 + k * 34}" style="font-size:13px;fill:var(--ink)">${esc(s.textContent)}</text>`).join('')
      + `<rect x="${x + 12}" y="${y + 4}" width="${bw}" height="6" fill="var(--ln)"/><rect x="${x + 12}" y="${y + 4}" width="${bw * part}" height="6" fill="var(--bs)"/><text x="${x + 12}" y="${y + 28}" style="font-size:13px">${esc(volume.textContent)}</text>`;
  }), h = 40 + box.children[0].querySelectorAll('span').length * 34 + 44;
  return card(w, h, box.getAttribute('aria-label'), o.join('\n')).replace(/<rect x="\.5" y="\.5" width="759"[^>]*>\n/, '');
}

/* ===== README.md ===== */
const safe = s => { if (/[*_<>|`[\]]/.test(s)) throw new Error(`Not a plain text: ${s}`); return s; };
function chart(name, figure) {
  const text = s => figure.querySelector(s).textContent, rows = [...figure.querySelectorAll('details tr')].map(r => `| ${[...r.children].map(c => safe(c.textContent)).join(' | ')} |`);
  rows.splice(1, 0, rows[0].replace(/[^|]+/g, '---'));
  return `![${safe(text('.ch-h b'))}](charts/${name}.svg)\n\n${safe(text('figcaption'))}\n\n<details><summary>Show the numbers</summary>\n\n${rows.join('\n')}\n\n</details>`;
}
function contents(md) {
  return sections(md).map(p => {
    const lines = [];
    for (const h of p.heads) {
      const link = `[${h.text}](#${h.link})`;
      if (h.level === 2) lines.push([link]); else lines.at(-1).push(link);
    }
    return `**${p.name}**\n\n${lines.map(([main, ...rest]) => `- ${main}${rest.length ? `<br>\n  ${rest.join(' · ')}` : ''}`).join('\n')}`;
  }).join('\n\n');
}

/** What has to be in each file of tutorial/ */
export function build() {
  const old = read('tutorial/README.md'), all = groups(old), size = {'': 760, two: 420, three: 300}, width = {}, files = {};
  all.forEach(g => g.names.forEach(name => { width[name] = size[g.size]; }));
  const page = open(old, width), figure = Object.fromEntries(page.all('figure').map(f => [f.dataset.chart, f]));
  if (page.errors.length) throw page.errors[0];
  for (const [name, f] of Object.entries(figure)) files[`tutorial/charts/${name}.svg`] = picture(f, width[name]);
  files['tutorial/charts/rounds.svg'] = rounds(old);
  const row = (names, per) => `<tr>\n${names.map(n => `<td width="${Math.floor(100 / per)}%" valign="top">\n\n${chart(n, figure[n])}\n\n</td>`).join('\n')}\n</tr>`;
  files['tutorial/README.md'] = old.replace(CHARTS, (_, kind = '', list) => {
    const names = list.split(' '), per = {'': 1, ' two': 2, ' three': 3}[kind], rows = [];
    for (let i = 0; i < names.length; i += per) rows.push(names.slice(i, i + per));
    return `<!-- charts${kind}: ${list} -->\n${per === 1 ? names.map(n => chart(n, figure[n])).join('\n\n') : `<table>\n${rows.map(r => row(r, per)).join('\n')}\n</table>`}\n<!-- /charts -->`;
  }).replace(/<!-- contents -->[\s\S]*?<!-- \/contents -->/, () => `<!-- contents -->\n${contents(old)}\n<!-- /contents -->`);
  return files;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  for (const [path, text] of Object.entries(build())) writeFileSync(file(path), text);
}

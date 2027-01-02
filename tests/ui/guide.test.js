// The guide: its text without the server, its script, and the files that are made from them
import test from 'node:test';
import assert from 'node:assert/strict';
import {JSDOM} from 'jsdom';
import {build, groups, open as start, read, sections, slugs} from './tutorial.js';

const README = read('tutorial/README.md'), open = () => start(README);

test('the pictures, the contents and the numbers of tutorial/ are up to date', () => {
  for (const [path, text] of Object.entries(build())) assert.ok(read(path) === text, `${path} is old, run 'make tutorial'`);
});

test('README.md has every chart once, and each picture is a correct SVG without anything from the site', () => {
  const names = groups(README).flatMap(g => g.names), {window} = new JSDOM();
  assert.deepEqual([...names].sort(), Object.keys(JSON.parse(read('tutorial/charts.json'))).sort());
  for (const name of [...names, 'rounds']) {
    const text = read(`tutorial/charts/${name}.svg`), svg = new window.DOMParser().parseFromString(text, 'image/svg+xml');
    assert.equal(svg.documentElement.tagName, 'svg', name);
    assert.ok(!svg.querySelector('parsererror') && !/var\(|NaN|undefined/.test(text), name);
    assert.ok(README.includes(`](charts/${name}.svg)`), name);
  }
});

test('the links in README.md lead to the titles of the chapters: some viewers of Markdown know no other ids', () => {
  const heads = sections(README).flatMap(p => p.heads), text = README.replace(/^<!--[\s\S]*?-->/, '');
  const links = new Set([...text.matchAll(/\]\(#([^)]*)\)/g)].map(m => m[1]));
  assert.ok(heads.every(h => h.id && links.has(h.link)));
  assert.equal(links.size, heads.length);
  assert.ok(!/<a (id|name)=/.test(text));
});

test('README.md, docs/ and the guide link to chapters that exist', () => {
  const files = ['README.md', 'docs/suite-api.md', 'tutorial/README.md'], text = Object.fromEntries(files.map(f => [f, read(f).replace(/^```[\s\S]*?^```$/gm, '')])), known = {};
  for (const f of files) { const slug = slugs(); known[f] = [...text[f].matchAll(/^#{1,6} (.*)$/gm)].map(m => slug(m[1].replace(/\]\([^)]*\)/g, ']'))); }
  const links = files.flatMap(f => [...text[f].replace(/^<!--[\s\S]*?-->/, '').matchAll(/\]\(([\w./-]*)#([^)]*)\)/g)].map(m => [f, m[1] ? new URL(m[1], `http://x/${f}`).pathname.slice(1) : f, m[2]])).filter(([, to]) => files.includes(to));
  assert.ok(links.length > 100);
  assert.deepEqual(links.filter(([, to, chapter]) => !known[to].includes(chapter)), []);
});

test('the contents have the headings, and every link leads somewhere', () => {
  const p = open(), heads = p.all('#text h2, #text h3'), ids = p.all('[id]').map(e => e.id);
  assert.deepEqual(p.errors, []);
  assert.ok(heads.length > 30);
  // The menu has all of them, but not the only section of a chapter
  const alone = heads.filter((h, i) => h.tagName === 'H3' && heads[i - 1].tagName === 'H2' && (heads[i + 1] || {}).tagName !== 'H3');
  assert.ok(alone.length); assert.ok(p.all('#toc .gd-sub').every(d => d.children.length !== 1));
  assert.deepEqual(p.all('#toc a').map(a => a.getAttribute('href')), heads.filter(h => !alone.includes(h)).map(h => `#${h.id}`));
  assert.equal(new Set(ids).size, ids.length);
  for (const a of p.all('a[href^="#"]')) assert.ok(ids.includes(a.getAttribute('href').slice(1)), a.outerHTML);
  for (const word of ['Fillers and probes', 'Profiles', 'Expectations', 'Verdicts', 'REST API', 'MCP, for AI assistants']) assert.ok(p.all('#toc .gd-part > a').some(a => a.textContent === word), word);
});

test('every chart is drawn, says that it is an example, and has its numbers in a table', () => {
  const p = open(), figures = p.all('figure[data-chart]');
  assert.ok(figures.length > 15);
  for (const f of figures) {
    assert.ok(f.querySelector('svg[aria-label]'), f.dataset.chart);
    assert.equal(f.querySelector('.ch-h small').textContent, 'Example');
    assert.ok(f.querySelector('figcaption').textContent && f.querySelectorAll('details tr').length > 3);
    assert.ok(!/NaN|undefined/.test(f.innerHTML), f.dataset.chart);
  }
});

test('the colors of the code do not change its text, and it can be copied', async () => {
  const p = open(), pre = p.all('pre').find(e => e.textContent.includes('class AddOrders'));
  assert.ok(pre.textContent.includes('"INSERT INTO orders VALUES (?, ?)"') && pre.querySelector('q') && pre.querySelector('i'));
  let copied; Object.defineProperty(p.window.navigator, 'clipboard', {value: {writeText: async s => { copied = s; }}});
  const button = pre.parentElement.querySelector('button'); button.click();
  await new Promise(r => setTimeout(r)); assert.equal(copied, pre.textContent); assert.equal(button.textContent, 'Copied');
});

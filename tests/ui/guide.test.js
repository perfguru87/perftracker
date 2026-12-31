// The guide: its text without the server, its script, and the files that are made from them
import test from 'node:test';
import assert from 'node:assert/strict';
import {JSDOM} from 'jsdom';
import {build, groups, open as start, read, sections} from './tutorial.js';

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

test('the links from the main README.md to the chapters of the guide are correct', () => {
  const links = [...read('README.md').matchAll(/\]\(tutorial\/README\.md#([^)]*)\)/g)].map(m => m[1]), known = sections(README).flatMap(p => p.heads.map(h => h.link));
  assert.ok(links.length > 20);
  assert.deepEqual(links.filter(link => !known.includes(link)), []);
});

test('the contents have every heading, and every link leads somewhere', () => {
  const p = open(), heads = p.all('#text h2, #text h3'), ids = p.all('[id]').map(e => e.id);
  assert.deepEqual(p.errors, []);
  assert.ok(heads.length > 30);
  assert.deepEqual(p.all('#toc a').map(a => a.getAttribute('href')), heads.map(h => `#${h.id}`));
  assert.equal(new Set(ids).size, ids.length);
  for (const a of p.all('a[href^="#"]')) assert.ok(ids.includes(a.getAttribute('href').slice(1)), a.outerHTML);
  for (const word of ['Fillers and probes', 'Profiles', 'Expectations', 'Verdicts', 'REST API', 'MCP, for AI assistants']) assert.ok(p.all('#toc > a').some(a => a.textContent === word), word);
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

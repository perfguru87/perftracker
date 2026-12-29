// The guide: its template without the server, and its script
import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {JSDOM, VirtualConsole} from 'jsdom';

const read = path => readFileSync(new URL(`../../${path}`, import.meta.url), 'utf8');

function open() {
  const html = read('crates/perftracker-gear/templates/guide.html').replace(/\{%[\s\S]*?%\}|\{\{[\s\S]*?\}\}/g, '').replace(/<script[^>]*>\s*<\/script>/g, '');
  const errors = [], virtualConsole = new VirtualConsole().on('jsdomError', e => errors.push(e));
  const {window} = new JSDOM(html, {runScripts: 'outside-only', url: 'http://pt/1/guide/', virtualConsole});
  window.matchMedia = () => ({matches: false, addEventListener() {}});
  window.eval(read('static/js/pt_guide.js'));
  return {doc: window.document, window, errors, all: s => [...window.document.querySelectorAll(s)]};
}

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

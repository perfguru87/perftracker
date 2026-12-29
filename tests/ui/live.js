// The popups of the real pages of a server that runs, from the end of a job to a click. The test notifications::the_popups_of_real_pages
// starts the server and this: node live.js http://localhost:8000 <id of the project> (it adds jobs, so never use a server that somebody needs)
import assert from 'node:assert/strict';
import {randomUUID} from 'node:crypto';
import {JSDOM} from 'jsdom';

const [BASE, PROJECT] = process.argv.slice(2), wait = ms => new Promise(r => setTimeout(r, ms));
async function until(what, f) {
  for (const end = Date.now() + 20000; Date.now() < end; await wait(20)) if (await f()) return;
  assert.fail(`no ${what}`);
}
async function get(path) {
  const r = await fetch(BASE + path);
  assert.equal(r.status, 200, path);
  return r.text();
}
async function post(path, data) {
  const r = await fetch(`${BASE}/api/v1.0/${PROJECT}/job/${path}`, {method: 'POST', headers: {'Content-Type': 'application/json'}, body: JSON.stringify(data)});
  assert.equal(r.status, 200, `${path}: ${await r.text()}`);
}
// All that a test suite sends
async function job(title, status = 'COMPLETED') {
  const id = randomUUID(), now = Date.now(), at = min => new Date(now - min * 60000).toISOString(), beat = {session: randomUUID(), title, suite_name: 'disk', begin: at(62)};
  await post(`${id}/heartbeat`, beat);
  await post('', {uuid: id, project_name: 'Test project', job_title: title, suite_name: 'disk', begin: at(62), end: at(0),
    tests: [{tag: 'a', group: 'disk', scores: [1]}, {tag: 'b', group: 'disk', scores: [1], errors: ['x']}]});
  await post(`${id}/heartbeat`, {...beat, status});
}

// The tabs of a browser have one storage, jsdom has one for each window
class Browser {
  constructor() { this.data = new Map(); this.tabs = new Set(); }
  async open(path) {
    const {window} = new JSDOM(await get(path), {url: BASE + path, runScripts: 'outside-only'}), d = window.document, tab = {window, d, streams: 0, hidden: false};
    const script = d.querySelector('script[src*="pt_notify"]');
    assert.ok(script, `${path} has no popups`);
    Object.defineProperty(d, 'currentScript', {value: script});
    Object.defineProperty(d, 'hidden', {get: () => tab.hidden});
    Object.defineProperty(window, 'localStorage', {value: {
      getItem: key => this.data.get(key) ?? null,
      setItem: (key, value) => {
        this.data.set(key, value);
        for (const other of this.tabs) if (other !== tab) other.window.dispatchEvent(new other.window.StorageEvent('storage', {key}));
      },
    }});
    Object.assign(window, {TextDecoder, AbortController, fetch: async (url, init) => {
      const r = await fetch(new URL(url, BASE), init);
      if (r.ok && url.includes('/events:sse')) tab.streams++;
      return r;
    }});
    this.tabs.add(tab);
    tab.titles = () => [...d.querySelectorAll('.ptj-off b')].map(e => e.textContent.replace(/^#\d+ /, ''));
    tab.has = async (...titles) => { await until(`${titles} in ${path}`, () => titles.every(i => tab.titles().includes(i))); assert.deepEqual(tab.titles(), titles); };
    tab.close = () => { this.tabs.delete(tab); window.dispatchEvent(new window.Event('pagehide')); window.close(); };
    window.eval(await get(script.getAttribute('src')));
    return tab;
  }
}

const browser = new Browser();
let first = await browser.open('/0/home/');
await until('connection', () => first.streams);
await job('Before <b>all</b>');
await first.has('Before <b>all</b>');
const popup = first.d.querySelector('.ptj-job');
assert.match(popup.querySelector('span').textContent, /^✓ Completed · disk · 2 tests · 1\u00a0h\u00a02\u00a0min$/);
assert.match(popup.textContent, /1 test with errors/);
await get(popup.querySelector('a').getAttribute('href'));

// Two windows: each popup is in both, once, and a click in one of them is enough
const second = await browser.open(`/${PROJECT}/job/`);
await second.has('Before <b>all</b>');
await until('connection of the second tab', () => second.streams);
await job('For both', 'ABORTED');
for (const tab of [first, second]) await tab.has('Before <b>all</b>', 'For both');
second.d.querySelector('.ptj-off').click();
for (const tab of [first, second]) assert.deepEqual(tab.titles(), ['For both']);

// Any of them can close, and the other one gets the next events
first.close();
await job('For the second');
await second.has('For both', 'For the second');

// A browser without visible pages gets nothing, and the next page shows what it has missed
second.hidden = true;
second.d.dispatchEvent(new second.window.Event('visibilitychange'));
await job('Missed');
await wait(300);
assert.deepEqual(second.titles(), ['For both', 'For the second']);
second.close();
first = await browser.open('/0/suite/');
await first.has('For both', 'For the second', 'Missed');

// For another person, the jobs of the past are not news
const other = await new Browser().open('/0/problem/');
await until('connection of the other browser', () => other.streams);
await job('For all');
await other.has('For all');
await first.has('For both', 'For the second', 'Missed', 'For all');
first.close(); other.close();
console.log('ok');

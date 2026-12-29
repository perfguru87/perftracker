// The popups about the jobs that have ended, static/js/pt_notify.js
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import test from 'node:test';
import {JSDOM} from 'jsdom';

const SCRIPT = readFileSync(new URL('../../static/js/pt_notify.js', import.meta.url), 'utf8');
const TOPIC = 'topic~jobs', TIME = '2026-12-29T10:00:00.123456Z';
const event = (n, change = {}) => ({id: `e${n}`, sequence_time: TIME, data: {job_id: n, project_id: 1, title: `Job ${n}`, suite: 'disk', status: 'COMPLETED', tests: 1200, errors: 0, duration: 3720, ...change}});
const popup = n => ({id: `e${n}`, job: n, project: 1, title: `Job ${n}`, suite: 'disk', status: 'COMPLETED', tests: 1, errors: 0, duration: 1});
const SAVED = {last: TIME, jobs: [], seen: [], group: 'g0', browser: 'b0'};
const settle = async () => { for (let i = 0; i < 30; i++) await new Promise(r => setImmediate(r)); };

// The API of the broker. saved: what the storage of the browser has; answer(request): another answer than the usual one
async function open(t, {saved, hidden = false, answer = () => null, assigned = [{topic: TOPIC, partition: 0}]} = {}) {
  const {window} = new JSDOM('<!DOCTYPE html><body></body>', {url: 'http://localhost/1/job/', runScripts: 'outside-only'});
  const d = window.document, asked = [], streams = [], timers = [], now = {assigned};
  t.after(() => window.close());
  Object.defineProperty(d, 'hidden', {get: () => hidden});
  Object.defineProperty(d, 'currentScript', {value: {dataset: {token: '/token/', broker: '/broker'}}});
  Object.assign(window, {TextDecoder, AbortController, setTimeout: (f, ms) => timers.push({f, ms}), clearTimeout: id => { if (id) timers[id - 1].f = null; }});
  const json = (status, data) => ({ok: status < 300, status, json: async () => data});
  window.fetch = async (path, init) => {
    const r = {what: `${init.method} ${path}`, body: init.body && JSON.parse(init.body), init};
    asked.push(r);
    init.signal?.throwIfAborted();
    const other = answer(r, asked);
    if (other) return json(other, {});
    if (path === '/token/') return json(200, {token: 'secret', lifetime: 600, topic: TOPIC, type: 'ended'});
    if (path === '/broker/consumer-groups') return json(201, {id: 'g1'});
    if (path === '/broker/subscriptions') return json(201, {id: `s${asked.length}`, topology_version: 3, assigned});
    if (init.method === 'GET' && path.startsWith('/broker/subscriptions/')) return json(200, {id: path.split('/').pop(), topology_version: 4, assigned: now.assigned});
    if (!path.startsWith('/broker/events:sse')) return json(200, {});
    const s = {is_open: true};
    const body = new ReadableStream({start(c) { s.write = text => c.enqueue(new TextEncoder().encode(text)); s.end = () => { s.is_open = false; c.close(); }; s.fail = e => { s.is_open = false; c.error(e); }; }});
    init.signal.addEventListener('abort', () => s.is_open && s.fail(new Error('aborted')));
    streams.push(s);
    return {ok: true, status: 200, body};
  };
  if (saved) window.localStorage.setItem('pt_ended', JSON.stringify(saved));
  window.eval(SCRIPT);
  await settle();
  const frame = f => `event: ${f.kind}\ndata: ${JSON.stringify(f)}\n\n`;
  return {
    now, d, window, asked, streams, frame, what: () => asked.map(r => r.what), live: () => streams.filter(s => s.is_open).length,
    saved: () => JSON.parse(window.localStorage.getItem('pt_ended')), titles: () => [...d.querySelectorAll('.ptj-off b')].map(e => e.textContent),
    async write(text) { streams.at(-1).write(text); await settle(); },
    async send(...events) { for (const e of events) streams.at(-1).write(frame({kind: 'event', payload: e})); await settle(); },
    async hide(h) { hidden = h; d.dispatchEvent(new window.Event('visibilitychange')); await settle(); },
    async tick(ms) { const now = timers.filter(i => i.f && i.ms === ms); now.forEach(i => { const f = i.f; i.f = null; f(); }); await settle(); return now.length; },
  };
}

test('a popup tells how the job has ended, and a click dismisses it', async t => {
  const p = await open(t);
  await p.send(event(11), event(12, {status: 'ABORTED', errors: 1, tests: 1, duration: 5, suite: ''}));
  assert.deepEqual([...p.d.querySelectorAll('.ptj-off')].map(e => e.textContent), ['#11 Job 11✓ Completed · disk · 1,200 tests · 1\u00a0h\u00a02\u00a0min', '#12 Job 12✕ Aborted · 1 test · 5\u00a0s1 test with errors']);
  assert.equal(p.d.querySelector('.ptj a').getAttribute('href'), '/1/job/11');
  p.d.querySelector('.ptj-off i').click(); assert.deepEqual(p.titles(), ['#12 Job 12']); assert.deepEqual(p.saved().jobs.map(j => j.id), ['e12']);
  p.d.querySelector('.ptj-job').click(); assert.deepEqual(p.titles(), []); assert.equal(p.saved().last, TIME);
});

test('the title of a job is not HTML', async t => {
  const p = await open(t); await p.send(event(1, {title: '<img src=x onerror=alert(1)>'}));
  assert.deepEqual(p.titles(), ['#1 <img src=x onerror=alert(1)>']); assert.equal(p.d.querySelector('.ptj img'), null);
});

test('the first visit makes a consumer group and begins with now', async t => {
  const p = await open(t);
  assert.deepEqual(p.what(), ['POST /token/', 'POST /broker/consumer-groups', 'POST /broker/subscriptions', 'POST /broker/subscriptions/s3:seek', 'GET /broker/events:sse?subscription=s3']);
  assert.match(p.asked[0].body.browser, /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/);
  assert.ok(p.asked.slice(1).every(r => r.init.headers.Authorization === 'Bearer secret'));
  assert.equal(p.asked[2].body.consumer_group, 'g1');
  assert.deepEqual(p.asked[3].body, {topology_version: 3, positions: {[TOPIC]: [{partition: 0, value: 'latest'}]}});
  await p.write(p.frame({kind: 'heartbeat', at: 'T1'})); await p.write(p.frame({kind: 'heartbeat', at: 'T2'}));
  assert.equal(p.saved().last, 'T1');
});

test('the popups stay on the next page, and it continues from the last event', async t => {
  const p = await open(t, {saved: {...SAVED, jobs: [popup(12)], seen: ['e12']}});
  assert.deepEqual(p.titles(), ['#12 Job 12']); assert.equal(p.asked[1].body.consumer_group, 'g0'); assert.equal(p.asked[0].body.browser, 'b0');
  assert.equal(p.asked[2].body.positions[TOPIC][0].value, `at:${TIME}`);
  await p.send(event(12), event(13)); assert.deepEqual(p.titles(), ['#12 Job 12', '#13 Job 13']);
});

test('the frames can come in any pieces', async t => {
  const p = await open(t), text = p.frame({kind: 'event', payload: event(1, {title: 'Größe'})}), bytes = [...text];
  for (const c of bytes) await p.write(c);
  await p.write(p.frame({kind: 'topology', assigned: []}) + p.frame({kind: 'event', payload: event(2)}));
  assert.deepEqual(p.titles(), ['#1 Größe', '#2 Job 2']);
});

test('the latest popups are shown, one for each job', async t => {
  const p = await open(t); for (let n = 1; n < 8; n++) await p.send(event(n));
  assert.deepEqual(p.titles(), [3, 4, 5, 6, 7].map(n => `#${n} Job ${n}`));
  const kept = p.d.querySelector('.ptj-job:nth-child(2)'); await p.send(event(8, {job_id: 5, title: 'Again'}));
  assert.deepEqual(p.titles(), ['#3 Job 3', '#4 Job 4', '#6 Job 6', '#7 Job 7', '#5 Again']); assert.equal(p.d.querySelector('.ptj-job:nth-child(2)'), kept);
});

test('a click in one tab dismisses the popup in the others', async t => {
  const saved = {...SAVED, jobs: [popup(1), popup(2)], seen: ['e1', 'e2']}, p = await open(t, {saved});
  p.window.localStorage.setItem('pt_ended', JSON.stringify({...saved, jobs: [popup(2)]}));
  p.window.dispatchEvent(new p.window.StorageEvent('storage', {key: 'pt_ended'})); assert.deepEqual(p.titles(), ['#2 Job 2']);
  await p.send(event(1)); assert.deepEqual(p.titles(), ['#2 Job 2']);
});

test('a tab without a partition only waits', async t => {
  const p = await open(t, {saved: SAVED, assigned: []});
  assert.ok(!p.what().some(w => w.includes(':seek'))); assert.equal(p.live(), 1);
});

test('a tab stays a member when the broker moves the partitions', async t => {
  const p = await open(t, {saved: SAVED});
  p.now.assigned = []; p.streams.at(-1).end(); await settle(); await p.tick(1000);
  assert.deepEqual(p.what().slice(-2), ['GET /broker/subscriptions/s2', 'GET /broker/events:sse?subscription=s2']); assert.equal(p.live(), 1);
  p.now.assigned = [{topic: TOPIC, partition: 0}]; p.streams.at(-1).end(); await settle(); await p.tick(1000);
  assert.equal(p.asked.at(-2).what, 'POST /broker/subscriptions/s2:seek'); assert.equal(p.asked.at(-2).body.topology_version, 4); assert.equal(p.live(), 1);
  assert.equal(p.what().filter(w => w === 'POST /broker/subscriptions').length, 1); assert.ok(!p.what().some(w => w.startsWith('DELETE')));
});

test('only a visible tab is a member of the group', async t => {
  const p = await open(t, {hidden: true}); assert.equal(p.asked.length, 0);
  await p.hide(false); assert.equal(p.live(), 1);
  await p.hide(true); assert.equal(p.live(), 0);
  const last = p.asked.at(-1); assert.equal(last.what, 'DELETE /broker/subscriptions/s3'); assert.equal(last.init.keepalive, true);
  await p.hide(false); assert.equal(p.live(), 1);
});

test('a page that closes while it joins does not stay in the group', async t => {
  let p, page; const wait = new Promise(r => { page = r; });
  p = await open(t, {hidden: true, saved: SAVED, answer: r => { if (r.what === 'POST /broker/subscriptions') page(); return null; }});
  const shown = p.hide(false); await wait; p.hide(true); await shown; await settle();
  assert.equal(p.live(), 0); assert.match(p.what().at(-1), /^DELETE /);
});

test('a group that is gone is replaced', async t => {
  for (const status of [403, 404]) {
    const p = await open(t, {saved: {...SAVED, jobs: [popup(1)]}, answer: r => r.body?.consumer_group === 'g0' ? status : null});
    assert.equal(p.saved().group, 'g1'); assert.equal(p.live(), 1); assert.deepEqual(p.titles(), ['#1 Job 1']);
  }
});

test('it connects again', async t => {
  let is_down = true;
  const p = await open(t, {saved: SAVED, answer: () => is_down ? 503 : null});
  assert.equal(p.asked.length, 1); is_down = false;
  assert.equal(await p.tick(15000), 1); assert.equal(p.live(), 1);             // after an error
  assert.equal(await p.tick(30000), 1); assert.equal(p.live(), 0);             // a dead connection
  await p.tick(15000); assert.equal(p.live(), 1);
  const tokens = p.what().filter(w => w === 'POST /token/').length;
  assert.equal(await p.tick(540000), 1); await p.tick(0);                      // the token is old
  assert.equal(p.live(), 1); assert.equal(p.what().filter(w => w === 'POST /token/').length, tokens + 1);
});

// The list of jobs in the new skin, see page.js
import assert from 'node:assert/strict';
import test from 'node:test';
import {makeJob, openJob, running} from './page.js';

const IDLE = {name: 'COMPLETED', message: '', heartbeat_age: null, percent: null, done: null, total: null, eta: null, current_test: null};
const tables = p => [...p.d.querySelectorAll('.page .tw')].map(t => [...t.querySelectorAll('tr.rw .nm')].map(p.text));

test('the running jobs are in a table of their own above the other jobs', async t => {
  const now = makeJob({id: 9, status: running(null)}), p = await openJob(t, makeJob({id: 7}), {list: [makeJob({id: 8}), now]});
  assert.deepEqual(p.texts('.page h2.jt'), ['Running jobs 1', 'Other jobs']);
  assert.deepEqual(tables(p), [['Job 9'], ['Job 7', 'Job 8']]);
  // Both tables have the same columns, and the title of a table is before it
  const heads = [...p.d.querySelectorAll('.page .tw thead')].map(p.text); assert.equal(heads[0], heads[1]);
  assert.ok(p.d.querySelector('h2.jt + .tw [data-go="/1/job/9"]'));
  // The job ends: there is one table again, without the titles
  now.meta.status = IDLE; await p.poll();
  assert.deepEqual(p.texts('.page h2.jt'), []); assert.equal(tables(p).length, 1); assert.deepEqual(tables(p)[0].sort(), ['Job 7', 'Job 8', 'Job 9']);
  assert.deepEqual(p.errors, []);
});

test('the column Env has the host and the profile of a job', async t => {
  const job = makeJob({id: 7}), p = await openJob(t, (Object.assign(job.meta, {env_profile: {name: 'small', about: ''}, env_node: [{id: 1, name: 'lab-1'}]}), job), {list: [makeJob({id: 8})]});
  assert.deepEqual(p.texts('.page tr.rw td:nth-child(2) .mu'), ['suite 1', 'suite 1']); const env = p.d.querySelector('[data-go="/1/job/7"]').cells[2];
  assert.deepEqual([...env.children].map(p.text), ['lab-1', 'small']); assert.equal(env.title, 'lab-1\nProfile: small'); assert.deepEqual(p.errors, []);
});

test('the jobs that wait for a lock are in a table of their own, and tell what they wait for', async t => {
  const message = "Waiting for the host mac: job #9 'Job 9' runs there", waiting = makeJob({id: 10, status: {...IDLE, name: 'WAITING', message, heartbeat_age: 1}});
  const now = makeJob({id: 9, status: running(null)}), p = await openJob(t, makeJob({id: 7}), {list: [now, waiting]});
  assert.deepEqual(p.texts('.page h2.jt'), ['Running jobs 1', 'Jobs that wait for a lock 1', 'Other jobs']);
  assert.deepEqual(tables(p), [['Job 9'], ['Job 10'], ['Job 7']]);
  assert.match(p.text(p.d.querySelector('[data-k=jwait] .jst')), /^Waiting for a lock.*Waiting for the host mac: job #9 'Job 9' runs there$/);
  // It gets the lock: it is with the running jobs now
  waiting.meta.status = running(null); await p.poll();
  assert.deepEqual(p.texts('.page h2.jt'), ['Running jobs 2', 'Other jobs']); assert.deepEqual(tables(p).map(x => x.sort()), [['Job 10', 'Job 9'], ['Job 7']]);
  assert.deepEqual(p.errors, []);
});

test('a list without running jobs is one table without a title, and a list of only running jobs has no empty table', async t => {
  const p = await openJob(t, makeJob({id: 7}), {list: [makeJob({id: 8})]});
  assert.deepEqual(p.texts('.page h2.jt'), []); assert.deepEqual(tables(p), [['Job 7', 'Job 8']]); assert.deepEqual(p.errors, []);
  const q = await openJob(t, makeJob({id: 7, status: running(null)}), {list: []});
  assert.deepEqual(q.texts('.page h2.jt'), ['Running jobs 1']); assert.deepEqual(tables(q), [['Job 7']]); assert.deepEqual(q.errors, []);
});

const ALL = ['results', 'client_logs', 'server_logs', 'output', 'files', 'metrics'];
const parts = (...states) => states.map((state, n) => ({key: ALL[n], state, done: 50, total: 100, note: ''}));
const until = async f => { for (let n = 0; n < 200 && !f(); n++) await new Promise(r => setTimeout(r, 10)); assert.ok(f(), String(f)); };

test('import a file of another server: it goes in pieces, and the page shows the progress', async t => {
  const p = await openJob(t, makeJob({id: 7}), {list: [makeJob({id: 8})]}), w = p.d.defaultView, dlg = () => p.text(p.d.querySelector('.dlg')), asked = [];
  let state = {uuid: 'u1', state: 'uploading', message: '', size: 0, expected: 40 * 2 ** 20, job: null, parts: []};
  p.serve((method, path, body) => {
    asked.push(`${method} ${path}`);
    if (method === 'PUT') { state = {...state, size: state.size + body.size}; if (state.size === state.expected) state = {...state, state: 'running', parts: parts('done', 'running', 'waiting')}; }
    if (method === 'POST' && path === '/transfer/u1') state = {...state, state: 'running'};
    return path === '/import/' || path.startsWith('/transfer/') ? state : undefined;
  });
  await p.click('[data-a=import]');
  assert.equal(p.d.querySelector('[data-a=isend]').disabled, true);
  const input = p.d.querySelector('input[name=job_file]'), file = new w.File([new w.Blob([new Uint8Array(40 * 2 ** 20)])], 'job.zip');
  Object.defineProperty(input, 'files', {value: [file]}); input.dispatchEvent(new w.Event('change', {bubbles: true}));
  assert.match(dlg(), /job\.zip, 40\.0 MB/);
  await p.click('[data-a=isend]'); await until(() => state.state === 'running');
  assert.deepEqual(asked.slice(0, 4), ['POST /import/', 'PUT /transfer/u1?offset=0', 'PUT /transfer/u1?offset=16777216', 'PUT /transfer/u1?offset=33554432']);
  await until(() => /Results✓ ?Client logs50 B of ~100 B/.test(dlg())); assert.equal(p.d.querySelector('.xbar i').style.width, '50%');
  // The server has this job: it asks
  state = {...state, state: 'confirm', job: 5}; await until(() => /already has this job, #5/.test(dlg()));
  await p.click('[data-a=iyes]');
  state = {...state, state: 'done', parts: [...parts('done', 'done'), {key: 'metrics', state: 'skipped', done: 0, total: 0, note: 'This server has them already'}]};
  await until(() => /The job #5 is imported/.test(dlg())); assert.match(dlg(), /Grafana datanot included ?This server has them already/);
  assert.equal(p.d.querySelector('.dlg a.b.pri').getAttribute('href'), '/1/job/5');
  assert.deepEqual(p.errors, []);
});

test('a row of the list has two lines at most, and the whole texts are in the tooltips', async t => {
  const job = makeJob({id: 7}), hosts = ['lab-1', 'lab-2 <b>', 'lab-3'], year = new Date().getFullYear();
  Object.assign(job.meta, {title: 'A <i>long</i> title', product_name: 'Shop', product_ver: 'v1+changes', env_node: hosts.map((name, id) => ({id, name})), end: `${year}-03-05T10:07:00`, status: {...IDLE, name: 'RUNNING', percent: 17, done: 17, total: 100, eta: 9600, heartbeat_age: 1}});
  const old = makeJob({id: 8}); old.meta.end = '2020-03-05T10:07:00';
  const p = await openJob(t, job, {list: [old]}), row = id => p.d.querySelector(`[data-go="/1/job/${id}"]`), cells = [...row(7).cells];
  cells.filter(c => c.matches('.el')).forEach(c => assert.ok(c.querySelectorAll(':scope > div').length <= 2 && !c.querySelector('br')));
  assert.equal(cells[1].title, 'A <i>long</i> title\nsuite 1'); assert.equal(cells[2].title, hosts.join('\n')); assert.equal(p.text(cells[2]), 'lab-1+2');
  // The bar and the time that is left are in one line under the status
  assert.equal(p.text(row(7).querySelector('.jsl')), '2 h 40 min left'); assert.ok(row(7).querySelector('.jsl .prg'));
  // The date is short, the year is there only for the other years
  const end = id => row(id).querySelector('[data-live$=".fin"] span'); assert.equal(p.text(end(7)), 'Mar 5, 10:07'); assert.equal(end(7).title, `${year}-03-05 10:07`); assert.equal(p.text(end(8)), 'Mar 5, 2020');
  assert.deepEqual(p.errors, []);
});

test('the checkbox of a job is in the cell of its number, and all rows show it while a job is selected', async t => {
  const p = await openJob(t, makeJob({id: 7}), {list: [makeJob({id: 8})]}), box = id => p.d.querySelector(`[data-pick="${id}"]`), on = () => !!p.d.querySelector('.jobs.pkon');
  assert.equal(p.text(box(7).closest('td')), '7'); assert.equal(box(7).getAttribute('aria-label'), 'Select job #7'); assert.equal(on(), false);
  box(7).click(); assert.ok(on()); assert.ok(box(7).checked && !box(8).checked); assert.match(p.text(p.d.querySelector('.warn')), /^1 job selected: #7/);
  box(7).click(); assert.equal(on(), false); assert.equal(p.d.querySelector('.warn'), null);
  assert.deepEqual(p.errors, []);
});

test('a completed job has a badge at the left of the text', async t => {
  const p = await openJob(t, makeJob({id: 7}), {list: [makeJob({id: 9, status: running(null)})]}), done = p.d.querySelector('[data-k=jrest] .done');
  assert.equal(done.firstElementChild.tagName, 'svg'); assert.equal(p.text(done), 'Completed'); assert.equal(p.d.querySelector('[data-k=jrun] .dn'), null); assert.deepEqual(p.errors, []);
});

test('the list is filtered by the type of the job and by the environment', async t => {
  const p = await openJob(t, makeJob({id: 7}), {list: [makeJob({id: 8})], hash: '#page=2&type=gone'}), last = () => p.asked.filter(a => a.startsWith('/job/?')).pop(), opts = k => p.texts(`[data-set=${k}] option`);
  // A type that no job has any more is still what the list shows
  assert.deepEqual(opts('jsuite'), ['All job types', 'disk', 'net', 'gone']); assert.deepEqual(opts('jenv'), ['All environments', 'Lab 1']);
  assert.equal(p.d.querySelector('[data-set=jsuite]').value, 'gone'); assert.match(last(), /&suite=gone&/);
  await p.set('[data-set=jsuite]', 'disk'); await p.set('[data-set=jenv]', 'lab-1');
  assert.match(last(), /&suite=disk&env=lab-1&start=0&/); assert.match(p.hash(), /type=disk/); assert.match(p.hash(), /env=lab-1/);
  await p.set('[data-set=jsuite]', ''); assert.doesNotMatch(last(), /suite=/); assert.doesNotMatch(p.hash(), /type=/); assert.deepEqual(p.errors, []);
});

test('the bookings of the hosts are on the page only if the server has them', async t => {
  const p = await openJob(t, makeJob({id: 7}), {list: [makeJob({id: 8})]}); assert.deepEqual(p.texts('.tl b'), ['Host bookings']);
  const q = await openJob(t, makeJob({id: 7}), {list: [makeJob({id: 8})], boot: {booking: false}});
  assert.equal(q.d.querySelector('.tl'), null); assert.ok(!q.asked.some(a => a.startsWith('/hw_lock/'))); assert.doesNotMatch(q.d.getElementById('app').textContent, /book/i); assert.deepEqual(q.errors, []);
});

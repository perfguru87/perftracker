// The notes of people, AI models and suites on the page of a suite, of a job and of a test
import assert from 'node:assert/strict';
import test from 'node:test';
import {makeJob, openJob, IDLE} from './page.js';

const at = '2026-01-01T10:00:00Z';
const note = more => ({id: 1, project: 1, suite: 'suite', job: 7, job_title: 'Job 7', group: '', tag: '', category: '', text: 'The **network** was slow <i>', author: 'ann', source: 'person', created: at, updated: at, ...more});
const suite = {id: 4, project: {id: 1, name: 'Project'}, name: 'orders <i>', title: 'T', profile: null, host: '', about: '', runs: 1, main: 0, status: IDLE, others: [], lines: [], history: []};

test('a job shows its notes, and who has written them', async t => {
  const job = makeJob(); job.notes = [note(), note({id: 2, source: 'model', text: 'A cold cache'}), note({id: 3, source: 'suite', author: '', tag: 'Write, 1 worker', category: '1000 events', text: 'Warm'})];
  const p = await openJob(t, job), rows = p.texts('.nts .note');
  assert.ok(p.asked.includes('/note/?per_page=200&jobs=7'));
  assert.equal(rows.length, 3);
  assert.match(rows[0], /^ann.*The network was slow <i>$/); assert.equal(p.d.querySelector('.ntx b').textContent, 'network');
  assert.match(rows[1], /^annAI model/); assert.match(rows[2], /^Suite.*Write, 1 worker, 1000 events/);
  assert.match(p.hint('[data-k=nt3] .v'), /The next upload of the job replaces it/);
  assert.deepEqual([...p.d.querySelectorAll('[data-a=nedit]')].map(e => e.dataset.x), ['1', '2']);   // the suite would write its own again
  assert.deepEqual(p.errors, []);
});

test('a job without notes has only the command in its menu', async t => {
  const p = await openJob(t, makeJob());
  assert.equal(p.d.querySelector('.page .nts'), null);
  await p.click('.menu [data-a=nadd]');
  assert.ok(p.text(p.d.querySelector('.dlg')).includes('About the job #7')); assert.equal(p.d.activeElement.dataset.k, 'ntt');
  await p.click('[data-a=nsave]'); assert.equal(p.text(p.d.querySelector('.dlg [role=alert]')), 'Write a text'); assert.deepEqual(p.sent, []);
  await p.type('.ntt', 'Slow day'); await p.click('[data-a=nsave]');
  assert.deepEqual(p.sent, [['POST', '/api/v1.0/0/note/', {job: 7, text: 'Slow day'}]]);
  assert.equal(p.d.querySelector('.dlg'), null); assert.deepEqual(p.errors, []);
});

test('a note about a test is about all its points, or about one', async t => {
  const job = makeJob(), here = {group: 'Write group', tag: 'Write, 1 worker'};
  job.notes = [note({id: 1, ...here, text: 'All points'}), note({id: 2, ...here, category: '1000 events', text: 'The first'}), note({id: 3, ...here, category: '2000 events', text: 'The second'}), note({id: 4, text: 'The job'})];
  const p = await openJob(t, job, {hash: '#g=0&k=0&i=0&o=1&d=1'});
  assert.deepEqual(p.texts('.abt.nts .ntx'), ['All points', 'The first']);
  await p.click('.abt.nts [data-a=nadd]'); await p.type('.ntt', 'x');
  const box = p.d.querySelector('[data-set=npt]'); box.checked = true; await p.set('[data-set=npt]', 'on');
  assert.equal(p.d.querySelector('.ntt').value, 'x');
  await p.click('[data-a=nsave]');
  assert.deepEqual(p.sent, [['POST', '/api/v1.0/0/note/', {job: 7, ...here, category: '1000 events', text: 'x'}]]);
  assert.deepEqual(p.errors, []);
});

test('a suite shows the notes about it and about its jobs', async t => {
  const job = makeJob(); job.notes = [note({id: 5, job: null, suite: 'orders <i>', text: 'Each night'}), ...[1, 2, 3].map(id => note({id, text: `Note ${id}`}))];
  const p = await openJob(t, job, {boot: {page: 'suite', id: 4}, suite, hash: '#'});
  assert.ok(p.asked.includes('/note/?per_page=200&suite=orders%20%3Ci%3E&with_jobs=1'));
  assert.equal(p.texts('.nts .note').length, 3); assert.equal(p.d.querySelector('[data-k=nt1] a').getAttribute('href'), '/1/job/7');
  await p.click('[data-a=nall]'); assert.equal(p.texts('.nts .note').length, 4);
  await p.click('[data-k=nt5] [data-a=nedit]'); assert.equal(p.d.querySelector('.ntt').value, 'Each night');
  await p.type('.ntt', 'Each day'); await p.click('[data-a=nsave]');
  await p.click('.nts [data-a=nadd]'); await p.type('.ntt', 'New'); await p.click('[data-a=nsave]');
  assert.deepEqual(p.sent, [['PATCH', '/api/v1.0/0/note/5', {text: 'Each day'}], ['POST', '/note/', {suite: 'orders <i>', text: 'New'}]]);
  assert.deepEqual(p.errors, []);
});

test('without a login nobody can change a note', async t => {
  const job = makeJob(); job.notes = [note()];
  const p = await openJob(t, job, {boot: {user: false}});
  assert.equal(p.texts('.nts .note').length, 1); assert.equal(p.d.querySelector('[data-a=nedit],[data-a=ndel]'), null);
});

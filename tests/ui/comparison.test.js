// The page of a comparison in the new skin, see page.js
import assert from 'node:assert/strict';
import test from 'node:test';
import {makeJob, openJob} from './page.js';

const CANCELLED = {name: 'CANCELLED', message: 'SIGINT', heartbeat_age: 100, percent: 5, done: 1, total: 16, eta: null, current_test: null};
// Job 8 is two times faster in the first test, has an error in the second one, and was cancelled
const jobs = () => [makeJob({id: 7}), makeJob({id: 8, change: {1: {score: 200}, 2: {errors: 1}}, status: CANCELLED})];
const check = (name, f, more = {}) => test(name, async t => {
  const [a, b] = jobs(), p = await openJob(t, a, {comparison: {id: 5, title: 'Seven and eight', jobs: [b], ...more}, hash: f.hash || ''});
  await f(p); assert.deepEqual(p.errors, []);
});

check('the header has the title with one menu of actions, a line of facts, and the jobs in one line', async p => {
  const top = p.d.querySelector('.top');
  assert.equal(p.text(top.querySelector('.crumb')), 'Comparisons / #5'); assert.equal(top.querySelector('.crumb a').getAttribute('href'), '/1/comparison/');
  assert.equal(p.text(top.querySelector('h1')), 'Seven and eight');
  assert.deepEqual(p.texts('.top .menu [role=menuitem]'), ['Add job', 'Rename', 'Export as Excel', 'Delete']);
  assert.match(top.querySelector('.menu a[download]').getAttribute('href'), /^\?as_xlsx=1&jobs=7,8&baseline=0&threshold=\d+$/);
  // The charts: 3 flavours of 'Write' and one of 'Read'. Only the first one has a difference
  const facts = p.texts('.top .jf > span'); assert.deepEqual(facts.slice(0, 2), ['2 jobs', '4 charts, 1 different']); assert.match(facts[facts.length - 1], /^Updated /);
  assert.equal(p.text(top.querySelector('.cj .tg')), '2 jobs'); assert.equal(top.querySelector('.cj .tg').getAttribute('aria-expanded'), 'false');
  assert.deepEqual(p.texts('.cj .cx'), ['⠿A#7', '⠿B#8']); assert.equal(top.querySelector('.cjr'), null);
  // The settings of the view stay in the header
  assert.deepEqual([...top.querySelectorAll('select')].map(e => e.dataset.set), ['view', 'cbase', 'thr']);
});

check('a click opens the table of the jobs: tests, status, errors, and in how many charts a job is better', async p => {
  await p.click('.cj [data-a=cj]');
  assert.equal(p.hash(), '#jl=1'); assert.equal(p.d.querySelector('.cj .cx'), null);
  const rows = [...p.d.querySelectorAll('.cjr[data-job]')].map(r => [...r.children].map(p.text));
  assert.deepEqual(rows, [['⠿', 'A', 'Job 7 #7', '8', 'Completed', '0', '0% 0 of 4', ''], ['⠿', 'B', 'Job 8 #8', '8', 'Cancelled', '1', '25% 1 of 4', '']]);
  assert.equal(p.d.querySelector('.cjr[data-job="8"] a.c-w').getAttribute('href'), '/1/job/8#tab=log&f=x');
  assert.deepEqual(p.texts('.cjr [data-a=drop]').length, 2); assert.equal(p.text(p.d.querySelector('.cja [data-a=pk]')), '+ Add job ▾');
  await p.click('.cj [data-a=cj]'); assert.equal(p.hash(), ''); assert.equal(p.d.querySelector('.cjr'), null);
});

check('a job is removed and moved in the table, and the header says that it is not saved', async p => {
  await p.click('.cj [data-a=cj]');
  const grip = p.d.querySelector('.cjr[data-job="7"] .grip'); grip.focus(); grip.dispatchEvent(new p.d.defaultView.KeyboardEvent('keydown', {key: 'ArrowDown', bubbles: true})); await p.poll();
  assert.deepEqual([...p.d.querySelectorAll('.cjr[data-job]')].map(r => r.dataset.job), ['8', '7']); assert.equal(p.hash(), '#jl=1&jobs=8.7');
  assert.deepEqual(p.texts('.top .uns > *'), ['Not saved', 'Save', 'Undo']);
  await p.click('.cjr [data-a=drop][data-x="7"]');
  assert.deepEqual(p.texts('.cjr[data-job] .nm2'), ['Job 8 #8']); assert.equal(p.d.querySelector('.cjr [data-a=drop]'), null); assert.equal(p.texts('.top .jf > span')[0], '1 job');
  await p.click('[data-a=cundo]'); assert.deepEqual(p.texts('.cjr[data-job] .nm2'), ['Job 7 #7', 'Job 8 #8']); assert.equal(p.d.querySelector('.top .uns'), null);
});

check('"Add job" of the menu opens the table of the jobs with the search of a job', async p => {
  await p.click('.top [data-a=cadd]');
  assert.equal(p.d.querySelector('.cj .tg').getAttribute('aria-expanded'), 'true'); assert.ok(p.d.querySelector('.cja .pop input[type=search]'));
});

check('the dashboards of the suites are in the menu: one link for all jobs, or a link for each job', async p => {
  const menu = '.top .menu', shown = [...p.d.querySelectorAll(`${menu} a[target=_blank]`)].map(a => [p.text(a), a.getAttribute('href')]);
  assert.deepEqual(shown, [['Both ↗', '/grafana/d/both?var-comparison=c'], ['A', '/grafana/d/each?var-run=7'], ['B', '/grafana/d/each?var-run=8']]);
  assert.equal(p.text(p.d.querySelector(`${menu} .mdj > span`)), 'Each');
  assert.equal(p.d.querySelector(`${menu} .mdj a`).getAttribute('aria-label'), 'Each: Job 7');
}, {dashboards: [{uid: 'both', title: 'Both', url: '/grafana/d/both?var-comparison=c', jobs: ['/grafana/d/both?var-run=7', '']},
  {uid: 'each', title: 'Each', url: '', jobs: ['/grafana/d/each?var-run=7', '/grafana/d/each?var-run=8']}, {uid: 'none', title: 'None', url: '', jobs: ['', '']}]});

test('jobs with the same title have the names of their profiles', async t => {
  const [a, b] = jobs(); for (const [j, name] of [[a, 'small'], [b, 'large']]) for (const x of [j.meta, j.row]) Object.assign(x, {title: 'Nightly', env_profile: {name, about: ''}});
  const p = await openJob(t, a, {comparison: {id: 5, title: 'Profiles', jobs: [b]}});
  assert.match(p.text(p.d.body), /small profile/); await p.click('.cj [data-a=cj]');
  assert.deepEqual(p.texts('.cjr[data-job] .nm2'), ['Nightly #7 small profile', 'Nightly #8 large profile']);
  assert.deepEqual([...p.d.querySelectorAll('.cjr [data-a=drop]')].map(e => e.getAttribute('aria-label')), ['Remove small profile', 'Remove large profile']);
  assert.deepEqual(p.errors, []);
});

// The home page: the cards, the jobs on the hosts, and the lists
import test from 'node:test';
import assert from 'node:assert/strict';
import {makeJob, openJob, running, IDLE} from './page.js';

const at = hours => new Date(Date.now() - hours * 3600e3).toISOString();
const job = (id, begin, end, more = {}) => ({id, project: 1, title: `Job ${id}`, status: IDLE, begin: at(begin), end: at(end), tests_total: 10, tests_errors: 0, ...more});
const EMPTY = {running: 0, undecided: [], problems_count: 0, regressions: 0, degraded: 0, days: 7, hosts: [], attention: [], attention_count: 0, problems: [], comparisons: [], jobs: []};
const open = (t, summary) => openJob(t, makeJob(), {boot: {page: 'home'}, home: {...EMPTY, ...summary}});
const cards = p => [...p.d.querySelectorAll('.hc')].map(e => [...e.children].map(p.text).concat(e.getAttribute('href')));

test('the cards of the home page lead to what they count', async t => {
  const p = await open(t, {running: 2, undecided: [{job: 5, project: 1, charts: 3}, {job: 6, project: 1, charts: 4}], problems_count: 1, problems: [{id: 9, project: 1, title: 'Slow <b>read</b>', created: at(50)}], regressions: 3, degraded: 1, jobs: [job(6, 2, 1)]});
  assert.deepEqual(cards(p), [
    ['Running now', '2', 'jobs', '/1/job/'],
    ['Results wait for a decision', '7', 'charts with a problem, in 2 jobs', '/1/job/6'],
    ['Open problems', '1', 'the latest is #9', '/1/problem/#type=problem'],
    ['Tracked / degraded regressions', '3 / 1', 'some tests are worse than before', '/1/regression/']]);
  assert.deepEqual(p.texts('h2.jt').map(x => x.replace(' Show all', '')), ['Needs your attention', 'Open problems', 'Latest comparisons', 'Latest jobs']);
  assert.ok(p.text(p.d.querySelector('.hgr')).includes('#9 Slow <b>read</b>2 days ago'));
  assert.deepEqual(p.errors, []);
});

test('the jobs of the hosts: how they ended, and one under another if they ran together', async t => {
  const jobs = [job(4, 1, 0, {status: running('read')}), job(3, 1.5, .5, {status: {...IDLE, name: 'ABORTED'}}), job(2, 5, 4, {tests_errors: 2}), job(1, 9, 8), job(5, 1, 0, {status: {...IDLE, name: 'WAITING'}})];
  const p = await open(t, {hosts: [{id: 7, name: 's1', jobs}, {id: null, name: 's2', jobs: [job(8, 9, 8)]}], jobs});
  assert.equal(p.text(p.d.querySelector('.hrs b')), '7 days on the hosts');
  const bars = [...p.d.querySelectorAll('.tlr')[0].querySelectorAll('.hr')].map(e => [e.getAttribute('href'), e.className, e.style.top]);
  assert.deepEqual(bars, [['/1/job/1', 'hr hr-g', '4px'], ['/1/job/2', 'hr hr-e', '4px'], ['/1/job/3', 'hr hr-w', '4px'], ['/1/job/4', 'hr hr-r', '28px']]);
  assert.deepEqual(p.texts('.hl'), ['Running', 'Completed', 'With errors', 'Ended early']);
  assert.deepEqual(p.texts('.tlh'), ['s14 jobs', 's21 job']);
  assert.deepEqual(p.errors, []);
});

test('a project without jobs says how to begin', async t => {
  const p = await open(t, {});
  assert.ok(p.text(p.d.querySelector('.hgr')).includes('There are no jobs yet'));
  assert.equal(p.text(p.d.querySelector('.hrs')), '7 days on the host No jobs in the last 7 days');
  assert.deepEqual(p.errors, []);
});

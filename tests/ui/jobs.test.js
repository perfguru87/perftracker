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

test('the profile of a job is under its title', async t => {
  const job = makeJob({id: 7}), p = await openJob(t, (job.meta.env_profile = {name: 'small', about: ''}, job), {list: [makeJob({id: 8})]});
  assert.deepEqual(p.texts('.page tr.rw .nm + .mu').sort(), ['suite 1', 'suite 1, small profile']); assert.deepEqual(p.errors, []);
});

test('a list without running jobs is one table without a title, and a list of only running jobs has no empty table', async t => {
  const p = await openJob(t, makeJob({id: 7}), {list: [makeJob({id: 8})]});
  assert.deepEqual(p.texts('.page h2.jt'), []); assert.deepEqual(tables(p), [['Job 7', 'Job 8']]); assert.deepEqual(p.errors, []);
  const q = await openJob(t, makeJob({id: 7, status: running(null)}), {list: []});
  assert.deepEqual(q.texts('.page h2.jt'), ['Running jobs 1']); assert.deepEqual(tables(q), [['Job 7']]); assert.deepEqual(q.errors, []);
});

// The page of the problems: the two types, the actions, the charts of a problem and the links to its expectation
import assert from 'node:assert/strict';
import test from 'node:test';
import {makeJob, openJob} from './page.js';

const TEST = {job: 7, group: 'Write group', tag: 'Write, 8 workers', reason: '4:expected'};
const item = more => ({id: 31, project: 1, kind: 'problem', status: 'open', title: 'Write: Volume scale', description: '**Verdict:** Fail\n**Job:** [#7](/1/job/7) Nightly\n\n- Write, 8 workers', links: [], author: 'me', created: '2026-09-01T10:00:00Z', updated: '2026-09-01T10:00:00Z', tests: [TEST], ...more});
const ALL = [item(), item({id: 32, status: 'closed'}), item({id: 33, kind: 'rerun', title: 'Again'}), item({id: 34, kind: 'rerun', status: 'closed'})];
async function open(t, hash = '', all = ALL) {
  const p = await openJob(t, makeJob({id: 7}), {boot: {page: 'problems'}, hash, problems: all}); return p;
}
const texts = p => p.texts('aside [data-a=pdo]');

test('a problem and a request to run again have their types, states and buttons', async t => {
  const p = await open(t); assert.deepEqual(p.texts('tbody .va'), ['Problem', 'Problem', '↻ Needs rerun', '↻ Needs rerun']); assert.deepEqual([...p.d.querySelectorAll('tbody .cb')].map(e => e.matches('.ok')), [false, true]); assert.deepEqual(p.texts('[data-k=kind] option'), ['any', 'Problem', 'Needs rerun']);
  assert.ok(p.d.querySelector('tbody tr:nth-child(3) .a-r')); assert.ok(p.d.querySelector('tbody tr:nth-child(4) .a-c'));
  for (const [id, names] of [[31, ['Close problem', 'Delete problem', 'Needs rerun']], [32, ['Re-open problem', 'Delete problem', 'Needs rerun']], [33, ['Close', 'Delete']], [34, ['Re-open', 'Delete']]]) { await p.click(`button[data-a=popen][data-x="${id}"]`); assert.deepEqual(texts(p), names); }
  assert.deepEqual(p.errors, []);
});

test('an opened problem has its text, the chart of its test and a link to the expectation', async t => {
  const p = await open(t, '#p=31'); assert.equal(p.text(p.d.querySelector('aside h3')), 'Problem #31 Problem');
  assert.equal(p.d.querySelector('aside .md a').getAttribute('href'), '/1/job/7');   // the text has a link to a page of PerfTracker
  assert.equal(p.d.querySelectorAll('aside .pch .ch').length, 1); assert.ok(p.text(p.d.querySelector('aside .pch')).includes('8 workers'));
  const a = [...p.d.querySelectorAll('aside a')].find(e => e.getAttribute('href').includes('#why=')); assert.deepEqual(JSON.parse(decodeURIComponent(a.getAttribute('href').split('#why=')[1])), ['Write group', 'Write, 8 workers', '4:expected']);
  assert.ok(p.text(a.parentNode).includes('Write group; Volume scale')); assert.deepEqual(p.errors, []);
});

test('the buttons change the state, and a deleted request is asked about', async t => {
  const p = await open(t, '#p=31'), W = p.d.defaultView, asked = []; W.confirm = text => { asked.push(text); return true; };
  await p.click('[data-a=pdo][data-x=close]'); assert.deepEqual(p.sent.pop(), ['PATCH', '/problem/31', {status: 'closed'}]);
  await p.click('button[data-a=popen][data-x="31"]'); await p.click('[data-a=pdo][data-x=rerun]'); assert.deepEqual(p.sent.pop(), ['POST', '/problem/', {kind: 'rerun', tests: [TEST]}]);
  await p.click('button[data-a=popen][data-x="32"]'); await p.click('[data-a=pdo][data-x=remove]'); assert.deepEqual([p.sent.pop().slice(0, 2), asked.length, p.d.querySelector('aside')], [['DELETE', '/problem/32'], 0, null]);   // it can be confirmed again
  await p.click('button[data-a=popen][data-x="33"]'); await p.click('[data-a=pdo][data-x=remove]'); assert.deepEqual([p.sent.pop().slice(0, 2), asked], [['DELETE', '/problem/33'], ["Delete #33? It can't be restored."]]); assert.deepEqual(p.errors, []);
});

test('a link from a job shows only its requests', async t => {
  const p = await open(t, '#type=rerun&job=7'); assert.ok(p.asked.some(x => x.includes('kind=rerun&jobs=7&'))); assert.ok(p.texts('.v').includes('Job #7'));
  await p.click('[data-a=pjob]'); assert.doesNotMatch(p.hash(), /job=/); assert.ok(p.asked.some(x => x.includes('kind=rerun&page=1'))); assert.deepEqual(p.errors, []);
});

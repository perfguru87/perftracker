// The verdicts on the pages of jobs and comparisons, and the pages of the suites
import assert from 'node:assert/strict';
import test from 'node:test';
import {makeJob, openJob, running, IDLE} from './page.js';

const problem = more => ({group: 'Write group', check: 3, answer: 'd', kind: 'new', tag: 'Write, 8 workers', text: '40 <b>ms</b> at 2000 events, expected at most 30 ms', tags: ['Write, 8 workers'], noise: .021, history: 'dppp', since: {job: 7, ver: 'v2'}, open: true, problem: null, ...more});
const report = more => ({strip: 'pppdeme', groups: [{group: 'Write group', strip: 'pppdeme', lines: 3}, {group: 'Read group', strip: 'ppppeee', lines: 1}], problems: [problem()], to_decide: 1, lines: 4, expects: 2,
  noise: {jobs: [5], typical: .01, worst: .2, worst_tag: 'Read', exact: true}, runs: [7, 6, 5, 4], suite: 4, ...more});
const good = {...report(), strip: 'ppppppp', groups: [{group: 'Write group', strip: 'ppppppp', lines: 3}], problems: [], to_decide: 0};
const letters = e => [...e.querySelectorAll('i')].map(i => i.className.slice(2)).join('');

test('the list of jobs has the seven checks and the first problem in words', async t => {
  const p = await openJob(t, makeJob({id: 7}), {list: [makeJob({id: 8}), makeJob({id: 9}), makeJob({id: 10, status: running(null)})], verdicts: {7: report(), 8: good}});
  const cell = id => p.d.querySelector(`[data-go="/1/job/${id}"]`).cells[3];
  assert.equal(p.text(cell(7)), 'CESDWNLData: new'); assert.equal(letters(cell(7)), 'pppdeme');
  assert.equal(p.text(cell(8)), 'CESDWNLOK'); assert.equal(p.text(cell(9)), ''); assert.equal(p.text(cell(10)), '');
  assert.deepEqual(p.errors, []);
});

test('a job says what is wrong, and a cell of the table shows its charts', async t => {
  const p = await openJob(t, makeJob({id: 7}), {verdicts: {7: report()}}), card = p.d.querySelector('.vcard');
  assert.deepEqual(p.texts('.vst .va'), ['✓ Client', '✓ Errors', '✓ Start', '✕ Data: problem', '– Concurrency: not checked', '– Connections: not measured', '– Limits: not checked']);
  const said = p.text(card.querySelector('.vsay'));
  assert.ok(said.includes('Write group: DataNew') && said.includes('Write, 8 workers: 40 <b>ms</b> at 2000 events') && said.includes('Since job #7, version v2; the noise of this chart is 2.1%'), said);
  assert.ok(p.text(card).includes('Noise of this job: 1% in a typical chart, up to 20% in "Read". Measured with #5'));
  // Only the group with a problem, until the user wants all of them
  assert.deepEqual(p.texts('.vmx tbody tr td:first-child'), ['Write group, 3 charts']);
  await p.click('[data-a=vo]'); assert.equal(p.d.querySelectorAll('.vmx tbody tr').length, 2);
  const all = p.cards().length; await p.click('.vmx [data-a=vc][data-x="3.Write group"]');
  assert.ok(p.cards().length < all && p.cards().every(x => x.includes('Write')), p.cards().join()); assert.match(p.hash(), /check=3/);
  await p.filter('all'); assert.equal(p.cards().length, all); assert.doesNotMatch(p.hash(), /check=/);
  assert.deepEqual(p.errors, []);
});

test('a decision about a problem has its tests', async t => {
  const p = await openJob(t, makeJob({id: 7}), {verdicts: {7: report()}});
  await p.click('.vsay [data-x="bug.0"]'); await p.click('[data-a=dsave]');
  const [method, path, body] = p.sent[0]; assert.deepEqual([method, path, body.kind, body.title], ['POST', '/problem/', 'bug', 'Write group: Write, 8 workers']);
  assert.deepEqual(body.tests, [{job: 7, group: 'Write group', tag: 'Write, 8 workers'}]);
});

test('a decided problem has its bug and no buttons, and the noise can be not known', async t => {
  const decided = problem({open: false, problem: {id: 31, project: 1, kind: 'bug', status: 'open', title: 'Slow'}});
  const p = await openJob(t, makeJob({id: 7}), {verdicts: {7: report({problems: [decided], noise: {jobs: [], typical: null, worst: null, worst_tag: null}})}});
  assert.ok(p.text(p.d.querySelector('.vsay')).includes('Bug#31')); assert.equal(p.d.querySelector('.vsay [data-a=vdec]'), null);
  assert.ok(p.text(p.d.querySelector('.vcard')).includes('Noise of this job is not known')); assert.deepEqual(p.errors, []);
});

test('a job with many problems stays short: the same one is told once, and the table has a limit', async t => {
  const groups = Array.from({length: 20}, (_, n) => ({group: `G${n}`, strip: 'pdppppp', lines: 1})), problems = groups.map((g, n) => problem({group: g.group, check: 1, text: n < 17 ? 'the same' : `text ${n}`}));
  const p = await openJob(t, makeJob({id: 7}), {verdicts: {7: report({groups, problems})}}), count = () => ['.vsay', '.vmx tbody tr'].map(q => p.d.querySelectorAll(q).length);
  assert.deepEqual(count(), [3, 8]); assert.ok(p.text(p.d.querySelector('.vsay')).includes('The same in 16 more groups'));
  await p.click('[data-a=vo]'); assert.deepEqual(count(), [20, 20]); assert.deepEqual(p.errors, []);
});

test('a job without verdicts has no card', async t => {
  const p = await openJob(t, makeJob({id: 7})); assert.equal(p.d.querySelector('.vcard'), null); assert.deepEqual(p.errors, []);
});

test('a comparison says what has changed between the checks', async t => {
  const p = await openJob(t, makeJob({id: 7}), {comparison: {id: 3, title: 'Two', jobs: [makeJob({id: 8})]}, verdicts: {7: {...good, lines_noise: [['Write group', 'Write, 8 workers', .1], ['Read group', 'Read', .1]]}, 8: report()}});
  assert.deepEqual([...p.d.querySelectorAll('.cver .vds')].map(letters), ['ppppppp', 'pppdeme']);
  assert.deepEqual(p.texts('.cver .vsay').map(x => x.replace(/^\S+ /, '')), ['Worse: Write group, Data. 40 <b>ms</b> at 2000 events, expected at most 30 ms']);
  assert.ok(p.text(p.d.querySelector('.cver')).endsWith('B differs from A by less than the noise in 2 of 2 charts with a known noise'), p.text(p.d.querySelector('.cver')));
  assert.deepEqual(p.errors, []);
});

const ago = h => new Date(Date.now() - h * 3600e3).toISOString();
const suite = more => ({id: 4, project: {id: 1, name: 'Project'}, name: 'orders <i>', title: 'T', profile: {name: 'small'}, host: 'lab-1', host_id: 2, about: '8 CPUs, 16 GB', runs: 6, main: 4, last: ago(1), last_job: 9, status: {name: 'ABORTED'}, job: {id: 7, end: ago(30)}, report: report(), ...more});

test('all suites: the checks, the latest and the typical problem', async t => {
  const typical = problem({kind: 'typical', check: 1, history: 'dddp', since: {job: 5, ver: ''}, open: false}), empty = suite({id: 5, name: 'new', profile: null, host: '', host_id: null, about: '', job: undefined, report: undefined, status: IDLE});
  const p = await openJob(t, makeJob(), {boot: {page: 'suites'}, suites: {suites: [suite({report: report({problems: [problem(), typical]})}), empty], total: 2, per_page: 50}});
  assert.deepEqual(p.texts('.sus th'), ['#', 'Suite', 'Env profile', 'Verdicts', 'Latest problem', 'Typical problem', 'Charts to decide', 'Lines with expectations', 'Verdicts from']);
  const [a, b] = p.rows();
  assert.deepEqual(a, ['1', 'orders <i>6 runs, 4 main', 'smalllab-1, 8 CPUs, 16 GB', 'CESDWNLThe last run, #9, ended early', 'Write group: Datasince #7', 'Write group: Errors3 of 4 runs', '1', '50%', '#71 day ago']);
  assert.deepEqual(b.slice(1, 4), ['new6 runs, 4 main', 'No profileHost not known', 'No results yet']);
  assert.equal(p.d.querySelector('.sus tbody a[href*="check="]').getAttribute('href'), '/1/job/7#check=3.Write%20group'); assert.deepEqual(p.errors, []);
});

test('the page of a suite: problems with their history, charts, coverage and runs', async t => {
  const line = more => ({group: 'Write group', tag: 'Write, 8 workers', metrics: 'ms', less_better: true, axis: 3, unit: 'events', answers: 'pppdeme', expects: true, expected: 'flat, within 10%', from: '1000 events', to: '2000 events', points: 2, texts: ['', '', '', '40 ms', '', '', ''],
    load: [{what: 'CPU', op: '<', bound: 50, unit: '%', guard: false, answer: 'p', value: 31, because: 'Writes wait'}], history: ['pppdeme'], values: [40, 30], noise: .02, problem: null, ratio: 1.33, ...more});
  const lines = [line(), line({tag: 'Read', group: 'Read group', answers: 'epeeeee', expects: false, expected: '', load: [], ratio: 1, noise: null, texts: ['', '', '', '', '', '', '']})];
  const run = (id, more) => ({id, title: `Run ${id}`, product_ver: 'v2', end: ago(40), duration: 60, tests_total: 5, tests_errors: 0, status: IDLE, main: true, ...more});
  const data = {...suite(), others: [{id: 12, profile: {name: 'large'}, host: 'lab-2', about: '', runs: 1, job: 11}], lines, history: [run(7, {strip: 'pppdeme', noise: {jobs: [6], typical: .013}}), run(6, {strip: 'ppppeme', noise: {jobs: [], typical: null}}), run(5, {main: false})]};
  const p = await openJob(t, makeJob(), {boot: {page: 'suite', id: 4}, suite: data}), body = () => p.text(p.d.querySelector('.page'));
  assert.deepEqual(p.texts('.tabsr button'), ['Problems, 1 chart to decide', 'Charts 2', 'Coverage', 'Runs 6']);
  assert.ok(body().includes('Decide in job #7') && body().includes('Compare job #7 with #11')); assert.equal(p.text(p.d.querySelector('td .vds')), '✓✓✓✕');   // the newest is on the right
  await p.click('[data-a=tab][data-x=charts]'); assert.ok(body().includes('+33%') && body().includes('CPU < 50 %: OK, 31 %'), body());
  await p.click('[data-a=sf][data-x=e]'); assert.deepEqual(p.texts('.sul .nm'), ['Read']);
  await p.click('[data-a=tab][data-x=cover]'); assert.ok(body().includes('Charts that expect nothing 1 of 2') && body().includes('Connections is expected, but the run has not measured it'), body());
  await p.click('[data-a=tab][data-x=runs]'); assert.deepEqual(p.rows().map(r => r.slice(3, 5)), [['CESDWNL', '1.3%'], ['CESDWNL', 'not known'], ['Too few tests', '']]);
  assert.deepEqual(p.errors, []);
});

const stop = more => ({group: 'G', title: 'Create <i>, rate', tag: 'Create, 64 workers', from: 8, to: 64, gain: 1.137, latency: 6.45, unit: 'worker', ...more});
const scaling = {tests: 34, usual: {from: 8, to: 64, unit: 'worker', tests: 28, gain: 1.1, latency: 6.7}, stops: [stop(), ...Array(28).fill(stop({gain: .95, latency: null}))]};

test('a job says where more workers stop to help, also without a problem', async t => {
  const none = report({strip: 'epeeeee', problems: [], to_decide: 0, scaling}), p = await openJob(t, makeJob({id: 7}), {verdicts: {7: none}}), said = p.text(p.d.querySelector('.vscale'));
  assert.ok(said.includes('Throughput stops growing after 8 workersin 28 of 34 tests'), said);
  assert.ok(said.includes('With 64 workers the throughput is +10%, and the latency is 6.7 times as high, in a typical test. 1 more test stops at another number'), said);
  assert.ok(said.includes('so it can be the limit too') && said.includes('Create <i>, rate8 workers+14% with 64×6.5') && said.includes('−5% with 64'), said);
  assert.ok(p.texts('.vst .va').includes('? Concurrency: stops after 8 workers'));
  const list = await openJob(t, makeJob({id: 7}), {list: [], verdicts: {7: none}}); assert.equal(list.text(list.d.querySelector('[data-go="/1/job/7"]').cells[3]), 'CESDWNLStops scaling after 8 workers');
  const sure = await openJob(t, makeJob({id: 7}), {verdicts: {7: {...none, strip: 'ppeeeee'}}}); assert.ok(sure.text(sure.d.querySelector('.vscale')).includes('The load client had room'));
  const unsure = await openJob(t, makeJob({id: 7}), {verdicts: {7: {...none, strip: 'npeeeee'}}}); assert.ok(unsure.text(unsure.d.querySelector('.vscale')).includes('Some checks of the load client or of the computer have failed'));
  const quiet = await openJob(t, makeJob({id: 7}), {verdicts: {7: report({scaling: {tests: 3, usual: null, stops: []}})}}); assert.equal(quiet.d.querySelector('.vscale'), null);
  assert.deepEqual(p.errors, []);
});

test('a run that broke is told first and once', async t => {
  const broken = problem({kind: 'broken', check: 1, text: 'from this test, at 2000 events, 141 results have errors, in 141 charts'}), p = await openJob(t, makeJob({id: 7}), {verdicts: {7: report({problems: [broken, problem()], scaling})}});
  assert.deepEqual([...p.d.querySelectorAll('.vsay')].map(e => p.text(e.querySelector('b'))), ['The run broke', 'Throughput stops growing after 8 workers', 'Write group: Data']);
  assert.ok(p.text(p.d.querySelector('.vsay')).includes('141 results have errors, in 141 charts')); assert.ok(p.d.querySelector('.vsay [data-x="bug.0"]'));
  await p.click('[data-a=vo]'); assert.equal([...p.d.querySelectorAll('.vsay b')].filter(b => p.text(b) === 'The run broke').length, 1);
  assert.deepEqual(p.errors, []);
});

test('the verdicts say if the charts have no limits', async t => {
  const said = async more => p1((await openJob(t, makeJob({id: 7}), {verdicts: {7: report(more)}}))), p1 = p => p.text(p.d.querySelector('.vcard'));
  assert.ok((await said({limits: 0})).includes('The suite sets no limits: OK in Start and Data means only that the shape is as expected'));
  assert.ok((await said({limits: 1})).includes('3 of 4 charts have no limit')); assert.ok(!(await said({limits: 4})).includes('no limit'));
});

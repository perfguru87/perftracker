// The verdicts in the list of jobs and on the page of a comparison, and the pages of the suites. The summary of a job is in summary.test.js
import assert from 'node:assert/strict';
import test from 'node:test';
import {makeJob, openJob, running, IDLE} from './page.js';

const problem = more => ({group: 'Write group', check: 4, answer: 'd', reason: '4', kind: 'new', tag: 'Write, 8 workers', text: '40 <b>ms</b> at 2000 events, expected at most 30 ms', tags: ['Write, 8 workers'], run_difference: .021, history: 'dppp', since: {job: 7, ver: 'v2'}, open: true, problem: null, ...more});
const report = more => ({strip: 'peppdemee', groups: [{group: 'Write group', strip: 'peppdemee', lines: 3}, {group: 'Read group', strip: 'pepppeeee', lines: 1}], problems: [problem()], to_decide: 1, lines: 4, expects: 2,
  run_difference: {jobs: [5], typical: .01, worst: .2, worst_tag: 'Read', exact: true}, runs: [7, 6, 5, 4], suite: 4, ...more});
const good = {...report(), strip: 'ppppppppp', groups: [{group: 'Write group', strip: 'ppppppppp', lines: 3}], problems: [], to_decide: 0};
const letters = e => [...e.querySelectorAll('i')].map(i => i.className.slice(2)).join('');

test('the list of jobs has the nine checks and the first problem in words', async t => {
  const p = await openJob(t, makeJob({id: 7}), {list: [makeJob({id: 8}), makeJob({id: 9}), makeJob({id: 10, status: running(null)})], verdicts: {7: report(), 8: good}});
  const cell = id => p.d.querySelector(`[data-go="/1/job/${id}"]`).cells[3];
  assert.equal(p.text(cell(7)), 'TBCEVWNOUVolume scale: new'); assert.equal(letters(cell(7)), 'peppdemee');
  assert.equal(p.text(cell(8)), 'TBCEVWNOUOK'); assert.equal(p.text(cell(9)), ''); assert.equal(p.text(cell(10)), '');
  assert.deepEqual(p.errors, []);
});

const cause = more => ({check: 8, reason: '8:Temporary files', what: 'Temporary files: <b>', op: '=', bound: 0, unit: 'bytes per second', because: 'the memory is enough', failed: 2, of: 4, value: 28311552, at: '2000 events', test: 0, tag: 'Write, 8 workers', group: 'Write group', lines: [['Write group', 'Write, 8 workers', 2, 2, 28311552, '2000 events', 0], ['Read group', 'Read', 1, 2, 5, '1000 events', 0]], bad: 2, open: true, problem: null, ...more});
const guard = cause({check: 2, what: 'CPU: client', op: '<', bound: 90, unit: '%', value: 98.7654, lines: [['Write group', 'Write, 8 workers', 1, 2, 98.7654, '2000 events', 0]], bad: 1, open: false});

test('a comparison says what has changed between the checks', async t => {
  const p = await openJob(t, makeJob({id: 7}), {comparison: {id: 3, title: 'Two', jobs: [makeJob({id: 8})]}, verdicts: {7: {...good, lines_run_difference: [['Write group', 'Write, 8 workers', .1], ['Read group', 'Read', .1]]}, 8: report()}});
  assert.deepEqual([...p.d.querySelectorAll('.cver .vds')].map(letters), ['ppppppppp', 'peppdemee']);
  assert.deepEqual(p.texts('.cver .vsay').map(x => x.replace(/^\S+ /, '')), ['Worse: Write group, Volume scale. 40 <b>ms</b> at 2000 events, expected at most 30 ms']);
  assert.ok(p.text(p.d.querySelector('.cver')).endsWith('B differs from A by less than the usual difference between runs in 2 of 2 charts where it is known'), p.text(p.d.querySelector('.cver')));
  assert.deepEqual(p.errors, []);
});

const ago = h => new Date(Date.now() - h * 3600e3).toISOString();
const suite = more => ({id: 4, project: {id: 1, name: 'Project'}, name: 'orders <i>', title: 'T', profile: {name: 'small'}, host: 'lab-1', host_id: 2, about: '8 CPUs, 16 GB', runs: 6, main: 4, last: ago(1), last_job: 9, status: {name: 'ABORTED'}, job: {id: 7, end: ago(30)}, report: report(), ...more});

test('all suites: the checks, the latest and the typical problem', async t => {
  const typical = problem({kind: 'typical', check: 0, history: 'dddp', since: {job: 5, ver: ''}, open: false}), empty = suite({id: 5, name: 'new', profile: null, host: '', host_id: null, about: '', job: undefined, report: undefined, status: IDLE, jobs: 2});
  const p = await openJob(t, makeJob(), {boot: {page: 'suites'}, suites: {suites: [suite({suite_ver: '2', description: 'Tests of orders', profiles: ['small', 'large'], deployments: [], jobs: 6, report: report({problems: [problem(), typical]})}), empty], total: 2, per_page: 50}});
  assert.deepEqual(p.texts('.sus th'), ['Suite', 'Infra profiles', 'Deployments', 'Verdicts', 'Problem', 'To decide', 'Jobs', 'Last job']);
  const [a, b] = p.rows();
  assert.deepEqual(a, ['orders <i> v2Tests of orders', 'smalllarge', '–', 'TBCEVWNOUThe last run, #9, ended early', 'Write group: Volume scalesince #7', '1', '6', '#91 h ago']);
  assert.deepEqual(b, ['new', '–', '–', 'No results yet', '–', '', '2', '#91 h ago']);
  assert.equal(p.d.querySelector('.sus a[href*="#type="]').getAttribute('href'), '/1/job/#type=orders%20%3Ci%3E');
  assert.equal(p.d.querySelector('.sus tbody a[href*="check="]').getAttribute('href'), '/1/job/7#check=4.Write%20group'); assert.deepEqual(p.errors, []);
});

test('the page of a suite: problems with their history, charts, coverage and runs', async t => {
  const line = more => ({group: 'Write group', tag: 'Write, 8 workers', metrics: 'ms', less_better: true, axis: 3, unit: 'events', answers: 'peppdemee', expects: true, expected: 'flat, within 10%', from: '1000 events', to: '2000 events', points: 2, texts: ['', '', '', '40 ms', '', '', '', ''],
    load: [{what: 'CPU', op: '<', bound: 50, unit: '%', guard: false, answer: 'p', value: 31, because: 'Writes wait'}], history: ['peppdemee'], values: [40, 30], variation: .034, run_difference: .02, problem: null, ratio: 1.33, ...more});
  const lines = [line(), line({tag: 'Read', group: 'Read group', answers: 'peeeeeeee', expects: false, expected: '', load: [], ratio: 1, variation: null, run_difference: null, texts: ['', '', '', '', '', '', '', '', '']})];
  const run = (id, more) => ({id, title: `Run ${id}`, product_ver: 'v2', end: ago(40), duration: 60, tests_total: 5, tests_errors: 0, status: IDLE, main: true, ...more});
  const data = {...suite(), others: [{id: 12, profile: {name: 'large'}, host: 'lab-2', about: '', runs: 1, job: 11}], lines, history: [run(7, {strip: 'peppdemee', run_difference: {jobs: [6], typical: .013}}), run(6, {strip: 'pepppemee', run_difference: {jobs: [], typical: null}}), run(5, {main: false})]};
  const p = await openJob(t, makeJob(), {boot: {page: 'suite', id: 4}, suite: data, hash: '#tab=sum'}), body = () => p.text(p.d.querySelector('.page'));
  assert.deepEqual(p.texts('.tabsr button'), ['Tests 0', 'Problems, 1 chart to decide', 'Charts 2', 'Coverage', 'Runs 6']);
  assert.ok(body().includes('Decide in job #7') && body().includes('Compare job #7 with #11')); assert.equal(p.text(p.d.querySelector('td .vds')), '✓✓✓✕');   // the newest is on the right
  await p.click('[data-a=tab][data-x=charts]'); assert.ok(body().includes('+33%') && body().includes('CPU < 50 %: OK, 31 %'), body());
  await p.click('[data-a=sf][data-x=e]'); assert.deepEqual(p.texts('.sul .nm'), ['Read']);
  await p.click('[data-a=tab][data-x=cover]'); assert.ok(body().includes('Charts that expect nothing 1 of 2') && body().includes('Connections is expected, but the run has not measured it'), body());
  await p.click('[data-a=tab][data-x=runs]'); assert.deepEqual(p.rows().map(r => r.slice(3, 5)), [['TBCEVWNOU', '1.3%'], ['TBCEVWNOU', 'not known'], ['Too few tests', '']]);
  assert.deepEqual(p.errors, []);
});

test('the page of a suite tells one reason once too, and leads to its evidence', async t => {
  const problems = ['Write group', 'Read group'].map(group => problem({group, check: 8, text: 'x'}));
  const data = {...suite({report: report({strip: 'penppeeed', problems: [problem(), problem({kind: 'fixed', answer: 'p', open: false}), ...problems], causes: [cause(), guard]})}), others: [], lines: [], history: []};
  const p = await openJob(t, makeJob(), {boot: {page: 'suite', id: 4}, suite: data, hash: '#tab=sum'}), rows = [...p.d.querySelectorAll('.page table tbody tr')].slice(0, 3).map(x => [...x.cells].map(c => p.text(c)));
  assert.deepEqual(rows.map(x => x[2]), ['Newsince #7 v2', 'Out of its bound', 'Warning']); assert.ok(rows[1][0].includes('In 2 charts. The worst result is 27.0 MB per second'), rows[1][0]);
  assert.deepEqual([...p.d.querySelectorAll('tbody a[href*="check="]')].map(a => a.getAttribute('href').split('#')[1]), ['check=4.Write%20group', 'check=8.*', 'check=2.*']);
  assert.equal(p.d.querySelector('.vcard a').getAttribute('href'), '/1/job/7#check=0.*'); assert.deepEqual(p.errors, []);
});

const stop = more => ({group: 'G', title: 'Create <i>, rate', tag: 'Create, 64 workers', from: 8, to: 64, gain: 1.137, latency: 6.45, unit: 'worker', ...more});
const scaling = {tests: 34, usual: {from: 8, to: 64, unit: 'worker', tests: 28, gain: 1.1, latency: 6.7}, stops: [stop(), ...Array(28).fill(stop({gain: .95, latency: null}))]};

const suitePageWith = (t, more) => openJob(t, makeJob(), {hash: '#tab=sum', boot: {page: 'suite', id: 4}, suite: {...suite({report: report(more)}), others: [], lines: [], history: []}});

test('the page of a suite says where more workers stop to help, also without a problem', async t => {
  const none = {strip: 'peeeeeeee', problems: [], to_decide: 0, scaling}, p = await suitePageWith(t, none), said = p.text(p.d.querySelector('.vscale'));
  assert.ok(said.includes('Throughput stops growing after 8 workersin 28 of 34 tests'), said);
  assert.ok(said.includes('With 64 workers the throughput is +10%, and the latency is 6.7 times as high, in a typical test. 1 more test stops at another number'), said);
  assert.ok(said.includes('so it can be the limit too') && said.includes('Create <i>, rate8 workers+14% with 64×6.5') && said.includes('−5% with 64'), said);
  assert.ok(p.texts('.vst .va').includes('? Concurrency: stops after 8 workers'));
  const list = await openJob(t, makeJob({id: 7}), {list: [], verdicts: {7: report(none)}}); assert.equal(list.text(list.d.querySelector('[data-go="/1/job/7"]').cells[3]), 'TBCEVWNOUStops scaling after 8 workers');
  const sure = await suitePageWith(t, {...none, strip: 'pepeeeeee'}); assert.ok(sure.text(sure.d.querySelector('.vscale')).includes('The load client had room'));
  const unsure = await suitePageWith(t, {...none, strip: 'peneeeeee'}); assert.ok(unsure.text(unsure.d.querySelector('.vscale')).includes('Some checks of the load client or of the computer have failed'));
  const quiet = await suitePageWith(t, {scaling: {tests: 3, usual: null, stops: []}}); assert.equal(quiet.d.querySelector('.vscale'), null);
  assert.deepEqual(p.errors, []);
});

test('the page of a suite says if the charts have no limits', async t => {
  const said = async more => { const p = await suitePageWith(t, more); return p.text(p.d.querySelector('.vcard')); };
  assert.ok((await said({limits: 0})).includes('The suite sets no limits: OK in Volume scale means only that the shape is as expected'));
  assert.ok((await said({limits: 1})).includes('3 of 4 charts have no limit')); assert.ok(!(await said({limits: 4})).includes('no limit'));
});

const fact = more => ({check: 3, what: 'At most 1% of requests fail', real: '0% failed', answer: 'p', own: true, rule: 'errors_allowed', because: 'A client repeats them', group: 'Write group', tag: 'Write, 8 workers', ...more});
const about = {description: 'Tests of <b>orders</b>', source_url: 'https://git.example.com/orders', suite_ver: '3', lib_ver: '0.28.0', code_job: null, described_by: 9,
  options: [{flags: '--batch', value: 'N', default: '100', help: 'Rows <i>', group: 'Load'}, {flags: '--quick', help: 'A short run', group: 'Load'}, {flags: '--profile', choices: ['small', 'large']}],
  profiles: [{name: 'small', about: 'A small VM', default: true, containers: [{name: 'server', cpus: 2, memory_gb: 4}, {name: 'client', external: true}], jobs: 5, last_job: 9}, {name: 'old', told: false, jobs: 1, last_job: 3}, {name: 'large', containers: [], jobs: 0, last_job: null}],
  deployments: [{name: 'cluster', about: '', components: [{role: 'server', name: 'Shop', version: '2', mode: 'cluster', instances: 3, uses: ['database']}], jobs: 6, last_job: 9}]};
const described = more => ({...suite(), jobs: 6, others: [], lines: [], history: [], suite: about, last_jobs: [9, 7].map(id => ({id, title: `Run ${id}`, end: ago(id), status: IDLE, tests_errors: id === 7 ? 2 : 0, profile: 'small', deployment: 'cluster'})),
  tests: [{group: 'Write', title: 'Write <i>', about: 'Writes orders', commands: ['k6 run write.js', 'k6 run write.js -e N=2'], commands_total: 3, charts: 2, facts: [fact(), fact({own: false, because: '', what: 'No jumps', real: 'a jump at 2000 events', answer: 'd', check: 4})],
    jobs: [{id: 9, end: ago(9), product_ver: 'v3', errors: 0, answers: 'peppdemee'}, {id: 7, end: ago(30), product_ver: 'v2', errors: 2, answers: null}]}, {group: 'Read', title: 'Read', about: '', commands: [], commands_total: 0, charts: 1, facts: [], jobs: []}], ...more});

test('the page of a suite tells what it is, and what it can run with', async t => {
  const p = await openJob(t, makeJob(), {boot: {page: 'suite', id: 4}, suite: described()}), body = p.text(p.d.querySelector('.page'));
  assert.equal(p.text(p.d.querySelector('.sud')), 'Tests of <b>orders</b>');
  assert.equal(p.text(p.d.querySelector('.jtops > section')), 'SuiteVersion: v3perftracker-lib: v0.28.0Source code ↗');
  assert.equal(p.d.querySelector('.jtops a[href*="#type="]').getAttribute('href'), '/1/job/#type=orders%20%3Ci%3E');
  const jobs = p.d.querySelectorAll('.jtops > section')[1]; assert.ok(p.text(jobs).startsWith('Jobs6 jobs executed in 1 environment'), p.text(jobs));
  assert.deepEqual([...jobs.querySelectorAll('.ljt a')].map(a => a.getAttribute('href')), ['/1/job/9', '/1/job/7']); assert.deepEqual(p.texts('.ljt .jbad'), ['2 errors']);
  // The longer list goes down: three profiles with two containers are rows, one deployment is a column
  const table = id => [...p.d.querySelectorAll(`#${id} tr`)].map(r => [...r.cells].map(p.text));
  assert.deepEqual(table('profiles'), [['Name', 'server', 'client', 'Jobs'], ['small defaultA small VM', '2 CPU, 4 GB', 'no limitsnot run by the suite', '5, last #9'], ['old from a job', '–', '–', '1, last #3'], ['large', '–', '–', 'none yet']]);
  assert.deepEqual(table('deployments'), [['Name', 'server', 'Jobs'], ['cluster', 'Shop 2, 3 instances, clusteruses database', '6, last #9']]);
  assert.equal(p.d.querySelector('.opcs').classList.contains('one'), false);
  assert.deepEqual([...p.d.querySelectorAll('.optd tbody tr')].map(r => [...r.cells].map(p.text)), [['--batch N', '100', 'Rows <i>'], ['--quick', '–', 'A short run'], ['--profile', '–', 'One of: small, large']]);
  assert.ok(!body.includes('undefined') && !body.includes('null'), body); assert.deepEqual(p.errors, []);
});

test('the profiles and the deployments are laid out by how many there are', async t => {
  const comps = n => Array.from({length: n}, (_, i) => ({role: `part ${i}`, name: 'x', instances: 1})), at = async more => { const p = await openJob(t, makeJob(), {boot: {page: 'suite', id: 4}, suite: described({suite: {...about, ...more}})}); assert.deepEqual(p.errors, []); return p; };
  const few = await at({deployments: [{name: 'cluster', components: comps(3), jobs: 1, last_job: 9}]});       // the parts go down
  assert.deepEqual([...few.d.querySelectorAll('#deployments tbody tr')].map(r => few.text(r.cells[0])), ['part 0', 'part 1', 'part 2', 'Jobs']);
  const many = await at({deployments: Array.from({length: 9}, (_, i) => ({name: `d${i}`, components: comps(9), jobs: 0}))}); assert.ok(many.d.querySelector('.opcs.one'));
  const none = await at({profiles: [], deployments: []}); assert.ok(none.text(none.d.querySelector('#profiles')).includes('has not told its infra profiles yet'));
});

test('the trends are in percent, with the job that still runs', async t => {
  const st = more => ({...IDLE, ...more}), job = (id, status, answers, more) => ({id, title: `Run ${id}`, end: ago(20 - id), product_ver: `v${id}`, status, running: false, answers, ...more});
  const trend = [job(10, st({name: 'RUNNING', percent: 40, done: 4, total: 10}), ['peppdppee', 'pppppppee'], {running: true}), job(9, st({name: 'CANCELLED', percent: 25, done: 1, total: 4}), ['peupdppee']), job(8, IDLE, ['peppdppee', 'peppdppee', 'ppmpnppee', 'pppppppee'])];
  const p = await openJob(t, makeJob(), {boot: {page: 'suite', id: 4}, suite: described({trend})}), says = p.d.querySelectorAll('.vtr .trb'), label = (i, k) => says[i * 3 + k].getAttribute('aria-label');
  assert.equal(p.text(p.d.querySelector('.vtr h3')), 'Verdict trends 2 last jobs, #8 to #9 #10 is running, 40%'); assert.equal(says.length, 27);
  assert.equal(label(4, 0), 'Volume scale, Fails: #8 75%; #9 100%; #10 50%, running'); assert.equal(label(2, 1), 'Load client, Unsure: #8 25%; #9 100%; #10 0%, running');
  assert.deepEqual([...says[12].querySelectorAll('a')].map(e => [e.firstChild.style.height, e.classList.contains('run')]), [['75%', false], ['100%', false], ['50%', true]]);
  // The numbers are of the last job that has ended
  assert.deepEqual([...p.d.querySelectorAll('.vtr .vn')].map(e => [p.text(e), e.className, e.getAttribute('href')]).filter(x => x[1] !== 'vn a-e').slice(0, 2), [['100%', 'vn a-u', '/1/job/9#cols=..u......'], ['100%', 'vn a-d', '/1/job/9#cols=....w....']]);
  assert.match(p.text(await p.hover('.vtr .trb .t-w')), /^#8: Volume scale, fails75%: 3 of 4 tests with resultsv8, \d{4}-\d\d-\d\d \d\d:\d\d(:\d\d)?$/);
  assert.ok(p.hint('.vtr .trb .run.t-w').includes('It is running, 40% is done'));
  // A job without a progress that has completed has done everything
  assert.deepEqual([...p.d.querySelectorAll('.tds a')].map(e => [p.text(e), e.className, e.querySelector('i').style.height]), [['100%#8', '', '100%'], ['25%#9', 'cut', '25%'], ['40%#10', 'run', '40%']]);
  const paused = await openJob(t, makeJob(), {boot: {page: 'suite', id: 4}, suite: described({trend: [{...trend[0], status: {...trend[0].status, name: 'PAUSED'}}]})}); assert.equal(paused.text(paused.d.querySelector('.trn')), '#10 is paused, 40%');
  const busy = await openJob(t, makeJob(), {boot: {page: 'suite', id: 4}, suite: described({running: [{...described().last_jobs[0], id: 10, status: {...trend[0].status, name: 'PAUSED', pause_by: 'admin'}}]})});
  assert.deepEqual([...busy.d.querySelectorAll('.ljt tr')].map(r => busy.text(r.cells[0])), ['#10', '#9', '#7']); assert.match(busy.text(busy.d.querySelector('.ljt tr')), /Paused, 40%.*now$/);
  const none = await openJob(t, makeJob(), {boot: {page: 'suite', id: 4}, suite: described({trend: []})}); assert.equal(none.d.querySelector('.vtr'), null);
  const first = await openJob(t, makeJob(), {boot: {page: 'suite', id: 4}, suite: described({trend: [job(10, st({name: 'RUNNING', percent: 0}), [], {running: true})]})});
  assert.deepEqual(first.texts('.tds a'), ['0%#10']); assert.deepEqual([...p.errors, ...none.errors, ...first.errors], []);
});

test('a test of a suite opens under its row, with its command lines, expectations and last jobs', async t => {
  const p = await openJob(t, makeJob(), {boot: {page: 'suite', id: 4}, suite: described()}), rows = () => [...p.d.querySelectorAll('.stt > tbody > tr:not(.stx)')].map(r => [...r.cells].map(p.text));
  assert.deepEqual(rows(), [['Write <i>Write', 'Writes orders', '2 expectations1 own, 1 standard', 'TBCEVWNOU#9 9 h ago'], ['Read', '', '0 expectations0 own, 0 standard', '']]);
  assert.equal(p.d.querySelector('.stx'), null); await p.click('button[data-a=stest][data-x="0"]');
  const x = p.d.querySelector('.stx'); assert.equal(p.d.querySelector('.stt .tg').getAttribute('aria-expanded'), 'true'); assert.match(p.hash(), /test=/);
  assert.deepEqual([...x.querySelectorAll('.cmdl code')].map(p.text), ['k6 run write.js', 'k6 run write.js -e N=2']); assert.ok(p.text(x).includes('and 1 more'));
  assert.deepEqual([...x.querySelectorAll('table')[0].tBodies[0].rows].map(r => [...r.cells].map(p.text)), [['Errors', 'At most 1% of requests failBecause a client repeats them', 'Own', '✓ 0% failed'], ['Volume scale', 'No jumps', 'Standard', '✕ fail a jump at 2,000 events']]);
  assert.deepEqual([...x.querySelectorAll('table')[1].tBodies[0].rows].map(r => p.text(r)), ['#9TBCEVWNOUv39 h ago', '#7 2 errorsv21 day ago']);
  await p.click('button[data-a=stest][data-x="0"]'); assert.equal(p.d.querySelector('.stx'), null);
  await p.type('[data-f=stq]', 'read'); assert.deepEqual(rows().map(r => r[0]), ['Read']); assert.deepEqual(p.errors, []);
});

test('a suite of an older library says what is missing', async t => {
  const empty = {description: '', source_url: '', suite_ver: '', lib_ver: '', code_job: null, options: [], profiles: [], deployments: []};
  const p = await openJob(t, makeJob(), {boot: {page: 'suite', id: 4}, suite: described({suite: empty, tests: [], last_jobs: [], report: undefined, job: undefined})}), body = p.text(p.d.querySelector('.page'));
  for (const s of ['The suite has no description', 'perftracker-lib: not known', 'Source code not known', 'has not told its infra profiles yet', 'has not told its deployments yet', 'has not told its options yet']) assert.ok(body.includes(s), s);
  assert.deepEqual(p.errors, []);
});

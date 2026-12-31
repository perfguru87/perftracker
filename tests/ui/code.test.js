// The window with the source code of the suite: from a rule of a test, and from the command line of a test
import assert from 'node:assert/strict';
import {test} from 'node:test';
import {makeJob, openJob} from './page.js';

const PY = `# the rules
SCALING = ptScaling(until=8, efficiency=0.5)
GUARDS = [
    ptExpect("CPU: client", "throttled", "<", 1),
]


def write(name):
    """Two
    lines <b>"""
    return ptStep(name, scaling=SCALING)
`, JS = `import http from 'k6/http';
import { run } from './pt.js';
export default () => run(\`a \${1}
b\`, 10 / 2, /a\\/b"/g); // the end
`;
const CODE = {version: 1, files: [{path: 'perf/suite.py', language: 'python', text: PY}, {path: 'perf/k6/create.js', language: 'javascript', text: JS}, {path: 'perf/k6/pt.js', language: 'javascript', text: 'export function run(a) {}\n'}],
  charts: [{group: 'Write group', tag: 'Write, 8 workers', rules: {test: [[0, 11, 11, '']], scaling: [[0, 2, 2, 'SCALING'], [0, 11, 11, '']], 'expect: CPU: client: throttled': [[0, 4, 4, '']]}}],
  scripts: [{container: 'perf_client', seen: '/scripts/create.js', file: 1}]};
const fact = more => ({check: 4, what: 'at least 4 times', real: '2 times', answer: 'd', own: true, rule: 'scaling', because: '', at: null, group: 'Write group', tag: 'Write, 8 workers', metrics: 'events/sec', lines: 1, bad: 1, load: null, background_load: null, ...more});
const FACTS = [fact(), fact({check: 2, what: 'Almost no request fails', own: false, rule: 'errors_allowed'}), fact({check: 0, what: 'CPU: client: throttled < 1', rule: 'expect: CPU: client: throttled'})];

async function open(t, {code = CODE, hash = '', cmdline = "docker exec -e A=1 perf_client k6 run -e URL=http://x/a.js /scripts/create.js", ...more} = {}) {
  const job = makeJob({change: {4: {binary: '', cmdline}}});
  if (code) { job.meta.artifacts = [{uuid: 'src', filename: 'code.json', kind: 'source', mime: 'application/json', size: 9, description: '', uploaded_dt: 'a'}]; job.files.src = JSON.stringify(code); }
  const p = await openJob(t, job, {hash, summary: {rows: [{group: 'Write group', title: 'Write', answers: 'peepdeeee', charts: [['Write group', 'Write', 'events/sec']], problems: [], facts: FACTS}], broken: null, to_decide: 0, moments: [], runs: []}, ...more});
  return p;
}
const rule = async (p, n) => { await p.click('[data-a=srow]'); await p.click(`[data-a=rcode][data-x="${n}"]`); };
const on = p => p.texts('.cdl1 .on'), file = p => p.text(p.d.querySelector('.cdh .mono'));

test('a rule shows where the suite configures it, and where the test uses it', async t => {
  const p = await open(t, {hash: '#tab=sum'}); await rule(p, 0);
  assert.equal(p.text(p.d.querySelector('.dlg h1')), 'Concurrency scale: at least 4 times'); assert.equal(file(p), 'perf/suite.py');
  assert.deepEqual(p.texts('.cdp button'), ['Rule SCALING, suite.py:2', 'Test suite.py:11']); assert.deepEqual(on(p), ['SCALING = ptScaling(until=8, efficiency=0.5)']);
  await p.click('[data-a=cplace][data-x="1"]'); assert.deepEqual(on(p), ['return ptStep(name, scaling=SCALING)']);
  await p.click('.cdl1 .on [data-a=cgo]'); assert.deepEqual(on(p), ['SCALING = ptScaling(until=8, efficiency=0.5)']);
  await p.click('.dlg [data-a=cancel]'); assert.equal(p.d.querySelector('.dlg'), null); assert.ok(p.d.querySelector('.srd'));
});

test('a guard, and a rule that the suite does not set', async t => {
  const p = await open(t, {hash: '#tab=sum'}); await rule(p, 2); assert.deepEqual(on(p), ['ptExpect("CPU: client", "throttled", "<", 1),']);
  await p.click('.dlg [data-a=cancel]'); await p.click('[data-a=rcode][data-x="1"]');
  assert.match(p.text(p.d.querySelector('.cdn')), /^The suite does not set this rule, so it is a default of PerfTracker.*errors_allowed=0.01/); assert.deepEqual(on(p), ['return ptStep(name, scaling=SCALING)']);
});

test('the command line of a test leads to its script, with the container', async t => {
  const p = await open(t, {hash: '#tab=charts&g=0&k=1&i=1&o=1'}), b = p.d.querySelector('.cdb'); assert.equal(p.text(b), 'View test code: perf_client /scripts/create.js');
  await p.click('.cdb'); assert.equal(file(p), 'perf/k6/create.js'); assert.equal(p.text(p.d.querySelector('.dlg .mu')), 'Container perf_client, script /scripts/create.js');
  assert.deepEqual(p.texts('.cdt .cdd'), ['perf', 'perf/k6']); assert.deepEqual(p.texts('.cdt .cdf'), ['suite.py', 'create.js', 'pt.js']);
  await p.click('.cdl1 [data-a=cgo]'); assert.equal(file(p), 'perf/k6/pt.js'); assert.deepEqual(on(p), ['export function run(a) {}']);
});

test('the colors of Python and JavaScript, and strings of several lines', async t => {
  const p = await open(t, {hash: '#tab=charts&g=0&k=1&i=1&o=1'}); await p.click('.cdb'); const all = c => p.texts(`.cdl1 ${c}`);
  assert.deepEqual(all('.k-s'), ["'k6/http'", "'./pt.js'", '`a ${1}', 'b`', '/a\\/b"/g']); assert.deepEqual(all('.k-c'), ['// the end']); assert.ok(all('.k-k').includes('import')); assert.deepEqual(all('.k-m'), ['10', '2']);
  await p.click('[data-a=cfile][data-x="0"]'); assert.deepEqual(all('.k-c'), ['# the rules']); assert.ok(all('.k-s').includes('"""Two') && all('.k-s').includes('lines <b>"""')); assert.deepEqual(all('.k-n'), ['write']);
  assert.equal([...p.d.querySelectorAll('.cdl1 > div')].map(e => e.textContent.replace(/^ $/, '')).join('\n') + '\n', PY); assert.equal(p.d.querySelector('.cdl1 b'), null);
});

test('the search looks in all files', async t => {
  const p = await open(t, {hash: '#tab=charts&g=0&k=1&i=1&o=1'}); await p.click('.cdb'); await p.type('[data-f="dlg.q"]', 'scaling=');
  assert.deepEqual(p.texts('.cdt button'), ['11 return ptStep(name, scaling=SCALING)']); await p.click('.cdt button'); assert.equal(file(p), 'perf/suite.py'); assert.equal(p.d.querySelectorAll('.cdl1 .hit').length, 1);
});

test('a job without the code says why, and a command without a script has no link', async t => {
  const p = await open(t, {hash: '#tab=sum', code: null}); await rule(p, 0); assert.match(p.text(p.d.querySelector('.dlg')), /This job has no source code of its suite.*perftrackerlib 0\.24/);
  const p2 = await open(t, {hash: '#tab=charts&g=0&k=1&i=1&o=1', cmdline: 'k6 run --help'}); assert.equal(p2.d.querySelector('.cdb'), null);
  const p3 = await open(t, {hash: '#tab=charts&g=0&k=1&i=1&o=1', cmdline: 'python "other test.py"'}); await p3.click('.cdb'); assert.match(p3.text(p3.d.querySelector('.cdn')), /^The file other test.py is not in the code/);
});

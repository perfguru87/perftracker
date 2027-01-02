// The summary of a job: a row for each test with its answers, the filters of the columns, and the opened row with all expectations
import assert from 'node:assert/strict';
import test from 'node:test';
import {fullRow, makeJob, openJob} from './page.js';

const layout = p => p.d.defaultView.Object.defineProperties(p.d.defaultView.HTMLElement.prototype, {clientWidth: {get: () => 800, configurable: true}, clientHeight: {get: () => 300, configurable: true}});
const fact = more => ({check: 4, what: 'It stays flat, within 20%', real: '400 events/sec at 2000 events, expected at most 360', answer: 'd', own: true, because: 'an <index>', at: '2000 events', group: 'Write group', tag: 'Write, 8 workers', metrics: 'events/sec', lines: 3, bad: 1, load: null, background_load: null, ...more});
const load = more => ({what: 'CPU: client', op: '<', bound: 90, unit: '%', because: '', guard: true, value: 98.7654, test: 3, at: '1000 events', answer: 'd', failed: 1, of: 2, near: false, points: [['1000 events', 98.7654, 3, 1], ['2000 events', 31, 4, 0]], ...more});
const decision = more => ({check: 4, answer: 'd', reason: '4', text: '400 at 2000 events', tag: 'Write, 8 workers', kind: 'first', tests: [['Write group', 'Write, 8 workers'], ['Write group', 'Write, 64 workers']], since: {job: 5, ver: 'v1'}, open: true, problem: null, ...more});
const WRITE = {group: 'Write group', title: 'Write', answers: 'penddpeee', charts: [['Write group', 'Write', 'events/sec']], problems: [decision()], facts: [
  fact({check: 2, what: 'CPU: client < 90%', real: 'At most 98.8% at 1000 events. Out of the bound in 1 of 2 results', answer: 'n', at: '1000 events', load: load()}),
  fact({check: 0, what: 'Memory < 90%', real: 'At most 10% at 1000 events', answer: 'p', own: false, because: ''}), fact({check: 3, what: 'At most 0.01% of the requests fail', real: '3 of 100 requests', own: false, because: ''}), fact(),
  fact({check: 5, what: 'With 8 workers at least 4 times the rate', real: 'With 8 workers it is 4.2 times', answer: 'p', own: false, because: ''})]};
const quiet = {quiet: false, wait: 4, after: 'Write', limit: {cpu: .2, disk: 5e6}, samples: [[.3, 1.5, 0], [.6, .1, 0]], at: '2000 events', test: 8};
const READ = {group: 'Read group', title: 'Read', answers: 'pnpppeeeu', charts: [['Read group', 'Read', 'ms, p95']], problems: [], facts: [fact({check: 1, what: 'Quiet before each test', real: '1 of 2 tests started too early', answer: 'n', group: 'Read group', tag: 'Read', lines: 1, background_load: [quiet]}), fact({check: 7, what: 'Disk', real: 'Not measured', answer: 'm', at: null, group: 'Read group', tag: 'Read', lines: 1})]};
const summary = more => ({rows: [WRITE, READ], broken: null, to_decide: 1, moments: [], runs: [7, 5], ...more});
const open = async (t, o = {}) => { const p = await openJob(t, makeJob({id: 7}), {summary: summary(o.summary), ...o.page}); layout(p); return p; };
const shown = p => p.texts('.srr .nm'), row = (p, id = 'Write group|Write') => p.click(`.srr .nm[data-x="${id}"]`), status = p => [...p.d.querySelectorAll('.srx tbody tr[data-r]')].map(r => [...r.cells].map(p.text));

test('the summary opens first: a row for each test, and a badge for each answer', async t => {
  const p = await open(t); assert.deepEqual(p.texts('[data-a=tab][aria-pressed=true]'), ['Summary']); assert.equal(p.hash(), '');
  assert.deepEqual(p.texts('.srt > thead tr:first-child th'), ['Test', 'Test env', 'Background load', 'Load client', 'Errors', 'Volume scale', 'Concurrency', 'Connections', 'Noise', 'Custom check']);
  assert.deepEqual([...p.d.querySelectorAll('.srr')].map(r => [...r.cells].slice(1).map(p.text)), [['✓', '–', '! warning', '✕ fail', '✕ fail', '✓', '–', '–', '–'], ['✓', '! warning', '✓', '✓', '✓', '–', '–', '–', '? unsure']]);
  assert.deepEqual(p.texts('[data-a=show]'), ['All tests 2', 'Failed 1', 'Failed or warning 2', 'Unsure 1', 'Problems 0', 'Ignored 0']);
  assert.equal(p.d.querySelector('.vcard'), null); assert.equal(p.d.querySelector('.pc'), null); assert.deepEqual(p.errors, []);   // no cards of the verdicts
});

test('the verdicts by check: how many tests fail, are unsure or have no answer, and a click shows them', async t => {
  const p = await open(t), rows = () => [...p.d.querySelectorAll('.vsum tbody tr')].map(r => [...r.cells].map(p.text));
  assert.equal(p.text(p.d.querySelector('.vsum h3')), 'Verdicts by check 2 tests'); assert.deepEqual(p.texts('.vsum thead th'), ['#', 'Expectation', 'Fails', 'Problems', 'Unsure', 'No answer']);
  assert.deepEqual(rows(), [['1', 'Test env', '0', '0', '0', '0'], ['2', 'Background load', '150%', '0', '0', '150%'], ['3', 'Load client', '150%', '0', '0', '0'], ['4', 'Errors', '150%', '0', '0', '0'],
    ['5', 'Volume scale', '150%', '0', '0', '0'], ['6', 'Concurrency', '0', '0', '0', '150%'], ['7', 'Connections', '0', '0', '0', '2100%'], ['8', 'Noise', '0', '0', '0', '2100%'], ['9', 'Custom check', '0', '0', '150%', '150%']]);
  for (const [k, cls] of [['w', 'a-d'], ['u', 'a-u'], ['e', 'a-e']]) { const all = [...p.d.querySelectorAll(`.vsum [data-x$=".${k}"]`)]; assert.ok(all.length && all.every(e => e.classList.contains(cls)), k); }   // the colors of the answers
  await p.click('.vsum [data-x="8.u"]'); assert.deepEqual(shown(p), ['Read']); assert.match(p.hash(), /cols=\.{8}u/);
  await p.click('.vsum [data-x="4.w"]'); assert.deepEqual(shown(p), ['Write']); assert.deepEqual(p.errors, []);   // only the last click counts
  await p.view('data'); await p.click('.vsum [data-x="8.u"]'); assert.deepEqual(p.texts('[data-a=tab][aria-pressed=true]'), ['Summary']); assert.deepEqual(shown(p), ['Read']);
});

test('each column has a filter, and a link keeps it', async t => {
  const p = await open(t), col = (i, v) => p.set(`[data-k=col${i}]`, v);
  assert.deepEqual(['col0', 'col4'].map(k => p.texts(`[data-k=${k}] option`).join()), ['All,OK,Unsure,Warning,–,Problem, open,Problem, closed,Ignored', 'All,OK,Unsure,Fail,–,Problem, open,Problem, closed,Ignored']);
  await col(4, 'w'); assert.deepEqual(shown(p), ['Write']); assert.match(p.hash(), /cols=\.{4}w/); assert.ok(p.texts('.srb .mu').includes('1 of 2 tests'));
  await col(2, 'p'); assert.deepEqual(shown(p), []); assert.ok(p.texts('.srt td').includes('No test has these answers'));
  await p.click('[data-a=sclear]'); assert.deepEqual(shown(p), ['Write', 'Read']); assert.equal(p.hash(), '');
  await col(8, 'u'); assert.deepEqual(shown(p), ['Read']); await col(8, 'e'); assert.deepEqual(shown(p), ['Write']); await col(8, '');   // not measured is unsure
  await p.search('rea'); assert.deepEqual(shown(p), ['Read']); await p.search('');
  await p.click('[data-a=show][data-x=fail]'); assert.deepEqual(shown(p), ['Write']);
  const q = await open(t, {page: {hash: '#cols=.w.......'}}); assert.deepEqual(shown(q), ['Read']); assert.deepEqual([...p.errors, ...q.errors], []);
});

test('an opened row has the worst problem, the chart and all expectations', async t => {
  const p = await open(t); await row(p); assert.match(p.hash(), /row=Write/); assert.equal(p.text(p.d.querySelector('.srh h3')), 'Write');
  assert.deepEqual(status(p).map(r => [r[0], r[1], r[4]]), [['1', 'Test env', '✓'], ['2', 'Load client', '! warning'], ['3', 'Errors', '✕ fail'], ['4', 'Volume scale', '✕ fail'], ['5', 'Concurrency', '✓']]);
  assert.deepEqual(p.texts('.srq2 h3'), ['Expectations: 2 of 5 are OK']); assert.equal(p.text(p.d.querySelector('.srn')), 'Not checked: Background load, Connections, Noise');
  assert.deepEqual([...p.d.querySelectorAll('.srn span')].map(e => p.hint(e)), ['The suite does not say if the system was quiet before the tests', 'This test does not keep connections open', 'It needs three results of one line, at three amounts of data']);
  assert.deepEqual([p.texts('.srx tr.on .nm'), p.text(p.d.querySelector('.srx .why.open')).startsWith('PerfTracker default')], [['Errors'], true]);   // the worst one is selected
  await p.click('[data-a=fact][data-x="3"]');              // the selected expectation is on the chart, and says where it is from
  assert.equal(p.d.querySelectorAll('.srd .ch .mkc').length, 1); assert.equal(p.text(p.d.querySelector('.srd .mkt')), '400 events/sec at 2,000 events');
  const why = p.text(p.d.querySelector('.srx .why.open')); assert.ok(['From the suite: an <index>', 'In 1 of 3 lines', 'Since job #5, version v1'].every(x => why.includes(x)), why);
  assert.ok(p.d.querySelector('.srb [data-a=full]')); assert.deepEqual(p.errors, []);
  await row(p); assert.equal(p.d.querySelector('.srd'), null);
});

test('a button next to the enlarging one shows and hides the details of the test', async t => {
  const p = await open(t), b = () => p.d.querySelector('.srb [data-a=rdet]'), side = () => p.d.querySelector('aside.side[data-w=a]'); await row(p);
  assert.equal(p.d.querySelector('.srb [data-a=full]').nextElementSibling, b()); assert.deepEqual([b().getAttribute('aria-expanded'), b().title, side()], ['false', 'Show the details of the test', null]);
  await p.click('.srb [data-a=rdet]'); assert.match(p.text(side().querySelector('h3')), /Write/); assert.deepEqual([b().getAttribute('aria-expanded'), b().title], ['true', 'Hide the details of the test']);
  assert.ok(p.d.querySelector('.srd'));                    // the row stays open
  await p.click('.srb [data-a=rdet]'); assert.equal(side(), null); assert.equal(b().getAttribute('aria-expanded'), 'false');
  await p.click('[data-a=rdet]'); await row(p, 'Read group|Read'); assert.equal(b().getAttribute('aria-expanded'), 'false');   // the sidebar has the other test
  await p.click('.srb [data-a=rdet]'); assert.match(p.text(side().querySelector('h3')), /Read/); await p.click('aside [data-a=l1x]'); assert.equal(side(), null); assert.deepEqual(p.errors, []);
});

test('nothing is selected in a row where all is OK', async t => {
  const p = await open(t, {summary: {rows: [{...WRITE, answers: 'peppppeee', problems: [], facts: WRITE.facts.map(f => ({...f, answer: 'p'}))}]}}); await row(p);
  assert.equal(p.d.querySelector('.srx tr.on'), null); assert.equal(p.d.querySelector('.open .srp'), null); assert.equal(p.d.querySelector('.srh button'), null);
  await p.click('[data-a=fact][data-x="0"]'); assert.equal(p.d.querySelectorAll('.open .srp').length, 1); assert.deepEqual(p.errors, []);
});

test('a limit that is too low makes the test env unsure, and the page tells what to do', async t => {
  const f = fact({check: 0, answer: 'u', what: 'The CPU limit does not hold the product back', real: 'Held back in 2 of 4 results, for example at 2000 events', at: '2000 events', because: 'server uses 99% of its limit', load: load({what: 'Free while a limit is reached: CPU', op: '<=', bound: 40, unsure: true, answer: 'u'})});
  const p = await open(t, {summary: {rows: [{...WRITE, answers: 'ueppppeee', problems: [], facts: [f]}]}}); await row(p);
  const why = p.text(p.d.querySelector('.srx .why.open')); assert.ok(['At 2,000 events: server uses 99% of its limit', 'must not use over 80% of its CPU limit while over 40% of the CPU around it is free', 'raise this limit', 'turn the check off'].every(x => why.includes(x)), why); assert.ok(!why.includes('From the suite'), why);
  const chart = p.text(p.d.querySelector('.open .srp')); assert.match(chart, /Free CPU around a container at its limit.*Over 40%: the limit holds the product back/); assert.deepEqual(p.errors, []);
});

test('the table of the lines: the change, the expected range and the result', async t => {
  const zone = {growth: 'flat', threshold: 20, strict: false, low: [90, 90], high: [110, 110], out: []}, job = makeJob({id: 7, expected: {'Write, 1 worker': zone, 'Write, 8 workers': {...zone, out: [1]}}});
  job.groups[0].flavours[0].grafana = ['http://localhost/g'];
  const p = await openJob(t, job, {summary: summary()}); layout(p); await row(p);
  assert.deepEqual(p.texts('.srl th'), ['', '', 'Line', 'First to last', 'Noise', 'Grafana', 'Show range', 'Result']);
  assert.deepEqual([...p.d.querySelectorAll('.srl tbody tr')].map(r => [p.text(r.cells[2]), p.text(r.cells[7])]), [['1 worker', 'expected'], ['8 workers', '1 out of the range'], ['64 workers', '–']]);
  assert.equal(p.d.querySelectorAll('.srl a.gfl').length, 1); assert.equal(p.d.querySelectorAll('.srl tbody [data-set=rng]').length, 2);
  await p.click('.srl [data-k=rng0]'); assert.match(p.hash(), /norange=0/); assert.equal(p.d.querySelector('.srl [data-k=rng0]').checked, false); assert.equal(p.d.querySelector('.srl [data-k=rng1]').checked, true);
  await p.click('.srl thead input'); assert.doesNotMatch(p.hash(), /norange/); await p.click('.srl thead input'); assert.equal(p.d.querySelectorAll('.srl [data-set=rng]:checked').length, 0); assert.deepEqual(p.errors, []);
});

test('the saturation during the tests of a line', async t => {
  const job = makeJob({id: 7}), node = (name, more) => ({name, uuid: name, id: name, node_type: {name: 'Docker container'}, cpus: 2, ram_mb: 1000, children: [], ...more});
  job.meta.env_node = [node('vm', {node_type: {name: 'Docker VM'}, cpus: 8, ram_mb: 8000, children: [node('perf_server'), node('perf_client')]})];
  const p = await openJob(t, job, {summary: summary()}); layout(p); const asked = [];
  p.serve((m, path) => { const l = /usage\/\?tests=([\d,]+)/.exec(path); if (!l) return; asked.push(l[1]); return {tests: l[1].split(',').map(Number), nodes: {perf_server: {cpu: [1, 1.9]}}, vm: {}, host: {}, api: {}}; });
  await row(p); const card = () => p.d.querySelector('.srd .envc'); assert.ok(p.text(card()).startsWith('Saturation')); assert.deepEqual(asked, ['5,6']);   // the most workers
  const tip = await p.hover('.srd .sg[data-u=cpu]'); assert.ok(p.text(tip).includes('95%') && p.text(tip).includes('at 2,000 events'), p.text(tip));
  await p.click('.srd [data-a=sat][data-x="0"]'); assert.deepEqual(asked, ['5,6', '1,2']);
  assert.equal(card().classList.contains('open'), false); await p.click('.srd [data-a=renv]'); assert.ok(card().classList.contains('open')); assert.equal(p.d.querySelectorAll('.envc.open').length, 1);
  await p.click('.srd [data-a=ev][data-x=charts]'); assert.deepEqual(p.texts('.srd .ec .xa span').slice(0, 2), ['1,000 events', '2,000 events']); assert.deepEqual(p.errors, []);
});

test('the line under the mouse is at the same point of all charts of the row', async t => {
  const job = makeJob({id: 7}), node = (name, more) => ({name, uuid: name, id: name, node_type: {name: 'Docker container'}, cpus: 2, ram_mb: 1000, children: [], ...more});
  job.meta.env_node = [node('vm', {node_type: {name: 'Docker VM'}, cpus: 8, ram_mb: 8000, children: [node('perf_server')]})];
  const p = await openJob(t, job, {summary: summary()}), W = p.d.defaultView; layout(p);
  p.serve((m, path) => { const l = /usage\/\?tests=([\d,]+)/.exec(path); return l ? {tests: l[1].split(',').map(Number), nodes: {perf_server: {cpu: [1, 1.9]}}, vm: {}, host: {}, api: {}} : undefined; });
  await row(p); await p.click('.srd [data-a=split][data-x="1"]'); await p.click('.srd [data-a=ev][data-x=charts]');
  const move = (q, x) => { const e = p.d.querySelector(q); for (const type of ['pointerover', 'pointermove']) e.dispatchEvent(new W.MouseEvent(type, {bubbles: true, clientX: x})); };
  const mains = [...p.d.querySelectorAll('.srs .ch')], curs = () => [...p.d.querySelectorAll('.srd .plot .cur')]; assert.equal(mains.length, 3); assert.ok(curs().length);
  const lines = () => mains.map(e => { const q = e.querySelector('.xh'); return +q.style.opacity ? e._x.xs.findIndex(x => String(x) === q.getAttribute('x1')) : -1; });
  move('.srs .ch', 790); assert.deepEqual(lines(), [1, 1, 1]); assert.ok(curs().every(e => !e.hidden && e.style.left === '100%'), curs().map(e => e.style.left).join());
  move('.srs .ch', 0); assert.deepEqual(lines(), [0, 0, 0]); assert.ok(curs().every(e => !e.hidden && e.style.left === '0%'));
  move('.srd h3', 0); assert.deepEqual(lines(), [-1, -1, -1]); assert.ok(curs().every(e => e.hidden));
  move('.srd .plot[data-ec=cpu]', 0); assert.deepEqual(lines(), [0, 0, 0]); assert.ok(curs().every(e => !e.hidden));   // and from the load to the charts
  move('.srd h3', 0); assert.deepEqual(lines(), [-1, -1, -1]); assert.ok(curs().every(e => e.hidden));
  const ev = p.d.querySelector('.srd .ch[data-ch=ev]'); assert.ok(ev); move('.srs .ch', 0); assert.deepEqual(p.errors, []);
});

test('an unsure answer says what to do', async t => {
  const said = async more => { const p = await open(t, {summary: {rows: [{...WRITE, facts: [fact({answer: 'u', ...more})]}]}}); await row(p); return p.text(p.d.querySelector('.srx .why.open')); };
  assert.ok((await said({check: 2, own: false})).includes('Make the test longer')); assert.ok((await said({check: 2, load: load()})).includes('Give it more room'));
  assert.ok((await said({check: 4, own: false})).includes('how much slower it may be')); assert.ok((await said({check: 5, own: false})).includes('what more workers must give'));
  assert.ok((await said({check: 6})).includes('until it reaches this number')); assert.ok((await said({check: 5})).includes('It is too close to say'));
});

test('the chart of a row can hide lines, and can be split by workers', async t => {
  const p = await open(t); await row(p); const curves = () => p.d.querySelectorAll('.srq1 .ch path.sr:not(.dashed)').length; await p.click('[data-a=fact][data-x="3"]');
  assert.equal(curves(), 3); await p.click('.srd [data-set=hl]'); assert.equal(curves(), 2); assert.equal(p.d.querySelectorAll('.srl tbody tr').length, 3); assert.equal(p.d.querySelectorAll('.srl .off').length, 1);
  await p.click('.srd [data-set=hl]'); await p.click('.srd [data-a=split][data-x="1"]'); assert.equal(p.d.querySelectorAll('.srs .ch').length, 3); assert.match(p.hash(), /split=1/);
  assert.deepEqual(p.errors, []);
});

test('the load of the client and the background load between the tests have their own charts', async t => {
  const p = await open(t); await p.click('.srr [data-a=scell][data-x="2.Write group|Write"]'); assert.deepEqual(p.texts('.srx tr.on .nm'), ['Load client']); assert.equal(p.d.querySelectorAll('.open .srp').length, 1); assert.ok(p.text(p.d.querySelector('.srp')).includes('it must be under 90%'));
  assert.equal(p.d.querySelectorAll('.srp .ch circle').length, 2); assert.equal(p.d.querySelectorAll('.srp .ch .evb').length, 1);
  await p.click('.srr [data-a=scell][data-x="1.Read group|Read"]'); assert.equal(p.d.querySelectorAll('.srd').length, 1);
  assert.deepEqual(p.texts('.srp b'), ['CPU of the server and the database, in cores, after "Write", at 2,000 events']); assert.deepEqual(p.errors, []);
});

// The summary where the fourth expectation has a decision
const LINES = [['Write group', 'Write, 8 workers'], ['Write group', 'Write, 64 workers']], said = (more, k) => ({rows: [{...WRITE, shown: `pend${k}peee`, facts: WRITE.facts.map((f, n) => n === 3 ? {...f, reason: '4:expected', tests: LINES, ...more} : f)}]});
const problem = more => ({id: 31, project: 1, kind: 'problem', status: 'open', title: 'Slow <b>write</b>', ...more}), buttons = p => p.texts('.why.open [data-a=vdo]'),
  tools = p => [...p.d.querySelectorAll('.why.open .srd1 > .sp:last-child button')].map(b => { assert.equal(p.text(b), ''); assert.ok(p.hint(b).startsWith(b.getAttribute('aria-label'))); return b.getAttribute('aria-label'); });
const openFact = async (t, more, k, o) => { const p = await open(t, {summary: said(more, k), ...o}); await p.click('.srr [data-a=scell][data-x="4.Write group|Write"]'); return p; };
const TESTS = LINES.map(([group, tag]) => ({job: 7, group, tag, reason: '4:expected'}));

test('the buttons are below the chart of an expectation, and one click confirms, ignores or asks to run again', async t => {
  for (const [name, sent] of [['Confirm', {kind: 'problem', status: 'open'}], ['Ignore', {kind: 'problem', status: 'ignored'}], ['Needs rerun', {kind: 'rerun'}]]) {
    const p = await openFact(t, {}, 'd'); assert.deepEqual(buttons(p), ['Confirm', 'Ignore', 'Needs rerun']); assert.equal(p.d.querySelector('.srh button'), null);
    const asked = () => p.asked.filter(x => x.endsWith('/summary/')).length, n = asked(), b = [...p.d.querySelectorAll('.why.open [data-a=vdo]')].find(e => p.text(e) === name); assert.ok(p.hint(b).length > 20);
    await p.click(`.why.open [data-x="${b.dataset.x}"]`); assert.deepEqual(p.sent, [['POST', '/problem/', {...sent, tests: TESTS}]]);   // the server writes the title
    assert.equal(p.d.querySelector('.dlg'), null); assert.equal(asked(), n + 1); assert.deepEqual(p.errors, []);   // the table has the decision at once
  }
  const p = await open(t); await p.click('.srr [data-a=scell][data-x="2.Write group|Write"]');
  assert.ok(p.d.querySelector('.why.open .srp').compareDocumentPosition(p.d.querySelector('.why.open .srd1')) & p.d.defaultView.Node.DOCUMENT_POSITION_FOLLOWING);   // the chart is first
  await p.click('[data-a=fact][data-x="1"]'); assert.deepEqual(buttons(p), []);   // OK needs no decision
});

test('each state of a confirmation has its badge, its buttons and a link to the problem', async t => {
  const box = (p, e) => { const c = e.querySelector('.cb'); return (c ? c.matches('.ok') ? '☑ ' : '☐ ' : '') + p.text(e); }, badge = p => box(p, p.d.querySelector('.srr .lnk[data-x^="4."]')), own = p => box(p, p.d.querySelectorAll('.srx tr[data-r] .va')[3]), link = p => p.d.querySelector('.why.open .prb');
  const a = await openFact(t, {confirmation: 'open', problem: problem()}, 'o'); assert.deepEqual([badge(a), own(a), buttons(a)], ['☐ Problem', '☐ Problem', ['Close problem', 'Delete problem', 'Needs rerun']]);
  assert.equal(link(a).getAttribute('href'), '/1/problem/#p=31&status=all'); assert.ok(a.d.querySelector('.srr .a-o')); await a.click('.why.open [data-x="close.3"]');
  assert.deepEqual(a.sent, [['PATCH', '/problem/31', {status: 'closed', add_tests: TESTS}]]);
  const b = await openFact(t, {confirmation: 'closed', problem: problem({status: 'closed'})}, 'c'); assert.deepEqual([badge(b), own(b), buttons(b)], ['☑ Problem', '☑ Problem', ['Re-open problem', 'Delete problem', 'Needs rerun']]);
  await b.click('.why.open [data-x="reopen.3"]'); assert.deepEqual(b.sent[0][2].status, 'open'); assert.ok(b.d.querySelector('.srr .a-c'));
  await b.click('.why.open [data-x="remove.3"]'); assert.deepEqual([b.sent[1][0], b.sent[1][2].status], ['PATCH', 'ignored']);   // the verdict stays ignored
  const c = await openFact(t, {confirmation: 'ignored', problem: problem({status: 'ignored'})}, 'i'); assert.deepEqual([badge(c), own(c), buttons(c)], ['⊘ Ignored', '⊘ Ignored', ['Confirm', 'Needs rerun']]);
  assert.equal(c.text(c.d.querySelector('.srq2 h3')), 'Expectations: 3 of 5 are OK 1 ignored'); await c.click('.why.open [data-x="confirm.3"]'); assert.deepEqual(c.sent[0].slice(0, 2), ['PATCH', '/problem/31']);
  const d = await openFact(t, {rerun: problem({id: 32, kind: 'rerun'})}, 'd'); assert.deepEqual([badge(d), buttons(d), d.text(link(d))], ['✕ fail', ['Confirm', 'Ignore'], 'Needs rerun#32']);   // no second request
  assert.deepEqual([a, b, c, d].flatMap(p => p.errors), []);
});

test('a confirmed fail is still a fail, and an ignored one is not', async t => {
  const count = p => p.text(p.d.querySelector('.vsum tbody tr:nth-child(5)')), fix = s => ({rows: s.rows.map(r => ({...r, answers: 'peppdpeee', shown: r.shown.replace('pend', 'pepp'), facts: r.facts.map((f, n) => n === 3 ? f : {...f, answer: 'p'})}))});
  const a = await open(t, {summary: fix(said({}, 'o'))}); assert.equal(count(a), '5Volume scale1100%1100%00'); assert.deepEqual(a.texts('[data-a=show]').slice(1), ['Failed 1', 'Failed or warning 1', 'Unsure 0', 'Problems 1', 'Ignored 0']);
  const b = await open(t, {summary: fix(said({confirmation: 'ignored', problem: problem({status: 'ignored'})}, 'i'))}); assert.equal(count(b), '5Volume scale0000'); assert.deepEqual(b.texts('[data-a=show]').slice(1), ['Failed 0', 'Failed or warning 0', 'Unsure 0', 'Problems 0', 'Ignored 1']);
  await b.set('[data-k=col4]', 'i'); assert.deepEqual(shown(b), ['Write']); await b.set('[data-k=col4]', 'w'); assert.deepEqual(shown(b), []);
  await b.set('[data-k=col4]', ''); await row(b); assert.equal(b.d.querySelector('.srx tr.on'), null); assert.deepEqual([...a.errors, ...b.errors], []);   // nothing waits in this row
});

test('a legend below the table explains all badges', async t => {
  const p = await open(t); assert.deepEqual(p.texts('.vleg .va'), ['✓', '✕ fail', '! warning', '? unsure', '–', 'Problem', 'Problem', '⊘ Ignored']); assert.deepEqual([...p.d.querySelectorAll('.vleg .cb')].map(e => e.getAttribute('aria-label')), ['Open', 'Fixed']);
  assert.ok(p.d.querySelector('.srw').compareDocumentPosition(p.d.querySelector('.vleg')) & p.d.defaultView.Node.DOCUMENT_POSITION_FOLLOWING); assert.ok(p.texts('.vleg li').every(x => x.length > 8));
});

test('the prompt for an AI agent has the verdict, the numbers and the other checks', async t => {
  const p = await openFact(t, {}, 'd'); assert.deepEqual(tools(p), ['View code', 'AI prompt']); await p.click('.why.open [data-a=rask]');
  const text = p.d.querySelector('.prm').textContent;
  for (const x of ['- Test: Write (group "Write group")', '- Check: Volume scale', 'FAIL: it is not as expected', '- Expected: It stays flat, within 20%', '- Measured: 400 events/sec at 2,000 events', '- The rule is from the suite\n- Why: an <index>', '/1/job/7', 'Write, 8 workers (events/sec, higher is better):', '2,000 events: ', 'Load client: warning', 'missing index', '/mcp', 'the product, the suite, the test, or the configuration']) assert.ok(text.includes(x), `${x}\n${text}`);
  assert.ok(!/undefined|null|NaN|\[object/.test(text), text); assert.ok(p.d.querySelector('.dlg [data-a=pcopy]'));
  await p.click('.dlg [data-a=cancel]'); await p.click('[data-a=fact][data-x="1"]'); assert.deepEqual(tools(p), ['View code']);   // nothing to fix
  await p.click('.srr [data-a=scell][data-x="2.Write group|Write"]'); await p.click('.why.open [data-a=rask]'); assert.match(p.d.querySelector('.prm').textContent, /## The load during the tests\nCPU: client, it must be under 90%:\n- 1,000 events: 98.8%, it is OUT of it/); assert.deepEqual(p.errors, []);
});

test('the prompt tells only the side of a shape that is a limit', async t => {
  const zone = (strict, growth = 'flat') => ({growth, threshold: 20, strict, low: [90, 90], high: [70, 110], out: [1]});
  const ask = async expected => { const p = await openJob(t, makeJob({id: 7, expected: {'Write, 8 workers': expected}}), {summary: said({}, 'd')}); layout(p); await p.click('.srr [data-a=scell][data-x="4.Write group|Write"]'); await p.click('.why.open [data-a=rask]'); assert.deepEqual(p.errors, []); return p.d.querySelector('.prm').textContent.match(/- 2,000 events: .*/)[0]; };
  assert.match(await ask(zone(false)), /\(expected at least 90\.0, it is OUT of it\)/); assert.match(await ask(zone(true)), /\(expected at least 90\.0 and at most 110, it is OUT of it\)/);
  assert.match(await ask(zone(false, 'above-90')), /at least 90\.0 and at most 110/);
});

test('the card Execution shows the requests to run tests of the job again', async t => {
  const problems = [problem({id: 1, kind: 'rerun', tests: TESTS}), problem({id: 2, kind: 'rerun', tests: TESTS}), problem({id: 3, kind: 'rerun', status: 'closed', tests: TESTS}), problem({id: 4, tests: TESTS})];
  const p = await open(t); assert.ok(!p.text(p.d.querySelector('.jtops')).includes('Needs rerun'));
  p.serve((m, path) => path.startsWith('/problem/?') ? {problems} : undefined); await p.click('.srr [data-a=scell][data-x="4.Write group|Write"]'); await p.click('.why.open [data-x="rerun.3"]');
  assert.ok(p.asked.some(x => x.includes('status=any'))); const a = p.d.querySelector('.jtops a[href*="/problem/"]');
  assert.deepEqual([p.text(a), a.getAttribute('href'), p.text(a.parentNode)], ['2 requests', '/1/problem/#type=rerun&job=7', '↻ Needs rerun 2 requests']); assert.deepEqual(p.errors, []);
});

test('a link from a problem opens its expectation', async t => {
  const hash = why => `#why=${encodeURIComponent(JSON.stringify(why))}`, on = async why => { const p = await open(t, {summary: said({}, 'd'), page: {hash: hash(why)}}); assert.deepEqual(p.errors, []); assert.doesNotMatch(p.hash(), /why=/); return p.texts('.srx tr.on .nm').join(); };
  assert.equal(await on(['Write group', 'Write, 64 workers', '4:expected']), 'Volume scale'); assert.equal(await on(['Write group', 'Write, 8 workers', '2']), 'Load client');
  assert.equal(await on(['Write group', 'Write, 8 workers', '']), 'Errors'); assert.equal(await on(['No group', 'x', '4']), ''); assert.equal(await on(5), '');
});

test('the links of other pages open the row or the filter', async t => {
  const p = await open(t, {page: {hash: '#check=4.Write%20group'}}); assert.deepEqual(p.texts('.srx tr.on .nm'), ['Volume scale']); assert.doesNotMatch(p.hash(), /check=/);
  const q = await open(t, {page: {hash: '#check=1.*'}}); assert.deepEqual(shown(q), ['Read']); assert.equal(q.d.querySelector('.srd'), null);
  const r = await open(t, {page: {hash: '#check=9.*'}}); assert.deepEqual(shown(r), ['Write', 'Read']);
  const s = await open(t, {page: {hash: '#f=p'}}); assert.deepEqual(s.texts('[data-a=tab][aria-pressed=true]'), ['Charts']); assert.deepEqual([p, q, r, s].flatMap(x => x.errors), []);
});

test('a run that broke is told first, and a moment with many glitches at the end', async t => {
  const p = await open(t, {summary: {broken: {text: 'from this test, at 2000 events, 141 results have errors, in 141 charts'}, moments: [{at: '480000 rows', unit: 'rows', lines: 52}]}});
  assert.ok(p.text(p.d.querySelector('.warn')).startsWith('The run broke. From this test, at 2,000 events, 141 results have errors'));
  assert.ok(p.texts('p').some(x => x.startsWith('At 480,000 rows 52 lines had one bad result and came back'))); assert.deepEqual(p.errors, []);
});

test('rows with the same beginning of their names are under one heading', async t => {
  const rows = ['Probe, fixed load: count', 'Probe, fixed load: claim', 'Other'].map(title => ({...READ, group: title, title, facts: []})), p = await open(t, {summary: {rows}});
  assert.deepEqual(p.texts('.srg'), ['Probe, fixed load 2']); assert.deepEqual(shown(p), ['Count', 'Claim', 'Other']); assert.deepEqual(p.errors, []);
});

test('a job with no answer of the server can ask again', async t => {
  const p = await openJob(t, makeJob({id: 7}), {summary: 500}); assert.ok(p.text(p.d.body).includes('The summary is not loaded'));
  p.serve((m, path) => path.endsWith('/summary/') ? {...summary(), rows: summary().rows.map(fullRow)} : undefined); await p.click('[data-a=sagain]'); assert.deepEqual(shown(p), ['Write', 'Read']);
  const q = await openJob(t, makeJob({id: 7}), {summary: summary({rows: []})}); assert.ok(q.texts('.srt td').includes('No results yet')); assert.deepEqual([...p.errors, ...q.errors], []);
});

test('a click on the selected expectation closes it with its buttons', async t => {
  const p = await open(t); await row(p); assert.equal(p.text(p.d.querySelector('.srm')), 'events/sec, higher is better'); assert.ok(p.d.querySelector('.srm .ki-higher'));
  assert.deepEqual(p.texts('.srx tr.on .nm'), ['Errors']); await p.click('[data-a=fact][data-x="2"]');
  assert.equal(p.d.querySelector('.srx .open'), null); assert.match(p.hash(), /fact=-1/); await p.click('[data-a=fact][data-x="3"]'); assert.deepEqual(p.texts('.srx tr.on .nm'), ['Volume scale']);
  assert.equal(p.d.querySelector('.srh button'), null); assert.ok(p.d.querySelector('.open [data-a=vdo]')); await p.click('[data-a=fact][data-x="3"]'); assert.equal(p.d.querySelector('.srx .open'), null); assert.deepEqual(p.errors, []);
  const q = await open(t, {page: {hash: p.hash()}}); assert.ok(q.d.querySelector('.srx')); assert.equal(q.d.querySelector('.srx .open'), null);   // and a link keeps it closed
});

test('a line with only failed results has no range, and nobody knows if it is as expected', async t => {
  const job = makeJob({id: 7, change: {5: {errors: 1}, 6: {errors: 1}}, expected: {'Write, 64 workers': {growth: 'flat', threshold: 20, strict: false, low: [null, null], high: [null, null], out: []}}});
  const p = await openJob(t, job, {summary: summary()}); layout(p); await row(p); const line = [...p.d.querySelectorAll('.srl tbody tr')][2];
  assert.equal(p.text(line.cells[7]), '? unsure'); assert.equal(line.querySelector('[data-set=rng]'), null); assert.equal(p.d.querySelectorAll('.srd .ezf').length, 0); assert.deepEqual(p.errors, []);
});

test('a load client at its limit does not hide the expected range', async t => {
  const g = {what: 'CPU', value: 100, op: '<', bound: 90, guard: true, verdict: 'disproved'}, job = makeJob({id: 7, change: {5: {expectations: [g]}, 6: {expectations: [g]}}, expected: {'Write, 64 workers': {growth: 'flat', threshold: 20, strict: false, low: [400, 400], high: [700, 700], out: []}}});
  const p = await openJob(t, job, {summary: summary()}); layout(p); await row(p); const line = [...p.d.querySelectorAll('.srl tbody tr')][2];
  assert.equal(p.text(line.cells[7]), 'expected'); assert.ok(line.querySelector('[data-set=rng]')); assert.equal(p.d.querySelectorAll('.srd .ezf').length, 1); assert.deepEqual(p.errors, []);
});

test('the popup of a verdict is a part of the page and is shown at once', async t => {
  const p = await open(t), tip = await p.hover('.srr td .a-n, .srr td .a-d');
  assert.equal(tip.hidden, false); assert.equal(tip.className, 'tt'); assert.match(p.text(tip.querySelector('h5')), /^(Load client! warning|Errors✕ fail)$/); assert.ok(p.text(tip.querySelector('p')).length > 20);
  await p.hover('h1, h2, h3'); assert.equal(tip.hidden, true);
  await row(p); assert.deepEqual([...p.d.querySelectorAll('.va[title], .vds [title], .vst [title], [data-tt][title], [title] [data-tt]')].map(p.text), []);   // no second one from the browser
  p.d.dispatchEvent(new p.d.defaultView.KeyboardEvent('keydown', {key: 'Escape', bubbles: true})); assert.equal(tip.hidden, true); assert.deepEqual(p.errors, []);
});

test('the noise is a check of its own, and each line and the whole job have the number', async t => {
  const jumps = {...WRITE, answers: 'peppupene', problems: [decision({check: 7, answer: 'n', reason: '7', kind: 'not_valid', open: false, text: '28.6% from the trend, in 8 results'})], variation: [['Write group', 'Write, 1 worker', .034], ['Write group', 'Write, 8 workers', .286]],
    facts: [fact({check: 7, what: 'A typical result is within 10% of the trend', real: '28.6% from the trend, in 8 results', answer: 'n', own: false, because: '', lines: 3, bad: 1})]};
  const p = await open(t, {summary: {rows: [jumps, READ], variation: {typical: .034, worst: .286, worst_tag: 'Write, <8> workers', lines: 2}}});
  assert.ok(p.texts('.jtop div').includes('3.4% noise, up to 29%')); assert.match(p.hint('.jtop:nth-child(3) > div:last-child > span'), /29% in "Write, <8> workers".*does not count/);
  assert.ok(p.texts('.page p.sm').some(x => x.includes('Noise in this run: 3.4% in a typical chart, up to 29% in "Write, <8> workers"')));
  assert.deepEqual(p.texts('[data-k=col7] option'), ['All', 'OK', 'Unsure', 'Fail or warning', '–', 'Problem, open', 'Problem, closed', 'Ignored']); await p.set('[data-k=col7]', 'w'); assert.deepEqual(shown(p), ['Write']);
  await row(p); assert.deepEqual(status(p).map(r => [r[1], r[3], r[4]]), [['Noise', '28.6% from the trend, in 8 results', '! warning']]);
  assert.deepEqual([...p.d.querySelectorAll('.srl tbody tr')].map(r => p.text(r.cells[4])), ['3.4%', '29%', '–']);
  assert.match(p.text(p.d.querySelector('.srx .why.open')), /PerfTracker default.*In 1 of 3 lines.*write in the suite how much is fine/); assert.equal(p.d.querySelectorAll('.srd .ch .mkc').length, 1);   // the furthest result has a mark
  assert.deepEqual(p.errors, []);
});

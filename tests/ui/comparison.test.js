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
  assert.deepEqual(p.texts('.cj .cx'), ['⠿AJob 7 #7', '⠿BJob 8 #8']); assert.equal(top.querySelector('.cjt'), null);
  // The settings of the view stay in the header
  assert.deepEqual([...top.querySelectorAll('select')].map(e => e.dataset.set), ['cbase', 'thr']);
});

// The rows of the table: the name of the row, and a cell for each job
const table = p => { const jobs = [...p.d.querySelectorAll('.cjc')].map(c => [p.text(c.querySelector('.cjn')), ...[...c.querySelectorAll('dd')].map(p.text)]);
  [...p.d.querySelectorAll('.cjc')].forEach(c => assert.deepEqual([...c.querySelectorAll('dt')].map(p.text), p.texts('.cjl > div').slice(1)));   // each card has the names of the rows
  return p.texts('.cjl > div').map((t, n) => [t, ...jobs.map(j => j[n])]); };
const all = async p => { const box = p.d.querySelector('[data-set=jdf]'); box.checked = !box.checked; box.dispatchEvent(new p.d.defaultView.Event('change', {bubbles: true})); await p.poll(); };

check('a click opens the table of the jobs: a column for each job, and only the rows that are different', async p => {
  await p.click('.cj [data-a=cj]');
  assert.equal(p.hash(), '#jl=1'); assert.equal(p.d.querySelector('.cj .cx'), null);
  const LIB = ['perftracker-lib', 'not known', 'not known'];   // it is there also when it is the same
  const head = ['Job', '⠿A Job 7 #7', '⠿B Job 8 #8'].map(t => t.replace(/ (?=Job)/, '')), diff = [['Status', 'Completed', 'Cancelled'], ['Test errors', '0', '1'], LIB, ['Better in', '0% 0 of 4 charts', '25% 1 of 4 charts']];
  assert.deepEqual(table(p), [head, ...diff]);
  assert.equal(p.d.querySelector('.cjt a.c-w').getAttribute('href'), '/1/job/8#tab=log&f=x');
  assert.equal(p.text(p.d.querySelector('.cja [data-a=pk]')), ''); assert.equal(p.text(p.d.querySelector('.cjb > .cjf:first-child')), 'Show differences only6 rows are the same in all jobs');
  await all(p);
  assert.equal(p.hash(), '#jl=1&diff=0'); assert.equal(p.text(p.d.querySelector('.cjf')), 'Show differences only');
  assert.deepEqual(table(p), [head, diff[0], ['Tests', '8', '8'], diff[1], ['Server errors', 'not known', 'not known'], ['Product', 'product 2', 'product 2'], ['Suite', 'suite, version 1', 'suite, version 1'], LIB, ['Profile', '–', '–'], ['Deployment', '–', '–'], diff[3]]);
  await all(p); assert.equal(p.hash(), '#jl=1');
  assert.deepEqual(p.texts('.cjt [data-a=drop]').length, 2);
  await p.click('.cj [data-a=cj]'); assert.equal(p.hash(), ''); assert.equal(p.d.querySelector('.cjt'), null);
});

test('the table of the jobs compares the product, the suite, the profile and the errors of the server', async t => {
  const [a, b] = jobs(); Object.assign(a.row, {product_ver: '<b>3</b>', log_errors: 0, env_profile: {name: 'small', about: '2 vCPU'}}); Object.assign(b.row, {suite_ver: '', log_errors: 12, env_profile: {name: 'small', about: ''}});
  const p = await openJob(t, a, {comparison: {id: 5, title: 'x', jobs: [b]}, hash: '#jl=1'}), rows = Object.fromEntries(table(p).map(([k, ...v]) => [k, v]));
  assert.deepEqual([rows.Product, rows.Suite, rows['Server errors'], rows.Profile], [['product <b>3</b>', 'product 2'], ['suite, version 1', 'suite'], ['0', '12'], undefined]);
  assert.equal(p.d.querySelector('.cjt a[href$="f=srv"]').getAttribute('href'), '/1/job/8#tab=log&f=srv'); assert.deepEqual(p.errors, []);
});

test('one job has nothing to compare with, so the table has all rows and no filter', async t => {
  const p = await openJob(t, jobs()[0], {comparison: {id: 5, title: 'x', jobs: []}, hash: '#jl=1'});
  assert.equal(p.d.querySelector('.cjf'), null); assert.equal(table(p).length, 11); assert.deepEqual(p.errors, []);
});

test('a comparison always tells the versions of the library, and warns if they differ', async t => {
  const [a, b] = jobs(), open = async (x, y) => { a.row.lib_ver = x; b.row.lib_ver = y; const p = await openJob(t, a, {comparison: {id: 5, title: 'x', jobs: [b]}, hash: '#jl=1'}); assert.deepEqual(p.errors, []);
    return [p.texts('.top .jf > span').find(s => s.includes('perftracker-lib')), table(p).find(r => r[0] === 'perftracker-lib').slice(1)]; };
  assert.deepEqual(await open('0.28.0', '0.28.0'), ['perftracker-lib v0.28.0', ['v0.28.0', 'v0.28.0']]);
  assert.deepEqual(await open('0.28.0', '0.29.0'), ['! perftracker-lib: v0.28.0, v0.29.0', ['v0.28.0', 'v0.29.0']]);
  assert.deepEqual(await open('0.28.0', ''), ['! perftracker-lib: v0.28.0, not known', ['v0.28.0', 'not known']]);
});

check('a job is removed and moved in the table, and the header says that it is not saved', async p => {
  await p.click('.cj [data-a=cj]');
  const grip = p.d.querySelector('.cjt [data-job="7"] .grip'); grip.focus(); grip.dispatchEvent(new p.d.defaultView.KeyboardEvent('keydown', {key: 'ArrowRight', bubbles: true})); await p.poll();
  assert.deepEqual([...p.d.querySelectorAll('.cjt [data-job]')].map(r => r.dataset.job), ['8', '7']); assert.equal(p.hash(), '#jl=1&jobs=8.7');
  assert.deepEqual(p.texts('.top .uns > *'), ['Not saved', 'Save', 'Undo']);
  await p.click('.cjt [data-a=drop][data-x="7"]');
  assert.deepEqual(p.texts('.cjt .nm2'), ['Job 8 #8']); assert.equal(p.d.querySelector('.cjt [data-a=drop]'), null); assert.equal(p.texts('.top .jf > span')[0], '1 job');
  await p.click('[data-a=cundo]'); assert.deepEqual(p.texts('.cjt .nm2'), ['Job 7 #7', 'Job 8 #8']); assert.equal(p.d.querySelector('.top .uns'), null);
});

check('"Add job" of the menu opens the search of a job, also when the table is closed', async p => {
  await p.click('.top [data-a=cadd]');
  assert.equal(p.d.querySelector('.cj .tg').getAttribute('aria-expanded'), 'false'); assert.ok(p.d.querySelector('.cja .pop input[type=search]'));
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
  assert.deepEqual(p.texts('.cjt .nm2'), ['Nightly #7', 'Nightly #8']); assert.ok(table(p).some(r => r.join() === 'Profile,small,large'));
  assert.deepEqual([...p.d.querySelectorAll('.cjt [data-a=drop]')].map(e => e.getAttribute('aria-label')), ['Remove small profile', 'Remove large profile']);
  assert.deepEqual(p.errors, []);
});

check('the closed panel shows a tooltip of a job at once', async p => {
  const {PointerEvent = p.d.defaultView.MouseEvent} = p.d.defaultView, tip = p.d.getElementById('tip'), over = q => p.d.querySelector(q).dispatchEvent(new PointerEvent('pointermove', {bubbles: true}));
  over('.cx[data-job="8"] a'); assert.equal(tip.hidden, false);
  assert.equal(p.text(tip.querySelector('p')), 'BJob 8'); assert.deepEqual([...tip.querySelectorAll('div')].slice(0, 4).map(p.text), ['Job#8', 'Productproduct 2', 'Suitesuite, v1', 'perftracker-libnot known']);
  over('.cx[data-job="7"] a'); assert.equal(p.text(tip.querySelector('p')), 'AJob 7');
  over('.top h1'); assert.equal(tip.hidden, true);
  assert.deepEqual([...p.d.querySelectorAll('.cx, .cx [title]')].filter(e => e.title), []);   // no second one from the browser
  assert.equal(p.d.querySelector('.cxs.many'), null);
});

test('the titles are short when there are three jobs or more', async t => {
  const [a, b] = jobs(), p = await openJob(t, a, {comparison: {id: 5, title: 'x', jobs: [b, makeJob({id: 9})]}});
  assert.ok(p.d.querySelector('.cxs.many')); assert.equal(p.texts('.cx .cxt').length, 3);
});

check('a zone under a chart selects this part of the charts, and does not open the sidebar', async p => {
  const zones = () => [...p.d.querySelectorAll('.pc .stp button')], on = () => zones().filter(b => b.getAttribute('aria-pressed') === 'true').map(b => b.dataset.x);
  assert.equal(zones().length, 8); await p.click('.pc [data-x="0.1.2"]');
  assert.deepEqual(on(), ['0.1.0', '0.1.1', '0.1.2']); assert.equal(p.d.querySelector('.side'), null); assert.match(p.hash(), /z=1/);   // all charts of the group
  await p.click('.pc [data-x="1.0.0"]'); assert.deepEqual(on(), ['1.0.0']);
  await p.click('.pc [data-x="1.0.0"]'); assert.deepEqual(on(), []);
});

test('the best result has a colour only if the next one is worse by the margin', async t => {
  // The results of job 7 are 100 and 200 with 1 worker, 300 and 400 with 8 workers
  const a = makeJob({id: 7}), b = makeJob({id: 8, change: {1: {score: 100}, 2: {score: 208}, 3: {score: 330}, 4: {score: 380}}});
  const p = await openJob(t, a, {comparison: {id: 5, title: 'x', jobs: [b]}, hash: '#o=1&sc=all'}), best = () => p.texts('.side .bst');
  assert.deepEqual(best().slice(0, 2), ['330', '400']);
  const thr = p.d.querySelector('[data-set=thr]'); thr.value = '10'; thr.dispatchEvent(new p.d.defaultView.Event('change', {bubbles: true})); await p.poll();
  assert.deepEqual(best(), []);
  thr.value = '2'; p.d.querySelector('[data-set=thr]').value = '2'; p.d.querySelector('[data-set=thr]').dispatchEvent(new p.d.defaultView.Event('change', {bubbles: true})); await p.poll();
  assert.deepEqual(best().slice(0, 3), ['208', '330', '400']); assert.deepEqual(p.errors, []);
});

check('the menu has the views, and the other comparisons open with the chosen one', async p => {
  const views = () => [...p.d.querySelectorAll('.top [role=menuitemradio]')].map(b => [p.text(b), b.getAttribute('aria-checked')]);
  assert.deepEqual(views(), [['All charts', 'true'], ['One group, two columns', 'false'], ['One group, sidebar', 'false']]); assert.ok(p.d.querySelector('.pv'));
  await p.click('.top [data-a=view][data-x=side]');
  assert.deepEqual(views().map(v => v[1]), ['false', 'false', 'true']); assert.equal(p.d.querySelector('.pv'), null); assert.ok(p.d.querySelector('.lf'));
  assert.equal(p.d.defaultView.localStorage.getItem('pt_new_cview'), 'side');
});

check('the letter of a job looks the same everywhere', async p => {
  await p.click('.cj [data-a=cj]');
  const letters = [...p.d.querySelectorAll('.cjn i, .j i, .win i')]; assert.ok(letters.length > 4); assert.ok(letters.every(e => e.className === 'jb'));
  assert.ok([...p.d.querySelectorAll('.stp > *')].filter(e => /^[AB]$/.test(e.textContent)).every(e => e.classList.contains('jb')));
});

/* ---- What differs between the jobs in their environment, deployment and configuration ---- */
const PROFILES = {
  environment: {known: [true, true], more: 0, rows: [{what: 'Host / cache', field: '', values: [null, 'yes'], unknown: []}, {what: 'Host / <db>', field: 'RAM', values: ['4 GB', '8 GB'], unknown: []}, {what: 'Host / <db>', field: 'CPUs', values: ['2', null], unknown: []}]},
  deployment: {known: [true, true], more: 0, rows: []},
  configuration: {known: [true, false], more: 0, rows: []},
};
const differs = async (t, profiles, hash = '#jl=1') => { const [a, b] = jobs(); a.profiles = profiles; a.row.deployment = 'single-node'; b.row.deployment = 'cluster';
  return openJob(t, a, {comparison: {id: 5, title: 'Seven and eight', jobs: [b]}, hash}); };

test('the closed list of the jobs says that the jobs did not run the same way', async t => {
  const p = await differs(t, PROFILES, ''), note = () => p.d.querySelector('.cj0 .v.n');
  assert.equal(p.text(note()), '! Differs: environment 3'); assert.match(p.hint('.cj0 .v.n'), /^Differences\nThe jobs did not run the same way/);
  await p.click('[data-a=cj]'); assert.equal(note(), null); assert.equal(p.d.querySelectorAll('.pfs').length, 3);
  // Nothing differs, or nobody knows: no note
  const same = {known: [true, true], more: 0, rows: []}, q = await differs(t, {environment: same, deployment: same, configuration: {...PROFILES.environment, known: [true, false]}}, '');
  assert.equal(q.d.querySelector('.cj0 .v.n'), null);
});

test('the comparison tells what differs in the three profiles of its jobs', async t => {
  const p = await differs(t, PROFILES), sections = () => p.texts('.pfs > .bar');
  assert.deepEqual(table(p).find(r => r[0] === 'Deployment'), ['Deployment', 'single-node', 'cluster']);
  assert.deepEqual(sections(), ['Environment! 3 differences', 'Deployment✓ the same', 'Configurationonly one job describes it, so nobody knows if it differs']);
  // Only a profile with differences can be opened
  assert.deepEqual([...p.d.querySelectorAll('.pfs .tg')].map(e => e.dataset.x), ['environment']); assert.equal(p.d.querySelector('.pft'), null);
  assert.match(p.hint('.pfs .tg'), /^Environment\nThe hosts, the virtual machines and the containers/);
  await p.click('[data-a=pf]'); assert.match(p.hash(), /differs=environment/);
  assert.deepEqual(p.texts('.pft thead th').slice(2), ['AJob 7', 'BJob 8']);
  assert.deepEqual(p.texts('.pft tbody tr'), ['Host / cacheis there–yes', 'Host / <db>RAM4 GB8 GB', 'CPUs2–']);
  await p.click('[data-a=pf]'); assert.equal(p.d.querySelector('.pft'), null);
  assert.deepEqual(p.errors, []);
});

test('a job that does not describe a profile is not different, it is not known', async t => {
  const rows = [{what: 'database: settings', field: 'work_mem', values: ['4 MB', '64 MB', null], unknown: [2]}];
  const three = {environment: {known: [true, true, false], more: 0, rows: []}, deployment: {known: [false, false, false], more: 0, rows: []}, configuration: {known: [true, true, true], more: 7, rows}};
  const [a, b] = jobs(), c = makeJob({id: 9}); a.profiles = three;
  const p = await openJob(t, a, {comparison: {id: 5, title: 'Three', jobs: [b, c]}, hash: '#jl=1&differs=configuration'});
  assert.deepEqual(p.texts('.pfs > .bar'), ['Environment✓ the same#9 does not describe it', 'Deploymentthe jobs do not describe it', 'Configuration! 8 differences']);
  assert.deepEqual(p.texts('.pft tbody tr'), ['database: settingswork_mem4 MB64 MBnot known']);
  assert.match(p.text(p.d.querySelector('.pfs.open')), /7 more differences not shown here/);
  assert.deepEqual(p.errors, []);
});

test('a comparison of an older server, and one job, have no such section', async t => {
  const p = await differs(t, undefined); assert.equal(p.d.querySelector('.pfd'), null); assert.deepEqual(p.errors, []);
});

test('the list of comparisons asks the server for one page', async t => {
  const row = (id, title) => ({id, title, project: {id: 1, name: 'Project'}, jobs: [7, 8], baseline: 7, env_node: [{name: 'lab-1', display_name: 'Lab 1'}], suite_name: 'suite', tests_total: [40, 40], tests_errors: [0, 1], updated: '2026-01-01T10:00:00Z'});
  const p = await openJob(t, makeJob({id: 7}), {boot: {page: 'comparisons'}, comparisons: {data: [row(12, 'Twelve'), row(11, 'Eleven')], recordsFiltered: 120}});
  const last = () => { const q = new URLSearchParams(p.asked.at(-1).split('?')[1]); return [q.get('start'), q.get('length'), q.get('order[0][column]'), q.get('order[0][dir]'), q.get('q')]; };
  assert.deepEqual(p.texts('a.nm'), ['Twelve', 'Eleven']); assert.deepEqual(last(), ['0', '50', '1', 'desc', '']);
  await p.click('[data-a=page][data-x="3"]'); assert.deepEqual(last(), ['100', '50', '1', 'desc', '']);
  await p.click('[data-a=sort][data-x=errors]'); assert.deepEqual(last(), ['0', '50', '8', 'desc', '']);
  p.serve((method, path) => path.startsWith('/comparison/?') ? {data: [], recordsFiltered: 0} : undefined);
  await p.type('[data-f=find]', 'no such'); await new Promise(r => setTimeout(r, 600));
  assert.ok(p.text(p.d.querySelector('#app')).includes('No comparisons match the search'));
  assert.deepEqual(p.errors, []);
});

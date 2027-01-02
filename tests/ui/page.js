// Opens the page of a job in jsdom. The answers of the server come from the test, there is no network
import {readFileSync} from 'node:fs';
import {JSDOM, VirtualConsole} from 'jsdom';

const SCRIPT = readFileSync(new URL('../../static/js/pt_new.js', import.meta.url), 'utf8');
const API = '/api/v1.0/1';
export const IDLE = {name: 'COMPLETED', message: '', heartbeat_age: null, percent: null, done: null, total: null, eta: null, current_test: null};
const at = s => new Date(Date.UTC(2026, 0, 1, 10, 0, s)).toISOString();

export const running = current_test => ({...IDLE, name: 'RUNNING', heartbeat_age: 1, percent: 50, done: 8, total: 16, current_test});

// Two groups, 'Write' has 3 flavours and 'Read' has one, with two points each: 8 tests with ids from 1, 10 seconds each.
// change: {id: {score, errors, status, log_errors}}, logs: {id: [{kind, filename, text}]} are the logs of the tests
// output: [[stream, text]] is what the launcher has printed
// The load of the environment is job.usage, see noUsage: a job has none until a test sets it
export const noUsage = () => ({begin: 0, end: 600, step: 200, nodes: {}, vm: {}, host: {}, message: 'The job has no metrics'});
// expected: {tag: {growth, threshold, low, high, out}}, titles: [[title, names of the flavours, metrics, less is better]] are other groups
// What the server says about `expectations` of a test: the counts, and the failed checks of the test itself
const guards = t => (t.expectations || []).filter(e => e.guard && !e.unsure && e.verdict === 'disproved').map(e => `${e.what} ${e.value}, expected ${e.op} ${e.bound}`);
const verdicts = t => { const e = t.expectations || [], c = {proved: 0, disproved: 0, not_measured: 0, not_valid: 0}; if (!e.length) return null; if (guards(t).length) return {...c, not_valid: 1};
  for (const x of e) { if (x.guard && x.unsure && x.verdict === 'disproved') continue; if (x.verdict === 'not_measured') c.not_measured++; else if (x.verdict === 'disproved') c.disproved++; else if (!x.guard) c.proved++; } return c; };
const sum = l => l.reduce((a, c) => { for (const k in a) a[k] += c ? c[k] : 0; return a; }, {proved: 0, disproved: 0, not_measured: 0, not_valid: 0});
export function makeJob({id = 7, change = {}, logErrors = 0, status = IDLE, logs = {}, output = [], expected = {}, titles} = {}) {
  const x = ['1000 events', '2000 events'], tests = [], groups = [];
  for (const [title, names, metrics, less] of titles || [['Write', ['1 worker', '8 workers', '64 workers'], 'events/sec', false], ['Read', [''], 'ms, p95', true]]) {
    groups.push({title, group: `${title} group`, metrics, less_better: less, unit: 'worker', x, numbers: [1000, 2000], x_unit: 'events',
      flavours: names.map(name => ({name, tag: [title, name].filter(Boolean).join(', '), grafana: [''], expected: [expected[[title, name].filter(Boolean).join(', ')] || null], cells: [x.map(category => {
        const n = tests.length + 1, t = {id: n, tag: [title, name].filter(Boolean).join(', '), group: `${title} group`, category, metrics,
          score: 100 * n, status: 'SUCCESS', errors: 0, log_errors: 0, begin: at(n * 20), end: at(n * 20 + 10), ...change[n]};
        tests.push(t); return [t.id, t.score, 0, t.errors, +(t.status === 'FAILED'), t.log_errors, verdicts(t), guards(t)];
      })]}))});
    // As the server counts them: of each line, and below of the whole job
    for (const f of groups[groups.length - 1].flavours) f.expectations = [sum(f.cells[0].map(c => c[6]))];
  }
  const failed = tests.filter(t => t.errors || t.status === 'FAILED').length, files = {};
  for (const [n, list] of Object.entries(logs)) tests[n - 1].logs = list.map(({text, ...a}, k) => { const uuid = `log-${n}-${k}`; files[uuid] = text;
    return {uuid, description: '', mime: 'text/plain', size: text.length, uploaded_dt: at(600), expires_dt: at(601), ...a}; });
  const info = {id, title: `Job ${id}`, status, suite_name: 'suite', suite_ver: '1', product_name: 'product', product_ver: '2', begin: at(0), end: at(600),
    upload: at(600), duration: 600, tests_total: tests.length, tests_completed: tests.length, tests_errors: failed, cmdline: ''};
  return {tests, groups, files, usage: noUsage(), output: output.map(([stream, text], n) => [n, stream, at(n), text]), meta: {...info, project: {id: 1, name: 'Project'}, log_errors: logErrors, env_node: [], artifacts: [], links: {}},
    row: {...info, project: 1, env: [], params: [], expectations: {...sum(groups.flatMap(g => g.flavours.map(f => f.expectations[0]))), no_expectation: groups.flatMap(g => g.flavours).filter(f => !f.expected[0] && !tests.some(t => t.tag === f.tag && t.expectations)).length}}};
}

const settle = () => new Promise(r => setTimeout(r, 20));

// comparison: {id, title, jobs: [the other jobs], dashboards} opens the page of a comparison of the job with these jobs instead
// summary: the answer about the expectations of the job, 500 is an error. Without it the page of a job opens at its charts, and not at the summary
// comparisons: the answer for the list of comparisons, boot: {page: 'comparisons'} opens it
// list: [more jobs] opens the list of jobs with the job and these jobs instead
// problems: [problems] are the answer for their list, with boot: {page: 'problems'} it opens it
// A row of the summary as the server sends it, if nobody has decided anything about it
export const fullRow = r => ({shown: r.answers, ...r, facts: r.facts.map(f => ({reason: String(f.check), tests: 'dnum'.includes(f.answer) ? [[f.group, f.tag]] : [], confirmation: null, problem: null, rerun: null, ...f}))});
export async function openJob(t, job, {hash = '', baseline, comparison, list, comparisons, home, suites, suite, summary, problems, verdicts: verdicts1, boot: boot1 = {}} = {}) {
  if (!summary && !comparison && !list && !boot1.page && !/tab=/.test(hash)) hash = hash ? `${hash}&tab=charts` : '#tab=charts';
  let page = {}; const errors = [], asked = [], sent = [], all = comparison ? [job, ...comparison.jobs] : baseline ? [baseline, job] : [job], shown = path => { const ids = (path.match(/[?&]jobs=([\d,]+)/) || [])[1]; return ids ? ids.split(',').map(i => all.find(j => j.meta.id === +i)) : all; };
  let jobs = all;
  const answer = path => {
    if (path === `/job/${job.meta.id}`) return job.meta;
    const file = path.match(/^\/1\/artifact_content\/(.+)$/); if (file && file[1] in job.files) return {raw: job.files[file[1]]};
    if (path === `/job/${job.meta.id}/log/`) return {tests: [...job.tests].reverse()};
    if (path === `/job/${job.meta.id}/usage/`) return job.usage;
    if (path === `/job/${job.meta.id}/configs/` && job.configs) return job.configs;   // all settings, the page of the job has only their numbers
    const out = path.match(/^\/job\/(\d+)\/output\/\?(tail|after)=(-?\d+)$/);
    if (out && +out[1] === job.meta.id) { const chunks = job.output.filter(c => out[2] === 'tail' || c[0] > +out[3]); asked.push(path);
      return {chunks, next: chunks.length ? chunks[chunks.length - 1][0] : +out[3], more: false, skipped: false, size: job.output.reduce((a, c) => a + c[3].length, 0), full: false}; }
    const one = path.match(/^\/job\/(\d+)\/group\/0\/test\/(\d+)$/), found = one && jobs.find(j => j.meta.id === +one[1]);
    if (found) { asked.push(path); const t = found.tests[+one[2] - 1]; return {logs: [], warnings: 0, samples: 1, loops: 1, duration: 10, seq_num: t.id, uuid: `test-${t.id}`, ...t, description: `About ${t.tag}`, binary: 'k6', cmdline: `run ${t.id}`, ...(t.cmdline && {binary: '', cmdline: t.cmdline}), scores: [t.score], deviations: [0], attribs: {}, links: {}}; }
    if (path.startsWith('/history/')) { asked.push(path); return {jobs: [], tags: {}}; }
    if (comparison && path === `/comparison/${comparison.id}`) return {id: comparison.id, title: comparison.title, updated: at(700), project: {id: 1, name: 'Project'}, jobs: [job, ...comparison.jobs].map(j => j.meta), baseline: null, deleted: false};
    if (path.startsWith('/results/')) jobs = shown(path);
    if (path.startsWith('/results/')) return {jobs: jobs.map(j => j.row), groups: job.groups.map((g, n) => ({...g, flavours: g.flavours.map((f, k) => ({
      ...f, grafana: jobs.map(() => f.grafana[0]), cells: jobs.map(j => j.groups[n].flavours[k].cells[0])}))})), ...(comparison && {dashboards: comparison.dashboards}), ...(job.profiles && jobs.length > 1 && {profiles: job.profiles})};
    if (path.startsWith('/problem/')) { asked.push(path); const id = +path.slice(9); return id ? (problems || []).find(p => p.id === id) || null : {problems: problems || [], counts: {open: 2, closed: 2, all: 4}, page: 1, pages: 1}; }
    if (path.startsWith('/note/')) { asked.push(path); return {notes: job.notes || [], count: (job.notes || []).length}; }   // job.notes, on all pages
    if (home && path === '/home/summary/') return home;
    if (/^\/verdicts\/\d+\/summary\/$/.test(path)) { asked.push(path); if (summary === 500) return null; return summary ? {...summary, rows: (summary.rows || []).map(fullRow)} : {rows: [], broken: null, to_decide: 0, moments: [], runs: []}; }
    if (path.startsWith('/verdicts/')) return verdicts1 || {};
    if (suites && path.startsWith('/suite/?')) return suites; if (suite && path.startsWith('/suite/')) return suite;
    if (comparisons && path.startsWith('/comparison/?')) { asked.push(path); return comparisons; }
    if (path.startsWith('/comparison/')) return {data: []};
    if (list && path.startsWith('/job/?')) asked.push(path); if (list && path.startsWith('/job/?')) return {data: [job, ...list].map(j => ({...j.meta})), recordsFiltered: list.length + 1, filters: {suites: ['disk', 'net'], envs: [{name: 'lab-1', display_name: 'Lab 1'}]}};
    if (list && path.startsWith('/hw_lock/timeline/')) { asked.push(path); return {hosts: [{id: 1, name: 'lab-1', purpose: ''}], locks: [], types: []}; }
    if (list && path.startsWith('/job/status/')) return {newest: Math.max(job.meta.id, ...list.map(j => j.meta.id)), jobs: [job, ...list].map(j => ({...j.meta}))};
    if (path.startsWith('/job/?')) return {data: [], recordsFiltered: 0};   // the selector of a job to compare with
    if (path.startsWith('/job/status/')) return {newest: job.meta.id, jobs: [{...job.meta}]};
    errors.push(`No answer for ${path}`); return null;
  };
  const vc = new VirtualConsole(); vc.on('jsdomError', e => errors.push(e.stack || e.message)); vc.on('error', e => errors.push(String(e)));
  const boot = JSON.stringify(list ? {page: 'jobs', project: 1, api: API, ...boot1} : comparison ? {page: 'comparison', project: 1, id: comparison.id, title: comparison.title, api: API, deleted: false, user: true, ...boot1} : {page: 'job', project: 1, id: job.meta.id, title: job.meta.title, api: API, deleted: false, user: true, ...boot1});
  const {window} = new JSDOM(`<!DOCTYPE html><main id="app"></main><div id="tip" hidden></div><div id="toast" hidden></div><form id="upload" hidden><input type="file" name="job_file"><input type="text" name="job_title"></form><script id="boot" type="application/json">${boot}</script>`,
    {url: `http://localhost/1/${list ? 'job/' : comparison ? 'comparison/' + comparison.id : 'job/' + job.meta.id}${hash}`, runScripts: 'outside-only', pretendToBeVisual: true, virtualConsole: vc});
  // What jsdom does not have. It has no layout either, so the charts are not drawn
  Object.assign(window, {
    fetch: async (url, o = {}) => {
      const own = page.answer && await page.answer(o.method || 'GET', url.replace(API, ''), o.body);   // see serve()
      if (own !== undefined && own !== null) return own.error ? {ok: false, status: own.error, text: async () => ''} : {ok: true, status: 200, text: async () => JSON.stringify(own)};
      if (o.method && o.method !== 'GET') { sent.push([o.method, url.replace(API, ''), JSON.parse(o.body || 'null')]); const old = (problems || []).find(p => url.endsWith(`/problem/${p.id}`)) || (problems || [])[0], [status, r] = job.reply || [200, old ? {...old, ...JSON.parse(o.body || '{}')} : {}]; return {ok: status < 400, status, text: async () => JSON.stringify(r)}; }
      const r = answer(url.replace(API, '')); return {ok: r !== null, status: r === null ? 404 : 200, text: async () => r && 'raw' in r ? r.raw : JSON.stringify(r)}; },
    ResizeObserver: class { observe() {} disconnect() {} },
    CSS: {escape: s => s},
  });
  window.Element.prototype.scrollIntoView = () => {};
  window.addEventListener('unhandledrejection', e => errors.push(String(e.reason)));
  t.after(() => window.close());
  window.eval(SCRIPT); await settle();

  const d = window.document, text = e => e.textContent.replace(/\s+/g, ' ').trim(), texts = q => [...d.querySelectorAll(q)].map(text);
  page = {
    serve(f) { page.answer = f; },                                 // f(method, path, body) answers first, undefined: the usual answer
    d, errors, text, texts, asked, sent,                          // asked: the requests for the details of the tests and the history
    async click(q) { const e = d.querySelector(q); if (!e) throw new Error(`No ${q} on the page`); e.click(); await settle(); },
    async set(q, v) { const e = d.querySelector(q); if (!e) throw new Error(`No ${q} on the page`); e.value = v; e.dispatchEvent(new window.Event('change', {bubbles: true})); await settle(); },
    view: x => page.click(`[data-a=tab][data-x=${x}]`),
    filter: x => page.click(`[data-a=jf][data-x=${x}]`),
    async type(q, v) { const e = d.querySelector(q); e.value = v; e.dispatchEvent(new window.Event('input', {bubbles: true})); await settle(); },
    async search(s) { const e = d.querySelector('[data-f=jq]'); e.value = s; e.dispatchEvent(new window.Event('input', {bubbles: true})); await settle(); },
    async hover(q) { const e = d.querySelector(q); if (!e) throw new Error(`No ${q} on the page`); e.dispatchEvent(new window.Event('pointerover', {bubbles: true})); await settle(); return d.getElementById('tp'); },
    // The text of a popup made by hint(): the title and the paragraphs are on their own lines
    hint(e) { const x = d.createElement('div'); x.innerHTML = (typeof e === 'string' ? d.querySelector(e) : e).dataset.tt; return [...x.children].map(text).join('\n'); },
    async poll() { d.dispatchEvent(new window.Event('visibilitychange')); await settle(); },   // the page asks for the status of the job
    filters: () => texts('[data-a=jf]'),
    pressed: () => texts('[data-a=jf][aria-pressed=true]'),
    cards: () => texts('.pc .nm'),
    lines: () => [...d.querySelectorAll('.pc')].map(c => { const e = c.querySelector('.ln1'); return e ? text(e) : ''; }),   // the numbers of workers of the cards
    names: () => texts('tr.rw .nm'),
    rows: () => [...d.querySelectorAll('tr.rw')].map(r => [...r.cells].map(text)),
    hash: () => window.location.hash,
  };
  return page;
}

// What the users and the running suites do, again and again for DURATION seconds. OP is one of OPS.
// One loop is one action of a user, with all requests that the page sends for it (`static/js/pt_new.js`). The latency is the
// time until the last answer, so it is what the user waits for. The requests that a page sends together go together here.
import exec from 'k6/execution';
import http from 'k6/http';
import { sleep } from 'k6';
import { Counter, Trend } from 'k6/metrics';
import { SharedArray } from 'k6/data';
import { repeat, worker, TREND_STATS } from './pt.js';
import { headers, test, uuid } from './world.js';

export { handleSummary } from './pt.js';

const { URL, OP } = __ENV;
const WORKERS = Number(__ENV.WORKERS), DURATION = Number(__ENV.DURATION), LOOPS = Number(__ENV.LOOPS || 0);
const PER = 50; // rows on a page of the UI

export const options = {
  scenarios: { probe: { executor: 'per-vu-iterations', vus: WORKERS, iterations: 1, maxDuration: '1h' } },
  summaryTrendStats: TREND_STATS,
};

const latency = new Trend('op_latency', true);
const done = new Counter('op_done'), failed = new Counter('op_failed'), bytes = new Counter('op_bytes');
const requests = new Counter('op_requests');

// The tenants of the scope, and the ids of what they have. See `Database.targets` in lib/database.py
const targets = new SharedArray('targets', () => JSON.parse(open(__ENV.TARGETS)));

let loop = 0;

/** Another item for each worker and each loop. */
const pick = (list) => list[(worker() * 7 + loop) % list.length];

class Failed extends Error {}

function send(target, calls) {
  // Without the name, each address with an id would be a metric of its own
  const params = { headers: headers(target.tenant), timeout: '60s', tags: { name: OP } };
  const answers = http.batch(calls.map(([method, path, body]) => [
    method, `${URL}${path[0] === '/' ? path : `/api/v1.0/0/${path}`}`, body ? JSON.stringify(body) : null, params]));
  requests.add(answers.length);
  answers.forEach((r, i) => {
    bytes.add(r.body ? r.body.length : 0);
    if (r.status !== 200) throw new Failed(`${calls[i][0]} ${calls[i][1]} ${r.status}: ${String(r.body || r.error).slice(0, 200)}`);
  });
  return answers;
}

const get = (target, ...paths) => send(target, paths.map((path) => ['GET', path]));

const jobsPage = ({ page = 1, column = 1, search = '', filters = '' }) => `job/?with_logs=1&with_filters=1${filters}`
  + `&start=${(page - 1) * PER}&length=${PER}&order%5B0%5D%5Bcolumn%5D=${column}&order%5B0%5D%5Bdir%5D=desc`
  + `&q=${encodeURIComponent(search)}`;

/** The page must show rows, or the test would measure an empty answer. */
function rows(answer, least = 1) {
  const { data } = answer.json();
  if (data.length < least) throw new Failed(`${data.length} rows, expected ${least} or more`);
  return data;
}

/** The page asks for the verdicts of its jobs in parts of 25. */
function verdicts(target, ids) {
  const parts = [];
  for (let i = 0; i < ids.length; i += 25) parts.push(`verdicts/?jobs=${ids.slice(i, i + 25)}`);
  parts.forEach((part) => get(target, part));
}

/** The running job of this worker, `Database.targets` has made it. A suite reports only about its own job. */
const running = () => {
  const target = targets[worker() % targets.length], number = Math.floor(worker() / targets.length);
  return { target, number, url: `/api/v1.0/${target.project}/job/${uuid('0005', target.tenant, number)}` };
};

const OPS = {
  // The menu of every page asks for it every 15 seconds
  'menu': (t) => get(t, 'job/status/'),
  'home': (t) => get(t, 'home/summary/'),
  'html': (t) => get(t, '/0/job/'),

  'jobs': (t) => rows(get(t, jobsPage({}))[0]),
  'jobs, verdicts': (t) => verdicts(t, t.jobs),
  'jobs, deep page': (t) => rows(get(t, jobsPage({ page: t.pages }))[0]),
  'jobs, search': (t) => rows(get(t, jobsPage({ search: pick(t.words) }))[0]),
  'jobs, filters': (t) => rows(get(t, jobsPage({ filters: `&suite=${encodeURIComponent(t.suite)}&env=${t.host}` }))[0]),
  'jobs, sort': (t) => rows(get(t, jobsPage({ column: 10 }))[0]),
  'jobs, poll': (t) => get(t, `job/status/?ids=${t.jobs}`),

  'job': (t) => { // a big one, the page sends the requests in two steps
    const id = pick(t.big);
    get(t, `job/${id}`, `results/?jobs=${id}`);
    get(t, `verdicts/${id}/summary/`, `verdicts/?jobs=${id}`, `problem/?status=open&per_page=200&jobs=${id}`,
      `comparison/?job=${id}`, `job/${id}/log/`, `job/${id}/usage/`);
  },
  'job, results': (t) => get(t, `results/?jobs=${pick(t.big)}`),

  'suites': (t) => get(t, 'suite/?page=1&search='),
  'suite': (t) => get(t, `suite/${pick(t.jobs)}`),
  'comparisons': (t) => rows(get(t, `comparison/?start=0&length=${PER}&order%5B0%5D%5Bcolumn%5D=1&order%5B0%5D%5Bdir%5D=desc&q=`)[0]),
  'comparison': (t) => {
    const [id, jobs] = pick(t.comparisons);
    get(t, `comparison/${id}`);
    get(t, `results/?jobs=${jobs}&comparison=${id}`);
  },
  'regressions': (t) => rows(get(t, 'regression/')[0]),
  'regression': (t) => get(t, `/0/regression/${t.regression}`),
  'problems': (t) => get(t, `problem/?status=open&kind=&page=1&per_page=${PER}&search=`),
  'hosts': (t) => rows(get(t, 'hw_farm/?start=0&length=5000')[0]),

  'heartbeat': () => {
    const { target, number, url } = running();
    send(target, [['POST', `${url}/heartbeat`, {
      session: uuid('0006', target.tenant, number), status: 'RUNNING', progress_done: loop % 100, progress_total: 100, eta: 60,
      current_test: { tag: 'Search orders', group: 'Group 1' },
    }]]);
  },
  // A running suite sends its results after each test. The same tests again: the number of rows stays the same
  'results of a running job': () => {
    const { target, number, url } = running(), now = Date.now();
    const tests = [0, 1].map((i) => ({
      ...test(target.tenant, i, now), uuid: uuid('0007', target.tenant, number * 2 + i), scores: [100 + (loop % 9)] }));
    send(target, [['PATCH', url, { tests }]]);
  },
  'rename a job': (t) => send(t, [['PATCH', `job/${t.jobs[worker() % t.jobs.length]}`, { title: `A renamed job ${loop % 2}` }]]),
};

let reported = false;

/** In ms with fractions. Date.now() has whole ones, and many requests take 2 ms. */
const now = () => exec.instance.currentTestRunDuration;

function one(measured) {
  // A scope with many tenants: each request is from another one
  const target = targets[(worker() * 31 + loop) % targets.length], start = now();
  try {
    OPS[OP](target);
    if (measured) {
      done.add(1);
      latency.add(now() - start);
    }
  } catch (error) {
    if (!(error instanceof Failed)) throw error;
    failed.add(1);
    if (!reported) console.error(error.message);
    reported = true;
    sleep(0.1); // a server that has crashed refuses the requests at once, do not send thousands of them
  }
  loop += 1;
}

export default function () {
  repeat(one, { seconds: DURATION, loops: LOOPS, workers: WORKERS, warmup: 1 });
}

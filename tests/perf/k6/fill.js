// Adds data with the REST API, as the test suites and the users do. WHAT: jobs, comparisons, or problems.
import http from 'k6/http';
import { Counter, Trend } from 'k6/metrics';
import { SharedArray } from 'k6/data';
import { repeat, worker, TREND_STATS } from './pt.js';
import { headers, job } from './world.js';

export { handleSummary } from './pt.js';

const { URL, WHAT } = __ENV;
const WORKERS = Number(__ENV.WORKERS), COUNT = Number(__ENV.COUNT), FROM = Number(__ENV.FROM), EPOCH = Number(__ENV.EPOCH);

export const options = {
  scenarios: { fill: { executor: 'per-vu-iterations', vus: WORKERS, iterations: 1, maxDuration: '24h' } },
  summaryTrendStats: TREND_STATS,
};

const latency = new Trend('op_latency', true);
const done = new Counter('op_done'), failed = new Counter('op_failed'), tests = new Counter('tests_added');

// The jobs are computed here. The others need the ids of jobs, so the suite writes them to a file: [tenant, project, body]
const items = new SharedArray('items', () => (__ENV.ITEMS ? JSON.parse(open(__ENV.ITEMS)) : []));

// The number of the last item of this worker. The items go around: worker 0, worker 1, and so on
let next = -1;

function request(n) {
  if (WHAT === 'jobs') {
    const { tenant, body } = job(n, EPOCH);
    return [tenant, 'job/', 0, body];
  }
  const [tenant, project, body] = items[n];
  return [tenant, `${WHAT === 'comparisons' ? 'comparison' : 'problem'}/`, project, body];
}

function one(measured) {
  if (!measured) return void http.get(`${URL}/readyz`, { tags: { name: 'warm-up' } });
  next = next < 0 ? FROM + worker() : next + WORKERS;
  const [tenant, path, project, body] = request(next);
  const r = http.post(`${URL}/api/v1.0/${project}/${path}`, JSON.stringify(body), {
    headers: headers(tenant), timeout: '120s', tags: { name: `add ${WHAT}` } });
  if (r.status !== 200) {
    failed.add(1);
    if (__ITER === 0 && worker() === 0) console.error(`${path} ${r.status}: ${String(r.body).slice(0, 300)}`);
    return;
  }
  done.add(1);
  latency.add(r.timings.duration);
  if (WHAT === 'jobs') tests.add(body.tests.length);
}

export default function () {
  repeat(one, { loops: COUNT, workers: WORKERS, warmup: 1 });
}

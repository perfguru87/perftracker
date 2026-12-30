// What is in a job, by its number. `lib/world.py` says who owns it: keep both files the same.
// Nothing is random: the same number always gives the same job, also in another run.

const LARGE = 4, BUSY = 100, DAY = 86400000;
// Projects of a tenant, suites of a project, and hosts of a tenant
const SIZES = { large: [10, 50, 40], medium: [3, 10, 10], small: [1, 3, 2] };
const KINDS = ['Create an order', 'Search orders', 'Read a file', 'Write a file', 'Login', 'Open the page', 'Export a report',
  'Send a message', 'Compile a query', 'Restore a backup'];

export const scopeOf = (tenant) => (tenant < LARGE ? 'large' : tenant < BUSY ? 'medium' : 'small');

export const headers = (tenant) => ({ Authorization: `Bearer perf-tenant-${tenant}`, 'Content-Type': 'application/json' });

/** A number from 0 to 2^32 that looks random, but is always the same for the same arguments. */
export function mix(n, salt) {
  let h = Math.imul((n ^ Math.imul(salt, 0x9e3779b1)) >>> 0, 0x85ebca6b);
  h = Math.imul(h ^ (h >>> 13), 0xc2b2ae35);
  return (h ^ (h >>> 16)) >>> 0;
}

/** `kind` says what has this uuid, 4 hex digits. The server locks a new job by the last 16 digits of its uuid, so they must
 * differ between jobs, or all uploads wait for one lock. */
export const uuid = (kind, a, b = 0) => {
  const hex = (n, size) => n.toString(16).padStart(size, '0');
  return `${hex(a, 8)}-${kind}-4000-8000-${hex(b, 12)}`;
};

function tenantOf(n) {
  const place = n % 100, hundred = Math.floor(n / 100);
  if (place < 40) return place % LARGE;
  if (place < 70) return LARGE + ((hundred * 30 + place - 40) % (BUSY - LARGE));
  return BUSY + hundred;
}

/** Most jobs are small, some are big: 90% have 2 tests, 9% have 10, and 1% has 100. It is 3.7 on average. */
function testsOf(n) {
  const part = mix(n, 1) % 100;
  return part < 90 ? 2 : part < 99 ? 10 : 100;
}

/** 1% of the jobs ended in the last 6 days, the others in the two years before: Home shows only the last week. */
function endOf(n, epoch) {
  const part = mix(n, 2) / 4294967296;
  return epoch - Math.round((mix(n, 3) % 100 === 0 ? 6 * part : 6 + 724 * part) * DAY);
}

/** The tests of a suite have the same names in all its jobs, so the page of a job can show the runs before it. */
export function test(job, i, begin) {
  const slow = i % 2 === 1, base = 100 + (mix(i, 4) % 900);
  return {
    uuid: uuid('0002', job, i), group: `Group ${Math.floor(i / 10) + 1}`,
    tag: `${KINDS[i % 10]}, ${slow ? 'latency' : 'rate'}, ${1 << (Math.floor(i / 20) % 5)} workers`,
    category: `${(Math.floor(i / 10) % 10) * 1000} orders`, scores: [base * (0.95 + (mix(job, i + 5) % 100) / 1000)],
    metrics: slow ? 'ms' : 'requests/sec', less_better: slow, errors: mix(job, i + 6) % 200 === 0 ? 1 : 0, loops: 1000,
    status: 'SUCCESS', begin: new Date(begin + i * 1000).toISOString(), end: new Date(begin + i * 1000 + 900).toISOString(),
    description: 'A test of the performance suite of PerfTracker',
  };
}

export function job(n, epoch) {
  const tenant = tenantOf(n), [projects, suites, hosts] = SIZES[scopeOf(tenant)];
  const project = mix(n, 10) % projects, suite = mix(n, 11) % suites, host = mix(suite, 12) % hosts;
  const count = testsOf(n), end = endOf(n, epoch), begin = end - count * 1000;
  return {
    tenant,
    body: {
      uuid: uuid('0001', n, n), project_name: `Project ${project + 1}`, title: `Nightly run of suite ${suite + 1}, build ${n}`,
      suite_name: `Suite ${suite + 1}`, suite_ver: '1', cmdline: `./suite_${suite + 1}.py --build ${n}`, author: 'perf',
      product_name: 'Shop', product_ver: `1.0.${Math.floor(n / 5000)}`, begin: new Date(begin).toISOString(),
      end: new Date(end).toISOString(), tests: Array.from({ length: count }, (_, i) => test(n, i, begin)),
      env_nodes: [{
        uuid: uuid('0003', n), hw_uuid: uuid('0004', tenant, host), name: `host-${host + 1}`, hostname: `host-${host + 1}`,
        node_type: 'Host', version: 'Ubuntu 24.04', cpus: 16, ram_mb: 65536, params: '',
      }],
    },
  };
}

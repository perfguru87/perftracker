import assert from 'node:assert/strict';
import {test} from 'node:test';
import {makeJob, openJob, running} from './page.js';

// Test 3 has errors, test 5 is failed, there are server errors during the tests 5 and 7
const BROKEN = {3: {errors: 2}, 5: {status: 'FAILED', score: null, log_errors: 4}, 7: {log_errors: 1}};
const CURRENT = {tag: 'Delete', group: 'Delete group', category: '1000 events', begin: new Date().toISOString(), cmdline: '', description: ''};
const VIEWS = ['prev', 'data', 'log'];

// The page must also have no errors in the console
const check = (name, f) => test(name, async t => {
  const pages = []; await f(async (...a) => { const p = await openJob(t, ...a); pages.push(p); return p; });
  assert.deepEqual(pages.flatMap(p => p.errors), []);
});

check('the job has three views, and none has a selector of the order', async open => {
  const p = await open(makeJob({change: BROKEN}));
  assert.deepEqual(p.texts('[data-a=tab]'), ['Results preview', 'Data view', 'Test log']);
  assert.deepEqual(p.texts('[data-a=tab][aria-pressed=true]'), ['Results preview']);
  for (const v of VIEWS) {
    await p.view(v);
    assert.doesNotMatch(p.text(p.d.body), /Errors first|Worst first|By group|Tests log/);
  }
});

check('the preview and the data are always by group, in the order of the tests', async open => {
  const p = await open(makeJob({change: {7: {errors: 1}}}));
  assert.deepEqual(p.texts('.pv h3'), ['#1 Write events/sec, higher is better', '#2 Read ms, p95, lower is better']);
  assert.deepEqual(p.cards(), ['1 worker', '8 workers', '64 workers', 'Result']);
  await p.view('data');
  assert.deepEqual(p.texts('tr.fh'), ['1Write events/sec, higher is better', '2Read ms, p95, lower is better']);
  assert.deepEqual(p.names(), ['1 worker', '8 workers', '64 workers', 'Result']);
});

check('"Group by workers" is to the right of the filters, only in the preview', async open => {
  const p = await open(makeJob({change: BROKEN})), box = () => p.d.querySelector('[data-set=wk]');
  const bar = [...box().closest('.bar').children].map(p.text);
  assert.deepEqual(bar.slice(0, 4), ['All 4', 'Test errors 2', 'Server errors 2', 'Group by workers']);
  await p.click('[data-set=wk]');
  assert.deepEqual(p.cards(), ['#1 Write', '#2 Read']);
  assert.deepEqual(p.filters(), ['All 2', 'Test errors 1', 'Server errors 2']);
  for (const v of ['data', 'log']) { await p.view(v); assert.equal(box(), null); }
});

check('the filters select the tests with errors in every view', async open => {
  const p = await open(makeJob({change: BROKEN}));
  const shown = {prev: p.cards, data: p.names, log: p.names};
  const expected = {
    prev: [['All 4', 'Test errors 2', 'Server errors 2'], ['8 workers', '64 workers'], ['64 workers', 'Result']],
    data: [['All 4', 'Test errors 2', 'Server errors 2'], ['8 workers', '64 workers'], ['64 workers', 'Result']],
    log: [['All 8', 'Test errors 2', 'Server errors 2'], ['Write, 64 workers', 'Write, 8 workers'], ['Read', 'Write, 64 workers']],
  };
  for (const v of VIEWS) {
    await p.view(v); await p.filter('all'); assert.deepEqual(p.filters(), expected[v][0], v);
    await p.filter('x'); assert.deepEqual(shown[v](), expected[v][1], v);
    await p.filter('srv'); assert.deepEqual(shown[v](), expected[v][2], v);
  }
});

check('a job without errors has no filters of errors', async open => {
  const p = await open(makeJob());
  for (const [v, all] of [['prev', 4], ['data', 4], ['log', 8]]) { await p.view(v); assert.deepEqual(p.filters(), [`All ${all}`]); }
});

check('the page tells if the server errors are not during the tests', async open => {
  const p = await open(makeJob({logErrors: 198}));
  for (const v of VIEWS) {
    await p.view(v); assert.deepEqual(p.filters().slice(1), ['Test errors 0', 'Server errors 0']);
    await p.filter('srv'); assert.match(p.text(p.d.body), /The server log has 198 errors during the job, but none of them during a test/);
    await p.click('[data-a=jr]'); assert.match(p.pressed()[0], /^All/);
  }
});

check('the log has all columns, the latest test is on the top', async open => {
  const p = await open(makeJob({change: BROKEN}), {hash: '#tab=log'}), rows = p.rows();
  assert.deepEqual(p.texts('th'), ['Test', 'Started', 'Duration', 'Status', 'Score', 'Metric', 'Test errors', 'Server errors']);
  assert.equal(rows.length, 8);
  assert.deepEqual(rows.map(r => r[0]).slice(0, 2), ['ReadRead group · 2000 events', 'ReadRead group · 1000 events']);
  const values = n => rows[8 - n].filter((_, i) => i !== 1);   // the time depends on the time zone
  assert.deepEqual(values(1), ['Write, 1 workerWrite group · 1000 events', '10 s', 'Success', '100', 'events/sec', '0', '0']);
  assert.deepEqual(values(3).slice(2), ['Success', '300', 'events/sec', '2', '0']);
  assert.deepEqual(values(5).slice(2), ['Failed', '', 'events/sec', '0', '4']);
});

check('a job without a server log has no numbers of server errors', async open => {
  const none = Object.fromEntries([1, 2, 3, 4, 5, 6, 7, 8].map(n => [n, {log_errors: null}]));
  const p = await open(makeJob({change: none, logErrors: null}), {hash: '#tab=log'});
  assert.ok(p.rows().every(r => r[7] === ''));
});

check('the running test is the first one in the log', async open => {
  const p = await open(makeJob({change: BROKEN, status: running(CURRENT)}), {hash: '#tab=log'}), [first, second] = p.rows();
  assert.equal(first[0], 'DeleteDelete group · 1000 events'); assert.equal(first[3], 'In progress');
  assert.deepEqual(first.slice(4), ['', '', '', '']); assert.match(second[0], /^Read/);
  assert.equal(p.filters()[0], 'All 8');
  for (const f of ['x', 'srv']) { await p.filter(f); assert.ok(!p.names().includes('Delete')); }
  await p.filter('all'); await p.click('tr[data-r=cur] .nm');
  assert.deepEqual(p.texts('.side h3'), ['Delete']);
});

check('the log follows the running job', async open => {
  const job = makeJob({status: running(CURRENT)}), p = await open(job, {hash: '#tab=log'});
  job.meta.status = running({...CURRENT, tag: 'Update'}); await p.poll();
  assert.equal(p.names()[0], 'Update');
  job.meta.status = makeJob().meta.status; job.tests.push({...job.tests[0], id: 9, tag: 'Update'}); await p.poll();
  assert.equal(p.names()[0], 'Update'); assert.equal(p.rows()[0][3], 'Success'); assert.equal(p.rows().length, 9);
});

check('the search works together with the filters', async open => {
  const p = await open(makeJob({change: BROKEN}));
  await p.search('write 64'); assert.deepEqual(p.cards(), ['64 workers']);
  await p.view('data'); assert.deepEqual(p.names(), ['64 workers']);
  await p.view('log'); assert.deepEqual(p.names(), ['Write, 64 workers', 'Write, 64 workers']);
  await p.filter('srv'); assert.deepEqual(p.names(), ['Write, 64 workers']);
  await p.search('nothing'); assert.match(p.text(p.d.body), /No results match/);
});

check('the address keeps the view and the filter', async open => {
  const job = makeJob({change: BROKEN}), p = await open(job);
  await p.view('log'); await p.filter('srv'); assert.equal(p.hash(), '#tab=log&f=srv');
  const q = await open(job, {hash: p.hash()});
  assert.deepEqual(q.pressed(), ['Server errors 2']); assert.deepEqual(q.names(), ['Read', 'Write, 64 workers']);
});

check('with a baseline the results also have verdicts, the log does not', async open => {
  const slow = {1: {score: 50}, 2: {score: 100}}, p = await open(makeJob({change: {...slow, 7: {errors: 1}}}), {baseline: makeJob({id: 6}), hash: '#base=6'});
  assert.deepEqual(p.filters(), ['All 4', 'Test errors 1', 'Server errors 0', 'Worse 1', 'No change 2']);
  await p.filter('w'); assert.deepEqual(p.cards(), ['1 worker']);
  await p.view('data'); assert.deepEqual(p.names(), ['1 worker']);
  await p.view('log'); assert.deepEqual(p.filters(), ['All 8', 'Test errors 1', 'Server errors 0']); assert.deepEqual(p.pressed(), ['All 8']);
});

check('the names of the tests are not HTML', async open => {
  const p = await open(makeJob({change: {8: {tag: '<img src=x>', group: '<b>g</b>', metrics: '<i>m</i>'}}, status: running({...CURRENT, tag: '<img src=y>'})}), {hash: '#tab=log'});
  assert.equal(p.d.querySelector('#app img, #app td i, #app td .mu b'), null);
  assert.deepEqual(p.names().slice(0, 2), ['<img src=y>', '<img src=x>']);
});

// A host with three containers: all limits, one disk limit, and only a limit of the memory
const node = (name, type, more = {}) => ({name, display_name: name, node_type: {name: type}, version: '', ip: '', hostname: '', params: null, cpus: null, cpus_topology: null,
  ram_mb: null, disk_gb: null, disk_iops: null, disk_mbps: null, links: '', hw_chassis: null, hw_node: null, children: [], ...more});
const HOST = {cpus: 8, cpus_topology: 'Apple M5 Pro', ram_mb: 15957, params: 'profile=small'};
const withNodes = (...children) => { const job = makeJob(); job.meta.env_node = [node('vm', 'Docker VM', {...HOST, children})]; return job; };
const hardware = p => p.texts('.jc.six > div').find(s => s.startsWith('Hardware'));

check('the Hardware card has the limits of the nodes inside of the first node', async open => {
  const p = await open(withNodes(node('server', 'Docker container', {cpus: 4, ram_mb: 16384, disk_iops: 6000, disk_mbps: 145, params: 'build=release'}),
    node('database', 'Docker container', {cpus: 2, ram_mb: 8192, disk_iops: 3600}), node('client', 'KVM VM', {ram_mb: 2048}), node('redis', 'Component')));
  assert.equal(hardware(p), 'Hardware8 CPUApple M5 Pro, 15.6 GB RAMserver: 4 CPU, 16 GB RAM, IO: 6000 iops, 145 MB/sec'
    + 'database: 2 CPU, 8 GB RAM, IO: 3600 iops, unlim MB/secclient: unlim CPU, 2 GB RAM, IO: unlim iops, unlim MB/sec');
  await p.click('[data-a=jd]');
  const nodes = p.texts('.jinfo .node');
  assert.equal(nodes[0], 'vmTypeDocker VMCPU8 Apple M5 ProRAM15.6 GB');   // its parameters are in the section Parameters, it has no limits of the disk
  assert.equal(nodes[1], 'serverTypeDocker containerCPU4RAM16 GBIO6000 iops, 145 MB/secParametersbuild: release');
  assert.equal(nodes[2], 'databaseTypeDocker containerCPU2RAM8 GBIO3600 iops, unlim MB/sec');
  assert.equal(nodes[3], 'clientTypeKVM VMRAM2 GB');
  assert.equal(nodes[4], 'redisTypeComponent');
});

check('a job of a server without the limits of the disk, and a job without inner nodes, look as before', async open => {
  const old = ({disk_iops, disk_mbps, ...e}) => e, job = withNodes();
  job.meta.env_node = job.meta.env_node.map(old);
  let p = await open(job);
  assert.equal(hardware(p), 'Hardware8 CPUApple M5 Pro15.6 GB RAM');
  assert.equal(p.d.querySelector('.jc.lims'), null);
  const job2 = withNodes(old(node('server', 'Docker container', {cpus: 2, ram_mb: 8192})));
  p = await open(job2);
  assert.match(hardware(p), /server: 2 CPU, 8 GB RAM, IO: unlim iops, unlim MB\/sec$/);
  await p.click('[data-a=jd]');
  assert.equal(p.texts('.jinfo .node')[1], 'serverTypeDocker containerCPU2RAM8 GB');
});

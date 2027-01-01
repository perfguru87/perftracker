import assert from 'node:assert/strict';
import {test} from 'node:test';
import {IDLE, makeJob, noUsage, openJob, running} from './page.js';
import {readFileSync} from 'node:fs';

const CSS = readFileSync(new URL('../../static/css/pt_new.css', import.meta.url), 'utf8');

// Test 3 has errors, test 5 is failed, there are server errors during the tests 5 and 7
const BROKEN = {3: {errors: 2}, 5: {status: 'FAILED', score: null, log_errors: 4}, 7: {log_errors: 1}};
const CURRENT = {tag: 'Delete', group: 'Delete group', category: '1000 events', begin: new Date().toISOString(), cmdline: '', description: ''};
const VIEWS = ['charts', 'data', 'log'];
const W = ['Write', 'Write', 'Write', 'Read'];          // the cards of the job without a filter
// jsdom has no layout, so it draws the charts only with this
const layout = p => p.d.defaultView.Object.defineProperties(p.d.defaultView.HTMLElement.prototype, {clientWidth: {get: () => 400, configurable: true}, clientHeight: {get: () => 150, configurable: true}});

// The page must also have no errors in the console
const check = (name, f) => test(name, async t => {
  const pages = [];
  await f(async (job, o) => { const p = await openJob(t, job, o); pages.push(p); return p; });
  assert.deepEqual(pages.flatMap(p => p.errors), []);
});

check('the job has five views, and none has a selector of the order', async open => {
  const p = await open(makeJob({change: BROKEN}));
  assert.deepEqual(p.texts('[data-a=tab]'), ['Summary', 'Charts', 'Data view', 'Test log', 'Test output']);
  for (const hash of ['#tab=charts', '#tab=prev']) { const q = await open(makeJob(), {hash}); assert.deepEqual(q.texts('[data-a=tab][aria-pressed=true]'), ['Charts']); assert.equal(q.hash(), '#tab=charts'); }   // an old link to Large charts too
  for (const v of VIEWS) {
    await p.view(v);
    assert.doesNotMatch(p.text(p.d.body), /Errors first|Worst first|By group|Tests log/);
  }
});

check('the preview and the data are always by group, in the order of the tests', async open => {
  const p = await open(makeJob({change: {7: {errors: 1}}}));
  assert.deepEqual(p.cards(), W); assert.deepEqual(p.lines(), ['1 worker', '8 workers', '64 workers', '']);
  await p.view('data');
  assert.deepEqual(p.texts('tr.fh'), ['1Write events/sec, higher is better', '2Read ms, p95, lower is better']);
  assert.deepEqual(p.names(), ['1 worker', '8 workers', '64 workers', 'Result']);
});

check('"Group by workers" is in the settings of the charts, only in the preview', async open => {
  const p = await open(makeJob({change: BROKEN})), box = () => p.d.querySelector('[data-set=wk]');
  assert.equal(box(), null); await p.click('[data-a=cm]');
  await p.click('[data-set=wk]');
  assert.deepEqual(p.cards(), ['Write', 'Read']); assert.match(p.hash(), /workers=1/);
  assert.deepEqual(p.filters(), ['All 2', 'To check 0', 'Test errors 1', 'Server errors 2']);
  await p.view('data'); assert.equal(p.d.querySelector('.cfg'), null);   // a click beside the panel closes it
  await p.click('[data-a=cm]'); assert.equal(box(), null);
  await p.view('log'); assert.equal(p.d.querySelector('[data-a=cm]'), null);
});

check('the filters select the tests with errors in every view', async open => {
  const p = await open(makeJob({change: BROKEN}));
  const shown = {charts: p.lines, data: p.names, log: p.names};
  const expected = {
    charts: [['All 4', 'To check 0', 'Test errors 2', 'Server errors 2'], ['8 workers', '64 workers'], ['64 workers', '']],
    data: [['All 4', 'To check 0', 'Test errors 2', 'Server errors 2'], ['8 workers', '64 workers'], ['64 workers', 'Result']],
    log: [['All 8', 'To check 0', 'Test errors 2', 'Server errors 2'], ['Write, 64 workers', 'Write, 8 workers'], ['Read', 'Write, 64 workers']],
  };
  for (const v of VIEWS) {
    await p.view(v); await p.filter('all'); assert.deepEqual(p.filters(), expected[v][0], v);
    await p.filter('x'); assert.deepEqual(shown[v](), expected[v][1], v);
    await p.filter('srv'); assert.deepEqual(shown[v](), expected[v][2], v);
  }
});

check('a job without errors has no filters of errors', async open => {
  const p = await open(makeJob());
  for (const [v, all] of [['charts', 4], ['data', 4], ['log', 8]]) { await p.view(v); assert.deepEqual(p.filters(), [`All ${all}`, 'To check 0']); }
});

check('the page tells if the server errors are not during the tests', async open => {
  const p = await open(makeJob({logErrors: 198}));
  for (const v of VIEWS) {
    await p.view(v); assert.deepEqual(p.filters().slice(1), ['To check 0', 'Test errors 0', 'Server errors 0']);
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
  await p.search('write 64'); assert.deepEqual(p.lines(), ['64 workers']);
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
  assert.deepEqual(p.filters(), ['All 4', 'To check 0', 'Test errors 1', 'Server errors 0', 'Worse 1', 'No change 2']);
  await p.filter('w'); assert.deepEqual(p.lines(), ['1 worker']);
  await p.view('data'); assert.deepEqual(p.names(), ['1 worker']);
  await p.view('log'); assert.deepEqual(p.filters(), ['All 8', 'To check 0', 'Test errors 1', 'Server errors 0']); assert.deepEqual(p.pressed(), ['All 8']);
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
// A line of the table of the card: the name, what the node is, and for the CPU, the memory and the disk their limits
const environment = p => p.texts('.envc tbody tr');
// The title and the lines of each node of Job details, without the nodes inside of it
const details = p => [...p.d.querySelectorAll('.jinfo .node')].map(n => `${p.text(n.querySelector('b'))}: ${p.text(n.querySelector('.kv'))}`);

check('the Environment card and the job details have a link to the main dashboard in Grafana', async open => {
  const job = (links, dashboards) => { const j = withNodes(node('perf_server', 'Docker container')); j.meta.links = links; j.meta.dashboards = dashboards; return j; };
  const run = 'http://grafana/d/perf-run?var-run=r1&from=1&to=2', env = 'http://grafana/d/perf-env?var-run=r1&from=1&to=2', own = '/grafana/d/perf-run-my?var-run=r1&from=1&to=2';
  const gear = {uid: 'my', title: 'My', url: '/grafana/d/my?var-run=r1'}, main = {uid: 'perf-run-my', title: 'My, whole run', url: own};
  // The own version of the suite, then the one of PerfTracker. An older job has a separate link to the environment, or only the oldest name
  for (const [url, links, dashboards] of [[own, {}, [gear, main]], [run, {'Grafana: whole run': run}, [gear]], [run, {'Grafana: whole run': run}, [{...main, url: ''}]],
    [env, {'Grafana: whole run': run, 'Grafana: environment': env}], [run, JSON.stringify({Grafana: run})]]) {
    const p = await open(job(links, dashboards)), logo = p.d.querySelector('.envc .links a');
    assert.equal(logo.getAttribute('href'), url); assert.equal(logo.className, 'gfl'); assert.equal(logo.getAttribute('aria-label'), 'Grafana');   // the logo is the link
    assert.ok(p.texts('.menu a[target=_blank]').length, 'the menu of the job has all its links');
  }
  assert.equal((await open(job({Docs: 'http://docs/'}))).d.querySelector('.envc .links a'), null);
});

check('the Environment card has a line for each node, with its limits', async open => {
  const p = await open(withNodes(node('perf_server', 'Docker container', {cpus: 4, ram_mb: 16384, disk_iops: 6000, disk_mbps: 145, params: 'build=release'}),
    node('perf_database', 'Docker container', {cpus: 2, ram_mb: 8192, disk_iops: 3600, software: {PostgreSQL: '18.7'}, files: [{uuid: 'f1', filename: 'postgresql.conf', description: 'Settings'}]}),
    node('perf_client', 'KVM VM', {ram_mb: 2048}), node('perf_redis', 'Component')));
  // The names are without their common beginning. A limit that is not set is 'unlim' for a node that can have limits
  assert.deepEqual(environment(p), ['VMApple M5 Pro815.6Unlim', 'ServerDocker4166,000145 MB/sec', 'DatabasePostgreSQL 18.7, Docker283,600', 'ClientVMUnlim2 cap2Unlim', 'RedisComponent']);
  // A closed card has all nodes with their limits in one row
  assert.deepEqual([...p.d.querySelectorAll('.envc > .elm > div')].map(e => [p.text(e.querySelector('b')), p.text(e.querySelector('span'))]), [['VM', '8 CPU, 15.6 GB'], ['Server', '4 CPU, 16 GB, IO 6,000 iops, 145 MB/sec'], ['Database', '2 CPU, 8 GB, IO 3,600 iops, unlim MB/sec'], ['Client', '2 GB'], ['Redis', 'no limits']]);
  // The bars: a container with a limit is as wide as its part of the virtual machine, the other ones share the rest
  assert.deepEqual(p.texts('.envc .gr'), ['CPU4 CPUServer2 CPUDatabaseUnlimClient75%6 of 8 given', 'RAM16 GBServer8 GBDatabase2 GBClient167%26 of 15.6 GB given', 'Diskiops6,000Server3,600DatabaseUnlimClient']);
  assert.deepEqual([...p.d.querySelectorAll('.gr:first-child .sg')].map(e => e.style.getPropertyValue('--w')), ['50.00', '25.00', '25.00']);
  assert.equal(p.d.querySelectorAll('.envc .fr').length, 0);   // nothing is left: the containers together have more memory than the machine
  assert.match(p.text(p.d.querySelector('.envc > .bar')), /limits only, no load metrics/);
  await p.click('.menu [data-a=jd]');
  // Job details have the nodes once, not the tree of the card again. The title is what a node is, its name is a line
  assert.equal(p.d.querySelector('.jinfo .z'), null);
  assert.equal(p.d.querySelectorAll('.jinfo .node > .kids > .node').length, 4);
  const nodes = details(p);
  assert.equal(nodes[0], 'VM: NamevmTypeDocker VMCPU8 Apple M5 ProRAM15.6 GB');   // its parameters are in the section Parameters, it has no limits of the disk
  assert.equal(nodes[1], 'Server: Nameperf_serverTypeDocker containerCPU4RAM16 GBIO6000 iops, 145 MB/secParametersbuild: release');
  assert.equal(nodes[2], 'Database: Nameperf_databaseTypeDocker containerSoftwarePostgreSQL 18.7CPU2RAM8 GBIO3600 iops, unlim MB/secFilespostgresql.conf Settings');
  assert.equal(p.d.querySelector('.jinfo .node a[download]').getAttribute('href'), '/1/artifact_content/f1');
  assert.equal(nodes[3], 'Client: Nameperf_clientTypeKVM VMRAM2 GB');
  assert.equal(nodes[4], 'Redis: Nameperf_redisTypeComponent');
});

check('the environment can be a host, a host with containers, or a host with a virtual machine and containers', async open => {
  const job = makeJob(), docker = name => node(name, 'Docker container', {cpus: 2, ram_mb: 8192}), mac = {cpus: 18, cpus_topology: 'Apple M5 Pro', ram_mb: 65536};
  job.meta.env_node = [node('mac', 'Host', mac)];
  const alone = await open(job);
  assert.deepEqual(environment(alone), ['HostApple M5 Pro1864']);
  // Nothing to show in the bars, so the table is always open
  assert.equal(alone.d.querySelector('.envc .bars, .envc .tg'), null); assert.ok(alone.d.querySelector('.envc.open'));
  job.meta.env_node = [node('mac', 'Host', {...mac, children: [docker('eb_perf_server')]})];
  assert.deepEqual(environment(await open(job)), ['HostApple M5 Pro1864', 'eb_perf_serverDocker28Unlim']);
  job.meta.env_node = [node('mac', 'Host', {...mac, children: [node('colima', 'Docker VM', {cpus: 16, ram_mb: 40027, children: [docker('eb_perf_server'), docker('eb_perf_client')]})]})];
  const p = await open(job);
  assert.deepEqual(environment(p), ['HostApple M5 Pro1864', 'VMColima1639.1Unlim', 'ServerDocker28Unlim', 'ClientDocker28Unlim']);
  // The lines of the tree: a node hangs on its parent, and the last one ends the line
  assert.deepEqual([...p.d.querySelectorAll('.envc tbody tr')].map(r => [r.style.getPropertyValue('--d'), [...r.querySelectorAll('.eln, .eel')].map(e => e.className.replace('eln', '|').replace('eel', '-') + e.style.getPropertyValue('--x')).join(' ')]),
    [['0', '| dn0'], ['1', '| up0 -0 | dn1'], ['2', '|1 -1'], ['2', '| up1 -1']]);
  // Two hosts have their names
  job.meta.env_node = [node('mac1', 'Host', mac), node('mac2', 'Host', {...mac, children: [docker('db')]})];
  assert.deepEqual(environment(await open(job)), ['mac1Host, Apple M5 Pro1864', 'mac2Host, Apple M5 Pro1864', 'dbDocker28Unlim']);
});

check('a virtual machine of a registered host is shown inside of this host', async open => {
  // An older suite reports only the machine of Docker, and the server knows its host from Test Infrastructure
  const job = withNodes(node('perf_server', 'Docker container', {cpus: 2, ram_mb: 8192}), node('perf_client', 'Docker container'));
  Object.assign(job.meta.env_node[0], {name: 'colima on mac', display_name: 'colima on mac', hw_node: 7, version: 'Ubuntu 24.04', host: {id: 7, name: 'mac', hostname: 'mac.local', ip: '', os: 'macOS 26.5',
    vendor: 'Apple Inc.', model: 'Mac17,8', cpus_count: 18, cpu_info: 'Apple M5 Pro', ram_gb: 64, ram_info: '', storage_tb: 0.99, storage_info: ''}});
  const p = await open(job);
  assert.deepEqual(environment(p), ['HostApple M5 Pro, 990 GB disk1864', 'VMColima, Ubuntu 24.04815.6Unlim', 'ServerDocker28Unlim', 'ClientDockerUnlim6 capUnlim7.6 capUnlim']);
  assert.equal(p.d.querySelector('.envc a[href="/1/hw_farm/7"]').textContent, 'Host');
  await p.click('.menu [data-a=jd]');
  const nodes = details(p);
  assert.equal(nodes[0], 'Host: NamemacTypeHostHostname, IPmac.localSystemmacOS 26.5CPU18 Apple M5 ProRAM64 GBDisk990 GBHardwareApple Inc. Mac17,8');
  assert.equal(nodes[1], 'VM: Namecolima on macTypeDocker VMSystemUbuntu 24.04CPU8 Apple M5 ProRAM15.6 GB');
  assert.equal(p.d.querySelectorAll('.jinfo a[href="/1/hw_farm/7"]').length, 1);   // the link to the host is on the host only
  assert.equal(p.d.querySelectorAll('.jinfo .node > .kids > .node > .kids > .node').length, 2);
});

// The lines of a card at the top of the job
const cardOf = (p, name) => { const c = [...p.d.querySelectorAll('.jtops > section')].find(s => p.text(s.querySelector('h2')) === name); return [...c.querySelectorAll(':scope > div')].map(p.text); };

check('the profile is next to the host, and at the node that has the containers', async open => {
  const docker = (name, more) => node(name, 'Docker container', more), job = makeJob(), facts = p => cardOf(p, 'Environment');
  const kids = [docker('perf_server', {cpus: 2, ram_mb: 8192}), docker('perf_database', {cpus: 2, ram_mb: 8192, disk_iops: 3600, disk_mbps: 80}), docker('perf_client')];
  const vm = node('colima', 'Docker VM', {cpus: 16, ram_mb: 40027, version: 'Ubuntu 24.04.4 LTS', software: {Colima: '0.10.3'}, params: 'driver=QEMU', children: kids}), mac = {cpus: 18, cpus_topology: 'Apple M5 Pro', ram_mb: 65536};
  job.meta.env_profile = {name: 'small', about: '2 vCPU and 8 GiB'}; job.meta.env_node = [node('mac', 'Host', {...mac, children: [vm]})];
  let p = await open(job);
  assert.deepEqual(facts(p), ['mac - 18 CPU, 64 GB', 'Small infra limits - unlim CPU, unlim RAM', 'Deployment not described - 3 docker containers']);
  assert.match(p.text(await p.hover('.jcn[href$="at=profiles"]')), /^Infra limitsThe profile of the environment: the limits of the containers\.2 vCPU and 8 GiBServer: 2 CPU, 8 GB RAMDatabase: 2 CPU, 8 GB RAM, IO 3600 iops, 80 MB\/secClient: no limitsThe suite did not tell which infra profiles it has/);
  assert.deepEqual(environment(p).slice(0, 2), ['HostApple M5 Pro1864', 'VMColima 0.10.3, Ubuntu 24.04.4 LTS, small profile1639.1Unlim']);
  assert.equal(p.d.querySelectorAll('.envc tbody tr')[1].title, 'VM: colima\ndriver=QEMU');
  // Without a virtual machine the containers are on the host. The program that runs the machine can be unknown, or have no OS to tell
  job.meta.env_node = [node('linux', 'Host', {...mac, children: kids})];
  assert.equal(environment(await open(job))[0], 'HostApple M5 Pro, small profile1864');
  for (const [more, text] of [[{name: 'docker-desktop', version: 'Docker Desktop', software: {}}, 'Docker Desktop, small profile'], [{name: 'build', software: {}}, 'Ubuntu 24.04.4 LTS, small profile']]) {
    job.meta.env_node = [{...vm, ...more}]; assert.equal(environment(await open(job))[0], `VM${text}1639.1Unlim`);
  }
  // It is a text, and a job without a profile has no such fact
  job.meta.env_profile = {name: '<b>x</b>', about: ''}; p = await open(job);
  assert.equal(facts(p)[1], '<b>x</b> infra limits - unlim CPU, unlim RAM'); assert.equal(p.d.querySelector('.jcn b, .envc .sub b'), null);
  job.meta.env_profile = null; p = await open(job);
  assert.equal(facts(p)[1], 'No infra profile - unlim CPU, unlim RAM'); assert.equal(environment(p)[0], 'VMUbuntu 24.04.4 LTS1639.1Unlim');
});

check('a job of a server without the limits of the disk and the software looks the same', async open => {
  const old = ({disk_iops, disk_mbps, ...e}) => e, job = withNodes(old(node('server', 'Docker container', {cpus: 2, ram_mb: 8192})));
  job.meta.env_node = job.meta.env_node.map(old);
  const p = await open(job);
  assert.deepEqual(environment(p), ['VMApple M5 Pro815.6', 'serverDocker28']);
  await p.click('[data-a=jd]');
  assert.equal(details(p)[1], 'server: NameserverTypeDocker containerCPU2RAM8 GB');
  assert.equal(p.d.querySelector('.envc').parentElement.previousElementSibling, p.d.querySelector('.jtops'));   // under the cards of the job
  assert.equal((await open(makeJob())).d.querySelector('.envc'), null);   // no nodes, no card
});

check('the title and the status are on one line, the cards are below, and all actions are in one menu', async open => {
  const job = makeJob({status: running(CURRENT), change: BROKEN}); job.meta.artifacts = [{uuid: 'a1', filename: 'server.log', mime: 'text/plain', size: 2e6, description: '', uploaded_dt: 't1'}];
  Object.assign(job.meta, {log_errors: 5, links: {Docs: 'http://docs/', Bad: 'javascript:alert(1)'}});
  const p = await open(job), [title, status, actions] = p.d.querySelector('.hdr').children;
  assert.equal(p.text(title), 'Job 7'); assert.match(p.text(status), /^Running, 50%/);
  assert.deepEqual([...actions.children].map(e => e.tagName), ['DETAILS']);
  const ended = new Date(job.meta.end).toLocaleString('sv-SE').slice(0, 16);   // in the time zone of this computer
  assert.deepEqual(p.texts('.jtops h2'), ['Configuration', 'Environment', 'Tests metrics', 'Execution']);
  assert.deepEqual(cardOf(p, 'Configuration'), ['Target: product 2', 'Suite: suite, v1', 'perftracker-lib: not known']);
  assert.deepEqual(cardOf(p, 'Tests metrics'), ['8 tests, 2 errors', '– 5xx API errors', '5 Server log errors', '– noise']);
  assert.deepEqual(cardOf(p, 'Execution'), [`${p.text(p.d.querySelector('[data-live="7.duration"]'))}, last results at ${ended}`, '– DB volume', '– API requests total']);
  assert.deepEqual(p.texts('.jtops .jbad'), ['2 errors', '5 Server log errors']);                // only errors have a red badge
  assert.equal(p.d.querySelector('.jtops [data-a=log]').dataset.x, 'a1');                       // the server errors open the server log
  assert.deepEqual(p.texts('.menu [role=menuitem]'), ['Compare with…', 'New comparison', 'Job details', 'Server log 5', 'Export…', 'Export as Excel', 'Docs ↗', 'Edit', 'Add a note', 'Pause', 'Stop', 'Delete']);
  assert.ok([...p.d.querySelectorAll('.menu [role=menuitem]')].every(e => e.firstChild.matches('svg.mic') && e.firstChild.querySelector('path, rect, circle')), 'every command has an icon');
  // The menu closes when an action is selected, and by a click beside it
  const menu = p.d.querySelector('.menu');
  menu.open = true; await p.click('.menu [data-a=jd]'); assert.equal(menu.open, false); assert.ok(p.d.querySelector('.side .jinfo'));
  assert.equal(p.text(p.d.querySelector('.menu [data-a=jd]')), 'Hide job details');
  menu.open = true; await p.click('.jtops'); assert.equal(menu.open, false);
  // The selector of the job to compare with appears next to the menu
  assert.equal(p.d.querySelector('.hdr .pk'), null);
  await p.click('.menu [data-a=pk]'); assert.ok(p.d.querySelector('.hdr .pk .pop'));
});

const LOAD = {begin: 0, end: 600, step: 200, message: '', vm: {cpu: [1, 2, 4, 1], ram: [4e9, 4e9, 8e9, 8e9]}, host: {}, nodes: {
  perf_server: {cpu: [1, 2, 3.8, null], ram: [2 ** 33, 2 ** 33, 2 ** 33, 2 ** 33], thr: [0, .5, .5, 0], rx: [1e6, 1e6, 1e6, 1e6], tx: [2e3, 2e3, 2e3, 2e3], rd: [0, 0, 0, 0], wr: [3000, 6000, 3000, 0], wrb: [1e6, 3e6, 2e6, 0]},
  perf_database: {cpu: [.5, .5, .5, .5], ram: [1e9, 1e9, 1e9, 1e9], wr: [36, 36, 36, 36]}, perf_redis: {cpu: [.1, .3, .2, .1], ram: [1e8, 1e8, 3e8, 1e8]}}};
const loaded = () => { const job = withNodes(node('perf_server', 'Docker container', {cpus: 4, ram_mb: 16384, disk_iops: 6000, disk_mbps: 145}),
  node('perf_database', 'Docker container', {cpus: 2, ram_mb: 8192, disk_iops: 3600, software: {PostgreSQL: '18.7'}}), node('perf_client', 'KVM VM', {ram_mb: 2048}), node('perf_redis', 'Component')); job.usage = LOAD; return job; };

check('the Environment card shows the load of each node: the used part of its limit, with a chart', async open => {
  const p = await open(loaded());
  // The average of the points that are known, of the limit of the node itself
  assert.deepEqual(p.texts('.envc .sg'), ['57%Server', '25%Database', 'UnlimClient', 'UnlimRedis', '50%Server', '12%Database', '2 GBClient', 'UnlimRedis', '50%Server', '1%Database', 'UnlimClient']);
  assert.equal(p.d.querySelector('.sg[data-u=cpu]').getAttribute('aria-label'), 'Server, CPU: 57% of 4 CPU used');
  assert.equal(p.d.querySelectorAll('.envc .sg svg').length, 8);                              // the client has no metrics
  assert.doesNotMatch(p.text(p.d.querySelector('.envc > .bar')), /no load metrics/);
  // The virtual machine has its own metrics. A node without a limit has the amounts, and the disk has its limit at the left, the reads and the writes at the right
  assert.deepEqual(environment(p), ['VMApple M5 Pro825%peak 50%15.636%peak 48%Unlim', 'ServerDocker457%peak 95%1650%peak 50%6,000145 MB/sec↑ 0%↓ 50%',
    'DatabasePostgreSQL 18.7, Docker225%peak 25%812%peak 12%3,600↓ 1%', 'ClientVMUnlim2 cap2Unlim', 'RedisComponentUnlim2 cap0.18 CPUpeak 0.3 CPUUnlim15.6 cap143 MBpeak 286 MB']);
  assert.deepEqual(p.texts('.envc .hot'), []);                                               // an average under 85% is not marked
  const hot = loaded(); hot.usage = {...LOAD, nodes: {perf_database: {cpu: [1.8, 1.9, 2, 1.9]}}};
  assert.deepEqual((await open(hot)).texts('.envc .hot'), ['95%', '95%']);                    // in the bar and in the table
});

check('the reads of a disk go up and the writes go down, in one scale for the nodes without a limit', async open => {
  const job = loaded(); job.meta.env_node[0].children.forEach(e => { e.disk_iops = e.disk_mbps = null; });
  job.usage = {...LOAD, vm: {...LOAD.vm, rd: [10, 10, 10, 10], wr: [100, 300, 100, 100]}, nodes: {perf_server: {rd: [0, 50, 0, 0], wr: [0, 0, 25, 0]}, perf_database: {rd: [0, 0, 0, 0], wr: [100, 200, 100, 0]}}};
  let p = await open(job); const disk = () => [...p.d.querySelectorAll('.gr')].pop();
  assert.equal(p.text(disk()), 'DiskiopsUnlimServerUnlimDatabaseUnlimClient10 / 150read / write');
  assert.equal(disk().querySelector('.sg').getAttribute('aria-label'), 'Server, Disk IO: 13 read, 6 write per second, no limit');
  assert.deepEqual([...disk().querySelectorAll('.sg')].map(e => [...e.querySelectorAll('polyline')].map(l => l.getAttribute('points'))),
    [['0,50.0 1,37.5 2,50.0 3,50.0', '0,50.0 1,50.0 2,56.3 3,50.0'], ['0,50.0 1,50.0 2,50.0 3,50.0', '0,75.0 1,100.0 2,75.0 3,50.0'], []]);
  assert.match(environment(p)[0], /Unlim↑ 10↓ 150$/);
  p = await open(job, {hash: '#envview=charts'});
  assert.equal(p.d.querySelector('.plot[data-ec=disk] .ln[data-n="1"]').getAttribute('d'), 'M0 50.0h0L1 41.7L2 50.0L3 50.0M0 50.0h0L1 50.0L2 54.2L3 50.0');
  // Different limits for the reads and for the writes, and one of them can have none
  const split = loaded(), [server, database] = split.meta.env_node[0].children; split.usage = job.usage;
  Object.assign(server, {disk_iops: null, disk_read_iops: 500, disk_write_iops: 100}); Object.assign(database, {disk_iops: null, disk_read_iops: null, disk_write_iops: 200});
  p = await open(split); assert.match(environment(p)[1], /↑ 500↓ 100145 MB\/sec↑ 3%↓ 6%$/); assert.match(environment(p)[2], /↑ unlim↓ 200↑ 0↓ 50%$/);
  assert.deepEqual([...disk().querySelectorAll('.sg')].map(p.text), ['9%Server', '50%Database', 'UnlimClient']);
  assert.equal(p.text(p.d.querySelectorAll('.elm span')[1]), '4 CPU, 16 GB, IO 500 read / 100 write iops, 145 MB/sec');
  assert.match(p.text(await p.hover('tr[data-n="2"] td[data-u=io]')), /It may do any number of reads and 200 writes per second\. On average it did 0 read, 100 write\./);
  // What the disk of a host can do is not known, and it is not a limit
  const host = makeJob(); host.meta.env_node = [node('mac', 'Host', {cpus: 18, ram_mb: 65536})]; host.usage = {...LOAD, nodes: {}, host: {rd: [1, 1, 1, 1], wr: [2, 2, 2, 2]}};
  assert.deepEqual(environment(await open(host)), ['Host1864–↑ 1↓ 2']);
  Object.assign(host.meta.env_node[0], {disk_read_iops: 10, disk_write_iops: 4}); const known = await open(host);
  assert.deepEqual(environment(known), ['Host1864↑ 10↓ 4↑ 10%↓ 50%']);
  assert.match(known.text(await known.hover('td[data-u=io]')), /It can do 10 reads and 4 writes per second\..*100% is what this disk can do\./);
});

check('the table of the Environment card opens by a click, and the address keeps it', async open => {
  const p = await open(loaded()), card = p.d.querySelector('.envc'), button = card.querySelector('.tg');
  assert.equal(card.classList.contains('open'), false); assert.equal(button.getAttribute('aria-expanded'), 'false');
  await p.click('.envc .tg');
  assert.equal(p.d.querySelector('.envc'), card);            // the same element, so that the table slides out
  assert.ok(card.classList.contains('open')); assert.equal(button.getAttribute('aria-expanded'), 'true'); assert.match(p.hash(), /env=1/);
  await p.click('.envc .bars'); assert.equal(card.classList.contains('open'), false);   // the whole card is the button
  assert.equal(p.d.querySelector('.envc [data-a=jd]'), null);   // the details are in the menu of the actions
  await p.click('.menu [data-a=jd]'); assert.equal(card.classList.contains('open'), false); assert.ok(p.d.querySelector('.side .jinfo'));
  assert.ok((await open(loaded(), {hash: '#env=1'})).d.querySelector('.envc.open'));
});

const charts = p => [...p.d.querySelectorAll('.envc .ec')].map(c => `${p.text(c.querySelector('.et b'))}: ${[...c.querySelectorAll('.ya span')].map(p.text).join(' ')}: ${c.querySelectorAll('.ln').length}`);

check('the switch in the corner of the Environment card shows the load as charts, a line for each node', async open => {
  const p = await open(loaded()), pressed = () => p.d.querySelector('.envc .esw [aria-pressed=true]').dataset.x;
  assert.equal(p.d.querySelector('.envc .links').lastElementChild.className, 'esw'); assert.equal(pressed(), 'bars'); assert.equal(p.d.querySelector('.envc .ecs'), null);
  await p.click('.envc [data-a=ev][data-x=charts]');
  assert.equal(pressed(), 'charts'); assert.equal(p.d.querySelector('.envc .bars'), null); assert.match(p.hash(), /envview=charts/);
  // CPU and RAM are parts of the limit, from 0 to 100%. The disk and the network have their own units, and the writes to the disk are negative. The client has no metrics
  assert.deepEqual(charts(p), ['CPU: 100% 50 0: 4', 'RAM: 100% 50 0: 4', 'Disk: 6,000 0 -6,000: 2', 'Network: 1.2 MB 600 KB 0: 1']);
  assert.deepEqual(p.texts('.envc .elg span'), ['VM', 'Server', 'Database', 'Redis']);
  assert.equal(p.d.querySelector('.plot[data-ec=cpu] .ln[data-n="1"]').getAttribute('d'), 'M0 75.0h0L1 50.0L2 5.0');   // 1, 2 and 3.8 of 4 CPU, then a gap
  assert.match(p.d.querySelector('.plot[data-ec=cpu]').getAttribute('aria-label'), /^CPU: VM peak 50%, Server peak 95%, Database peak 25%, Redis peak 4%$/);
  // The card still opens the table of the nodes, and the switch does not
  assert.equal(p.d.querySelector('.envc').classList.contains('open'), false);
  await p.click('.envc .ecs'); assert.ok(p.d.querySelector('.envc.open')); assert.equal(environment(p).length, 5);
  // The view is remembered, and the address has it
  await p.click('.envc [data-a=ev][data-x=bars]'); assert.ok(p.d.querySelector('.envc .bars')); assert.ok(p.d.querySelector('.envc.open'));
  assert.equal((await open(loaded(), {hash: '#envview=charts'})).d.querySelectorAll('.envc .ec').length, 4);
});

check('a moment under the mouse shows the load of every node: the used part of its limit and the amount', async open => {
  const p = await open(loaded(), {hash: '#envview=charts'});
  let tip = await p.hover('.plot[data-ec=cpu]');
  assert.equal(tip.hidden, false); assert.equal(p.text(tip.querySelector('h5')), 'CPU0 s after the start');
  // A node without a limit can use all the CPUs of its virtual machine
  assert.deepEqual([...tip.querySelectorAll('.rw')].map(p.text), ['VM13% of 8 CPU1 CPU', 'Server25% of 4 CPU1 CPU', 'Database25% of 2 CPU0.5 CPU', 'Redis1% of 8 CPU of the VM0.1 CPU']);
  assert.equal(p.d.querySelectorAll('.plot .cur:not([hidden])').length, 4);                   // the same moment in all charts
  tip = await p.hover('.plot[data-ec=ram]');
  assert.equal([...tip.querySelectorAll('.rw')].map(p.text)[1], 'Server50% of 16 GB8 GB');
  tip = await p.hover('.plot[data-ec=disk]');
  assert.deepEqual([...tip.querySelectorAll('.rw')].map(p.text), ['Server0 read, 3,000 write', 'Database36 write']);
  tip = await p.hover('.plot[data-ec=net]');
  assert.deepEqual([...tip.querySelectorAll('.rw')].map(p.text), ['Server1 MB/sec']);
  // A node of the legend marks its lines
  await p.hover('.envc .elg [data-n="2"]');
  assert.equal(p.d.querySelectorAll('.ln.hi').length, 3); assert.equal(p.d.querySelectorAll('.plot .cur:not([hidden])').length, 0);
});

check('a suite selects the charts of its jobs, and the chart of the API has the requests, the answers 5xx and the errors of the server log', async open => {
  const job = loaded(); job.meta.env_charts = ['cpu', 'ram', 'disk', 'api', 'unknown'];
  job.usage = {...LOAD, api: {req: [100, 400, 250, null], err: [0, 0, 2.5, null], log: [0, 3, 0, 1]}};
  const p = await open(job, {hash: '#envview=charts'});
  assert.deepEqual(charts(p), ['CPU: 100% 50 0: 4', 'RAM: 100% 50 0: 4', 'Disk: 6,000 0 -6,000: 2', 'API: 400 200 0: 2']);
  assert.deepEqual(p.texts('.envc .elg span').slice(-3), ['Requests', 'Errors 5xx', 'Errors in the server log']);   // after the nodes
  assert.equal(p.d.querySelector('.plot[data-ec=api] .tk').getAttribute('d'), 'M1 100v-14M3 100v-14');   // a mark where the log has errors
  assert.match(p.d.querySelector('.plot[data-ec=api]').getAttribute('aria-label'), /^API: Requests peak 400 per sec, Errors 5xx peak 2\.5 per sec, 4 errors in the server log$/);
  const tip = await p.hover('.plot[data-ec=api]');
  assert.deepEqual([...tip.querySelectorAll('.rw')].map(p.text), ['Requests100 per sec', 'Errors 5xx0 per sec', 'Errors in the server log0in 3 min 20 s']);
  // The legend marks them too, as it does with the nodes
  for (const [id, mark] of [['req', '.ln.k1'], ['err', '.ln.bad'], ['log', '.tk']]) {
    await p.hover(`.envc .elg [data-n="${id}"]`); const on = [...p.d.querySelectorAll('.plot .hi')]; assert.deepEqual([on.length, on[0].matches(`[data-ec=api] ${mark}`)], [1, true]);
  }
  // A job without the metrics has empty charts, and the log alone is enough for its marks
  const none = loaded(); none.usage = {...noUsage(), api: {log: [0, 2, 0, 0]}}; none.meta.env_charts = ['api', 'cpu'];
  const q = await open(none, {hash: '#envview=charts'});
  assert.deepEqual(q.texts('.plot .no'), ['No load metrics']); assert.ok(q.d.querySelector('.plot[data-ec=api] .tk')); assert.equal(q.d.querySelector('.ecs').style.getPropertyValue('--c'), '2');
});

check('a node under the mouse shows its load, and is marked in the bars and in the table', async open => {
  const p = await open(loaded()), marked = () => [...p.d.querySelectorAll('.envc .hi')].map(e => e.tagName);
  let tip = await p.hover('.sg[data-u=cpu]');
  assert.equal(tip.hidden, false); assert.deepEqual(marked(), ['DIV', 'DIV', 'DIV', 'TR']);
  assert.equal(p.text(tip.querySelector('h5')), 'Server, CPUDocker');
  assert.deepEqual([...tip.querySelectorAll('.st div')].map(p.text), ['57%average', '95%peak, 6 min 40 s after the start', '95%at the end']);
  assert.match(p.text(tip), /Server may use up to 4 CPU, which is 50% of the VM\. On average it used 2\.27 CPU\. It came close to its limit at the peak\./);
  assert.deepEqual([...tip.querySelectorAll('.rw')].map(p.text), ['Throttled by its limit25% of the time, peak 50%', 'Network in / out1 MB/sec / 2 KB/sec']);
  tip = await p.hover('tr[data-n="1"] td[data-u=io]');
  assert.match(p.text(tip), /0%reads, peak 0%50%writes, peak 100%.*It may do 6,000 reads and 6,000 writes per second\. On average it did 0 read, 3,000 write\./);
  assert.deepEqual([...tip.querySelectorAll('.rw')].map(p.text).slice(0, 1), ['Disk traffic1.5 MB/sec of 145 MB/sec']);
  // Without a limit there are the amounts, without the metrics there is the limit
  tip = await p.hover('tr[data-n="4"] td[data-u=cpu]');
  assert.deepEqual([...tip.querySelectorAll('.st div')].map(p.text), ['0.18 CPUaverage', '0.3 CPUpeak, 3 min 20 s after the start']);
  assert.match(p.text(tip), /No limit is set here\. The limits of the other nodes leave 2 CPU of the 8 CPU on the VM, for all nodes without a limit together\. Redis can get more while the other nodes do not use their part\. On average it used 2% of the 8 CPU\./);
  assert.match(p.text(await p.hover('tr[data-n="3"] td[data-u=ram]')), /Client may use up to 2 GB\.The job has no load metrics of this node\./);
  const limited = loaded(); limited.meta.env_node[0].children.splice(2); const q = await open(limited);
  assert.match(q.text(await q.hover('.fr[data-u=cpu]')), /^Not given, CPU2 CPU of 8 CPU on the VM \(25%\) is not given to any of these nodes\.The whole VM used 25% on average/);
  await p.hover('.jtops'); assert.equal(tip.hidden, true); assert.deepEqual(marked(), []);
});

check('the sidebar of a chart has the description, the command line and the errors of each result', async open => {
  const p = await open(makeJob({change: BROKEN}));
  await p.click('.pc [data-a=l1][data-x="0.2"]');           // Write, 64 workers: the tests 5 and 6
  const side = p.d.querySelector('.side');
  assert.doesNotMatch(p.text(side), /undefined/);
  assert.deepEqual(p.texts('.side .abt'), ['DescriptionAbout Write, 64 workers', 'Command line, 2,000 eventsk6 run 6']);
  assert.deepEqual(p.texts('.side thead th'), ['Events', 'This job', 'Errors']);
  assert.match(side.querySelector('thead .hlp').title, /^Test errors \/ server errors/);
  assert.deepEqual([...side.querySelectorAll('tbody tr')].map(r => p.text(r.cells[2])), ['1 / 4', '0 / 0']);   // a failed test is an error
  const none = Object.fromEntries([1, 2, 3, 4, 5, 6, 7, 8].map(n => [n, {log_errors: null}]));
  const q = await open(makeJob({change: {...none, 3: {errors: 2, log_errors: null}}}), {hash: '#o=1&g=0&k=1'});
  assert.deepEqual([...q.d.querySelectorAll('.side tbody tr')].map(r => q.text(r.cells[2])), ['2 / –', '0 / –']);
});

check('new results of a running job do not load the sidebars again', async open => {
  const job = makeJob({status: running(CURRENT)}), p = await open(job, {hash: '#o=1&g=0&k=0'});
  const side = p.d.querySelector('.side'), about = side.querySelector('.abt'), card = p.d.querySelector('.pc'), asked = p.asked.length;
  job.meta.status = running({...CURRENT, tag: 'Update'}); job.meta.tests_total = 9; job.meta.upload = new Date().toISOString(); await p.poll();
  assert.equal(p.text(p.d.querySelector('.now b')), 'Update');
  // The same elements: nothing is created again, so the scroll and a selected text stay
  assert.equal(p.d.querySelector('.side'), side); assert.equal(side.querySelector('.abt'), about); assert.equal(p.d.querySelector('.pc'), card);
  assert.doesNotMatch(p.text(side), /Loading/);
  assert.ok(p.asked.length > asked);                         // but the data is asked again
  await p.click('[data-a=jd]');
  assert.doesNotMatch(p.text(p.d.querySelector('.side')), /Last executed tests/);
});

check('the sidebar of a result has the server logs and the client logs of the test', async open => {
  const server = '2026-01-01T10:02:01Z INFO started\n2026-01-01T10:02:02Z ERROR no connection\n', client = 'time="2026-01-01T10:02:03Z" level=warning msg="slow"\n';
  const logs = {6: [{kind: 'server_log', filename: 'server.log', text: server}, {kind: 'server_log', filename: 'database.log', text: ''}, {kind: 'client_log', filename: 'k6.log', text: client}]};
  const p = await open(makeJob({logs}), {hash: '#o=1&g=0&k=2'});
  await p.click('.side tr.rw[data-r=det]:last-of-type');     // Write, 64 workers, 2000 events: the test 6
  const parts = () => [...p.d.querySelectorAll('.tlg')];
  assert.deepEqual(parts().map(e => p.text(e.querySelector('h4'))), ['Server logs', 'Client logs']);
  assert.deepEqual(parts().map(e => [...e.querySelectorAll('.lgh > b')].map(p.text)), [['server.log', 'database.log'], ['k6.log']]);
  assert.match(p.text(parts()[0]), /server\.log2 lines, 1 error/);
  assert.match(p.text(parts()[0]), /The file is empty/);
  // The files are one under another: a rule of another page with the same class once put them into columns
  const style = p.d.createElement('style'); style.textContent = CSS; p.d.head.append(style);
  assert.deepEqual(parts().map(e => p.d.defaultView.getComputedStyle(e).display), ['block', 'block']);
  assert.deepEqual(p.texts('.tlg .lg'), ['2026-01-01T10:02:01Z INFO started 2026-01-01T10:02:02Z ERROR no connection', 'time="2026-01-01T10:02:03Z" level=warning msg="slow"']);
  assert.deepEqual(p.texts('.tlg .lg .c-w'), ['2026-01-01T10:02:02Z ERROR no connection']);
  assert.match(parts()[0].querySelector('.lgh .sp').title, /Stored until 2026-01-01/);
  await p.click('.tlg [data-a=log]');                        // all lines are from the time of the test
  assert.match(p.text(p.d.querySelector('.dlg')), /1 error and 0 warnings during the test\. 2 lines in the file/);
});

check('a result without logs says so, and shows the lines of the log of the job from its time', async open => {
  const job = makeJob();
  const p = await open(job, {hash: '#o=1&g=0&k=2'});
  await p.click('.side tr.rw[data-r=det]:last-of-type');
  assert.deepEqual(p.texts('.tlg'), ['Server logsThe suite did not report them for the test', 'Client logsThe suite did not report them for the test']);
  // The test 6 ran from 10:02:00 to 10:02:10
  job.meta.artifacts = [{uuid: 'whole', filename: 'server.log', description: '', mime: 'text/plain', size: 10, uploaded_dt: 'x'}];
  job.files.whole = '2026-01-01T10:01:00Z INFO before\n2026-01-01T10:02:05Z ERROR during\n2026-01-01T10:03:00Z INFO after\n';
  const q = await open(job, {hash: '#o=1&g=0&k=2'});
  await q.click('.side tr.rw[data-r=det]:last-of-type');
  assert.match(q.texts('.tlg')[0], /The log of the job has 1 line from the time of the test/);
  assert.deepEqual(q.texts('.tlg .lg'), ['2026-01-01T10:02:05Z ERROR during']);
});

check('a test that is opened in the log shows its chart in the sidebar, with the test marked', async open => {
  const p = await open(makeJob()), chart = () => p.d.querySelector('.side .onch .ch');
  await p.view('log');
  await p.click('[data-a=jt][data-x="4"]');                 // Write, 8 workers, 2000 events: the second point of the second chart
  assert.deepEqual([chart().dataset.m, chart().dataset.g, chart().dataset.f], ['side', '0', '1']);
  assert.match(p.text(p.d.querySelector('.side .ph')), /Write.*8 workers, 2,000 events/);
  // A click on another point of this chart opens the test of that point, and the sidebar stays
  const el = chart(); el._x = {xs: [10, 90], pick: () => 1}; el.getBoundingClientRect = () => ({left: 0, top: 0});
  el.dispatchEvent(new p.d.defaultView.MouseEvent('click', {bubbles: true, clientX: 12, clientY: 5}));
  await new Promise(r => setTimeout(r, 20));
  assert.match(p.text(p.d.querySelector('.side .ph')), /Write.*8 workers, 1,000 events/);
  assert.ok(chart());
  assert.deepEqual(p.texts('tr.rw.on .nm'), ['Write, 8 workers']);
  // The results of a chart have this chart beside them already
  await p.view('charts'); await p.click('.pc .nm');
  assert.equal(chart(), null);
});

const PRINTED = [['stdout', 'building\n'], ['stderr', 'a <b>warning</b>\n'], ['stdout', '\x1b[32m10%\r50%\r100%\x1b[0m\ndone\n']];
const LOGGED = [['stderr', '10:00:01 INF building\n10:00:02 WAR slow <disk>\n'], ['stderr', '10:00:03 ERR no server\nerror[E0425]: cannot find\n10:00:04 DBG x=1\n#1 DONE 0.0s\n']];

check('the output of the launcher has a switch of the streams', async open => {
  const p = await open(makeJob({output: PRINTED}), {hash: '#tab=out'}), out = () => p.d.querySelector('[data-k=out]');
  assert.deepEqual(p.texts('[data-a=tab][aria-pressed=true]'), ['Test output']);
  assert.deepEqual(p.texts('[data-a=os]'), ['All', 'stdout', 'stderr •']);
  assert.deepEqual(p.texts('[data-a=os][aria-pressed=true]'), ['All']);
  // The colors of a terminal are removed, a line that was printed again and again has its last text, and nothing is HTML
  assert.equal(out().textContent, 'building\na <b>warning</b>\n100%\ndone\n');
  // A line of the standard error is not marked: most programs write their log there
  assert.equal(p.d.querySelector('[data-k=out] [class]'), null);
  await p.click('[data-a=os][data-x=stderr]');
  assert.equal(out().textContent, 'a <b>warning</b>\n'); assert.equal(p.hash(), '#tab=out&out=stderr');
  assert.match(p.d.querySelector('a[download][href*=output]').getAttribute('href'), /\/job\/7\/output\/\?download=1&stream=stderr$/);
  await p.click('[data-a=os][data-x=stdout]');
  assert.equal(out().textContent, 'building\n100%\ndone\n');
  // The filters of the tests are not for the output
  assert.deepEqual(p.filters(), []);
});

check('a line of a log in the output has the color of its severity', async open => {
  const p = await open(makeJob({output: LOGGED}), {hash: '#tab=out'}), of = c => p.texts(`[data-k=out] .${c}`);
  assert.equal(p.d.querySelector('[data-k=out]').textContent, LOGGED.map(c => c[1]).join(''));
  assert.deepEqual([of('li'), of('lw'), of('le'), of('ld')], [['INF'], ['10:00:02 WAR slow <disk>'], ['10:00:03 ERR no server', 'error[E0425]: cannot find'], ['10:00:04 DBG x=1']]);
});

check('the output is at its end after a switch of the stream, and follows new lines only when it is at the end', async open => {
  const job = makeJob({status: running(null), output: PRINTED}), p = await open(job, {hash: '#tab=out'}), out = () => p.d.querySelector('[data-k=out]');
  const size = (e, top) => { Object.defineProperty(e, 'scrollHeight', {value: 1000, configurable: true}); Object.defineProperty(e, 'clientHeight', {value: 200, configurable: true}); e.scrollTop = top; };
  size(out(), 0); await p.click('[data-a=os][data-x=stderr]'); assert.equal(out().scrollTop, 1000);
  size(out(), 0); await p.click('[data-a=os][data-x=all]'); assert.equal(out().scrollTop, 1000);
  // The reader is at the end: new lines move the view. The reader has scrolled up: the view stays
  const print = async text => { job.output.push([job.output.length, 'stdout', '2024-04-30T10:00:09+00:00', text]); await new Promise(f => setTimeout(f, 1700)); };
  size(out(), 790); await print('more\n'); assert.match(out().textContent, /more\n$/); assert.equal(out().scrollTop, 1000);
  size(out(), 300); await print('and more\n'); assert.match(out().textContent, /and more\n$/); assert.equal(out().scrollTop, 300);
});

check('the output is asked for only when its view is open, and a job without it says so', async open => {
  const p = await open(makeJob());
  assert.deepEqual(p.asked.filter(a => a.includes('/output/')), []);
  await p.view('out');
  assert.deepEqual(p.asked.filter(a => a.includes('/output/')), ['/job/7/output/?tail=1500']);
  assert.match(p.text(p.d.body), /This job has no output/); assert.equal(p.d.querySelector('[data-k=out]'), null);
});

check('a running job without results shows its output', async open => {
  const job = makeJob({status: running(null), output: [['stdout', 'starting the server\n']]}); job.groups = []; job.tests = [];
  const p = await open(job);
  assert.deepEqual(p.texts('[data-a=tab]'), ['Results', 'Test output']);
  assert.match(p.text(p.d.body), /This job has no results yet/);
  await p.view('out');
  assert.equal(p.d.querySelector('[data-k=out]').textContent, 'starting the server\n');
  assert.match(p.text(p.d.body), /the job is running, new lines appear here/);
});

check('the dashboards of the suite in Grafana are links of the job, also with an address on this site', async open => {
  const job = makeJob(); job.meta.links = {Wiki: 'http://wiki/job'};
  job.meta.dashboards = [{uid: 'my', title: 'My <product>', url: '/grafana/d/my?var-run=r1&from=1&to=2'}, {uid: 'full', title: 'Far', url: 'https://grafana.example.com/d/full'}, {uid: 'bad', title: 'Bad', url: 'javascript:alert(1)'}, {uid: 'evil', title: 'Evil', url: '//evil/d/x'}];
  const p = await open(job), all = root => [...p.d.querySelectorAll(root)].map(a => [p.text(a), a.getAttribute('href')]);
  const expected = [['Wiki', 'http://wiki/job'], ['My <product>', '/grafana/d/my?var-run=r1&from=1&to=2'], ['Far', 'https://grafana.example.com/d/full']];
  assert.deepEqual(all('.menu a[target=_blank]'), expected.map(([t, u]) => [t + ' ↗', u]));
  await p.click('.menu [data-a=jd]'); assert.deepEqual(all('.jinfo a[target=_blank]'), expected);
});

const dialog = p => p.d.querySelector('.dlg'), acts = p => p.texts('.menu [role=menuitem]').slice(-5);

check('stop a running job, after a confirmation', async open => {
  const job = makeJob({status: {...running(CURRENT), can_stop: true, stop_by: null}}), p = await open(job);
  assert.deepEqual(acts(p), ['Edit', 'Add a note', 'Pause', 'Stop', 'Delete']);
  await p.click('.menu [data-a=stop]');
  assert.match(p.text(dialog(p)), /^Stop the job #7\?.*results that it has already sent stay.*can't be continued/);
  assert.deepEqual(p.sent, []);                                                              // nothing until the confirmation
  await p.click('.dlg [data-a=cancel]'); assert.equal(dialog(p), null); assert.deepEqual(p.sent, []);
  // The reason of the server is in the dialog
  await p.click('.menu [data-a=stop]'); job.reply = [409, {message: 'The job has already ended'}];
  assert.deepEqual(p.texts('.dlg > .bar button'), ['Cancel', 'Stop']); assert.ok(p.d.querySelector('[data-a=stopok]').matches('.sp'));   // on the opposite sides
  await p.click('.dlg [data-a=stopok]'); assert.match(p.text(p.d.querySelector('.dlg [role=alert]')), /The job has already ended/);
  job.reply = null; job.meta.status = {...job.meta.status, stop_by: 'admin'}; p.sent.length = 0;
  await p.click('.dlg [data-a=stopok]');
  assert.deepEqual(p.sent, [['POST', '/job/7/stop', {}]]); assert.equal(dialog(p), null);
  assert.match(p.text(p.d.querySelector('.hdr')), /Stopping/); assert.deepEqual(acts(p).slice(1), ['Edit', 'Add a note', 'Stopping…', 'Delete']);
  await p.click('.menu [data-a=stop]'); assert.match(p.text(dialog(p)), /^The job #7 is stopping.*admin has already asked/); assert.equal(p.d.querySelector('[data-a=stopok]'), null);
  await p.click('.dlg [data-a=cancel]');
  // The job has ended: there is nothing to stop
  job.meta.status = {...IDLE, name: 'CANCELLED', can_stop: false, stop_by: null}; await p.poll();
  assert.deepEqual(acts(p).slice(2), ['Edit', 'Add a note', 'Delete']);
});

check('stop a job of an old client, and a silent one', async open => {
  const job = makeJob({status: {...running(null), can_stop: false, stop_by: null}}), p = await open(job);
  await p.click('.menu [data-a=stop]'); assert.match(p.text(dialog(p)), /^The job #7 can't be stopped from here.*Ctrl\+C in the terminal of the suite\..*0\.15\.0/);
  // The button is there, so nobody looks for it, but it does nothing
  assert.deepEqual([...p.d.querySelectorAll('.dlg .bar button')].map(b => [p.text(b), b.disabled]), [['Close', false], ['Stop', true]]);
  const named = makeJob(); named.meta.env_node = [node('lab <1>', 'Host')]; named.meta.status = {...running(null), can_stop: false, stop_by: null}; const q = await open(named);
  await q.click('.menu [data-a=stop]'); assert.match(q.text(dialog(q)), /terminal of the suite on lab <1>\./);
  const silent = await open(makeJob({status: {...running(null), name: 'STALE', can_stop: true, stop_by: null}}));
  await silent.click('.menu [data-a=stop]'); assert.match(silent.text(dialog(silent)), /does not report any more/);
  await silent.click('.dlg [data-a=stopok]'); assert.deepEqual(silent.sent, [['POST', '/job/7/stop', {}]]);
});

check('delete a job, after a confirmation', async open => {
  const p = await open(makeJob({status: running(null)}));
  await p.click('.menu [data-a=del]');
  assert.match(p.text(dialog(p)), /^Delete the job #7\?.*#7 is still running/); assert.deepEqual(p.sent, []);
  await p.click('.dlg [data-a=cancel]'); assert.deepEqual(p.sent, []);
  await p.click('.menu [data-a=del]'); await p.click('.dlg [data-a=delok]');
  assert.deepEqual(p.sent, [['PATCH', '/job/7', {deleted: true}]]);
});

check('the containers without a limit are in the bars of the Environment card', async open => {
  const bars = async (...limits) => { const names = ['client', 'server', 'database'], job = withNodes(...names.map((n, i) => node('perf_' + n, 'Docker container', limits[i])));
    job.usage = {...LOAD, nodes: {perf_client: {cpu: [1, 1, 1, 1]}, perf_server: {cpu: [2, 2, 2, 2]}, perf_database: {cpu: [.5, .5, .5, .5]}}}; const p = await open(job), g = p.d.querySelector('.gr');
    return [p.text(g), [...g.querySelectorAll('.sg')].map(e => `${e.style.getPropertyValue('--w')}${e.classList.contains('ul') ? ' unlim' : ''}`), g.querySelectorAll('.fr').length]; };
  assert.deepEqual(await bars({cpus: 2}), ['CPU50%ClientUnlimServerUnlimDatabase25%2 of 8 given', ['25.00', '37.50 unlim', '37.50 unlim'], 0]);
  assert.deepEqual(await bars(), ['CPUUnlimClientUnlimServerUnlimDatabaseUnlimup to 8', ['33.33 unlim', '33.33 unlim', '33.33 unlim'], 0]);
  assert.deepEqual((await bars({cpus: 8}))[1], ['100.00', '10.00 unlim', '10.00 unlim']);   // nothing is left, but they are there
});

check('pause a running job, and resume it', async open => {
  const job = makeJob({status: {...running(CURRENT), can_stop: true, stop_by: null, can_pause: true, pause_by: null}}), p = await open(job), state = () => p.text(p.d.querySelector('.hdr .jst .v'));
  const set = more => Object.assign(job.meta.status = {...job.meta.status, ...more});
  job.reply = [409, {message: 'The client can not be paused'}]; await p.click('.menu [data-a=pause]');
  assert.match(p.text(p.d.getElementById('toast')), /can not be paused/); assert.equal(state(), 'Running, 50%');
  job.reply = null; p.sent.length = 0; set({pause_by: 'admin'});
  await p.click('.menu [data-a=pause]');
  assert.deepEqual(p.sent, [['POST', '/job/7/pause', {}]]); assert.equal(state(), 'Pausing, 50%');       // the test that runs finishes first
  assert.deepEqual(acts(p), ['Edit', 'Add a note', 'Resume', 'Stop', 'Delete']);
  set({name: 'PAUSED', current_test: null, message: 'Paused by admin in PerfTracker'}); await p.poll();
  assert.equal(state(), 'Paused, 50%'); assert.match(p.text(p.d.querySelector('.hdr')), /Paused by admin/);
  p.sent.length = 0; set({pause_by: null}); await p.click('.menu [data-a=resume]');
  assert.deepEqual(p.sent, [['POST', '/job/7/resume', {}]]); assert.equal(state(), 'Resuming, 50%');
  set({name: 'RUNNING', message: ''}); await p.poll(); assert.equal(state(), 'Running, 50%'); assert.deepEqual(acts(p), ['Edit', 'Add a note', 'Pause', 'Stop', 'Delete']);
});

check('export a job: everything or some of its parts, with the sizes, then the progress and the file', async open => {
  const p = await open(makeJob()), dlg = () => p.text(p.d.querySelector('.dlg')), until = async f => { for (let n = 0; n < 200 && !f(); n++) await new Promise(r => setTimeout(r, 10)); assert.ok(f(), String(f)); };
  const part = (key, count, size, note = '') => ({key, count, size, note}); let metrics, body, state = {uuid: 'u1', state: 'running', message: '', size: 0, expected: 0, job: null, parts: []};
  const gone = [];
  p.serve((method, path, data) => {
    if (path === '/job/7/export/' && method === 'GET') return {parts: [part('results', 8, 2 ** 20), part('client_logs', 2, 3 * 2 ** 20), part('server_logs', 1, 4 * 2 ** 20), part('output', 0, 0), part('files', 0, 0)], live: false, max_size: 2 ** 32};
    if (path === '/job/7/export/?metrics=1') return new Promise(r => { metrics = r; });
    if (path === '/job/7/export/') { body = JSON.parse(data); return state; }
    if (method === 'DELETE') gone.push(path);
    return path === '/transfer/u1' ? state : undefined;
  });
  await p.click('.menu [data-a=export]');
  // The metrics take longer, the other sizes do not wait for them
  assert.deepEqual(p.texts('.xp .chk .sp'), ['~1.00 MB', '2 files, ~3.00 MB', '1 file, ~4.00 MB', 'none', 'none', 'estimating…']);
  assert.match(dlg(), /About 8\.00 MB and the data of Grafana, which is still being estimated/);
  assert.equal(p.d.querySelectorAll('.xp input:not([disabled])').length, 0);
  metrics(Promise.resolve(part('metrics', 2, 12 * 2 ** 20))); await until(() => /About 20\.0 MB/.test(dlg()));
  // The results are always there
  const change = async (q, on) => { const e = p.d.querySelector(q); e.checked = on; e.dispatchEvent(new p.d.defaultView.Event('change', {bubbles: true})); };
  await change('[data-k=xa2]', true); assert.deepEqual([...p.d.querySelectorAll('.xp input:not([disabled])')].map(e => e.value), ['client_logs', 'server_logs', 'metrics']);
  await change('[data-k=xpmetrics]', false); assert.match(dlg(), /About 8\.00 MB/);
  await p.click('[data-a=xstart]'); assert.deepEqual(body, {parts: ['results', 'client_logs', 'server_logs', 'output', 'files']});
  assert.match(dlg(), /Preparing the file/); assert.equal(p.d.querySelector('a[href$="/file"]'), null);
  state = {...state, size: 2 ** 20, parts: [{key: 'results', state: 'done', done: 1, total: 1, note: ''}, {key: 'client_logs', state: 'running', done: 25, total: 100, note: ''}]};
  await until(() => /1\.00 MB so far.*Client logs25 B of ~100 B/.test(dlg())); assert.equal(p.d.querySelector('.xbar i').style.width, '25%');
  state = {...state, state: 'done', size: 7 * 2 ** 20}; await until(() => /The file is ready: 7\.00 MB/.test(dlg()));
  assert.equal(p.d.querySelector('.dlg a.b.pri').getAttribute('href'), '/api/v1.0/1/transfer/u1/file');
  await p.click('.dlg .bar [data-a=cancel]'); assert.equal(p.d.querySelector('.dlg'), null); assert.deepEqual(gone, []);   // the download can still go on
  // A closed dialog cancels the work, and a restarted server is explained
  state = {...state, state: 'running'}; await p.click('.menu [data-a=export]'); await p.click('[data-a=xstart]'); await p.click('.dlg .bar [data-a=cancel]'); assert.deepEqual(gone, ['/transfer/u1']);
  await p.click('.menu [data-a=export]'); await p.click('[data-a=xstart]'); state = {error: 404}; await until(() => /The export has failed.*maybe it was restarted/.test(dlg()));
});

/* ---- Expected growth ---- */
const zoneOfTest = (low, high, out, growth = 'flat', threshold = 20) => ({growth, threshold, low: [low, low], high: [high, high], out});
// The 8 workers have one point out of the zone, it is the test 4. Read is as expected
const expecting = () => makeJob({expected: {'Write, 8 workers': zoneOfTest(240, 360, [1]), Read: zoneOfTest(null, 900, [], 'below-900', 0)}});

check('the filter "To check" is next to "All", and has the charts with points out of their zone', async open => {
  const p = await open(expecting());
  assert.deepEqual(p.filters(), ['All 4', 'To check 1']);
  assert.deepEqual(p.texts('.pc .v.w'), ['1 point 11% above the zone']);
  assert.match(p.hint('.pc .v.w'), /Expected: flat, within 20%\.\nOut of this zone: 400 at 2,000 events/);
  await p.filter('p'); assert.deepEqual(p.lines(), ['8 workers']); assert.match(p.hash(), /f=p/);
  await p.view('data'); assert.deepEqual(p.names(), ['8 workers']); assert.match(p.rows()[0].join(), /1 point 11% above the zone/);
  await p.view('log'); assert.deepEqual(p.filters(), ['All 8', 'To check 1']); assert.equal(p.rows().length, 1); assert.match(p.rows()[0][0], /Write, 8 workers.*2000 events/);
});

check('the expected range is optional, and a shared link has it', async open => {
  const EX = '[data-set=ex]', gear = '[data-a=cm]', on = p => [p.d.querySelector(EX).checked, p.d.querySelectorAll('.pc .ezf').length];
  const p = await open(expecting()); layout(p); await p.view('data'); await p.view('charts'); await p.click(gear);
  assert.deepEqual(on(p), [false, 0]); assert.doesNotMatch(p.hash(), /expected/);
  assert.deepEqual(p.texts('.chkl').slice(0, 2), ['Group by workers', 'Show expected range']);
  // The filter does not change the choice: the crossed border is on the chart anyway
  await p.filter('p'); await p.click(gear); assert.deepEqual(on(p), [false, 0]); assert.equal(p.d.querySelectorAll('.pc .ezl.over').length, 1);
  await p.filter('all'); await p.click(gear);
  await p.click(EX); assert.deepEqual(on(p), [true, 2]); assert.match(p.hash(), /expected=1/);
  await p.click(EX); assert.deepEqual(on(p), [false, 0]); assert.match(p.hash(), /expected=0/);
  // A link is stronger than the settings
  const q = await open(expecting(), {hash: '#workers=1&expected=1', boot: {charts: {user: {expected: false}, job: {}, all: {}}}});
  await q.click(gear); assert.equal(q.d.querySelector(EX).checked, true); assert.match(q.hash(), /workers=1/);
  // The others see the page as the user does, also if the user has a setting that they do not have
  const own = await open(expecting(), {boot: {charts: {user: {expected: true}, job: {}, all: {}}}}); assert.match(own.hash(), /expected=1/);
  const all = await open(expecting(), {boot: {charts: {user: {}, job: {}, all: {expected: true}}}}); assert.doesNotMatch(all.hash(), /expected/);
  await all.click(gear); assert.equal(all.d.querySelector(EX).checked, true);
  // A suite that expects nothing has no such choice
  const r = await open(makeJob()); await r.click(gear); assert.equal(r.d.querySelector(EX), null);
});

check('the details of the job have the volume of the data, also while the job is running', async open => {
  const job = makeJob({status: running(CURRENT)}), panel = p => p.text(p.d.querySelector('.jsec'));
  const p = await open(job, {hash: '#info=1'}); assert.doesNotMatch(p.text(p.d.querySelector('.jinfo')), /Data volume/);
  job.meta.volume = {at: '2026-01-01T10:00:00+00:00', values: [{name: 'Database size', value: 1.254, unit: 'GB'}, {name: 'Tasks <all>', value: 1240000, unit: ''}, {name: 'Storage', value: 'S3', unit: ''}]};
  await p.poll(); assert.match(panel(p), /^Data volumeDatabase size1\.254 GBTasks <all>1,240,000StorageS3Measured 2026-01-01/);
  job.meta.volume = {...job.meta.volume, values: [{name: 'Events', value: 0, unit: ''}]};
  await p.poll(); assert.match(panel(p), /^Data volumeEvents0Measured/);
});

check('a strict expectation says so', async open => {
  const p = await open(makeJob({expected: {'Write, 8 workers': {...zoneOfTest(240, 360, [1]), strict: true}}}), {hash: '#expected=1'});
  assert.match(p.texts('.pc .sd')[1], /Expected ?flat, within 20%, strict$/);
});

check('the flavours on one chart are a problem together', async open => {
  const p = await open(expecting(), {hash: '#workers=1'});
  assert.deepEqual(p.filters(), ['All 2', 'To check 1']);
  await p.filter('p'); assert.deepEqual(p.cards(), ['Write']);
});

check('the sidebars tell what is expected and which point is out of the zone', async open => {
  const p = await open(expecting()); await p.click('.nm[data-x="0.1"]');
  assert.match(p.text(p.d.querySelector('[data-k=sa]')), /Expected: flat, within 20% ?1 point 11% above the zone/);
  const rows = p.texts('[data-k=sa] tr.rw'); assert.match(rows[0], /^1,000/); assert.match(rows[1], /^2,000/); assert.deepEqual([...p.d.querySelectorAll('[data-k=sa] tr.rw')].map(r => r.querySelectorAll('.ozm').length), [0, 1]);
  await p.click('[data-k=sa] tr.rw:nth-child(2)');
  assert.match(p.text(p.d.querySelector('[data-k=st]')), /Expected ?Out of expected zone\. 240 to 360 \(flat, within 20%\)/);
});

check('the filter "To check" without results tells why it is empty', async open => {
  let p = await open(makeJob(), {hash: '#f=p'}); assert.match(p.text(p.d.body), /The suite does not say how the charts of this job should grow/);
  p = await open(makeJob({expected: {Read: zoneOfTest(null, 900, [], 'below-900', 0)}}), {hash: '#f=p'}); assert.match(p.text(p.d.body), /All charts are as expected/);
  await p.click('[data-a=jr]'); assert.equal(p.cards().length, 4);
});

/* ---- The panels of the charts ---- */
const NAMES = ['Filler, fixed load: create a task, rate', 'Filler, fixed load: create a task, latency', 'Probe, fixed load: claim, rate', 'Probe, open load: claim, rate', 'Probe, fixed load: claim, latency', 'Start up'];
const named = (names, o = {}) => makeJob({...o, titles: names.map(t => [t, [''], 'ms', true])});
const tree = p => [...p.d.querySelectorAll('.gp, .sc .nm')].map(e => { let n = 0; for (let q = e.parentElement; q; q = q.parentElement) n += q.classList.contains('gp'); return '  '.repeat(n) + p.text(e.classList.contains('gp') ? e.querySelector('h2') : e); });

check('the charts are in panels of up to two levels by the beginning of their names', async open => {
  const p = await open(named(NAMES));
  assert.deepEqual(tree(p), ['Filler2 charts', '  Fixed load2 charts', '    Create a task, rate', '    Create a task, latency',
    'Probe3 charts', '  Fixed load2 charts', '    Claim, rate', '    Claim, latency', '  Open load: claim, rate', 'Start up']);
});

check('a panel can be closed, and the address keeps it', async open => {
  const p = await open(named(NAMES, {expected: {[NAMES[1]]: zoneOfTest(0, 1, [0])}}));
  assert.equal(tree(p)[0], 'Filler2 charts1 to check');
  const probe = '[data-a=gp][data-x="2.0"]', filler = '[data-a=gp][data-x="0.1"]';
  await p.click(probe); assert.equal(p.d.querySelector(probe).getAttribute('aria-expanded'), 'false'); assert.equal(p.cards().length, 3);
  await p.click(filler); assert.deepEqual(tree(p), ['Filler2 charts1 to check', '  Fixed load2 charts1 to check', 'Probe3 charts', 'Start up']);
  const again = await open(named(NAMES), {hash: p.hash()}); assert.equal(again.cards().length, 1);
  await p.click(probe); await p.click(filler); assert.equal(p.cards().length, 6); assert.doesNotMatch(p.hash(), /hide/);
  await p.filter('p'); assert.deepEqual(tree(p), ['Filler1 chart1 to check', '  Fixed load1 chart1 to check', '    Create a task, latency']);
});

check('numbers and words with a hyphen are not parts of a name', async open => {
  const p = await open(named(['Read-only 1,000 rows', 'Read-only 1,500 rows', 'At 10:30 a', 'At 10:45 b', 'Disk - read', 'Disk - write']));
  assert.deepEqual(p.texts('.gph'), ['Disk']);
});

const SUITE = [['Filler, fixed load: create a task, rate', ['1 worker', '8 workers', '64 workers'], 'tasks/sec', false], ['Probe, progressive load: connect, latency', [''], 'ms, p95', true], ['Start up', [''], 'sec', true]];
const kinds = e => [...e.querySelectorAll('.ki')].map(k => k.className.replace('ki ki-', ''));

check('the results preview has a card for each chart, and one for a family only if they are grouped', async open => {
  const p = await open(makeJob({titles: SUITE})), write = 'Filler, fixed load: create a task, rate';
  assert.deepEqual(p.cards(), [write, write, write, 'Probe, progressive load: connect, latency', 'Start up']);
  assert.deepEqual(p.texts('.sc .big'), ['200', '400', '600', '800', '1,000']);
  assert.match(p.texts('.sc .sco')[0], /tasks\/sec ?at 2,000 events/);
  assert.equal(p.d.querySelectorAll('.sc .ch[data-m=mini]').length, 5);
  assert.deepEqual(p.filters(), ['All 5', 'To check 0']);
  await p.click('[data-a=cm]'); await p.click('[data-set=wk]'); assert.equal(p.cards().length, 3);
  assert.equal(p.texts('.sc .big')[0], '600'); assert.match(p.texts('.sc .sco')[0], /tasks\/sec ?best, 64 workers/);
  await p.click('.sc .nm'); assert.equal(p.texts('.side h3')[0], `#1 ${write}`);
});

check('the results preview shows the problems, also without the expected range', async open => {
  const zone = {growth: 'flat', threshold: 20, low: [80, 80], high: [120, 120], out: [1]}, fine = {...zone, out: []};
  const p = await open(makeJob({change: BROKEN, expected: {'Write, 1 worker': zone, Read: fine}}), {hash: '#expected=0'});
  const chips = p.texts('.sc .chs');
  assert.match(chips[0], /^1 point 67% above the zone$/); assert.match(chips[1], /^1 result with errors$/); assert.match(chips[3], /^1 server error$/);
  assert.deepEqual([...p.d.querySelectorAll('.sc')].map(c => c.matches('.bad')), [true, true, true, false]);
  await p.filter('p'); assert.equal(p.cards().length, 1);
  const ok = await open(makeJob({expected: {Read: fine}}));
  assert.deepEqual(ok.texts('.sc .chs'), ['No problems', 'No problems', 'No problems', 'Shape as expected']);
});

check('a chart with points out of the zone has only the border that they crossed, dashed', async open => {
  const one = (out, less, growth) => makeJob({titles: [['Load', [''], less ? 'ms' : 'tasks/sec', less]], expected: {Load: {...zoneOfTest(...growth, out), tolerated: []}}});
  const draw = async (job, hash = '') => { const p = await open(job, {hash}); layout(p); await p.view('data'); await p.view('charts'); return p; };
  const seen = p => ['.ezf', '.ezl', '.ezl.over', '.oz'].map(q => p.d.querySelectorAll(`.sc ${q}`).length), height = p => +p.d.querySelector('.sc .ezl.over').getAttribute('d').match(/,([\d.]+)/)[1];
  const point = p => +p.d.querySelector('.sc .oz').getAttribute('cy');
  // The results are 100 and 200. Below the zone: its lower border is above the point
  const low = await draw(one([0], false, [150, 250])); assert.deepEqual(seen(low), [0, 1, 1, 1]); assert.ok(height(low) < point(low));
  const high = await draw(one([1], true, [50, 150])); assert.deepEqual(seen(high), [0, 1, 1, 1]); assert.ok(height(high) > point(high));
  assert.deepEqual(seen(await draw(one([0, 1], false, [120, 150]))), [0, 2, 2, 2]);                        // both sides, if the suite is strict
  assert.deepEqual(seen(await draw(one([0], false, [150, 250]), '#expected=1')), [1, 3, 1, 1]);             // and the whole zone, if the user wants it
  assert.deepEqual(seen(await draw(one([], false, [50, 250]))), [0, 0, 0, 0]);
});

// A line of `n` points with the value 100, except the given ones, and a zone from 80 to 120
function longJob(n, lines, tolerated = []) {
  const job = makeJob({titles: lines.map((_, i) => [`Load ${i}`, [''], 'tasks/sec', false])}), x = [...Array(n).keys()];
  job.groups.forEach((g, i) => { const f = g.flavours[0], at = lines[i], out = Object.keys(at).map(Number), ok = tolerated.includes(i); Object.assign(g, {x: x.map(v => `${v * 1000} events`), numbers: x.map(v => v * 1000)});
    f.cells = [x.map(v => [1000 * i + v + 1, at[v] ?? 100, 0, 0, 0, 0])]; f.expected = [{growth: 'flat', threshold: 20, low: x.map(() => 80), high: x.map(() => 120), out: ok ? [] : out, tolerated: ok ? out : []}]; });
  return job;
}

check('the border is only near the points that crossed it', async open => {
  const draw = async (at, hash) => { const p = await open(longJob(101, [at]), {hash}); layout(p); await p.view('data'); await p.view('charts'); return p; };
  const parts = p => [...p.d.querySelectorAll('.sc .ezl.over')].map(e => { const a = [...e.getAttribute('d').matchAll(/([\d.]+),/g)].map(m => +m[1]); return [a[0], a[a.length - 1]]; });
  const p = await draw({50: 60}), [[from, to]] = parts(p), all1 = +p.d.querySelector('.sc clipPath rect').getAttribute('width'), x = +p.d.querySelector('.sc .oz').getAttribute('cx');
  assert.ok(Math.abs(x - from - (to - x)) < .3 && Math.abs((to - from) / all1 - .2) < .02, `${from} ${x} ${to} of ${all1}`);
  assert.equal(parts(await draw({10: 60, 80: 60})).length, 2); assert.equal(parts(await draw({40: 60, 50: 60})).length, 1);   // the near ones are together
  const [[first, end]] = parts(await draw({0: 60})); assert.ok(first > 0 && end - first < (to - from) * .6);                // not outside of the line
});

check('the card tells how far the points are out of the zone', async open => {
  const text = async at => (await open(longJob(10, [at]))).texts('.sc .v.w')[0];
  assert.equal(await text({3: 60, 4: 40}), '2 points up to 50% below the zone'); assert.equal(await text({3: 60, 4: 180}), '2 points up to 50% out of the zone');
  assert.equal(await text({3: 79.5}), '1 point <1% below the zone');
  const zero = longJob(10, [{3: 60}]), e = zero.groups[0].flavours[0].expected[0]; e.high = e.high.map(() => 0); e.low = e.low.map(() => 0);
  assert.equal((await open(zero)).texts('.sc .v.w')[0], '1 point out of expected zone');
});

check('a moment that is bad for many charts can be about the environment', async open => {
  const p = await open(longJob(10, [{3: 60}, {3: 60}, {3: 60, 7: 60}, {3: 60}, {5: 60}, {}], [3])), title = n => p.hint(p.d.querySelectorAll('.sc .v.w')[n]);
  assert.match(title(0), /\nOther charts are out of their zones there too: 3 at 3,000 events\. It can be the environment$/);   // the tolerated one counts
  assert.match(title(2), /: 3 at 3,000 events\./); assert.doesNotMatch(title(3), /Other charts/);
  await p.click('.sc [data-a=full]'); assert.match(p.text(p.d.querySelector('.dlg .same')), /^Other charts are out/);
});

check('the points that are tolerated are not a problem, and the card tells about them', async open => {
  const calm = {...zoneOfTest(150, 250, []), tolerance: 5, tolerated: [0]}, p = await open(makeJob({expected: {'Write, 1 worker': calm}}));
  assert.deepEqual(p.filters(), ['All 4', 'To check 0']); assert.equal(p.d.querySelectorAll('.sc.bad').length, 0);
  assert.equal(p.texts('.sc .chs')[0], 'Shape as expected'); assert.match(p.hint('.sc .chs .v'), /still be slow\.\nOut of the expected zone, but not a problem: 100 at 1,000 events\./);
  await p.click('.sc [data-a=full]'); assert.match(p.texts('.zrs tbody tr')[0], /1 point out, tolerated/);
});

check('the enlarged chart tells what is expected from each line, and shows the zone of any of them', async open => {
  const p = await open(expecting(), {hash: '#workers=1'}); layout(p); await p.click('.sc [data-a=full]');
  const zones = () => p.d.querySelectorAll('.dlg .ezf').length, tick = async (x, on) => { const e = p.d.querySelector(`[data-set=zn][data-x="${x}"]`); assert.notEqual(e.checked, on); e.click(); await new Promise(f => setTimeout(f, 20)); };
  assert.deepEqual(p.texts('.zrs tbody tr'), ['8 workersflat, within 20%240 to 3601 point 11% above the zone Show']); assert.equal(zones(), 0); assert.equal(p.d.querySelectorAll('.dlg .ezl.over').length, 1);
  await tick(1, true); assert.equal(zones(), 1); assert.equal(p.d.querySelectorAll('.sc .ezf').length, 0);   // only here
  await tick(1, false); assert.equal(zones(), 0);
  // The lines have buttons of their own, also when they are not grouped
  assert.deepEqual(p.texts('.dlg .seg:first-child button'), ['All', '1 worker', '8 workers', '64 workers']);
  const both = await open(makeJob({expected: {'Write, 1 worker': zoneOfTest(50, 300, []), 'Write, 8 workers': zoneOfTest(240, 360, [1])}})); layout(both); await both.click('.sc [data-a=full]'); await both.click('.dlg [data-a=full][data-x="0.all"]');
  const all = both.d.querySelector('[data-x=all][data-set=zn]'); all.click(); await new Promise(f => setTimeout(f, 20)); assert.equal(both.d.querySelectorAll('.dlg .ezf').length, 2);
  await both.click('.dlg [data-a=cancel]'); await both.click('.sc [data-a=full]'); assert.equal(both.d.querySelectorAll('.dlg .ezf').length, 0);   // the choice is until it is closed
});

check('a problem can be reported from the enlarged chart, and then the chart is back', async open => {
  const p = await open(expecting()); await p.click('.sc [data-a=full][data-x="0.1"]');
  assert.deepEqual(p.texts('.dlg [data-a=mark]'), ['Confirm problem', 'Ignore problem', 'Needs rerun']);
  await p.click('.dlg [data-a=mark][data-x="problem.0.1"]'); assert.match(p.text(p.d.querySelector('.dlg')), /^Confirm a problem/);
  await p.click('.dlg [data-a=cancel]'); assert.ok(p.d.querySelector('.ov.full .ch'));
  await p.click('.dlg [data-a=mark][data-x="ignored.0.1"]'); assert.match(p.text(p.d.querySelector('.dlg')), /^Ignore the result/);
  assert.match(p.d.querySelector('.dlg [data-f="dlg.title"]').value, /8 workers$/); await p.click('.dlg [data-a=dsave]'); assert.deepEqual([p.sent[0][2].kind, p.sent[0][2].status], ['problem', 'ignored']); p.sent.length = 0;
  await p.click('.dlg [data-a=mark][data-x="rerun.0.1"]'); await p.click('.dlg [data-a=dsave]');
  assert.deepEqual(p.sent.map(a => [a[0], a[1], a[2].kind, a[2].tests]), [['POST', '/problem/', 'rerun', [{job: 7, group: 'Write group', tag: 'Write, 8 workers'}]]]);
  assert.ok(p.d.querySelector('.ov.full .ch')); await p.click('.dlg [data-a=cancel]'); assert.equal(p.d.querySelector('.dlg'), null);
});

check('the settings have the lines and the buttons of a card, and the height of its chart', async open => {
  const p = await open(expecting()), names = () => [...p.d.querySelectorAll('.sc')][1].querySelectorAll('dt'), dt = () => [...names()].map(p.text), ch = () => p.d.querySelector('.sc .ch');
  assert.deepEqual(dt(), ['First to last', 'Range', 'Against 1 worker', 'Expected']); assert.equal(p.d.querySelector('.sc [data-a=mark]'), null);
  assert.deepEqual([ch().style.height, ch().dataset.m], ['64px', 'mini']);
  await p.click('[data-a=cm]');
  for (const k of ['show_change', 'show_range', 'show_expected', 'show_buttons']) await p.click(`[data-n=${k}]`);
  assert.deepEqual(dt(), ['Against 1 worker']); assert.deepEqual(p.texts('.sc:first-child [data-a=mark]'), ['Confirm problem', 'Ignore problem', 'Needs rerun']);
  await p.set('[data-set=ch]', '300'); assert.deepEqual([ch().style.height, ch().dataset.m], ['300px', 'card']);   // with axes
  await p.set('[data-set=ch]', '5'); assert.equal(ch().style.height, '40px'); await p.set('[data-set=ch]', ''); assert.equal(ch().style.height, '64px');
  await p.set('[data-set=ch]', '120'); await p.click('[data-a=cfs][data-x=user]');
  assert.deepEqual(p.sent.pop()[2].settings, {show_change: false, show_range: false, show_expected: false, show_buttons: true, height: 120});
});

check('the icon of a chart tells which results are better', async open => {
  const p = await open(makeJob({titles: SUITE})), h = [...p.d.querySelectorAll('.sc .sh')].slice(2);
  assert.deepEqual(h.map(kinds), [['higher'], ['lower'], ['lower']]);
  assert.equal(h[1].querySelector('.ki').getAttribute('aria-label'), 'Lower is better'); assert.equal(p.d.querySelectorAll('.ki[title]').length, 0);
  const about = async k => { const e = await p.hover(`.sc .ki-${k}`); assert.equal(e.hidden, false); return p.text(e); };
  assert.match(await about('higher'), /^Higher is better ?This chart shows a speed/); assert.match(await about('lower'), /^Lower is better ?This chart shows a time/);
  assert.equal((await p.hover('.sc .nm')).hidden, true);
  await p.view('data'); assert.deepEqual([...p.d.querySelectorAll('tr.fh')].map(kinds), [['higher'], ['lower'], ['lower']]);
});

check('a chart is shaded if higher is better, the suite can choose another style', async open => {
  const three = ['1 worker', '8 workers', '64 workers'], job = makeJob({titles: [['Rate', three, 'tasks/sec', false], ['Latency', three, 'ms, p95', true]]});
  job.groups.forEach(g => { g.flavours[1].style = {line: 'dashed'}; }); job.groups[0].flavours[2].style = {shading: false, line: 'dotted'}; job.groups[1].flavours[2].style = {shading_transparency: 50};
  const p = await open(job, {hash: '#workers=1'}), lines = () => [...p.d.querySelectorAll('.pc .sd')].map(f => [...f.querySelectorAll('.sw')].map(e => e.className.replace(/^sw ?/, '')));
  assert.deepEqual(lines(), [['shaded', 'dashed shaded', 'dotted'], ['', 'dashed', 'shaded']]);
  // The settings are stronger than the suite
  await p.click('[data-a=cm]'); await p.set('[data-n=higher_line]', 'solid'); await p.set('[data-n=lower_shading]', 'show');
  assert.deepEqual(lines(), [['shaded', 'shaded', ''], ['shaded', 'dashed shaded', 'shaded']]);
  await p.set('[data-n=higher_shading]', 'hide'); assert.deepEqual(lines()[0], ['', '', '']);
  await p.click('[data-a=cf0]'); assert.deepEqual(lines()[1], ['', 'dashed', 'shaded']);
});

check('the background and the shading of a chart, by default, by the suite and by the settings', async open => {
  const job = makeJob({titles: SUITE}), f = job.groups[0].flavours, mix = (c, o) => `background:color-mix(in srgb, ${c} ${o}%, transparent)`;
  f[0].style = {background: '#fff4d6', shading_color: '#aa0000', shading_transparency: 60}; f[1].style = {background: '#fff4d6', background_transparency: 50, line: 'dashed', shading_transparency: 70}; f[2].style = {background: 'red;x:url(y)'};
  const p = await open(job), bg = s => [...p.d.querySelectorAll(s)].map(c => c.getAttribute('style'));
  const lower = mix('var(--pn)', 20);
  assert.deepEqual(bg('.pc'), [mix('#fff4d6', 100), mix('#fff4d6', 50), null, lower, lower]);   // white is the background of all cards
  layout(p); await p.view('data'); await p.view('charts');
  const areas = [...p.d.querySelectorAll('.pc .ch')].map(c => [...c.querySelectorAll('.ar')].map(a => a.getAttribute('style')));
  assert.deepEqual(areas, [['fill:#aa0000;fill-opacity:0.4'], ['fill:var(--ac);fill-opacity:0.3'], ['fill:var(--ac)'], [], []]);
  assert.equal(p.d.querySelectorAll('.pc .dashed').length, 1);
  // The color of the suite stays
  await p.click('[data-a=cm]'); await p.set('[data-n=higher_transparency]', '30'); await p.set('[data-n=lower_transparency]', '0');
  assert.deepEqual(bg('.sc'), [mix('#fff4d6', 70), mix('#fff4d6', 70), mix('var(--pn)', 70), null, null]);
  await p.click('[data-a=cf0]'); await p.click('[data-set=wk]'); assert.equal(bg('.sc')[0], null);   // a family without a common one
});

check('the settings of the charts ask where to keep them', async open => {
  const row = p => p.d.querySelector('.sgr').style.getPropertyValue('--n'), gear = '[data-a=cm]', saved = {user: {}, job: {}, all: {}}, sent = [];
  const serve = p => { p.answer = (method, path, body) => { if (method !== 'PATCH' || !path.startsWith('/chart_settings/')) return null; const b = JSON.parse(body); sent.push(b); saved[b.scope] = Object.fromEntries(Object.entries({...saved[b.scope], ...b.settings}).filter(e => e[1] !== null)); return saved; }; };
  const p = await open(makeJob()); serve(p); assert.equal(row(p), '5');
  await p.click(gear); assert.equal(p.d.querySelector('.cfs'), null);
  await p.click('[data-a=cfn][data-x="3"]'); assert.equal(row(p), '3'); assert.deepEqual(sent, []);   // only a try
  assert.deepEqual(p.texts('.cfs button'), ['Me', 'This job', 'Everyone', 'Discard']);
  await p.click('[data-a=cfs][data-x=all]'); assert.deepEqual(sent.pop(), {scope: 'all', settings: {columns: 3}, job: JSON.parse(p.d.getElementById('boot').textContent).id}); assert.equal(row(p), '3'); assert.equal(p.d.querySelector('.cfs'), null);
  await p.click('[data-a=cfn][data-x="4"]'); await p.click('[data-a=cfs][data-x=user]'); assert.equal(row(p), '4');
  assert.deepEqual(p.texts('.cfk span'), ['Saved for me: 1 setting', 'Saved for everyone: 1 setting']);
  // The own one is stronger, and the page says it
  await p.click('[data-a=cfn][data-x="6"]'); await p.click('[data-a=cfs][data-x=job]'); assert.equal(row(p), '4'); assert.match(p.text(p.d.getElementById('toast')), /Saved for this job\. You still see what is saved for me/);
  await p.click('[data-a=cfr][data-x=user]'); assert.equal(row(p), '6'); assert.deepEqual(sent.pop().settings, {columns: null});
  // The settings of the others need one more click
  await p.click('[data-a=cfx][data-x=job]'); assert.match(p.text(p.d.querySelector('.cfk .warn')), /Remove 1 setting for this job\?/); await p.click('[data-a=cfr][data-x=job]'); assert.equal(row(p), '3');

  // Without a login the own settings are in the browser, and the others can't be changed
  const q = await open(makeJob(), {boot: {user: false}}); await q.click(gear); await q.click('[data-a=cfn][data-x="2"]');
  assert.deepEqual([...q.d.querySelectorAll('.cfs [data-a=cfs]')].map(b => [q.text(b), b.disabled]), [['This browser', false], ['This job', true], ['Everyone', true]]);
  await q.click('[data-a=cfs][data-x=user]'); assert.equal(q.d.defaultView.localStorage.getItem('pt_new_charts'), '{"columns":2}'); assert.equal(row(q), '2'); assert.deepEqual(q.sent || [], []);
  // auto of the user is stronger than a choice for everybody
  const r = await open(makeJob(), {boot: {charts: {user: {higher_line: 'auto'}, job: {higher_line: 'dashed'}, all: {lower_line: 'dotted'}}}});
  layout(r); await r.view('data'); await r.view('charts'); assert.deepEqual([r.d.querySelectorAll('.pc .dashed').length, r.d.querySelectorAll('.pc .dotted').length], [0, 1]);
});

check('how many times more the lines with more workers give, and how much the suite expects', async open => {
  const job = makeJob(), f = job.groups[0].flavours, cells = f.map(q => q.cells[0]);
  f[1].speedup = [{times: 2, out: []}]; f[2].speedup = [{times: 3.5, out: [1]}];
  const p = await open(job, {hash: '#workers=1'}), last = cells.map(c => c[c.length - 1][1]);
  assert.deepEqual(p.texts('.sc:first-child .xn'), ['', `×${+(last[1] / last[0]).toFixed(1)}`, `×${+(last[2] / last[0]).toFixed(1)}`]);
  assert.deepEqual([...p.d.querySelectorAll('.sc:first-child .xn')].map(e => e.matches('.c-w')), [false, false, true]);
  assert.match(p.hint('.sc:first-child .xn.c-w'), /^3 times the result of 1 worker at 2,000 events\. Expected: at least ×3\.5$/);
  assert.match(p.texts('.sc:first-child .sd')[0], /Expected speedup ?at least ×2 with 8 workers ?at least ×3\.5 with 64 workers/);
  assert.match(p.texts('.sc:first-child .chs')[0], /^Low speedup at 1 point$/); assert.deepEqual(p.filters(), ['All 2', 'To check 1']);
  const q = await open(job); assert.match(q.texts('.sc .sd')[1], /Against 1 worker ?×2/); assert.equal(q.d.querySelectorAll('.sc .low .tls [data-a=full]').length, 4);
});

check('the job says what the expectations of the suite about the load of the tests are: proved, disproved, not valid', async open => {
  const e = (what, verdict, value, guard = false) => ({what, op: '<', bound: 70, unit: '%', because: guard ? '' : 'it is read from the cache', guard, value, verdict});
  // Test 1 is as expected, test 3 is not, the client of test 5 was at its limit, nothing is measured for test 7
  const change = {1: {expectations: [e('Disk reads', 'proved', 5), e('CPU: client', 'proved', 40, true), {...e('Free', 'disproved', 90, true), unsure: true}]}, 3: {expectations: [e('Disk reads', 'disproved', 90)]},
    5: {expectations: [e('Disk reads', 'proved', 5), e('CPU: client', 'disproved', 93, true)]}, 7: {expectations: [e('Disk reads', 'not_measured', null)]}};
  const p = await open(makeJob({change})); layout(p); await p.view('data'); await p.view('charts');
  assert.deepEqual(p.filters(), ['All 4', 'To check 0', 'Load out of bounds 2']);
  await p.click('[data-a=jf][data-x=ex]');
  assert.deepEqual(p.lines(), ['8 workers', '64 workers']);
  assert.deepEqual(p.texts('.pc .chs .v'), ['Load out of bounds in 1 result', '1 result can\'t be trusted']);
  assert.equal(p.d.querySelectorAll('.pt.nvp').length, 1);                        // the gray point of test 5
  await p.click('[data-a=jf][data-x=all]');
  await p.click('.pc .nm'); await p.click('tr[data-r=det]');                      // test 1
  assert.deepEqual(p.texts('.abt h4').filter(t => /^(Expect|Checks)/.test(t)), ['Expectations', 'Checks of the test itself']);
  assert.deepEqual(p.texts('.evt tbody tr'), ['Disk reads5% measured, it must be under 70%It is read from the cacheOK', 'Free90% measured, it must be under 70%Unsure', 'CPU: client40% measured, it must be under 70%OK']);
});

check('the lines can be hidden in all charts, and in one enlarged chart', async open => {
  const p = await open(makeJob(), {hash: '#workers=1'}); layout(p); await p.view('data'); await p.view('charts');
  const curves = q => p.d.querySelector(q).querySelectorAll('path.sr').length, card = '.sc .ch', n = curves(card), box = q => p.d.querySelector(q), flip = async q => { await p.click(q); };
  assert.ok(n > 1); const lines = p.d.querySelectorAll('.lns input'); assert.equal(lines.length, n);
  await flip('.lns input'); assert.equal(curves(card), n - 1); assert.match(p.hash(), /off=/);
  await p.click('.sc [data-a=full]'); assert.equal(curves('.dlg .ch'), n - 1); assert.equal(p.d.querySelectorAll('.dlg [data-set=ln]').length, n);
  await flip('.dlg [data-set=ln]'); assert.equal(curves('.dlg .ch'), n); assert.equal(curves(card), n - 1);   // only this chart
  for (const e of [...p.d.querySelectorAll('.dlg [data-set=ln]')].slice(1)) await flip(`.dlg [data-k="${e.dataset.k}"]`);
  assert.equal(curves('.dlg .ch'), 1); assert.ok(box('.dlg [data-set=ln]').disabled);            // the last one stays
  assert.deepEqual(p.errors, []);
});

check('a job without expectations has no line and no filter for them', async open => {
  const p = await open(makeJob());
  assert.equal(p.d.querySelector('.evs'), null); assert.deepEqual(p.filters(), ['All 4', 'To check 0']);
});

check('only a number of the suite makes a chart as expected, a shape is told as a shape', async open => {
  const chips = async e => (await open(makeJob({expected: {Read: e}}))).texts('.sc .chs')[3], flat = zoneOfTest(0, 900, []);
  assert.equal(await chips(flat), 'Shape as expected'); assert.equal(await chips({...flat, limit: 900, limit_side: 'at most'}), 'As expected');
  assert.equal(await chips(zoneOfTest(null, 900, [], 'below-900', 0)), 'As expected');
  const p = await open(makeJob({expected: {Read: {...flat, limit: 900, limit_side: 'at most'}}})); assert.match(p.texts('.sc .sd')[3], /flat, within 20%, at most 900/);
});

check('the number of a card is the last result without errors', async open => {
  const job = makeJob(), f = job.groups[0].flavours[0], cells = f.cells[0], good = cells[0][1]; cells[1] = [...cells[1]]; cells[1][1] = 0; cells[1][3] = 5;
  const p = await open(job), card = p.d.querySelector('.sc'); assert.equal(p.text(card.querySelector('.big')), String(good));
  assert.match(p.text(card.querySelector('.sco')), /at 1,000 events/); assert.match(p.text(card.querySelector('.chs')), /1 result with errors/); assert.doesNotMatch(p.text(card), /−100%/);
  cells[0] = [...cells[0]]; cells[0][3] = 1; const all = await open(job); assert.equal(all.text(all.d.querySelector('.sc .big')), '0.00');  // all have errors: the last one
});

/* ---- The deployment and the configurations ---- */
const SETTINGS = [{name: 'shared_buffers', value: '16384', unit: '8kB', default: false, origin: 'configuration file'}, {name: 'fsync', value: 'on', unit: '', default: true}, {name: 'work_mem', value: '<4096>', unit: 'kB', default: true}];
const deployed = () => {
  const job = makeJob(), db = {id: 2, name: 'perf_database', display_name: 'perf_database', uuid: 'u-db', node_type: {name: 'Docker container'}, children: []};
  job.meta.env_node = [{id: 1, name: 'lab', display_name: 'lab', uuid: 'u-host', node_type: {name: 'Host'}, cpus: 8, ram_mb: 16384, children: [db]}];
  job.meta.deployment = {name: 'single <node>', about: 'All on one computer', components: [
    {role: 'server', name: 'Shop', version: '', mode: 'single', instances: 1, managed: false, nodes: [], uses: ['database'], about: ''},
    {role: 'database', name: 'PostgreSQL', version: '16.4', mode: 'primary_replica', instances: 3, managed: false, nodes: ['u-db', 'u-gone'], uses: [], about: 'synchronous'}]};
  const config = {id: 5, component: 'database', name: 'PostgreSQL settings', source: 'pg_settings', node: 'u-db', file: 'f-1', fingerprint: 'abcdef0123456789', total: 3, changed: 1, knows_defaults: true};
  job.meta.configs = [config, {id: 6, component: 'server', name: 'server.yaml', source: '', node: null, file: null, fingerprint: 'ff', total: 2, changed: 0, knows_defaults: false}];
  job.configs = [{...config, settings: SETTINGS}, {...job.meta.configs[1], settings: [{name: 'port', value: '80', unit: ''}, {name: 'workers', value: '8', unit: ''}]}];
  return job;
};

const section = (p, id) => p.d.querySelector(`.jsec:has([data-a=jsec][data-x=${id}])`), fields = b => [...b.querySelectorAll('.kv > tbody > tr')].map(r => [...r.cells].map(c => c.textContent.replace(/\s+/g, ' ').trim()));

check('the job details have the deployment and the configurations, a block for each component', async open => {
  const p = await open(deployed());
  assert.equal(cardOf(p, 'Environment')[2], 'Single <node> deployment - 1 docker container');
  assert.match(p.text(await p.hover('.jcn[href$="at=deployments"]')), /database: PostgreSQL 16\.4, 3 instances, primary and replicas/);
  assert.equal(p.d.querySelector('.depc'), null);          // it has no card on the page
  await p.click('.menu [data-a=jd]'); const s = section(p, 'dep'), blocks = [...s.querySelectorAll('.cmp')]; assert.ok(s.classList.contains('open'));
  assert.equal(p.text(s.querySelector('.bar')), 'Deployment and configurationsingle <node>'); assert.deepEqual(blocks.map(b => p.text(b.querySelector('b'))), ['server', 'database']);
  assert.deepEqual(fields(blocks[0]), [['Software', 'Shop'], ['Mode', 'single'], ['Instances', '1'], ['Uses', 'database'], ['Configuration', 'server.yaml2 settings, defaults not knownSettings']]);
  assert.deepEqual(fields(blocks[1]), [['Software', 'PostgreSQL 16.4'], ['Mode', 'primary and replicas'], ['Instances', '3'], ['Runs on', 'perf_database, a node that the job does not have'], ['About', 'synchronous'],
    ['Configuration', 'PostgreSQL settings3 settings, 1 not default, from pg_settings, on perf_databaseFileSettings']]);
  assert.equal(s.querySelector('a[download]').getAttribute('href'), '/1/artifact_content/f-1');
});

check('the sections of the job details close and open, and an old link opens the deployment', async open => {
  const p = await open(deployed(), {hash: '#info=1'}), is = id => section(p, id).classList.contains('open'), button = id => `.jsec [data-a=jsec][data-x=${id}]`;
  assert.ok(p.d.querySelectorAll('.jsec').length > 2); assert.equal(p.d.querySelectorAll('.jsec:not(.open)').length, 0);   // all are open at first
  await p.click(button('dep')); assert.equal(is('dep'), false); assert.equal(p.d.querySelector(button('dep')).getAttribute('aria-expanded'), 'false');
  assert.equal(p.text(section(p, 'dep').querySelector('.bar')), 'Deployment and configurationsingle <node>'); assert.ok(is('env'));   // the title and the name stay
  await p.click('.menu [data-a=jd]'); await p.click('.menu [data-a=jd]'); assert.equal(is('dep'), false);   // also after the panel was closed
  await p.click(button('dep')); assert.ok(is('dep')); assert.ok(p.d.querySelector('.jsec [data-a=cfg]'));
  const q = await open(deployed(), {hash: '#deployment=1'}); assert.ok(section(q, 'dep').classList.contains('open')); assert.match(q.hash(), /info=1/);
});

check('the cards tell all that the suite can run with, the errors of the API and the data', async open => {
  const job = deployed();
  Object.assign(job.meta, {lib_ver: '0.28.0', log_errors: 0, env_profile: {name: 'small', about: ''}, volume: {at: job.meta.end, values: [{name: 'Orders', value: 5, unit: ''}, {name: 'Database size', value: 12, unit: 'GB'}]},
    artifacts: [{uuid: 'a1', filename: 'server.log', mime: 'text/plain', size: 2e6, description: '', uploaded_dt: 't1'}],
    suite_info: {description: 'Tests of <i>', profiles: [{name: 'small', about: '', default: true, containers: [{name: 'server', cpus: 2, memory_gb: 4}]}, {name: 'large', about: 'as in production', containers: []}], deployments: [{name: 'cluster', about: '', components: [{role: 'server', instances: 3, mode: 'cluster'}]}]}});
  job.meta.env_node[0].children[0].cpus = 2; job.meta.env_node[0].children[0].ram_mb = 4096;
  job.usage = {begin: 0, end: 600, step: 200, nodes: {}, vm: {}, host: {}, api: {req: [null, 10, 20.5], err: [null, 0, .01]}};
  const p = await open(job);
  assert.equal(cardOf(p, 'Configuration')[2], 'perftracker-lib: v0.28.0');
  assert.deepEqual(cardOf(p, 'Environment'), ['lab - 8 CPU, 16 GB', 'Small infra limits - 2 CPU, 4 GB', 'Single <node> deployment - 1 docker container']);
  assert.deepEqual(cardOf(p, 'Tests metrics').slice(1), ['2 5xx API errors', '0 Server log errors', '– noise']);
  assert.deepEqual(cardOf(p, 'Execution').slice(1), ['12 GB DB volume', '6,100 API requests total']);
  assert.ok(p.texts('.jtops .jbad').includes('2 5xx API errors') && !p.texts('.jtops .jbad').includes('0 Server log errors'));
  const bold = p.texts('.jtops b'); for (const v of ['8 tests', '0 Server log errors', '12 GB', '6,100']) assert.ok(bold.includes(v), v);
  assert.match(p.text(await p.hover('.jcn[href$="at=profiles"]')), /All infra profiles of the suite:✓ small \(default\): server 2 CPU, 4 GBlarge: as in production/);
  assert.match(p.text(await p.hover('.jcn[href$="at=deployments"]')), /All deployments of the suite:cluster: server ×3/);
  assert.match(p.text(await p.hover('.jcn[href="/1/suite/7"]')), /Tests of <i>/);
});

check('with a baseline the card tells its version of the library too', async open => {
  const job = makeJob(), old = makeJob({id: 6}); job.meta.lib_ver = '0.29.0'; Object.assign(job.row || {}, {lib_ver: '0.29.0'}); old.meta.lib_ver = '0.28.0'; Object.assign(old.row || {}, {lib_ver: '0.28.0'});
  const p = await open(job, {baseline: old, hash: '#base=6'}); assert.equal(cardOf(p, 'Configuration')[2], 'perftracker-lib: v0.29.0 (baseline: v0.28.0)');
});

check('the window of a configuration has its settings, and finds the ones that are not default', async open => {
  const p = await open(deployed(), {hash: '#deployment=1'}), names = () => p.texts('.cfgt tbody tr td:first-child');
  await p.click('[data-a=cfg][data-x="5"]');
  assert.match(p.text(p.d.querySelector('.dlg .ph')), /PostgreSQL settingsdatabase, read from pg_settings/);
  assert.deepEqual(p.texts('.dlg [data-a=lf]'), ['All 3', 'Not default 1']);
  assert.deepEqual(p.texts('.cfgt tbody tr'), ['shared_buffers16384 8kBconfiguration file', 'fsyncondefault', 'work_mem<4096> kBdefault']);
  await p.click('.dlg [data-a=lf][data-x=set]'); assert.deepEqual(names(), ['shared_buffers']);
  await p.click('.dlg [data-a=lf][data-x=all]'); await p.type('[data-f="dlg.q"]', 'MEM'); assert.deepEqual(names(), ['work_mem']);
  await p.type('[data-f="dlg.q"]', 'nothing'); assert.match(p.text(p.d.querySelector('.dlg')), /No settings match/);
  assert.match(p.text(p.d.querySelector('.dlg')), /Fingerprint abcdef012345\./);
  // A suite that does not know the defaults has no such filter
  await p.click('.dlg [data-a=cancel]'); await p.click('[data-a=cfg][data-x="6"]');
  assert.deepEqual(p.texts('.dlg [data-a=lf]'), ['All 2']); assert.deepEqual(names(), ['port', 'workers']);
});

check('a job without a deployment and configurations has no section of them', async open => {
  const p = await open(makeJob(), {hash: '#info=1'}); assert.equal(section(p, 'dep'), null); assert.equal(cardOf(p, 'Environment')[2], 'Deployment not described');
  const only = makeJob(); only.meta.configs = deployed().meta.configs; const q = await open(only, {hash: '#deployment=1'});
  assert.match(q.text(section(q, 'dep')), /The suite has not described the deployment\..*database.*3 settings.*server.*2 settings/);
});

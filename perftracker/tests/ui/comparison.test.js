// The page of a comparison in the new skin, see page.js
import assert from 'node:assert/strict';
import test from 'node:test';
import {makeJob, openJob} from './page.js';

const check = (name, f, more = {}) => test(name, async t => {
  const p = await openJob(t, makeJob({id: 7}), {comparison: {id: 5, title: 'Seven and eight', jobs: [makeJob({id: 8})], ...more}});
  await f(p); assert.deepEqual(p.errors, []);
});

check('the dashboards of the suites are in a menu: one link for all jobs, or a link for each job', async p => {
  const menu = '.top .menu', shown = [...p.d.querySelectorAll(`${menu} a[target=_blank]`)].map(a => [p.text(a), a.getAttribute('href')]);
  assert.deepEqual(shown, [['Both ↗', '/grafana/d/both?var-comparison=c'], ['A', '/grafana/d/each?var-run=7'], ['B', '/grafana/d/each?var-run=8']]);
  assert.equal(p.text(p.d.querySelector(`${menu} .mdj > span`)), 'Each');
  assert.equal(p.d.querySelector(`${menu} .mdj a`).getAttribute('aria-label'), 'Each: Job 7');
}, {dashboards: [{uid: 'both', title: 'Both', url: '/grafana/d/both?var-comparison=c', jobs: ['/grafana/d/both?var-run=7', '']},
  {uid: 'each', title: 'Each', url: '', jobs: ['/grafana/d/each?var-run=7', '/grafana/d/each?var-run=8']}, {uid: 'none', title: 'None', url: '', jobs: ['', '']}]});

check('without such dashboards there is no menu', async p => { assert.ok(p.d.querySelector('.top h1')); assert.equal(p.d.querySelector('.top .menu'), null); });

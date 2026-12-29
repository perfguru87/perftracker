/*
 * The popups about the jobs that have ended, in the top right corner of every page. A popup stays until a click on it.
 *
 * The list is in the storage of the browser: a popup is still there on the next page, and a click removes it in all tabs.
 *
 * The events come from the API of the event broker. A browser is one consumer group, and its visible tabs are the members: a
 * browser has few connections for all its tabs. The broker does not know what a browser has got, so a tab begins at the time
 * of the last event. It can get some events again, and leaves them out.
 */
(function() {
'use strict';

const TOKEN = document.currentScript.dataset.token, BROKER = document.currentScript.dataset.broker;
const KEY = 'pt_ended', MAX = 5, SEEN = 100, AGAIN = 15000, SILENCE = 30000, AGENT = 'perftracker-page';
const WORDS = {COMPLETED: ['✓', 'Completed', 'g'], ABORTED: ['✕', 'Aborted', 'w'], CANCELLED: ['–', 'Cancelled', '']};
// last: the time of the last event, by the clock of the broker; seen: the latest events; group: the consumer group
let session = null, timer = 0, memory = {last: '', jobs: [], seen: [], group: '', browser: ''};

const box = document.createElement('div');
box.className = 'ptj';
box.setAttribute('role', 'log');
box.setAttribute('aria-label', 'Jobs that have ended');
document.body.append(box);

function read() {
  try {
    const s = JSON.parse(localStorage.getItem(KEY));
    if (s && typeof s.last === 'string' && Array.isArray(s.jobs) && Array.isArray(s.seen)) memory = s;
  } catch (e) { /* the storage is off: the popups live as long as the page */ }
  return memory;
}
function write(s) {
  memory = s;
  try { localStorage.setItem(KEY, JSON.stringify(s)); } catch (e) { /* the same */ }
  render();
}

const count = (n, s) => `${n.toLocaleString('en-US')} ${s}${n === 1 ? '' : 's'}`;
function time(s) {
  const h = Math.floor(s / 3600), m = Math.floor(s / 60) % 60;
  return (h ? `${h} h ${m} min` : m ? `${m} min` : `${s} s`).replaceAll(' ', '\u00a0');   // on one line
}
function add(parent, tag, cls, text) {
  const e = document.createElement(tag);
  e.className = cls;
  if (text) e.textContent = text;   // never as HTML: the titles come from the test suites
  parent.append(e);
  return e;
}

function popup(j) {
  const card = document.createElement('div'), [sign, word, cls] = WORDS[j.status] || ['', j.status, ''];
  card.className = 'ptj-job';
  card.dataset.id = j.id;
  const b = add(card, 'button', 'ptj-off');
  b.type = 'button';
  add(b, 'b', '', `#${j.job} ${j.title}`);
  const line = add(b, 'span', '');
  add(line, 'i', cls, `${sign} ${word}`.trim());
  line.append([j.suite, count(j.tests, 'test'), time(j.duration)].filter(Boolean).map(t => ` · ${t}`).join(''));
  if (j.errors) add(b, 'span', 'w', `${count(j.errors, 'test')} with errors`);
  add(card, 'a', '', 'Open the job').href = `/${j.project}/job/${j.job}`;
  // The link opens the job, and the popup has done its work too
  card.addEventListener('click', () => { const s = read(); write({...s, jobs: s.jobs.filter(i => i.id !== j.id)}); });
  return card;
}
// Only what has changed: a new popup must not take the focus from the others, or make them blink
function render(first) {
  const jobs = read().jobs, old = new Map([...box.children].map(e => [e.dataset.id, e]));
  jobs.forEach(j => {
    if (old.delete(j.id)) return;
    const e = popup(j);
    e.classList.toggle('ptj-new', first !== true);   // the popups of the previous page are just there
    box.append(e);
  });
  old.forEach(e => e.remove());
}

function ended(e) {
  const s = read(), d = e.data;
  if (s.seen.includes(e.id)) return;   // another tab has it already, maybe it is even dismissed
  const j = {id: e.id, job: d.job_id, project: d.project_id, title: d.title, suite: d.suite, status: d.status, tests: d.tests, errors: d.errors, duration: d.duration};
  // A job that runs again has one popup, with the latest end
  write({...s, last: e.sequence_time || e.occurred_at, seen: [...s.seen, e.id].slice(-SEEN), jobs: [...s.jobs.filter(i => i.job !== j.job), j].slice(-MAX)});
}

// crypto.randomUUID() needs HTTPS
function uuid() {
  const b = crypto.getRandomValues(new Uint8Array(16));
  b[6] = b[6] & 15 | 64; b[8] = b[8] & 63 | 128;
  return [...b].map(i => i.toString(16).padStart(2, '0')).join('').replace(/^(.{8})(.{4})(.{4})(.{4})/, '$1-$2-$3-$4-');
}

// One connection, from the token to the end
class Session {
  constructor() { this.stop = new AbortController(); this.member = ''; this.silence = 0; }

  async ask(method, path, body, init = {}) {
    const headers = {Authorization: `Bearer ${this.access.token}`};
    if (body) headers['Content-Type'] = 'application/json';
    const r = await fetch(BROKER + path, {method, headers, body: body && JSON.stringify(body), signal: this.stop.signal, ...init});
    if (!r.ok) throw Object.assign(new Error(`${method} ${path}: ${r.status}`), {status: r.status});
    return r;
  }

  async run() {
    if (!read().browser) write({...read(), browser: uuid()});
    const r = await fetch(TOKEN, {method: 'POST', headers: {'Content-Type': 'application/json'}, body: JSON.stringify({browser: read().browser}), signal: this.stop.signal});
    if (!r.ok) throw new Error(`no token: ${r.status}`);
    this.access = await r.json();
    // The rights of the user are checked again with the next token
    this.end = setTimeout(() => this.stop.abort('old'), this.access.lifetime * 900);
    if (read().group) {
      try { return await this.listen(); } catch (e) {
        // The broker does not have the group any more, or it is the one of another user
        if (e.status !== 403 && e.status !== 404) throw e;
      }
    }
    write({...read(), group: (await (await this.ask('POST', '/consumer-groups', {client_agent: AGENT})).json()).id});
    await this.listen();
  }

  async listen() {
    const {topic, type} = this.access;
    // Without the signal: a member that nobody knows would keep the events from the other tabs
    const member = await (await this.ask('POST', '/subscriptions', {consumer_group: read().group, client_agent: AGENT, session_timeout: 'PT20S',
      interests: [{topic, types: [type], ownership_filter: 'entire_tenant'}]}, {signal: undefined})).json();
    this.member = member.id;
    if (this.stop.signal.aborted) { this.leave(); return; }
    // The broker closes the connection when another tab joins or leaves. The tab stays a member: with a new one, two open
    // windows would take the events from each other forever
    for (let m = member, begin; ; m = await (await this.ask('GET', `/subscriptions/${member.id}`)).json()) {
      if (Date.now() - begin < 1000) await new Promise(r => setTimeout(r, 1000));
      begin = Date.now();
      try { await this.stream(m); } catch (e) { if (e.status !== 409 && e.status !== 412) throw e; }   // the members have changed meanwhile
    }
  }

  async stream(member) {
    if (member.assigned.length) {
      // The first visit begins with now: the jobs of the past are not news
      const {last} = read(), positions = {};
      member.assigned.forEach(p => (positions[p.topic] ||= []).push({partition: p.partition, value: last ? `at:${last}` : 'latest'}));
      await this.ask('POST', `/subscriptions/${member.id}:seek`, {topology_version: member.topology_version, positions});
    }
    const r = await this.ask('GET', `/events:sse?subscription=${member.id}`), reader = r.body.getReader(), decoder = new TextDecoder();
    let text = '';
    for (;;) {
      clearTimeout(this.silence);
      this.silence = setTimeout(() => this.stop.abort('silence'), SILENCE);   // the broker has a heartbeat every 5 seconds
      const {done, value} = await reader.read();
      if (done) return;
      text += decoder.decode(value, {stream: true});
      const parts = text.split(/\r?\n\r?\n/);
      text = parts.pop();
      for (const part of parts) {
        const data = part.split(/\r?\n/).filter(l => l.startsWith('data:')).map(l => l.slice(5)).join('\n');
        if (data.trim()) this.frame(JSON.parse(data));
      }
    }
  }

  frame(f) {
    if (f.kind === 'event') ended(f.payload);
    // The time to begin with, if the browser has no events yet
    else if (f.kind === 'heartbeat' && f.at && !read().last) write({...read(), last: f.at});
  }

  leave() {
    clearTimeout(this.end); clearTimeout(this.silence);
    const member = this.member;
    this.member = '';
    // It must work also when the page closes. Then another tab gets the events at once
    if (member) this.ask('DELETE', `/subscriptions/${member}`, null, {keepalive: true, signal: undefined}).catch(() => {});
  }
}

function close() {
  clearTimeout(timer);
  const s = session;
  session = null;
  if (s) { s.stop.abort(); s.leave(); }
}
async function connect() {
  if (document.hidden || session) return;
  clearTimeout(timer);
  const s = session = new Session();
  let pause = AGAIN;
  try { await s.run(); } catch (e) { if (s.stop.signal.reason === 'old') pause = 0; }
  s.leave();
  if (session !== s) return;   // the page has closed it
  session = null;
  timer = setTimeout(connect, pause);
}

document.addEventListener('visibilitychange', () => { if (document.hidden) close(); else { render(); connect(); } });
addEventListener('pagehide', close);
addEventListener('pageshow', e => { if (e.persisted) { render(); connect(); } });
addEventListener('storage', e => { if (e.key === KEY) render(); });
render(true);
connect();
})();

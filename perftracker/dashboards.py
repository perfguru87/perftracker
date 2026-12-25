"""The dashboards of Grafana that the test suites bring with them.

A suite uploads the JSON of its dashboard, and names the uid in its job: "dashboards": ["my-product"]. PerfTracker keeps
the dashboard in the database, puts it into its Grafana, and makes the links on the pages of the jobs and of their
comparisons. So a suite needs no address and no password of Grafana.

Grafana gets a dashboard only if it has no such version yet. If it has lost the dashboard, or did not answer, the page
of a job with this dashboard brings it back, see check_later(). What people change in Grafana stays there until a suite
uploads another version.
"""
import base64
import hashlib
import json
import logging
import threading
import time
from http.client import HTTPException
from urllib.error import HTTPError
from urllib.parse import quote, urlencode
from urllib.request import Request, urlopen

from django.conf import settings
from django.core.exceptions import SuspiciousOperation
from django.db import connection, transaction
from django.db.models.signals import post_delete
from django.dispatch import receiver
from django.utils import timezone

from perftracker.helpers import pt_storable
from perftracker.models.dashboard import UID_RE, DashboardModel
from perftracker.models.job import JOB_RUNNING
from perftracker.usage import run_of

FOLDER = {'uid': 'perftracker-suites', 'title': 'Test suites'}
# The dashboards of PerfTracker itself, from compose/grafana/dashboards
OWN = ('perftracker', 'perf-run', 'perf-chart', 'perf-env')
# The uploads need no login
MAX_SIZE = 1024 * 1024
MAX_COUNT = 200
MAX_TITLE = 200

TIMEOUT_SEC = 5
CHECK_SEC = 60      # the pages do not look for the same dashboard more often
# Grafana locks a user after 5 wrong passwords in 5 minutes, and then a person can't sign in as this user either
DENIED_SEC = 600

logger = logging.getLogger(__name__)
_lock = threading.Lock()
_checked = {}       # {uid: when a page has looked for it in Grafana}
_denied_until = 0


class GrafanaError(Exception):
    pass


def is_on():
    return bool(settings.GRAFANA_URL)


# Grafana ###

def _call(method, path, data=None):
    """(the status, the json of the answer)"""
    global _denied_until
    if time.monotonic() < _denied_until:
        raise GrafanaError("Grafana has refused the user or the password, see GRAFANA_USER and GRAFANA_PASSWORD")
    login = '%s:%s' % (settings.GRAFANA_USER, settings.GRAFANA_PASSWORD)
    headers = {'Authorization': 'Basic ' + base64.b64encode(login.encode()).decode(), 'Content-Type': 'application/json'}
    body = None if data is None else json.dumps(data).encode()
    try:
        try:
            with urlopen(Request(settings.GRAFANA_URL.rstrip('/') + path, body, headers, method=method),
                         timeout=TIMEOUT_SEC) as f:
                status, answer = f.status, f.read()
        except HTTPError as e:
            status, answer = e.code, e.read()
    except (OSError, HTTPException, ValueError) as e:
        raise GrafanaError("Grafana does not answer: %s" % e)
    if status == 401:
        _denied_until = time.monotonic() + DENIED_SEC
        raise GrafanaError("Grafana has refused the user or the password, see GRAFANA_USER and GRAFANA_PASSWORD")
    try:
        answer = json.loads(answer)
    except ValueError:
        answer = None
    return status, answer if isinstance(answer, dict) else {}


def _expect(answer, *statuses):
    status, data = answer
    if status not in statuses:
        raise GrafanaError("Grafana has answered %d: %s" % (status, data.get('message') or 'no message'))
    return data


def _push(dashboard):
    """Puts the dashboard into Grafana, if it does not have this version"""
    status, found = _call('GET', '/api/dashboards/uid/' + dashboard.uid)
    folder = FOLDER['uid']
    if status == 200:
        if dashboard.pushed == dashboard.hash:
            return
        meta = found.get('meta') or {}
        # A dashboard that somebody else has made. The ones from here can be moved to another folder, and stay there
        if meta.get('provisioned') or (not dashboard.pushed and meta.get('folderUid') != folder):
            raise GrafanaError("Grafana has another dashboard with the uid '%s', choose another uid" % dashboard.uid)
        folder = meta.get('folderUid') or ''
    else:
        _expect((status, found), 404)
        _expect(_call('POST', '/api/folders', FOLDER), 200, 409, 412)  # the last two: it exists
    _expect(_call('POST', '/api/dashboards/db', {
        'dashboard': json.loads(dashboard.content), 'folderUid': folder, 'overwrite': True,
        'message': 'PerfTracker, version %s' % dashboard.hash[:8]}), 200)


def push(dashboard):
    """The same as _push(). The result is in the fields `pushed` and `error`"""
    if not is_on():
        return
    pushed, error = dashboard.pushed, ''
    try:
        _push(dashboard)
        pushed = dashboard.hash
    except GrafanaError as e:
        error = str(e)[:512]
        logger.warning("the dashboard '%s' is not in Grafana: %s", dashboard.uid, error)
    if (pushed, error) != (dashboard.pushed, dashboard.error):
        dashboard.pushed, dashboard.error = pushed, error
        DashboardModel.objects.filter(pk=dashboard.pk).update(pushed=pushed, error=error)


def check(ids):
    """Brings back the dashboards that Grafana does not have"""
    for dashboard in DashboardModel.objects.filter(id__in=ids):
        push(dashboard)


def check_later(dashboards):
    """The same in the background: a page does not wait for Grafana"""
    if not is_on():
        return
    now = time.monotonic()
    with _lock:
        ids = [d.id for d in dashboards if now - _checked.get(d.uid, -CHECK_SEC) >= CHECK_SEC]
        _checked.update({d.uid: now for d in dashboards if d.id in ids})
    if not ids:
        return

    def run():
        try:
            check(ids)
        except Exception:
            logger.exception("can't check the dashboards in Grafana")
        finally:
            connection.close()

    threading.Thread(target=run, daemon=True).start()


@receiver(post_delete, sender=DashboardModel)
def _remove(sender, instance, **kwargs):
    def remove():
        try:
            _expect(_call('DELETE', '/api/dashboards/uid/' + instance.uid), 200, 404)
        except GrafanaError as e:
            logger.warning("the dashboard '%s' stays in Grafana: %s", instance.uid, e)

    if instance.pushed and is_on():
        transaction.on_commit(remove)


# Uploads ###

def save(dashboard):
    """Saves a dashboard from a suite: (the dashboard, True if it is a new one or a new version)"""
    if not isinstance(dashboard, dict):
        raise SuspiciousOperation("'dashboard' must be an object: the JSON of a dashboard of Grafana")
    # Grafana has its own id and number of the version
    dashboard = {key: value for key, value in dashboard.items() if key not in ('id', 'version')}
    uid, title = dashboard.get('uid'), dashboard.get('title')
    if not isinstance(uid, str) or not UID_RE.fullmatch(uid):
        raise SuspiciousOperation("the dashboard needs a 'uid': up to 40 letters, digits, '-' and '_'")
    if uid in OWN:
        raise SuspiciousOperation("the dashboard '%s' belongs to PerfTracker, choose another 'uid'" % uid)
    if not isinstance(title, str) or not title.strip() or len(title) > MAX_TITLE or pt_storable(title) != title:
        raise SuspiciousOperation("the dashboard needs a 'title', up to %d characters" % MAX_TITLE)
    content = json.dumps(dashboard)
    if len(content) > MAX_SIZE:
        raise SuspiciousOperation("the dashboard is too large, the limit is %d KB" % (MAX_SIZE // 1024))
    fields = {'title': title.strip(), 'content': content, 'hash': hashlib.sha256(content.encode()).hexdigest(),
              'updated': timezone.now()}
    with transaction.atomic():
        old = DashboardModel.objects.select_for_update().filter(uid=uid).first()
        if old is None:
            if DashboardModel.objects.count() >= MAX_COUNT:
                raise SuspiciousOperation("there are %d dashboards already, delete the old ones on the admin site" % MAX_COUNT)
            old, created = DashboardModel.objects.get_or_create(uid=uid, defaults=fields)
            if created:
                return old, True
        if old.hash == fields['hash']:
            return old, False
        for name, value in fields.items():
            setattr(old, name, value)
        old.save(update_fields=list(fields))
        return old, True


# Links ###

def dashboard_json(dashboard):
    has_any = is_on() and dashboard.pushed
    return {'uid': dashboard.uid, 'title': dashboard.title, 'hash': dashboard.hash, 'updated': dashboard.updated,
            'in_grafana': bool(has_any and dashboard.pushed == dashboard.hash), 'message': dashboard.error,
            'url': _url(dashboard) if has_any else ''}


def _url(dashboard, **params):
    url = '%s/d/%s' % (settings.GRAFANA_PUBLIC_URL.rstrip('/'), quote(dashboard.uid))
    return url + ('?' + urlencode({k.replace('_', '-'): v for k, v in params.items()}) if params else '')


def _time(jobs):
    """The time of the jobs. The dashboard of a running job goes on"""
    begin = [job.begin for job in jobs if job.begin]
    end = [job.end for job in jobs if job.end]
    ret = {'from': int(min(begin).timestamp() * 1000)} if begin else {}
    if any(job.pt_get_status()['name'] == JOB_RUNNING for job in jobs):
        ret.update(to='now', refresh='10s')
    elif end:
        ret['to'] = int(max(end).timestamp() * 1000)
    return ret if 'from' in ret and 'to' in ret else {}


def _job_url(dashboard, job):
    run = run_of(job)
    return _url(dashboard, var_run=run, **_time([job])) if run else ''


def _of_jobs(jobs):
    """The dashboards that Grafana has, in the order of the jobs"""
    uids = list(dict.fromkeys(uid for job in jobs for uid in job.dashboards or []))
    if not uids or not is_on():
        return []
    found = {d.uid: d for d in DashboardModel.objects.filter(uid__in=uids)}
    check_later(found.values())
    return [found[uid] for uid in uids if uid in found and found[uid].pushed]


def job_links(job):
    """[{uid, title, url}] for the page of the job"""
    links = [{'uid': d.uid, 'title': d.title, 'url': _job_url(d, job)} for d in _of_jobs([job])]
    return [link for link in links if link['url']]


def _has_comparison(dashboard):
    try:
        variables = json.loads(dashboard.content)['templating']['list']
        return any(v['name'] == 'comparison' for v in variables)
    except (ValueError, KeyError, TypeError):
        return False


def comparison_links(jobs, comparison):
    """
    [{uid, title, url, jobs: [url or '' for each job]}] for the page of a comparison.

    comparison - see grafana.comparison_filter(), empty if the comparison is not saved. Only a dashboard with the
    variable `comparison` can show all jobs together, the `url` of the other ones is empty
    """
    ret = []
    for d in _of_jobs(jobs):
        own = [job for job in jobs if d.uid in (job.dashboards or [])]
        run = next(filter(None, map(run_of, own)), None)
        url = _url(d, var_run=run, var_comparison=comparison, **_time(own)) if comparison and run and _has_comparison(d) else ''
        ret.append({'uid': d.uid, 'title': d.title, 'url': url, 'jobs': [_job_url(d, job) if job in own else '' for job in jobs]})
    return ret

"""The data of the home page: the overall state of a project, and what needs attention"""
import json
from datetime import timedelta

from django.core.cache import cache
from django.db.models import Count, Q
from django.db.models.functions import TruncDate
from django.utils import timezone

from perftracker.models.comparison import ComparisonModel
from perftracker.models.hw_farm_node import HwFarmNodeModel
from perftracker.models.hw_farm_node_lock import HwFarmNodeLockModel
from perftracker.models.job import JobModel, JobStatusSerializer, JOB_ABORTED, JOB_CANCELLED, JOB_RUNNING, JOB_STALE, \
    JOB_STALE_SEC
from perftracker.models.regression import RegressionModel, PTRegressionServSideView

RECENT_DAYS = 7
ACTIVITY_DAYS = 14
# A regression without new jobs for this time is not shown
REGRESSION_DAYS = 30
# The calculation reads all tests of a regression
REGRESSIONS_MAX = 10
REGRESSION_CACHE_SEC = 60
ATTENTION_MAX = 10
LATEST_MAX = 8

CRITICAL = 'critical'
WARNING = 'warning'


def _plural(count, noun):
    return "%d %s%s" % (count, noun, "" if count == 1 else "s")


class PTHomeAttention:
    """A line of the list 'Needs attention'"""
    def __init__(self, severity, kind, url, title, reason, since):
        self.severity = severity
        self.kind = kind
        self.url = url
        self.title = title
        self.reason = reason
        self.since = since


def _regression_summary(regression):
    """Uses the same trends as the page of the regression, so the numbers are the same"""
    key = 'pt_home_regression_%d' % regression.id
    summary = cache.get(key)
    if summary is None:
        view = PTRegressionServSideView(regression)
        series = [s for group in view.groups.values() for s in group.series.values()]
        worst = min(series, key=lambda s: s.trend_ratio, default=None)
        summary = {
            'total': len(series),
            'degraded': view.info['pt_regr_neg'][0] + view.info['pt_regr_neg2'][0],
            'degraded_much': view.info['pt_regr_neg2'][0],
            'improved': view.info['pt_regr_pos'][0] + view.info['pt_regr_pos2'][0],
            'worst': worst.key if worst else '',
            'worst_percent': int(round(100 * (1 - worst.trend_ratio))) if worst else 0,
        }
        cache.set(key, summary, REGRESSION_CACHE_SEC)
    return summary


class PTHomeView:
    def __init__(self, project_id):
        self.project_id = project_id
        self.now = timezone.now()
        self.recent_days = RECENT_DAYS
        self.activity_days = ACTIVITY_DAYS

        alive = Q(status=JOB_RUNNING, heartbeat__gt=self.now - timedelta(seconds=JOB_STALE_SEC))
        self._is_problem = Q(status=JOB_ABORTED) | Q(tests_errors__gt=0) | (Q(status=JOB_RUNNING) & ~alive)

        self.jobs = self._of_project(JobModel.objects.filter(deleted=False))
        self.running = list(self.jobs.filter(alive).order_by('-id'))
        for job in self.running:
            job.status_json = json.dumps(JobStatusSerializer(job).data['status'])
        self.latest_jobs = self.jobs.exclude(alive).order_by('-end', '-id')[:LATEST_MAX]
        self.latest_comparisons = self._of_project(ComparisonModel.objects.filter(deleted=False)).order_by('-updated')[:LATEST_MAX]

        self._init_problem_jobs(alive)
        self._init_activity()
        self._init_regressions()
        self._init_hosts()
        self._init_attention()

    def _of_project(self, qs):
        return qs.filter(project_id=self.project_id) if self.project_id else qs

    def _init_problem_jobs(self, alive):
        # A cancelled run says nothing about the state, so the previous one counts
        finished = self.jobs.filter(end__gte=self.now - timedelta(days=RECENT_DAYS)).exclude(alive).exclude(status=JOB_CANCELLED)
        latest = {}
        for job in finished.order_by('-end', '-id').defer('links', 'cmdline'):
            latest.setdefault((job.project_id, job.suite_name, job.title), job)
        self.kinds_count = len(latest)
        self.problem_jobs = [job for job in latest.values()
                             if job.tests_errors or job.pt_get_status()['name'] in (JOB_ABORTED, JOB_STALE)]

    def _init_activity(self):
        today = timezone.localdate(self.now)
        first = today - timedelta(days=ACTIVITY_DAYS - 1)
        rows = self.jobs.annotate(day=TruncDate('end')).filter(day__gte=first, day__lte=today).values('day').annotate(
            total=Count('id'), problems=Count('id', filter=self._is_problem)).order_by('day')
        by_day = {row['day']: row for row in rows}
        highest = max([row['total'] for row in by_day.values()], default=0)

        self.activity = []
        for n in range(ACTIVITY_DAYS):
            day = first + timedelta(days=n)
            row = by_day.get(day, {'total': 0, 'problems': 0})
            clean = row['total'] - row['problems']
            self.activity.append({
                'day': day, 'total': row['total'], 'problems': row['problems'], 'clean': clean,
                'clean_percent': round(100 * clean / highest) if highest else 0,
                'problems_percent': round(100 * row['problems'] / highest) if highest else 0,
            })
        self.activity_max = highest
        self.recent_count = sum(day['total'] for day in self.activity[-RECENT_DAYS:])
        self.previous_count = sum(day['total'] for day in self.activity[-2 * RECENT_DAYS:-RECENT_DAYS])

    def _init_regressions(self):
        self.regressions = list(self._of_project(RegressionModel.objects.filter(
            deleted=False, last_job__end__gte=self.now - timedelta(days=REGRESSION_DAYS))
        ).select_related('last_job').order_by('-last_job__end')[:REGRESSIONS_MAX])
        for regression in self.regressions:
            regression.summary = _regression_summary(regression)
        self.degraded_regressions = [r for r in self.regressions if r.summary['degraded']]

    def _init_hosts(self):
        hosts = HwFarmNodeModel.objects.filter(hidden=False)
        if self.project_id:
            hosts = hosts.filter(projects=self.project_id)
        hosts = list(hosts.select_related('locked_by'))
        self.hosts_count = len(hosts)
        self.hosts_locked = len([h for h in hosts if h.locked_by and not h.locked_by.deleted and h.locked_by.is_active()])
        self.hosts_free = self.hosts_count - self.hosts_locked

        locks = HwFarmNodeLockModel.objects.filter(deleted=False, end=None, hw_nodes__in=hosts).distinct()
        self.overdue_locks = []
        for lock in locks.prefetch_related('hw_nodes'):
            lock.planned_end = lock.begin + timedelta(hours=lock.planned_dur_hrs)
            if lock.planned_end < self.now:
                self.overdue_locks.append(lock)

    def _init_attention(self):
        items = []
        for job in self.problem_jobs:
            status = job.pt_get_status()
            reasons = []
            if status['name'] == JOB_ABORTED:
                reasons.append("aborted" + (": %s" % status['message'] if status['message'] else ""))
            elif status['name'] == JOB_STALE:
                reasons.append("stopped reporting, the client is killed, frozen or disconnected")
            if job.tests_errors:
                reasons.append("%d of %s with errors" % (job.tests_errors, _plural(job.tests_total, "test")))
            items.append(PTHomeAttention(CRITICAL, "Job", "/%d/job/%d" % (job.project_id, job.id),
                                         "#%d %s" % (job.id, job.title), "; ".join(reasons), job.end))

        for regression in self.degraded_regressions:
            s = regression.summary
            reason = "%d of %s degraded by more than 10%%, the worst by %d%%: %s" % (
                s['degraded'], _plural(s['total'], "test"), s['worst_percent'], s['worst'])
            items.append(PTHomeAttention(CRITICAL if s['degraded_much'] else WARNING, "Regression",
                                         "/%d/regression/%d" % (regression.project_id, regression.id),
                                         regression.title, reason, regression.last_job.end))

        for lock in self.overdue_locks:
            hosts = ", ".join(node.name for node in lock.hw_nodes.all())
            reason = "%s locked longer than planned%s" % (hosts, " by %s" % lock.owner if lock.owner else "")
            items.append(PTHomeAttention(WARNING, "Host lock", "/%d/hw_farm/" % self.project_id, lock.title or "Lock #%d" % lock.id,
                                         reason, lock.planned_end))

        # The most important first, then the newest
        items.sort(key=lambda item: item.since, reverse=True)
        items.sort(key=lambda item: item.severity != CRITICAL)
        self.attention_count = len(items)
        self.attention = items[:ATTENTION_MAX]
        self.attention_hidden = self.attention_count - len(self.attention)

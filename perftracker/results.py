"""The results of some jobs side by side, in a compact form for the charts and tables of the new skin.

Family  : the tests that differ only by the number of workers, threads, etc: 'Submit events, 1 worker' and
          'Submit events, 8 workers'
          Or the tests that differ only by the size of the data: 'Search, 1000 events in DB' and
          'Search, 100000 events in DB'. Their X axis is something else, for example the number of clients
Flavour : one of them, a line of a chart. It has the same tag in all jobs
X axis  : the categories of the tests
"""
import math
import re
from collections import OrderedDict

from perftracker import grafana
from perftracker.models.job import JobModel, handle_job_duration
from perftracker.models.test import TestModel
from perftracker.server_log import PTServerLogErrors

HISTORY_JOBS = 16

# 'in DB' is a part of the name: '400 tenants in DB' is how much data the tested system had
FLAVOUR_RE = re.compile(r'\b(\d+)[ -]?(worker|thread|client|user|connection|process(?:e(?=s))?|stream|tenant)s?\b(?: in DB\b)?', re.IGNORECASE)
# The size of the data in a tag: '100000 events in DB'
SIZE_RE = re.compile(r'\b(\d+) ([a-z][a-z ]*? in DB)\b', re.IGNORECASE)
NUMERIC_RE = re.compile(r'^\s*(-?\d+(?:\.\d+)?)\s*(.*?)\s*$')

TEST_FIELDS = ('id', 'job_id', 'seq_num', 'tag', 'group', 'category', 'metrics', 'less_better', 'avg_score', 'avg_dev', 'errors',
               'status', 'links', 'begin', 'end')


def pt_split_tag(tag):
    """
    'Deliver events, 8 workers, rate' -> ('Deliver events, rate', '8 workers', 8, 'worker')
    'Connect, 400 tenants in DB' -> ('Connect', '400 tenants in DB', 400, 'tenant')
    'Search, 1000 events in DB'       -> ('Search', '1000 events in DB', 1000, 'events in DB')
    """
    found = FLAVOUR_RE.search(tag)
    size = None if found else SIZE_RE.search(tag)
    found = found or size
    if not found:
        return tag, '', 0, ''
    title = tag[:found.start()] + tag[found.end():]
    title = re.sub(r'\(\s*\)|\[\s*\]', '', title)
    title = re.sub(r'\s*([,;:])(\s*[,;:])+', r'\1', title)  # what was around the flavour
    title = re.sub(r'\s+', ' ', title).strip(' ,;:-')
    return title, found.group(0), int(found.group(1)), found.group(2) if size else found.group(2).lower()


def pt_x_axis(categories):
    """Returns (sorted categories, their numbers or None, the unit). '2000 events' -> 2000, 'events'"""
    categories = list(OrderedDict.fromkeys(categories))
    parsed = [NUMERIC_RE.match(c) for c in categories]
    if categories and all(parsed):
        numbers = [float(p.group(1)) for p in parsed]
        # '1 event' and '2 events' have the same unit
        units = {p.group(2).rstrip('s') for p in parsed}
        if len(units) == 1 and len(set(numbers)) == len(numbers):
            order = sorted(range(len(numbers)), key=lambda i: numbers[i])
            unit = max((p.group(2) for p in parsed), key=len)
            return [categories[i] for i in order], [numbers[i] for i in order], unit.strip(' -,')
    return categories, None, ''


def _cell(test, log_errors=None):
    """[test id, score or None, deviation in %, errors, is failed, errors in the server log or None if there is no log]"""
    failed = test['status'] == 'FAILED'
    score = test['avg_score']
    if score is None or (test['status'] != 'SUCCESS' and not score):
        score = None
    if score is not None and not math.isfinite(score):  # JSON and Excel have no such numbers
        score = None
    deviation = round(100 * abs(test['avg_dev'] / score), 2) if score and test['avg_dev'] else 0
    if not math.isfinite(deviation):
        deviation = 0
    return [test['id'], score, deviation, test['errors'], int(failed), log_errors]


class _Links:
    """The interface that perftracker.grafana needs"""
    def __init__(self, links):
        self.links = links


def pt_job_info(job):
    env = [e for e in job.env_nodes.all() if e.parent_id is None]
    return {
        'id': job.id, 'title': job.title, 'project': job.project_id, 'status': job.pt_get_status(),
        'suite_name': job.suite_name, 'suite_ver': job.suite_ver, 'product_name': job.product_name or '',
        'product_ver': job.product_ver or '', 'end': job.end, 'upload': job.upload, 'duration': handle_job_duration(job),
        'tests_total': job.tests_total, 'tests_errors': job.tests_errors, 'env': [e.display_name or e.name for e in env],
        'params': [e.params for e in env if e.params], 'cmdline': job.cmdline or '',
    }


def pt_get_jobs(project_id, ids):
    """The jobs in the order of the ids. Unknown ids are skipped"""
    jobs = JobModel.objects.filter(id__in=ids).select_related('project').prefetch_related('env_nodes')
    if int(project_id):
        jobs = jobs.filter(project_id=project_id)
    by_id = {job.id: job for job in jobs}
    return [by_id[i] for i in OrderedDict.fromkeys(ids) if i in by_id]


def pt_test_log(job):
    """The tests of the job that have been executed, the newest first"""
    logs = PTServerLogErrors([job])
    tests = TestModel.objects.filter(job=job, end__isnull=False).exclude(status__in=('NOTTESTED', 'INPROGRESS', 'SKIPPED'))
    ret = []
    for t in tests.order_by('-end', '-id').values(*TEST_FIELDS):
        cell = _cell(t, logs.count(job, t['begin'], t['end']))
        ret.append({'id': t['id'], 'tag': t['tag'], 'group': t['group'], 'category': t['category'], 'metrics': t['metrics'],
                    'score': cell[1], 'status': t['status'], 'errors': t['errors'], 'log_errors': cell[5],
                    'begin': t['begin'], 'end': t['end']})
    return ret


def pt_results(jobs, cmp_id=0, with_logs=False):
    logs = PTServerLogErrors(jobs) if with_logs else None
    tests = {job.id: [] for job in jobs}
    for test in TestModel.objects.filter(job__in=jobs).order_by('seq_num', 'id').values(*TEST_FIELDS):
        tests[test['job_id']].append(test)

    families = OrderedDict()
    comparison = grafana.comparison_filter(cmp_id, jobs) if cmp_id else ''
    for n, job in enumerate(jobs):
        for test in tests[job.id]:
            title, name, number, unit = pt_split_tag(test['tag'])
            key = (test['group'], title, test['metrics'], test['less_better'], unit)
            family = families.get(key)
            if family and family['flavours'].get(number, {}).get('tag', test['tag']) != test['tag']:
                # Another test looks the same without the number, e.g. 'Read, 8 threads' and 'Read 8 threads'
                key += (test['tag'],)
                title = test['tag']
                family = families.get(key)
            if family is None:
                family = families[key] = {'title': title or test['group'] or name, 'group': test['group'], 'metrics': test['metrics'],
                                          'less_better': test['less_better'], 'unit': unit, 'flavours': {}}
            flavour = family['flavours'].setdefault(number, {
                'name': name, 'tag': test['tag'], 'grafana': [''] * len(jobs), 'tests': [{} for _ in jobs]})
            flavour['tests'][n][test['category']] = _cell(test, logs.count(job, test['begin'], test['end']) if logs else None)
            if not flavour['grafana'][n]:
                links = _Links(test['links'])
                flavour['grafana'][n] = grafana.chart_url(links, comparison)

    groups = []
    for family in families.values():
        flavours = [family['flavours'][number] for number in sorted(family['flavours'])]
        categories = [c for f in flavours for t in f['tests'] for c in t]
        # The charts of a running job have the X axis of the whole run from the beginning, before its first result too
        for f in flavours:
            for job, job_tests in zip(jobs, f['tests']):
                categories += job.pt_get_planned_categories(family['group'], f['tag'], list(job_tests))
        categories, numbers, unit = pt_x_axis(categories)
        family.update(x=categories, numbers=numbers, x_unit=unit, flavours=[
            {'name': f['name'], 'tag': f['tag'], 'grafana': f['grafana'],
             'cells': [[t.get(c) for c in categories] for t in f['tests']]} for f in flavours])
        groups.append(family)
    return {'jobs': [pt_job_info(job) for job in jobs], 'groups': groups}


def pt_history(project_id, test_ids, job_ids):
    """The scores of the tests with the same tags as these ones, in the latest jobs of the same suite and in the given jobs"""
    samples = list(TestModel.objects.filter(id__in=test_ids).select_related('job'))
    if not samples:
        return {'jobs': [], 'tags': {}}
    sample = samples[0]
    tags = {t.tag for t in samples if (t.group, t.metrics) == (sample.group, sample.metrics)}
    tests = TestModel.objects.filter(group=sample.group, metrics=sample.metrics, tag__in=tags, job__deleted=False,
                                     job__project=sample.job.project_id, job__suite_name=sample.job.suite_name)
    latest = tests.order_by('-job_id').values_list('job_id', flat=True).distinct()[:HISTORY_JOBS]
    ids = sorted(set(latest) | set(tests.filter(job__in=job_ids).values_list('job_id', flat=True)))
    index = {job_id: n for n, job_id in enumerate(ids)}
    jobs = JobModel.objects.filter(id__in=ids).order_by('id').values('id', 'title', 'product_ver', 'end')

    ret = {tag: {} for tag in tags}
    for test in tests.filter(job__in=ids).values(*TEST_FIELDS):
        scores = ret[test['tag']].setdefault(test['category'], [None] * len(ids))
        cell = _cell(test)
        scores[index[test['job_id']]] = None if cell[4] else cell[1]
    return {'jobs': list(jobs), 'tags': ret}

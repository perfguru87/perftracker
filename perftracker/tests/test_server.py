import base64
import bz2
import io
import json
import re
import tempfile
import threading
import uuid
import zipfile
from datetime import timedelta
from unittest import skipUnless
from unittest.mock import patch
from urllib.parse import parse_qsl, urlsplit

from django.contrib.auth.models import User
from django.core.cache import cache
from django.core.files.uploadedfile import SimpleUploadedFile
from django.core.management import call_command
from django.db import connection, transaction
from django.db.migrations.executor import MigrationExecutor
from django.test import Client, TestCase, TransactionTestCase, override_settings
from django.test.utils import CaptureQueriesContext
from django.utils import timezone

from perftracker.models.artifact import ArtifactLinkModel, ArtifactLogErrorsModel, ArtifactMetaModel
from perftracker.models.comparison import ComparisonModel, PTCmpChartType, PTComparisonServSideView
from perftracker.models.hw_farm_node import HwFarmNodeModel
from perftracker.models.hw_farm_node_lock import HwFarmNodeLockModel, HwFarmNodeLockTypeModel
from perftracker.models.job import JobModel, pt_lock_job_uuid
from perftracker.models.test import TestModel
from perftracker.models.problem import ProblemModel
from perftracker.models.project import ProjectModel
from perftracker.models.regression import RegressionModel
from perftracker.models.test_group import TestGroupModel
from perftracker.models.train_data import TrainDataModel


class PTTestCase(TestCase):
    def setUp(self):
        self.project = ProjectModel.objects.create(name='Test project', nav_prio=1)
        self.url = '/%d' % self.project.id
        self.api = '/api/v1.0/%d' % self.project.id

    def login(self):
        self.client.force_login(User.objects.create_superuser('admin', 'admin@example.com', 'x'))

    def upload(self, **kwargs):
        job = {'uuid': str(uuid.uuid1()), 'project_name': self.project.name, 'job_title': 'My job',
               'begin': '2024-04-30T10:00:00+00:00', 'end': '2024-04-30T11:00:00+00:00',
               'tests': [{'tag': 'latency', 'group': 'disk', 'scores': [1, 2, 3]}]}
        job.update(kwargs)
        return self.client.post(self.api + '/job/', json.dumps(job), content_type='application/json')


class PagesTest(PTTestCase):
    def test_pages(self):
        for page in ('home', 'job', 'comparison', 'regression', 'hw_farm'):
            with self.subTest(page=page):
                self.assertEqual(self.client.get('%s/%s/' % (self.url, page)).status_code, 200)

    def test_metrics(self):
        self.assertContains(self.client.get('/metrics'), 'django_http')


class HomeTest(PTTestCase):
    def setUp(self):
        super().setUp()
        cache.clear()

    def run_job(self, title='My job', hours_ago=1, scores=(1,), errors=0, **kwargs):
        end = timezone.now() - timedelta(hours=hours_ago)
        self.upload(job_title=title, begin=(end - timedelta(hours=1)).isoformat(), end=end.isoformat(),
                    tests=[{'tag': 'latency', 'group': 'disk', 'scores': list(scores), 'errors': errors}], **kwargs)
        return JobModel.objects.latest('id')

    def heartbeat(self, status, seconds_ago=0):
        job = {'session': str(uuid.uuid4()), 'title': 'Live job', 'status': status, 'status_msg': 'no disk'}
        self.client.post('%s/job/%s/heartbeat' % (self.api, uuid.uuid1()), json.dumps(job), content_type='application/json')
        job = JobModel.objects.filter(title='Live job').latest('id')
        JobModel.objects.filter(id=job.id).update(heartbeat=timezone.now() - timedelta(seconds=seconds_ago))
        return job

    def home(self, project_id=None):
        page = self.client.get('/%d/home/' % (self.project.id if project_id is None else project_id))
        self.assertEqual(page.status_code, 200)
        return page.context['home']

    def attention(self):
        return [(item.severity, item.kind, item.title) for item in self.home().attention]

    def test_menu(self):
        page = self.client.get(self.url + '/home/')
        self.assertEqual([name for name, url in page.context['screens']],
                         ['Home', 'Jobs', 'Comparisons', 'Regressions', 'Test Infrastructure'])
        for name, url in page.context['screens']:
            with self.subTest(name=name):
                self.assertContains(self.client.get(url), '<li class="active"> <a href="%s">%s</a> </li>' % (url, name), html=True)
        self.assertRedirects(self.client.get('/'), '/1/home/', fetch_redirect_response=False)

    def test_empty(self):
        self.assertContains(self.client.get(self.url + '/home/'), 'There are no jobs yet')

    def test_no_problems(self):
        self.run_job()
        self.assertEqual(self.attention(), [])
        self.assertEqual(self.home().recent_count, 1)

    def test_latest_run_counts(self):
        self.run_job(hours_ago=5, errors=1)
        self.run_job('Other job', hours_ago=4)
        failed = self.run_job('Other job', hours_ago=3, errors=2)
        self.run_job(hours_ago=2)
        self.assertEqual(self.attention(), [('critical', 'Job', '#%d Other job' % failed.id)])
        self.assertEqual(sum(day['problems'] for day in self.home().activity), 2)

    def test_old_problem(self):
        self.run_job(hours_ago=24 * 8, errors=1)
        self.assertEqual(self.attention(), [])

    def test_job_status(self):
        for status, seconds_ago, running, problems in (('RUNNING', 0, 1, 0), ('RUNNING', 60, 0, 1), ('ABORTED', 0, 0, 1),
                                                       ('CANCELLED', 0, 0, 0), ('COMPLETED', 0, 0, 0)):
            with self.subTest(status=status, seconds_ago=seconds_ago):
                JobModel.objects.all().delete()
                self.heartbeat(status, seconds_ago)
                home = self.home()
                self.assertEqual((len(home.running), len(home.attention)), (running, problems))
                self.assertEqual(sum(day['problems'] for day in home.activity), problems)

    def test_degraded_regression(self):
        for n, score in enumerate((100, 100, 80)):
            self.run_job(hours_ago=9 - n, scores=(score,), regression_tag='v2')
        self.assertEqual([(severity, kind) for severity, kind, _ in self.attention()], [('warning', 'Regression')])
        cache.clear()
        self.run_job(scores=(10,), regression_tag='v2')
        self.assertEqual([(severity, kind) for severity, kind, _ in self.attention()], [('critical', 'Regression')])

    def test_overdue_lock(self):
        host = HwFarmNodeModel.objects.create(name='s1', hostname='s1')
        host.projects.add(self.project)
        self.assertEqual((self.home().hosts_free, self.attention()), (1, []))
        lock = HwFarmNodeLockModel.objects.create(title='Mine', planned_dur_hrs=2, begin=timezone.now() - timedelta(hours=1))
        lock.hw_nodes.add(host)
        lock.save()
        self.assertEqual((self.home().hosts_free, self.attention()), (0, []))
        lock.begin -= timedelta(hours=5)
        lock.save()
        self.assertEqual(self.attention(), [('warning', 'Host lock', 'Mine')])

    def test_projects(self):
        self.run_job(errors=1)
        other = ProjectModel.objects.create(name='Other project', nav_prio=2)
        self.assertEqual(self.home(other.id).attention_count, 0)
        self.assertEqual(self.home(0).attention_count, 1)


class GrafanaTest(PTTestCase):
    def compare(self, *runs, title='My comparison', scheme='http'):
        """Creates a comparison with one job for each run"""
        jobs = []
        for run in runs:
            url = '%s://grafana/d/%%s?var-run=%s' % (scheme, run)
            links = {'Grafana chart': url % 'perf-chart' + '&var-chart=a%2Fb+c'} if run else {}
            tests = [{'tag': 'latency', 'group': 'disk', 'scores': [1], 'category': '%d events' % n, 'links': links}
                     for n in range(4)]
            self.upload(tests=tests, links={'Grafana': url % 'perf-run'} if run else {})
            jobs.append(JobModel.objects.latest('id').id)
        response = self.client.post(self.api + '/comparison/', json.dumps({'title': title, 'jobs': jobs}),
                                    content_type='application/json')
        return response.json()['id']

    def link(self, *runs, **kwargs):
        """The parameters of the link on the only chart of a comparison"""
        self.cmp_id = self.compare(*runs, **kwargs)
        page = self.client.get('%s/comparison/%d' % (self.url, self.cmp_id))
        self.assertEqual(page.status_code, 200)
        group, = page.context['cmp_view'].groups.values()
        section, = group.sections.values()
        return dict(parse_qsl(urlsplit(section.grafana_url).query))

    def test_link(self):
        self.assertEqual(self.link('r1', 'r2'), {
            'var-run': 'r1', 'var-chart': 'a/b c', 'var-comparison': 'comparison-%d|r1|r2' % self.cmp_id})

    def test_link_of_some_jobs(self):
        self.assertEqual(self.link(None, 'r2'), {
            'var-run': 'r2', 'var-chart': 'a/b c', 'var-comparison': 'comparison-%d|r2' % self.cmp_id})

    def test_no_link(self):
        self.assertEqual(self.link(None, None), {})

    def test_unsafe_link(self):
        self.assertEqual(self.link('r1', scheme='javascript'), {})

    def test_comparisons_metrics(self):
        first = self.compare('r1', 'r2', title='A "quoted" \\ title\n')
        self.compare(None)
        self.assertEqual(self.client.get('/metrics/comparisons').content.decode(),
                         'perf_comparison{id="%d",title="#%d A \'quoted\' / title",runs="comparison-%d|r1|r2"} 1\n'
                         % (first, first, first))


class JobTest(PTTestCase):
    def test_upload(self):
        self.assertContains(self.upload(), 'created')
        job = JobModel.objects.get()
        self.assertEqual(job.tests_total, 1)
        self.assertEqual(self.client.get('%s/job/%d' % (self.url, job.id)).status_code, 200)
        self.assertEqual(self.client.get('%s/job/%d' % (self.api, job.id)).json()['title'], 'My job')

    def test_page(self):
        def test(category, **kwargs):
            return {'tag': 'back\\slash\\', 'group': 'disk', 'scores': [1], 'category': category, **kwargs}

        link = 'http://grafana/d/perf-chart?var-run=r1'
        self.upload(tests=[test('%d events' % n, links={'Grafana chart': link}) for n in range(6)],
                    links={'Grafana': link})
        job = JobModel.objects.get()
        page = self.client.get('%s/job/%d' % (self.url, job.id))
        for tab in ('results', 'data', 'details'):
            self.assertContains(page, "id='tab_%s'" % tab)
        self.assertContains(page, 'title: "back\\\\slash\\\\"')  # escaped, or the script is broken
        self.assertContains(page, '/job/%d";' % job.id)  # the root of API

        group, = page.context['cmp_view'].groups.values()
        section, = group.sections.values()
        self.assertEqual(section.chart_type, PTCmpChartType.XYLINE)
        self.assertEqual(section.grafana_url, link)

        # The table is hidden, the page loads it on demand
        for path in ('tables', 'group/0/section/%d' % section.id):
            tables = self.client.get('%s/job/%d/%s' % (self.api, job.id, path)).json()
            self.assertEqual(list(tables), [str(section.id)])
            self.assertEqual(len(tables[str(section.id)]['table_data']), 6)
        self.assertEqual(self.client.get('%s/job/0/tables' % self.api).status_code, 404)

    def test_page_without_tests(self):
        self.upload(tests=[])
        page = self.client.get('%s/job/%d' % (self.url, JobModel.objects.get().id))
        self.assertContains(page, 'The job has no test results')

    def test_append(self):
        job_uuid = str(uuid.uuid1())
        self.upload(uuid=job_uuid)
        response = self.upload(uuid=job_uuid, append=True,
                               tests=[{'tag': 'throughput', 'group': 'disk', 'scores': [5]}])
        self.assertContains(response, 'appended')
        self.assertEqual(JobModel.objects.get().tests_total, 2)

    def test_upload_without_uuid(self):
        self.assertEqual(self.upload(uuid=None).status_code, 400)


class JobStatusTest(PTTestCase):
    def setUp(self):
        super().setUp()
        self.uuid = str(uuid.uuid1())
        self.session = str(uuid.uuid4())

    def heartbeat(self, **kwargs):
        data = {'session': self.session, 'title': 'My job', 'suite_ver': '1', 'begin': '2024-04-30T10:00:00+00:00'}
        return self.client.post('%s/job/%s/heartbeat' % (self.api, self.uuid), json.dumps({**data, **kwargs}),
                                content_type='application/json')

    def status(self):
        job, = self.client.get(self.api + '/job/').json()['data']
        polled, = self.client.get('%s/job/status/?ids=%d' % (self.api, job['id'])).json()['jobs']
        self.assertEqual(polled['status'], job['status'])
        return job['status']

    def silence(self, seconds):
        JobModel.objects.update(heartbeat=timezone.now() - timedelta(seconds=seconds))

    def test_heartbeat_creates_the_job(self):
        response = self.heartbeat(progress_done=1, progress_total=4, eta=30, cmdline='x' * 5000)
        job = JobModel.objects.get()
        self.assertEqual(response.json(), {'id': job.id})
        self.assertEqual((job.title, str(job.uuid), job.tests_total), ('My job', self.uuid, 0))
        self.assertEqual(self.status(), {'name': 'RUNNING', 'message': '', 'heartbeat_age': 0, 'percent': 25,
                                         'done': 1, 'total': 4, 'eta': 30, 'current_test': None})
        self.assertEqual(self.client.get('%s/job/%d' % (self.url, job.id)).status_code, 200)
        self.assertEqual(self.client.get('%s/job/%d' % (self.api, job.id)).json()['status']['name'], 'RUNNING')

    def test_current_test(self):
        current = {'tag': 'Read', 'group': 'Disk', 'category': '1 thread', 'cmdline': 'fio\x00 -x', 'description': None,
                   'begin': '2024-04-30T10:00:05+00:00', 'unknown': 1}
        self.heartbeat(current_test=current)
        self.assertEqual(self.status()['current_test'], {'tag': 'Read', 'group': 'Disk', 'category': '1 thread',
                                                         'cmdline': 'fio -x', 'description': '',
                                                         'begin': '2024-04-30T10:00:05+00:00'})
        for wrong in ('Read', {}, {'tag': 'Read', 'begin': '2024-04-30T10:00:05'}):
            self.assertEqual(self.heartbeat(current_test=wrong).status_code, 400)
        self.heartbeat()  # between the tests
        self.assertIsNone(self.status()['current_test'])
        self.heartbeat(current_test=current)
        self.heartbeat(status='COMPLETED', current_test=current)
        self.assertIsNone(self.status()['current_test'])
        self.assertIsNone(JobModel.objects.get().current_test)

    def test_stale(self):
        self.heartbeat(eta=30)
        self.silence(14)
        self.assertEqual(self.status()['name'], 'RUNNING')
        self.silence(15)
        self.assertEqual((self.status()['name'], self.status()['eta']), ('STALE', None))
        self.heartbeat()
        self.assertEqual(self.status()['name'], 'RUNNING')

    def test_end(self):
        for status in ('COMPLETED', 'ABORTED', 'CANCELLED'):
            with self.subTest(status=status):
                self.session = str(uuid.uuid4())
                self.heartbeat()
                self.assertEqual(self.status()['name'], 'RUNNING')
                self.heartbeat(status=status, status_msg='why')
                self.silence(1000)
                self.heartbeat()  # late
                self.assertEqual((self.status()['name'], self.status()['message']), (status, 'why'))

    def test_uploads_keep_the_status(self):
        self.heartbeat(progress_done=1, progress_total=2)
        self.assertContains(self.upload(uuid=self.uuid, append=True), 'appended')
        self.assertContains(self.upload(uuid=self.uuid), 'updated')
        job = JobModel.objects.get()
        self.assertEqual((job.tests_total, job.duration), (1, timedelta(hours=1)))
        end = job.end
        self.heartbeat(status='COMPLETED')
        self.assertEqual(self.status()['name'], 'COMPLETED')
        self.assertEqual(JobModel.objects.get().end, end)

    def test_save_does_not_overwrite_a_heartbeat(self):
        self.heartbeat()
        old = JobModel.objects.get()
        self.heartbeat(status='COMPLETED')
        old.title = 'New title'
        old.save()
        job = JobModel.objects.get()
        self.assertEqual((job.title, job.status), ('New title', 'COMPLETED'))

    def chart(self, tests, planned, tag='Reads', **kwargs):
        """Uploads the results and returns the section of the page"""
        def categories(numbers):
            return ['%s events' % n for n in numbers]

        response = self.upload(uuid=self.uuid, tests=[
            {'tag': tag, 'group': 'disk', 'scores': [n + 1], 'category': c} for n, c in enumerate(categories(tests))],
            planned_tests=[{'tag': 'Reads', 'group': 'disk', 'categories': categories(planned)},
                           {'tag': 'Not started', 'group': 'cpu', 'categories': categories(planned)}], **kwargs)
        self.assertEqual(response.status_code, 200)
        return self.section()

    def section(self):
        page = self.client.get('%s/job/%d' % (self.url, JobModel.objects.get().id))
        group, = page.context['cmp_view'].groups.values()
        section, = group.sections.values()
        return section

    def test_planned_x_axis(self):
        self.heartbeat()
        plan = [0, 2000, 4000, 6000, 10000]
        section = self.chart([0], plan)
        self.assertEqual((section.chart_type, section.x_axis_type, section.x_axis_name),
                         (PTCmpChartType.XYLINE, 'value', 'events'))
        self.assertEqual(section.x_axis_categories, plan)
        self.assertEqual(section.series[0].data, [[0, 1]])
        self.assertEqual(len(section.table_data), 1)

        # A test out of the plan
        self.assertEqual(self.chart([0, 3000], plan).x_axis_categories, [0, 2000, 3000, 4000, 6000, 10000])
        self.assertEqual(self.chart([0], plan, tag='Writes').x_axis_categories, [0])

        self.chart([0], plan)
        self.silence(1000)
        self.assertEqual(self.section().x_axis_categories, plan)  # it can come back
        self.heartbeat(status='CANCELLED')
        section = self.section()
        self.assertEqual((section.chart_type, section.x_axis_categories), (PTCmpChartType.BAR, [0]))

    def test_x_axis_of_the_previous_run(self):
        def run(numbers, status='RUNNING', **kwargs):
            self.uuid = str(uuid.uuid1())
            self.heartbeat(status=status)
            tests = [{'tag': 'Reads', 'group': 'disk', 'scores': [1], 'category': '%d events' % n} for n in numbers]
            self.upload(uuid=self.uuid, tests=tests, **{'suite_name': 's', 'cmdline': 'suite.py --quick', **kwargs})
            page = self.client.get('%s/job/%d' % (self.url, JobModel.objects.get(uuid=self.uuid).id))
            group, = page.context['cmp_view'].groups.values()
            section, = group.sections.values()
            return section.x_axis_categories

        sizes = [0, 10, 20, 30, 40]
        self.assertEqual(run([0]), [0])  # the first run
        run(sizes, 'COMPLETED')
        run([0, 10], 'CANCELLED')
        self.assertEqual(run([0]), sizes)
        self.assertEqual(run([0], 'COMPLETED', suite_name='ended'), [0])
        self.assertEqual(run([0, 5]), [0, 5])  # the previous run was different
        self.assertEqual(run([0], cmdline='suite.py'), [0])
        self.assertEqual(run([0], cmdline=''), [0])
        self.assertEqual(run([0], suite_name='other'), [0])
        plan = [{'tag': 'Reads', 'group': 'disk', 'categories': ['0 events', '50 events']}]
        self.assertEqual(run([0], planned_tests=plan), [0, 50])

    def test_x_axis_of_a_comparison(self):
        """The running job has not come to the test that is compared, but this test is in its plan"""
        self.upload(uuid=str(uuid.uuid1()), tests=[
            {'tag': 'Reads', 'group': 'disk', 'scores': [1], 'category': '%d events' % n} for n in (0, 10)])
        ended = JobModel.objects.get()
        self.heartbeat()
        plan = [{'tag': tag, 'group': 'disk', 'categories': ['0 events', '50 events']} for tag in ('Writes', 'Reads')]
        self.upload(uuid=self.uuid, planned_tests=plan, tests=[
            {'tag': 'Writes', 'group': 'disk', 'scores': [1], 'category': '0 events'}])

        def x_axis():
            url = '%s/results/?jobs=%d,%d' % (self.api, ended.id, JobModel.objects.get(uuid=self.uuid).id)
            return {g['title']: g['numbers'] for g in self.client.get(url).json()['groups']}

        self.assertEqual(x_axis(), {'Reads': [0, 10, 50], 'Writes': [0, 50]})
        self.heartbeat(status='CANCELLED')
        self.assertEqual(x_axis(), {'Reads': [0, 10], 'Writes': [0]})

    def test_planned_bars(self):
        self.heartbeat()
        section = self.chart(['small'], ['small', 'medium', 'large'])
        self.assertEqual((section.chart_type, section.x_axis_categories),
                         (PTCmpChartType.BAR, ['small', 'medium', 'large']))
        self.assertEqual(section.series[0].data, [1])

    def test_planned_tests_of_appended_job(self):
        self.heartbeat()
        self.chart([0], [0, 1])
        self.upload(uuid=self.uuid, append=True, tests=[])  # like the dialog 'Edit'
        self.assertEqual(self.section().x_axis_categories, [0, 1])
        self.upload(uuid=self.uuid)
        self.assertEqual(JobModel.objects.get().planned_tests, [])

    def test_bad_planned_tests(self):
        for bad in ('x', {'a': 1}, [1], [{'categories': []}], [{'tag': 't'}], [{'tag': 't', 'categories': [1]}],
                    [{'tag': 't', 'group': 1, 'categories': []}]):
            with self.subTest(bad=bad):
                self.assertEqual(self.upload(planned_tests=bad).status_code, 400)

    def test_client_without_heartbeats(self):
        self.upload()
        self.assertEqual((self.status()['name'], self.status()['heartbeat_age']), ('COMPLETED', None))

    def test_sort_by_status(self):
        self.upload()
        self.heartbeat()
        self.uuid = str(uuid.uuid1())
        self.heartbeat(status='ABORTED')
        data = self.client.get(self.api + '/job/?order[0][column]=2&order[0][dir]=desc').json()['data']
        self.assertEqual([job['status']['name'] for job in data], ['RUNNING', 'COMPLETED', 'ABORTED'])

    def patch(self, *tests, **kwargs):
        return self.client.patch('%s/job/%s' % (self.api, self.uuid), json.dumps({'tests': tests, **kwargs}),
                                 content_type='application/json')

    @staticmethod
    def a_test(category, **kwargs):
        return {'uuid': str(uuid.uuid1()), 'tag': 'latency', 'group': 'disk', 'category': category, 'scores': [1], **kwargs}

    def test_patch(self):
        self.assertEqual(self.patch(self.a_test('1')).status_code, 404)
        self.heartbeat(begin=(timezone.now() - timedelta(minutes=5)).isoformat())
        first, second = self.a_test('1'), self.a_test('2', errors=1)
        self.assertEqual(self.patch(first).json(), {'id': JobModel.objects.get().id})
        self.assertEqual(self.patch(second).status_code, 200)
        self.assertEqual(self.patch({**first, 'scores': [7, 9]}).status_code, 200)

        job = JobModel.objects.get()
        self.assertEqual([(t.seq_num, t.category, t.avg_score, t.scores) for t in job.tests.order_by('seq_num')],
                         [(1, '1', 8, '[7, 9]'), (2, '2', 1, '[1]')])
        self.assertEqual((job.tests_total, job.tests_completed, job.tests_errors), (2, 2, 1))
        self.assertEqual((job.testcases_total, job.testcases_errors), (1, 1))
        self.assertIsNone(job.regression_original)
        polled, = self.client.get('%s/job/status/?ids=%d' % (self.api, job.id)).json()['jobs']
        self.assertAlmostEqual(polled['duration'], 300, delta=5)
        self.assertEqual(self.client.get('%s/job/%d' % (self.url, job.id)).status_code, 200)

        # The upload is the final word
        self.assertContains(self.upload(uuid=self.uuid, tests=[first]), 'updated')
        job = JobModel.objects.get()
        self.assertEqual((job.tests_total, job.tests_errors, job.duration), (1, 0, timedelta(hours=1)))
        self.assertEqual([t.scores for t in job.tests.all()], ['[1]'])

    def test_patch_of_an_uploaded_job(self):
        self.upload(uuid=self.uuid)
        before = JobModel.objects.get()
        added = self.a_test('new')
        self.assertEqual(self.patch(added).status_code, 200)
        job = JobModel.objects.get()
        self.assertEqual((job.tests_total, job.end, job.duration), (2, before.end, before.duration))
        self.assertGreater(job.upload, before.upload)
        # The same tests again in the upload of the client that appends
        self.assertContains(self.upload(uuid=self.uuid, append=True, tests=[added]), 'appended')
        self.assertEqual(JobModel.objects.get().tests_total, 2)

    def test_bad_patches(self):
        self.upload(uuid=self.uuid)
        other = self.a_test('x')
        self.upload(tests=[other])
        good = self.a_test('good')
        for bad in ({'tag': 'no uuid'}, 'x', self.a_test('1', scores=['x']), self.a_test('1', scores=None), other,
                    self.a_test('1', status='X'), {**good, 'uuid': str(uuid.uuid1())}, {**good, 'uuid': 'x'}):
            with self.subTest(bad=bad):
                self.assertEqual(self.patch(good, bad).status_code, 400)
        self.assertEqual(self.patch(tests=None).status_code, 400)
        self.assertEqual(JobModel.objects.get(uuid=self.uuid).tests.count(), 1)  # all or nothing
        self.assertEqual(self.client.get('%s/job/%s' % (self.api, self.uuid)).status_code, 405)

    def test_newest(self):
        self.upload()
        response = self.client.get(self.api + '/job/status/').json()
        self.assertEqual(response, {'newest': JobModel.objects.get().id, 'jobs': []})

    def test_bad_requests(self):
        for bad in ({'session': None}, {'status': 'STALE'}, {'progress_total': -1}, {'eta': float('nan')},
                    {'eta': float('inf')}, {'progress_done': 'x'}, {'title': ''}, {'begin': '2024-04-30T10:00:00'}):
            with self.subTest(bad=bad):
                self.assertEqual(self.heartbeat(**bad).status_code, 400)
        self.assertEqual(JobModel.objects.count(), 0)
        url = '%s/job/%s/heartbeat' % (self.api, self.uuid)
        self.assertEqual(self.client.post(url, '[]', content_type='application/json').status_code, 400)
        self.assertEqual(self.client.get(url).status_code, 405)
        self.assertEqual(self.client.get(self.api + '/job/status/?ids=x').status_code, 400)
        self.api = '/api/v1.0/0'
        self.assertEqual(self.heartbeat().status_code, 404)


@skipUnless(connection.vendor == 'postgresql', "needs PostgreSQL")
class JobRaceTest(TransactionTestCase):
    def test_first_upload_and_heartbeats(self):
        project = ProjectModel.objects.create(name='Test project', nav_prio=1)
        api = '/api/v1.0/%d/job/' % project.id
        job_uuid = str(uuid.uuid1())
        heartbeat = {'session': str(uuid.uuid4()), 'title': 'My job'}
        job = {'uuid': job_uuid, 'project_name': project.name, 'job_title': 'My job', 'tests': [],
               'begin': '2024-04-30T10:00:00+00:00', 'end': '2024-04-30T11:00:00+00:00'}
        answers = []

        def post(url, data):
            answers.append(Client().post(url, json.dumps(data), content_type='application/json'))
            connection.close()

        with transaction.atomic():
            # Like another upload that is creating the job now
            pt_lock_job_uuid(job_uuid)
            first = threading.Thread(target=post, args=(api + job_uuid + '/heartbeat', heartbeat))
            first.start()
            first.join(10)
            self.assertEqual(answers[0].json(), {'id': None})  # it does not wait
            others = [threading.Thread(target=post, args=(api, job)) for _ in range(3)]
            for thread in others:
                thread.start()
        for thread in others:
            thread.join(10)
        self.assertEqual([a.status_code for a in answers], [200] * 4)
        self.assertEqual(JobModel.objects.count(), 1)


class RegressionTest(PTTestCase):
    def page(self, regression):
        return self.client.get('%s/regression/%d' % (self.url, regression.id))

    def admin_save(self, path, **kwargs):
        data = {'title': 'r', 'tag': 'r', 'project': self.project.id, 'first_job': '', 'last_job': '', 'jobs': ''}
        data.update(kwargs)
        return self.client.post('/admin/perftracker/regressionmodel/' + path, data)

    def test_page_without_jobs(self):
        regression = RegressionModel.objects.create(title='r', tag='r', project=self.project, jobs=0)
        response = self.page(regression)
        self.assertEqual(response.status_code, 200)
        self.assertNotContains(response, 'First job')

    def test_page_with_jobs(self):
        self.upload(regression_tag='r')
        self.upload(regression_tag='r', end='2024-04-30T13:00:00+00:00')
        regression = RegressionModel.objects.get()
        self.assertEqual(regression.jobs, 2)
        self.assertContains(self.page(regression), '<b>02:00</b>')

    def test_admin_blank_jobs(self):
        self.login()
        self.assertEqual(self.admin_save('add/').status_code, 302)
        self.assertEqual(RegressionModel.objects.get().jobs, 0)

    def test_admin_blank_jobs_are_counted(self):
        self.login()
        self.upload(regression_tag='r')
        regression = RegressionModel.objects.get()
        self.assertEqual(self.admin_save('%d/change/' % regression.id).status_code, 302)
        regression.refresh_from_db()
        self.assertEqual(regression.jobs, 1)


class UsageTest(PTTestCase):
    """The load of the environment of a job is read from the metrics, see perftracker/usage.py"""
    NODES = [{'name': 'vm', 'uuid': str(uuid.uuid1()), 'node_type': 'Docker VM', 'children': [
        {'name': 'perf_server', 'uuid': str(uuid.uuid1()), 'node_type': 'Docker container', 'cpus': 2}]}]

    def usage(self, series=None, error=None, **kwargs):
        """Uploads a job of 10 minutes, and returns its usage and the queries that the server has sent to the metrics"""
        asked = []

        def urlopen(request, timeout):
            if error:
                raise error
            query = dict(parse_qsl(request.data.decode()))
            asked.append((request.full_url, query))
            result = [{'metric': {'name': name} if name else {}, 'values': values}
                      for name, values in (series or {}).items() if ('by (name)' in query['query']) == bool(name)]
            return io.BytesIO(json.dumps({'status': 'success', 'data': {'result': result}}).encode())

        self.assertContains(self.upload(env_nodes=self.NODES, begin='2024-04-30T10:00:00+00:00',
                                        end='2024-04-30T10:10:00+00:00', **kwargs), 'created')
        self.job = JobModel.objects.latest('id')
        with patch('perftracker.usage.urlopen', urlopen):
            response = self.client.get('%s/job/%d/usage/' % (self.api, self.job.id))
        self.assertEqual(response.status_code, 200)
        return response.json(), asked

    @override_settings(METRICS_URL='http://metrics:8428/')
    def test_series(self):
        begin = 1714471200
        usage, asked = self.usage({'perf_server': [[begin, '0.5'], [begin + 10, '1.23456'], [begin + 600, 'NaN']],
                                   'perftracker_db': [[begin, '3']], '': [[begin + 5, '7']]},
                                  links={'Grafana': 'http://grafana/d/perf-run?var-run=r1&from=1&to=2'})
        self.assertEqual((usage['begin'], usage['end'], usage['step']), (begin, begin + 600, 5))
        # A value for each step, the gaps are null. A container that is not a node of the job is not returned
        self.assertEqual(list(usage['nodes']), ['perf_server'])
        cpu = usage['nodes']['perf_server']['cpu']
        self.assertEqual((len(cpu), cpu[:3], cpu[-1]), (121, [0.5, None, 1.235], None))
        self.assertEqual(usage['vm']['cpu'][:2], [None, 7.0])
        self.assertEqual(usage['host']['ram'][1], 7.0)
        # The disk of the virtual machine and of the host, and the requests of the tests to the API
        self.assertEqual((usage['vm']['wr'][1], usage['host']['rd'][1], usage['api']['req'][:3]), (7.0, 7.0, [None, 7.0, None]))
        self.assertEqual(usage['api']['err'][:3], [None, 7.0, None])
        queries = [query['query'] for _, query in asked]
        self.assertIn('sum(increase_pure(k6_http_reqs{run="r1",status=~"5.."}[5s])) / 5', queries)
        self.assertNotIn('log', usage['api'])  # the job has no server log
        # The run is the one of the links to Grafana
        url, query = asked[0]
        self.assertEqual(url, 'http://metrics:8428/api/v1/query_range')
        self.assertIn('{run="r1"}', query['query'])
        self.assertEqual((query['start'], query['end'], query['step']), (str(begin), str(begin + 600), '5'))

    @override_settings(METRICS_URL='http://metrics:8428')
    def test_no_api_errors(self):
        """The metrics have no series of the answers 5xx until the first one"""
        asked = []

        def urlopen(request, timeout):
            query = dict(parse_qsl(request.data.decode()))['query']
            asked.append(query)
            found = 'k6_http_reqs{run="r1"}' in query
            result = [{'metric': {}, 'values': [[1714471200, '50'], [1714471210, '60']]}] if found else []
            return io.BytesIO(json.dumps({'status': 'success', 'data': {'result': result}}).encode())

        self.upload(env_nodes=self.NODES, begin='2024-04-30T10:00:00+00:00', end='2024-04-30T10:10:00+00:00',
                    links={'Grafana': 'http://grafana/d/perf-run?var-run=r1'})
        with patch('perftracker.usage.urlopen', urlopen):
            api = self.client.get('%s/job/%d/usage/' % (self.api, JobModel.objects.latest('id').id)).json()['api']
        self.assertEqual((api['req'][:4], api['err'][:4]), ([50.0, None, 60.0, None], [0, None, 0, None]))

    def test_env_charts(self):
        """A suite selects the charts of the card Environment of its job"""
        job_uuid = str(uuid.uuid1())

        def charts(**kwargs):
            self.assertContains(self.upload(uuid=job_uuid, **kwargs), 'ed')
            job = JobModel.objects.get(uuid=job_uuid)
            self.assertEqual(self.client.get('%s/job/%d' % (self.api, job.id)).json()['env_charts'], job.env_charts)
            return job.env_charts

        self.assertEqual(charts(env_charts=['CPU', 'ram', ' disk', 'api', 'cpu']), ['cpu', 'ram', 'disk', 'api'])
        self.assertEqual(charts(append=True, tests=[]), ['cpu', 'ram', 'disk', 'api'])  # new results keep them
        self.assertIsNone(charts())                                                     # a whole upload without them
        for bad in ('cpu', ['cpu', 'gpu'], [1]):
            self.assertEqual(self.upload(uuid=job_uuid, env_charts=bad).status_code, 400)

    @override_settings(METRICS_URL='http://metrics:8428')
    def test_run_of_a_job_without_links(self):
        usage, asked = self.usage()
        self.assertIn('{run="%s"}' % str(self.job.uuid)[:8], asked[0][1]['query'])
        self.assertEqual(usage['nodes'], {})

    @override_settings(METRICS_URL='http://metrics:8428')
    def test_unsafe_run(self):
        usage, asked = self.usage(links={'Grafana': 'http://grafana/d/perf-run?var-run=r1"} or up{x="'})
        self.assertEqual((usage['nodes'], asked, usage['message']), ({}, [], 'The job has no metrics'))

    @override_settings(METRICS_URL='http://metrics:8428')
    def test_metrics_are_down(self):
        usage, _ = self.usage(error=OSError('connection refused'))
        self.assertEqual((usage['nodes'], usage['vm'], usage['message']), ({}, {}, 'The metrics are not available'))

    @override_settings(METRICS_URL='')
    def test_no_metrics_server(self):
        usage, asked = self.usage()
        self.assertEqual((usage['nodes'], asked, usage['message']), ({}, [], 'The server has no address of the metrics'))

    def test_no_job(self):
        self.assertEqual(self.client.get(self.api + '/job/12345/usage/').status_code, 404)


class HostTest(PTTestCase):
    HW_UUID = str(uuid.uuid4())
    PROFILE = {'hw_uuid': HW_UUID, 'name': 'mac', 'hostname': 'mac.local', 'os': 'macOS 26', 'vendor': 'Apple',
               'model': 'Mac17,8', 'cpus_count': 18, 'cpu_info': 'Apple M5 Pro', 'ram_gb': 64, 'storage_tb': 1}

    def register(self, **kwargs):
        return self.client.post(self.api + '/hw_farm/', json.dumps({**self.PROFILE, **kwargs}),
                                content_type='application/json')

    def test_register(self):
        response = self.register().json()
        self.assertTrue(response['created'])
        node = HwFarmNodeModel.objects.get()
        self.assertEqual((response['id'], node.cpus_count, node.model), (node.id, 18, 'Mac17,8'))
        self.assertEqual(list(node.projects.all()), [self.project])

    def test_register_again(self):
        self.register()
        HwFarmNodeModel.objects.update(name='my mac', purpose='tests')
        response = self.register(os='macOS 27', hostname='other.local', purpose='x', ssh_user='x')
        self.assertFalse(response.json()['created'])
        node = HwFarmNodeModel.objects.get()
        self.assertEqual((node.os, node.hostname), ('macOS 27', 'other.local'))
        self.assertEqual((node.name, node.purpose, node.ssh_user), ('my mac', 'tests', ''))

    def test_register_a_host_added_by_hand(self):
        node = HwFarmNodeModel.objects.create(name='by hand', hostname='mac.local')
        node.projects.add(self.project)
        self.assertEqual(self.register().json(), {'id': node.id, 'created': False})

    def test_bad_requests(self):
        self.assertEqual(self.register(hw_uuid=None).status_code, 400)
        self.assertEqual(self.register(cpus_count='many').status_code, 400)
        self.assertEqual(self.client.post(self.api + '/hw_farm/', '[', content_type='application/json').status_code, 400)
        self.assertEqual(self.client.post('/api/v1.0/0/hw_farm/', '{}', content_type='application/json').status_code, 404)

    def test_job_refers_to_host(self):
        host_id = self.register().json()['id']
        host = {'name': 'mac', 'uuid': str(uuid.uuid1()), 'node_type': 'Host', 'hw_uuid': self.HW_UUID}
        vm = {'name': 'colima', 'uuid': str(uuid.uuid1()), 'node_type': 'Docker VM'}
        self.assertContains(self.upload(env_nodes=[{**host, 'children': [vm]}]), 'created')
        job = JobModel.objects.get()
        node, = self.client.get('%s/job/%d' % (self.api, job.id)).json()['env_node']
        self.assertEqual(node['hw_node'], host_id)
        self.assertIsNone(node['children'][0]['hw_node'])
        # The page shows this host above a virtual machine that a suite reports without it
        self.assertEqual((node['host']['id'], node['host']['name']), (host_id, HwFarmNodeModel.objects.get().name))
        self.assertLessEqual({'hostname', 'os', 'cpus_count', 'cpu_info', 'ram_gb', 'storage_tb'}, set(node['host']))
        self.assertIsNone(node['children'][0]['host'])
        page = self.client.get('%s/hw_farm/%d' % (self.url, host_id))
        self.assertContains(page, '/job/%d' % job.id)

    def test_disk_limits_of_nodes(self):
        limited = {'name': 'db', 'uuid': str(uuid.uuid1()), 'node_type': 'Docker container', 'disk_iops': 6000, 'disk_mbps': 145}
        free = {'name': 'client', 'uuid': str(uuid.uuid1()), 'node_type': 'Docker container'}
        host = {'name': 'mac', 'uuid': str(uuid.uuid1()), 'node_type': 'Host', 'children': [limited, free]}
        self.assertContains(self.upload(env_nodes=[host]), 'created')
        node, = self.client.get('%s/job/%d' % (self.api, JobModel.objects.get().id)).json()['env_node']
        self.assertEqual([(n['name'], n['disk_iops'], n['disk_mbps']) for n in node['children']],
                         [('db', 6000, 145), ('client', None, None)])
        self.assertEqual((node['disk_iops'], node['disk_mbps']), (None, None))
        self.assertEqual(self.upload(env_nodes=[{**limited, 'uuid': str(uuid.uuid1()), 'disk_iops': 'fast'}]).status_code, 400)

    def test_software_and_files_of_nodes(self):
        database = {'name': 'db', 'uuid': str(uuid.uuid1()), 'node_type': 'Docker container', 'software': {'PostgreSQL': '18.7'}}
        host = {'name': 'mac', 'uuid': str(uuid.uuid1()), 'node_type': 'Host', 'children': [database]}
        self.assertContains(self.upload(env_nodes=[host]), 'created')
        config = ArtifactMetaModel.objects.create(uuid=uuid.uuid1(), filename='postgresql.conf', description='Settings',
                                                  expires_dt=timezone.now(), size=7)
        ArtifactLinkModel.objects.create(artifact=config, linked_uuid=database['uuid'])
        node, = self.client.get('%s/job/%d' % (self.api, JobModel.objects.get().id)).json()['env_node']
        self.assertEqual((node['software'], node['files']), ({}, []))
        child, = node['children']
        self.assertEqual(child['software'], {'PostgreSQL': '18.7'})
        self.assertEqual([(f['uuid'], f['filename'], f['description']) for f in child['files']],
                         [(str(config.uuid), 'postgresql.conf', 'Settings')])
        for software in ('PostgreSQL 18', {'PostgreSQL': {'major': 18}}, {'x' * 129: '1'}):
            bad = {**database, 'uuid': str(uuid.uuid1()), 'software': software}
            self.assertEqual(self.upload(env_nodes=[bad]).status_code, 400, software)

    def test_job_with_unknown_host(self):
        for hw_uuid in (self.HW_UUID, 'not a uuid'):
            host = {'name': 'mac', 'uuid': str(uuid.uuid1()), 'node_type': 'Host', 'hw_uuid': hw_uuid}
            self.assertContains(self.upload(env_nodes=[host]), 'created')
        self.assertEqual(self.client.get('%s/hw_farm/1' % self.url).status_code, 404)


class HwLockTest(PTTestCase):
    def setUp(self):
        super().setUp()
        self.node = HwFarmNodeModel.objects.create(name='host')

    def lock(self, lock_type):
        return self.client.post(self.api + '/hw_lock/',
                                json.dumps({'title': 'lock', 'planned_dur_hrs': 2, 'hw_nodes': [self.node.id],
                                            'lock_type': {'name': lock_type}}),
                                content_type='application/json')

    def test_login_is_required(self):
        self.assertEqual(self.lock('').status_code, 401)

    def test_lock_and_unlock(self):
        self.login()
        self.assertEqual(self.lock('').status_code, 200)
        self.node.refresh_from_db()
        lock = HwFarmNodeLockModel.objects.get()
        self.assertEqual(self.node.locked_by, lock)

        self.assertEqual(self.client.delete('%s/hw_lock/%d' % (self.api, lock.id)).status_code, 200)
        self.node.refresh_from_db()
        self.assertIsNone(self.node.locked_by)

    def test_too_long_booking(self):
        self.login()
        data = {'title': 'lock', 'planned_dur_hrs': 10 ** 8, 'hw_nodes': [self.node.id], 'lock_type': {'name': ''}}
        page = self.client.post(self.api + '/hw_lock/', json.dumps(data), content_type='application/json')
        self.assertEqual(page.status_code, 400)

    def test_lock_types_with_the_same_name(self):
        self.login()
        HwFarmNodeLockTypeModel.objects.create(name='dup', bg_color='#111111', fg_color='#ffffff', order=2)
        first = HwFarmNodeLockTypeModel.objects.create(name='dup', bg_color='#222222', fg_color='#ffffff', order=1)
        self.assertEqual(self.lock('dup').status_code, 200)
        self.assertEqual(HwFarmNodeLockModel.objects.get().lock_type, first)


class SkinTest(PTTestCase):
    def test_switch(self):
        self.assertEqual(self.client.get(self.url + '/job/').context['skin'], 'classic')
        page = self.client.get(self.url + '/job/?skin=new')
        self.assertTemplateUsed(page, 'new_skin.html')
        self.assertEqual(page.cookies['pt_skin'].value, 'new')
        self.assertTemplateUsed(self.client.get(self.url + '/job/'), 'new_skin.html')
        self.assertEqual([name for name, url in self.client.get(self.url + '/home/').context['screens']],
                         ['Home', 'Jobs', 'Comparisons', 'Regressions', 'Problems', 'Test Infrastructure'])
        self.client.get(self.url + '/job/?skin=classic')
        self.assertTemplateNotUsed(self.client.get(self.url + '/job/'), 'new_skin.html')

    def test_unknown_skin(self):
        page = self.client.get(self.url + '/job/?skin=nope')
        self.assertEqual(page.context['skin'], 'classic')
        self.assertNotIn('pt_skin', page.cookies)

    def test_pages(self):
        self.upload(job_title='</script><script>alert(1)</script>')
        job = JobModel.objects.get()
        self.client.cookies['pt_skin'] = 'new'
        for page in ('home/', 'job/', 'comparison/', 'regression/', 'problem/', 'hw_farm/', 'job/%d' % job.id):
            with self.subTest(page=page):
                self.assertNotContains(self.client.get('%s/%s' % (self.url, page)), '<script>alert(1)')


class NewSkinApiTest(PTTestCase):
    def setUp(self):
        super().setUp()
        self.login()

    def send(self, method, path, data, content_type='application/json'):
        return getattr(self.client, method)(self.api + path, json.dumps(data), content_type=content_type)

    def run_job(self, score, title='My job', errors=0):
        tests = [{'tag': 'write, %d workers' % n, 'group': 'disk', 'category': '%d events' % x, 'scores': [score * n], 'errors': errors}
                 for n in (1, 8) for x in (0, 1000)]
        self.upload(job_title=title, tests=tests)
        return JobModel.objects.latest('id')

    def problem(self, **kwargs):
        return self.send('post', '/problem/', dict({'title': 'Slow disk'}, **kwargs))

    def problems(self, query=''):
        page = self.client.get(self.api + '/problem/?' + query)
        self.assertEqual(page.status_code, 200)
        return page.json()

    def test_results(self):
        jobs = [self.run_job(10), self.run_job(20, errors=2)]
        results = self.client.get('%s/results/?jobs=%d,%d' % (self.api, jobs[0].id, jobs[1].id)).json()
        self.assertEqual([job['id'] for job in results['jobs']], [job.id for job in jobs])
        group, = results['groups']
        self.assertEqual(len(group['x']), 2)
        self.assertEqual([flavour['tag'] for flavour in group['flavours']], ['write, 1 workers', 'write, 8 workers'])
        first, second = [cells[0] for cells in group['flavours'][1]['cells']]
        self.assertEqual((first[1], second[1], second[3]), (80, 160, 2))

    def test_lines_by_the_size_of_the_data(self):
        """The X axis is the number of clients, and each size of the data is a line of the same chart."""
        tests = [{'tag': 'Search, %d events in DB' % size, 'group': 'Search by clients', 'category': '%d clients' % clients,
                  'scores': [size + clients], 'status': 'SUCCESS'} for size in (100000, 1000) for clients in (8, 1)]
        tests.append({'tag': 'Search, 2 workers', 'group': 'Search by clients', 'category': '1000 events in DB',
                      'scores': [1], 'status': 'SUCCESS'})
        self.assertEqual(self.upload(tests=tests).status_code, 200)
        results = self.client.get('%s/results/?jobs=%d' % (self.api, JobModel.objects.get().id)).json()
        by_size, by_workers = results['groups']
        self.assertEqual((by_size['title'], by_size['unit']), ('Search', 'events in DB'))
        self.assertEqual((by_size['x'], by_size['numbers'], by_size['x_unit']), (['1 clients', '8 clients'], [1, 8], 'clients'))
        self.assertEqual([flavour['name'] for flavour in by_size['flavours']], ['1000 events in DB', '100000 events in DB'])
        self.assertEqual([[cell[1] for cell in flavour['cells'][0]] for flavour in by_size['flavours']],
                         [[1001, 1008], [100001, 100008]])
        # The number of workers wins, and the size stays the X axis
        self.assertEqual((by_workers['unit'], by_workers['x']), ('worker', ['1000 events in DB']))

    def test_test_log(self):
        tests = [{'tag': 'read %d' % n, 'group': 'disk', 'category': 'c', 'scores': [n], 'status': 'SUCCESS',
                  'begin': '2024-04-30T10:%02d:00+00:00' % n, 'end': '2024-04-30T10:%02d:30+00:00' % n}
                 for n in (7, 1, 6, 2, 5, 3, 4)]
        tests.append({'tag': 'later', 'group': 'disk', 'status': 'NOTTESTED', 'scores': [0], 'end': '2024-04-30T10:59:00+00:00'})
        response = self.upload(tests=tests)
        self.assertEqual(response.status_code, 200, response.content)
        log = self.client.get('%s/job/%d/log/' % (self.api, JobModel.objects.get().id)).json()['tests']
        self.assertEqual([(t['tag'], t['score']) for t in log], [('read %d' % n, n) for n in (7, 6, 5, 4, 3, 2, 1)])
        self.assertEqual(self.client.get(self.api + '/job/999999/log/').status_code, 404)

    def test_grafana_links(self):
        for run in ('r1', 'r2', ''):
            # The name of perftrackerlib 0.8.0 for the first job, and the older one for the second
            name = 'Grafana: this chart by data size' if run == 'r1' else 'Grafana chart'
            link = {name: 'http://grafana/d/perf-chart?var-run=%s&var-chart=a%%2Fb' % run} if run else {}
            self.upload(tests=[{'tag': 'read', 'group': 'disk', 'scores': [1], 'links': link}],
                        links={'Grafana': 'http://grafana/d/perf-run?var-run=%s' % run} if run else {})
        jobs = list(JobModel.objects.order_by('id').values_list('id', flat=True))
        self.send('post', '/comparison/', {'title': 'My comparison', 'jobs': jobs[:2]})
        cmp_id = ComparisonModel.objects.get().id

        def links(ids, comparison=''):
            url = '%s/results/?jobs=%s%s' % (self.api, ','.join(map(str, ids)), comparison)
            urls = self.client.get(url).json()['groups'][0]['flavours'][0]['grafana']
            return [dict(parse_qsl(urlsplit(url).query)) for url in urls]

        saved = {'var-chart': 'a/b', 'var-comparison': 'comparison-%d|r1|r2' % cmp_id}
        self.assertEqual(links(jobs[:2], '&comparison=%d' % cmp_id), [dict(saved, **{'var-run': run}) for run in ('r1', 'r2')])
        # The filter of Grafana does not have the jobs that are not saved yet
        plain = [{'var-chart': 'a/b', 'var-run': run} for run in ('r1', 'r2')] + [{}]
        self.assertEqual(links(jobs, '&comparison=%d' % cmp_id), plain)
        self.assertEqual(links(jobs), plain)

    def test_history(self):
        jobs = [self.run_job(score) for score in (10, 20, 30)]
        test = jobs[0].tests.get(tag='write, 8 workers', category='0 events')
        history = self.client.get('%s/history/?tests=%d' % (self.api, test.id)).json()
        self.assertEqual([job['id'] for job in history['jobs']], [job.id for job in jobs])
        self.assertEqual(history['tags']['write, 8 workers']['0 events'], [80, 160, 240])

    def test_history_without_failed_results(self):
        self.upload(tests=[{'tag': 'read', 'group': 'disk', 'scores': [100]}])
        self.upload(tests=[{'tag': 'read', 'group': 'disk', 'scores': [5], 'status': 'FAILED'}])
        test = JobModel.objects.order_by('id')[0].tests.get()
        history = self.client.get('%s/history/?tests=%d' % (self.api, test.id)).json()
        self.assertEqual(history['tags']['read'][''], [100, None])

    def test_jobs_of_other_projects(self):
        job = self.run_job(10)
        other = ProjectModel.objects.create(name='Other project', nav_prio=2)
        api = '/api/v1.0/%d' % other.id
        self.assertEqual([j['id'] for j in self.client.get('%s/results/?jobs=%d' % (api, job.id)).json()['jobs']], [job.id])
        self.assertEqual([j['id'] for j in self.client.get('%s/job/status/?ids=%d' % (api, job.id)).json()['jobs']], [job.id])

    def test_remove_tests_keeps_the_others(self):
        job = self.run_job(10)
        one, two = [{'job': job.id, 'group': 'disk', 'tag': 'write, %d workers' % n} for n in (1, 8)]
        path = '/problem/%d' % self.problem(tests=[one]).json()['id']
        self.send('patch', path, {'add_tests': [two]})
        self.assertEqual(self.send('patch', path, {'title': 'New', 'remove_tests': [one]}).json()['tests'], [two])

    def test_nul_characters(self):
        job = self.run_job(10)
        for data in ({'links': ['http://a/\0']}, {'tests': [{'job': job.id, 'tag': 'a\0'}]}):
            with self.subTest(data=data):
                self.assertEqual(self.problem(**data).status_code, 400)

    def test_bad_ids(self):
        for path in ('/results/?jobs=x', '/history/?tests=x', '/problem/?page=x'):
            with self.subTest(path=path):
                self.assertEqual(self.client.get(self.api + path).status_code, 400)

    def test_problem(self):
        job = self.run_job(10)
        tests = [{'job': job.id, 'group': 'disk', 'tag': 'write, 1 workers'}]
        links = ['https://github.com/org/repo/issues/1']
        problem = self.problem(links=links, tests=tests).json()
        self.assertEqual((problem['kind'], problem['status'], problem['links'], problem['tests']), ('bug', 'open', links, tests))
        path = '/problem/%d' % problem['id']
        more = {'job': job.id, 'group': 'disk', 'tag': 'write, 8 workers'}
        self.assertEqual(len(self.send('patch', path, {'add_tests': [more]}).json()['tests']), 2)
        problem = self.send('patch', path, {'status': 'closed', 'tests': [more]}).json()
        self.assertEqual((problem['status'], problem['title'], problem['tests']), ('closed', 'Slow disk', [more]))

    def test_problem_of_two_projects(self):
        other = ProjectModel.objects.create(name='Other project', nav_prio=2)
        jobs = [self.run_job(10), self.run_job(20)]
        JobModel.objects.filter(id=jobs[1].id).update(project=other)
        tests = [{'job': job.id, 'group': 'disk', 'tag': 'write, 1 workers'} for job in reversed(jobs)]
        problem = self.problem(tests=tests).json()
        self.assertEqual(problem['tests'], tests)
        # Each job shows it, but the list of the other project does not
        for api in (self.api, '/api/v1.0/%d' % other.id):
            found = self.client.get('%s/problem/?jobs=%d' % (api, jobs[1].id)).json()['problems']
            self.assertEqual([p['id'] for p in found], [problem['id']])
        self.assertEqual(self.client.get('/api/v1.0/%d/problem/' % other.id).json()['counts']['all'], 0)
        # The page attaches a test to a problem of any project so
        response = self.client.patch('/api/v1.0/0/problem/%d' % problem['id'], json.dumps({'remove_tests': tests[:1]}),
                                     content_type='application/json')
        self.assertEqual(response.json()['tests'], tests[1:])

    def test_problem_keeps_changes_of_others(self):
        problem = ProblemModel.objects.create(project=self.project, title='Old')
        ProblemModel.objects.get(id=problem.id).pt_update({'title': 'New', 'status': 'closed'})
        problem.pt_update({'links': ['http://a/']})  # it was read before that change
        problem = ProblemModel.objects.get(id=problem.id)
        self.assertEqual((problem.title, problem.status, problem.links), ('New', 'closed', ['http://a/']))

    def test_surrogates(self):
        self.assertEqual(self.problem(links=['http://a/\ud800']).status_code, 400)
        self.assertEqual(self.problem(title='a\ud800').status_code, 400)
        path = '/job/%s/heartbeat' % uuid.uuid1()
        response = self.send('post', path, {'session': str(uuid.uuid4()), 'title': 'My \ud800job', 'current_test': {'tag': 'read\udfff\0'}})
        self.assertEqual(response.status_code, 200, response.content)
        job = JobModel.objects.get(id=response.json()['id'])
        self.assertEqual((job.title, job.current_test['tag']), ('My ?job', 'read?'))

    def test_bad_problem(self):
        for data in ({'title': ' '}, {'title': 1}, {'title': 'x' * 513}, {'kind': 'x'}, {'status': 'x'}, {'links': 'x'},
                     {'links': ['javascript:alert(1)']}, {'links': ['https://a.b/%d' % i for i in range(21)]},
                     {'tests': [{'job': 0, 'tag': 'x'}]}, {'tests': [1]}):
            with self.subTest(data=data):
                self.assertEqual(self.problem(**data).status_code, 400)
        self.assertEqual(self.send('post', '/problem/', {'title': 'x'}, 'text/plain').status_code, 400)
        self.assertEqual(self.problems()['counts']['all'], 0)

    def test_problem_list(self):
        for n in range(5):
            self.problem(title='Problem %d' % n, status='closed' if n % 2 else 'open', kind='rerun' if n == 4 else 'bug',
                         links=['https://jira.example.com/browse/AUD-%d' % n])
        self.assertEqual(self.problems()['counts'], {'open': 3, 'closed': 2, 'all': 5})
        for query, titles in (('status=closed', [3, 1]), ('kind=rerun', [4]), ('search=AUD-2', [2]), ('search=problem+3', [3]),
                              ('per_page=2&page=2', [2, 1]), ('per_page=2&page=99', [0]), ('search=nothing', [])):
            with self.subTest(query=query):
                self.assertEqual([p['title'] for p in self.problems(query)['problems']], ['Problem %d' % n for n in titles])

    def test_comparison_patch(self):
        jobs = [self.run_job(score).id for score in (10, 20, 30)]
        self.send('post', '/comparison/', {'title': 'My comparison', 'jobs': jobs[:2], 'baseline': jobs[0]})
        found = self.client.get('%s/comparison/?job=%d' % (self.api, jobs[0])).json()
        found = found if isinstance(found, list) else found['data']
        self.assertEqual(len(found), 1)
        path = '/comparison/%d' % found[0]['id']
        self.assertEqual(self.client.get(self.api + path).json()['baseline'], jobs[0])
        self.assertEqual(self.send('patch', path, {'baseline': jobs[2]}).status_code, 400)
        self.assertEqual(self.send('patch', path, {'jobs': jobs[1:]}).status_code, 200)
        comparison = self.client.get(self.api + path).json()
        self.assertEqual((comparison['title'], comparison['baseline']), ('My comparison', None))
        self.assertEqual([job['id'] for job in comparison['jobs']], jobs[1:])

    def test_job_search(self):
        self.run_job(10, title='Audit quick')
        self.run_job(10, title='Audit full')
        found = self.client.get(self.api + '/job/?q=audit+full').json()
        found = found if isinstance(found, list) else found['data']
        self.assertEqual(len(found), 1)

    def test_job_patch(self):
        job = self.run_job(10)
        path = '/job/%d' % job.id
        data = {'title': 'New title', 'product_name': 'App', 'product_ver': '2.0', 'suite_ver': '7',
                'links': {'CI': 'https://ci.example.com/1'}}
        self.assertEqual(self.send('patch', path, data).status_code, 200)
        saved = JobModel.objects.get(id=job.id)
        self.assertEqual((saved.title, saved.product_name, saved.product_ver, saved.suite_ver), ('New title', 'App', '2.0', '7'))
        self.assertEqual(json.loads(saved.links), data['links'])
        # The rest is the same
        self.assertEqual((saved.uuid, saved.upload, saved.end, saved.tests_total), (job.uuid, job.upload, job.end, 4))
        for bad in ({}, {'title': ' '}, {'title': 1}, {'title': 'x' * 513}, {'deleted': 'False'}, {'links': []}, {'links': {'a': 1}},
                    {'links': {'a': 'javascript:alert(1)'}}, {'links': {'a': 'https://a.b/' + 'x' * 1024}}, {'product_ver': 'x' * 129}):
            with self.subTest(data=bad):
                self.assertEqual(self.send('patch', path, bad).status_code, 400)
        self.assertEqual(self.send('patch', path, {'title': 'x'}, 'text/plain').status_code, 400)
        self.assertEqual(self.send('patch', '/job/0', {'title': 'x'}).status_code, 404)

    def test_restore(self):
        jobs = [self.run_job(score).id for score in (10, 20)]
        self.send('post', '/comparison/', {'title': 'My comparison', 'jobs': jobs})
        cmp_id = ComparisonModel.objects.get().id
        for path, model, pk in (('/job/%d', JobModel, jobs[0]), ('/comparison/%d', ComparisonModel, cmp_id)):
            with self.subTest(path=path):
                self.client.delete(self.api + path % pk)
                self.send('patch', path % pk, {'title': 'Renamed'})
                self.assertTrue(model.objects.get(id=pk).deleted)
                self.send('patch', path % pk, {'deleted': False})
                self.assertFalse(model.objects.get(id=pk).deleted)

    def test_deleted_is_only_marked(self):
        jobs = [self.run_job(score).id for score in (10, 20)]
        self.send('post', '/comparison/', {'title': 'My comparison', 'jobs': jobs})
        cmp_id = ComparisonModel.objects.get().id

        def listed(path):
            return sorted(row['id'] for row in self.client.get(self.api + path).json()['data'])

        self.assertEqual(self.send('patch', '/job/%d' % jobs[0], {'deleted': True}).status_code, 200)
        self.assertEqual(listed('/job/'), jobs[1:])
        self.assertEqual(TestModel.objects.filter(job=jobs[0]).count(), 4)
        # The comparison still has the job
        results = self.client.get('%s/results/?jobs=%d,%d&comparison=%d' % (self.api, *jobs, cmp_id)).json()
        self.assertEqual([job['id'] for job in results['jobs']], jobs)

        self.assertEqual(self.send('patch', '/comparison/%d' % cmp_id, {'deleted': True}).status_code, 200)
        self.assertEqual(listed('/comparison/'), [])
        self.assertTrue(ComparisonModel.objects.get(id=cmp_id).deleted)

        # New results of a running job do not restore it, a new upload of the whole job does
        job = JobModel.objects.get(id=jobs[0])
        test = {'tag': 'read', 'group': 'disk', 'scores': [1]}
        self.upload(uuid=str(job.uuid), append=True, tests=[test])
        job.refresh_from_db()
        self.assertEqual((job.deleted, job.tests_total), (True, 5))
        self.upload(uuid=str(job.uuid), tests=[test])
        job.refresh_from_db()
        self.assertFalse(job.deleted)

    def test_comparison_order(self):
        jobs = [self.run_job(score).id for score in (10, 20, 30)]
        self.send('post', '/comparison/', {'title': 'My comparison', 'jobs': jobs})
        path = '/comparison/%d' % ComparisonModel.objects.get().id
        self.assertEqual(self.send('patch', path, {'jobs': jobs[::-1]}).status_code, 200)
        self.assertEqual([job['id'] for job in self.client.get(self.api + path).json()['jobs']], jobs[::-1])

    def test_job_selector(self):
        jobs = [self.run_job(10, title='Job %d' % n) for n in range(3)]
        JobModel.objects.filter(id=jobs[1].id).update(suite_name='other')
        self.upload(job_title='Empty', tests=[])
        for query, titles in (('with_tests=1', ['Job 0', 'Job 1', 'Job 2']), ('suite=other', ['Job 1']),
                              ('ids=%d,%d' % (jobs[0].id, jobs[2].id), ['Job 0', 'Job 2']), ('host=1', [])):
            with self.subTest(query=query):
                self.assertEqual(sorted(job['title'] for job in self.client.get(self.api + '/job/?' + query).json()['data']), titles)

    def test_host(self):
        node = HwFarmNodeModel.objects.create(name='s1', hostname='s1.example.com', ssh_passwd='secret', hw_uuid=uuid.uuid4())
        node.projects.add(self.project)
        self.upload(env_nodes=[{'name': 'vm', 'uuid': str(uuid.uuid4()), 'hw_uuid': str(node.hw_uuid)}])
        self.assertEqual(len(self.client.get('%s/job/?host=%d' % (self.api, node.id)).json()['data']), 1)
        self.assertNotContains(self.client.get('%s/hw_farm/%d' % (self.api, node.id)), 'secret')
        for path in ('/hw_farm/', '/hw_farm/%d' % node.id):
            page = self.client.get(self.url + path + '?skin=new')
            self.assertTemplateUsed(page, 'new_skin.html')

    def test_locks_timeline(self):
        other = ProjectModel.objects.create(name='Other project', nav_prio=2)
        nodes = [HwFarmNodeModel.objects.create(name=name, hostname=name) for name in ('s1', 's2')]
        nodes[0].projects.add(self.project)
        nodes[1].projects.add(other)
        now = timezone.now()
        self.send('post', '/hw_lock/', {'title': 'Mine', 'planned_dur_hrs': 5, 'hw_nodes': [n.id for n in nodes],
                                        'lock_type': {'name': 'x'}})
        old = HwFarmNodeLockModel.objects.create(title='Old', begin=now - timedelta(days=30), end=now - timedelta(days=29))
        old.hw_nodes.add(nodes[0])
        late = HwFarmNodeLockModel.objects.create(title='Late', begin=now - timedelta(days=3), planned_dur_hrs=1)
        late.hw_nodes.add(nodes[0])
        timeline = self.client.get(self.api + '/hw_lock/timeline/').json()
        self.assertEqual([host['name'] for host in timeline['hosts']], ['s1'])
        self.assertEqual([(lock['title'], lock['overdue'], lock['hosts'], lock['other_hosts']) for lock in timeline['locks']],
                         [('Late', True, [nodes[0].id], []), ('Mine', False, [nodes[0].id], [nodes[1].id])])

    def sheet(self, path, name):
        """The rows of a sheet, as {column letter: value}"""
        page = self.client.get(self.url + path)
        self.assertEqual(page.status_code, 200)
        self.assertIn('.xlsx', page['Content-Disposition'])
        book = zipfile.ZipFile(io.BytesIO(page.content))
        texts = [''.join(re.findall(r'<t[^>]*>([^<]*)</t>', text)) for text in
                 re.findall(r'<si>(.*?)</si>', book.read('xl/sharedStrings.xml').decode(), re.DOTALL)]
        number = re.findall(r'<sheet name="([^"]*)"', book.read('xl/workbook.xml').decode()).index(name) + 1
        rows = []
        for row in re.findall(r'<row [^>]*>(.*?)</row>', book.read('xl/worksheets/sheet%d.xml' % number).decode(), re.DOTALL):
            cells = re.findall(r'<c r="([A-Z]+)\d+"([^>]*)>(?:<f>[^<]*</f>)?<v>([^<]*)</v></c>', row)
            rows.append({col: texts[int(value)] if 't="s"' in attrs else value for col, attrs, value in cells})
        return rows

    def test_job_excel(self):
        base, job = self.run_job(10), self.run_job(20, title='=1+1', errors=2)
        rows = self.sheet('/job/%d?as_xlsx=1' % job.id, 'Tests')
        self.assertEqual(len(rows), 5)
        self.assertEqual((rows[1]['B'], rows[1]['C'], rows[1]['D'], float(rows[1]['E']), rows[1]['L']),
                         ('disk', 'write, 1 workers', '0 events', 20, '2'))
        self.assertIn({'A': 'Title', 'B': '=1+1'}, self.sheet('/job/%d?as_xlsx=1' % job.id, 'Job'))
        rows = self.sheet('/job/%d?as_xlsx=1&baseline=%d' % (job.id, base.id), 'Results')
        self.assertEqual([float(rows[1][col]) for col in 'GHI'], [10, 20, 1])

    def test_comparison_excel(self):
        jobs = [self.run_job(score) for score in (10, 20, 5)]
        self.send('post', '/comparison/', {'title': 'My comparison', 'jobs': [job.id for job in jobs[:2]]})
        path = '/comparison/%d?as_xlsx=1' % ComparisonModel.objects.get().id
        rows = self.sheet(path, 'Results')
        self.assertEqual((float(rows[1]['G']), float(rows[1]['H']), rows[1]['I']), (10, 20, 'B'))
        # What the user sees, not saved yet
        rows = self.sheet('%s&jobs=%d,%d&baseline=%d' % (path, jobs[0].id, jobs[2].id, jobs[0].id), 'Results')
        self.assertEqual([float(rows[1][col]) for col in 'GHI'], [10, 5, -.5])
        self.assertEqual(len(self.sheet(path, 'Jobs')), 3)
        self.assertEqual(self.client.get('%s%s&jobs=x' % (self.url, path)).status_code, 400)

    def test_regression_excel(self):
        self.run_job(10)
        self.upload(regression_tag='main')
        regression = RegressionModel.objects.latest('id')
        self.assertEqual(len(self.sheet('/regression/%d?as_xlsx=1' % regression.id, 'Results')), 2)

    def test_project_after_default(self):
        """The default project has an explicit id, the next project must not get the same one"""
        ProjectModel.objects.all().delete()
        with connection.cursor() as cursor:
            cursor.execute("SELECT setval(pg_get_serial_sequence('perftracker_projectmodel', 'id'), 1, false)")
        ProjectModel.pt_initialize()
        self.assertEqual(ProjectModel.objects.get().id, 1)
        self.assertEqual(ProjectModel.objects.create(name='Second', nav_prio=2).id, 2)

    def test_projects(self):
        """The selector of projects is the same in both skins"""
        ProjectModel.objects.create(name='Second', nav_prio=2)
        ProjectModel.objects.create(name='Hidden', nav_prio=3, nav_visible=False)
        for skin in ('classic', 'new'):
            for page in ('home', 'job', 'comparison', 'regression', 'hw_farm'):
                with self.subTest(skin=skin, page=page):
                    html = self.client.get('%s/%s/?skin=%s' % (self.url, page, skin)).content.decode()
                    links = [(link.rstrip('/'), name) for link, name in re.findall(r'<a href="(/\d+/%s/?)">([^<]*)</a>' % page, html)]
                    for project in ProjectModel.objects.filter(nav_visible=True):
                        self.assertIn(('/%d/%s' % (project.id, page), project.name), links)
                    self.assertIn(('/0/' + page, 'All projects'), links)
                    self.assertNotIn('Hidden', [name for _, name in links])


class ServerLogTest(PTTestCase):
    LOG = '\n'.join((
        '2024-04-30T09:59:59.9Z ERROR before the job',
        '2024-04-30T10:00:10Z ERROR first test',
        '\x1b[31m2024-04-30 12:00:11,500+02:00 [error]\x1b[0m first test, another time zone',
        '2024-04-30 10:00:12 FATAL no time zone, it is UTC',
        '2024-04-30T10:00:13Z WARN not an error, though it has the word ERROR',
        '2024-04-30T10:30:00Z ERROR between the tests',
        '2024-13-45T10:30:00Z ERROR wrong time',
        'ERROR no time',
    ))

    def setUp(self):
        super().setUp()
        cache.clear()
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        settings = override_settings(ARTIFACTS_STORAGE_DIR=folder.name)
        settings.enable()
        self.addCleanup(settings.disable)
        self.upload(tests=[
            {'tag': tag, 'group': 'disk', 'scores': [1], 'begin': '2024-04-30T10:%02d:00+00:00' % minute,
             'end': '2024-04-30T10:%02d:59+00:00' % minute} for tag, minute in (('first', 0), ('second', 5))])
        self.job = JobModel.objects.latest('id')

    def attach(self, text, filename='server.log', compression=True):
        data = text.encode()
        artifact = ArtifactMetaModel(uuid=uuid.uuid1(), filename=filename, mime='text/plain', compression=compression,
                                     expires_dt=timezone.now())
        self.assertIsNone(artifact._pt_save_file(bz2.compress(data) if compression else data))
        artifact.save()
        ArtifactLinkModel.objects.create(artifact=artifact, linked_uuid=self.job.uuid)
        return artifact

    def test_usage_has_the_errors_by_time(self):
        """The chart of the API on the page of a job marks the moments with errors in the server log"""
        usage = lambda: self.client.get('%s/job/%d/usage/' % (self.api, self.job.id)).json()  # noqa: E731
        self.assertEqual(usage()['api'], {})
        self.attach('2024-04-30T10:00:01Z ERROR a\n2024-04-30T10:00:02Z ERROR b\n2024-04-30T10:00:02Z INFO c\n'
                    '2024-04-30T10:05:30Z ERROR d\n2024-04-30T12:00:00Z ERROR after the job\n')
        found = usage()
        log, at = found['api']['log'], lambda sec: (1714471200 + sec - found['begin']) // found['step']
        self.assertEqual((sum(log), log[at(1)], log[at(330)]), (3, 2, 1))

    def counts(self):
        """The errors of the job in the list, in the status, and of its two tests"""
        row, = self.client.get(self.api + '/job/?with_logs=1&start=0&length=10').json()['data']
        status, = self.client.get('%s/job/status/?ids=%d' % (self.api, self.job.id)).json()['jobs']
        groups = self.client.get('%s/results/?jobs=%d' % (self.api, self.job.id)).json()['groups']
        job = self.client.get('%s/job/%d' % (self.api, self.job.id)).json()
        self.assertEqual(job['log_errors'], row['log_errors'])
        return [row['log_errors'], status['log_errors']] + [g['flavours'][0]['cells'][0][0][5] for g in groups]

    def test_no_log(self):
        self.assertEqual(self.counts(), [None] * 4)
        self.assertNotIn('log_errors', self.client.get(self.api + '/job/?start=0&length=10').json()['data'][0])

    def test_count(self):
        for compression in (True, False):
            with self.subTest(compression=compression):
                artifact = self.attach(self.LOG, compression=compression)
                self.assertEqual(self.counts(), [4, 4, 3, 0])
                artifact.delete()

    def test_two_logs(self):
        self.attach(self.LOG)
        self.attach('2024-04-30T10:05:01Z ERROR second test', 'other.log')
        self.assertEqual(self.counts(), [5, 5, 3, 1])

    def test_log_of_tests(self):
        """The view 'Test log' of the page of a job. tests/ui/page.js has the same fields"""
        def log():
            return self.client.get('%s/job/%d/log/' % (self.api, self.job.id)).json()['tests']

        self.assertEqual([t['log_errors'] for t in log()], [None, None])
        self.attach(self.LOG)
        self.assertEqual([(t['tag'], t['log_errors']) for t in log()], [('second', 0), ('first', 3)])

        self.upload(tests=[{'tag': 'broken', 'group': 'disk', 'category': '1 thread', 'metrics': 'MB/s', 'scores': [0], 'errors': 2,
                            'status': 'FAILED', 'begin': '2024-04-30T10:00:00+00:00', 'end': '2024-04-30T10:00:30+00:00'}])
        self.job = JobModel.objects.latest('id')
        test, = log()
        self.assertEqual(test.pop('id'), TestModel.objects.get(job=self.job).id)
        self.assertEqual(test, {
            'tag': 'broken', 'group': 'disk', 'category': '1 thread', 'metrics': 'MB/s', 'score': None, 'status': 'FAILED', 'errors': 2,
            'log_errors': None, 'begin': '2024-04-30T10:00:00Z', 'end': '2024-04-30T10:00:30Z'})

    def test_broken_file(self):
        artifact = self.attach('not bz2', compression=False)
        ArtifactMetaModel.objects.filter(id=artifact.id).update(compression=True)
        self.assertEqual(self.counts(), [None] * 4)

    def test_disabled_storage(self):
        self.attach(self.LOG)
        with override_settings(ARTIFACTS_STORAGE_DIR=None):
            self.assertEqual(self.counts(), [None] * 4)

    def send_log(self, artifact_uuid, text, filename='server.log'):
        data = {'filename': filename, 'linked_uuids': json.dumps([str(self.job.uuid)]),
                'file': SimpleUploadedFile(filename, text.encode())}
        response = self.client.post('%s/artifact/%s' % (self.api, artifact_uuid), data)
        self.assertEqual(response.status_code, 200, response.content)

    def test_log_is_read_once(self):
        artifact_uuid = uuid.uuid1()
        self.send_log(artifact_uuid, self.LOG)
        self.assertEqual(ArtifactLogErrorsModel.objects.count(), 1)  # before anybody opens a page
        with patch.object(ArtifactMetaModel, 'pt_open', side_effect=AssertionError('the log is read again')):
            self.assertEqual(self.counts(), [4, 4, 3, 0])
        self.send_log(artifact_uuid, '2024-04-30T10:05:01Z ERROR second test')
        self.assertEqual(self.counts(), [1, 1, 0, 1])
        self.send_log(uuid.uuid1(), 'ERROR', 'image.png')
        self.assertEqual(ArtifactLogErrorsModel.objects.count(), 1)


class SecurityTest(PTTestCase):
    SCRIPT = '</script><script>alert(1)</script>'

    def test_filter_does_not_tell_the_passwords(self):
        host = HwFarmNodeModel.objects.create(name='s1', hostname='s1', ssh_passwd='secret')
        host.projects.add(self.project)

        def hosts(column, value):
            return self.client.get(self.api + '/hw_farm/', {'filter[0][column]': column, 'filter[0][value]': value})

        for column in ('ssh_passwd', 'ssh_passwd__startswith', 'ipmi_passwd', 'locked_by__owner', 'nothing'):
            with self.subTest(column=column):
                self.assertEqual(hosts(column, 's').status_code, 400)
        self.assertEqual(len(hosts('locked_by', '').json()['data']), 1)  # the dialog that locks the hosts

    def test_texts_of_a_job_are_not_scripts(self):
        for day in (1, 2):
            self.upload(regression_tag='r', product_ver=self.SCRIPT, job_title=self.SCRIPT, end='2024-05-0%dT10:00:00+00:00' % day,
                        tests=[{'tag': self.SCRIPT, 'group': self.SCRIPT, 'metrics': self.SCRIPT, 'scores': [1]}])
        job, regression = JobModel.objects.latest('id'), RegressionModel.objects.get()
        for page in ('regression/%d' % regression.id, 'job/%d' % job.id, 'regression/', 'job/'):
            with self.subTest(page=page):
                self.assertNotContains(self.client.get('%s/%s' % (self.url, page)), self.SCRIPT)

    def test_messages_are_not_scripts(self):
        job = SimpleUploadedFile('job.json', json.dumps({'uuid': self.SCRIPT}).encode())
        page = self.client.post(self.url + '/job/', {'job_file': job, 'job_title': ''}, follow=True)
        self.assertContains(page, 'is not valid')
        self.assertNotContains(page, self.SCRIPT)

    def test_lock_timeline(self):
        host = HwFarmNodeModel.objects.create(name=self.SCRIPT, hostname='s1', purpose=self.SCRIPT)
        host.projects.add(self.project)
        HwFarmNodeLockModel.objects.create(title=self.SCRIPT).hw_nodes.add(host)
        page = self.client.get(self.url + '/hw_farm/')
        self.assertContains(page, 'pt_timeline_task_')
        self.assertNotContains(page, self.SCRIPT)


class ArtifactTest(PTTestCase):
    def setUp(self):
        super().setUp()
        self.login()
        storage = tempfile.TemporaryDirectory()
        self.addCleanup(storage.cleanup)
        settings = override_settings(ARTIFACTS_STORAGE_DIR=storage.name)
        settings.enable()
        self.addCleanup(settings.disable)
        self.uuid = str(uuid.uuid1())

    def send(self, name, data=b'text', **kwargs):
        return self.client.post('%s/artifact/%s' % (self.api, self.uuid),
                                dict(filename=name, file=SimpleUploadedFile(name, data), **kwargs))

    def get(self):
        return self.client.get('%s/artifact_content/%s' % (self.url, self.uuid))

    def content(self):
        return b''.join(self.get().streaming_content)

    def test_unpack(self):
        data = b'0' * 3000000
        packed = bz2.compress(data)
        self.send('a.log', packed, compression='True')
        self.assertEqual(self.content(), data)
        self.assertGreater(len(list(self.get().streaming_content)), 5)  # it is not in the memory as a whole
        with override_settings(ARTIFACTS_MAX_UNPACKED_SIZE=1000000), self.assertRaises(OSError):
            self.content()
        self.send('a.log', b'not packed', compression='True')
        self.assertEqual(self.get().status_code, 500)
        self.send('a.log', packed, compression='False')
        self.assertEqual((self.get()['Content-Length'], self.content()), (str(len(packed)), packed))

    def test_list(self):
        self.send('free.txt')
        self.upload()
        for name, linked in (('job.txt', JobModel.objects.get().uuid), ('test.txt', TestModel.objects.get().uuid)):
            self.uuid = str(uuid.uuid1())
            self.send(name, linked_uuids=json.dumps([str(linked)]))
        other = ProjectModel.objects.create(name='Other project', nav_prio=2)
        for project_id, names in ((self.project.id, ['test.txt', 'job.txt']), (other.id, []), (0, ['test.txt', 'job.txt', 'free.txt'])):
            response = self.client.get('/api/v1.0/%d/artifact/' % project_id)
            self.assertEqual([a['filename'] for a in response.json()], names)
        self.assertEqual(self.client.get(self.api + '/artifact/?start=-1').status_code, 400)
        self.assertEqual(self.client.delete(self.api + '/artifact/').status_code, 405)
        self.assertEqual(self.client.patch('%s/artifact/%s' % (self.api, self.uuid), 'x', content_type='application/json').status_code, 400)

    def test_page_is_in_a_sandbox(self):
        self.assertEqual(self.send('report.html', b'<script></script>', inline='true').status_code, 200)
        page = self.get()
        self.assertEqual((page['Content-Type'], page['Content-Disposition']), ('text/html', 'inline'))
        self.assertTrue(page['Content-Security-Policy'].startswith('sandbox'))
        self.assertNotIn('allow-same-origin', page['Content-Security-Policy'])
        self.assertEqual(page['X-Content-Type-Options'], 'nosniff')

    def test_names(self):
        for name in ('my report.xlsx', 'report.docx'):  # long types
            with self.subTest(name=name):
                self.uuid = str(uuid.uuid1())
                self.assertEqual(self.send(name).status_code, 200)
                self.assertEqual(self.get()['Content-Disposition'], 'attachment; filename="%s"' % name)

    def test_retry_after_an_error(self):
        self.assertEqual(self.send('a.txt', description='x' * 257).status_code, 400)
        self.assertEqual(self.send('a.txt', linked_uuids='["bad"]').status_code, 400)
        self.assertEqual(ArtifactMetaModel.objects.count(), 0)
        self.assertEqual(self.send('a.txt').status_code, 200)
        self.assertEqual(self.content(), b'text')

    def test_replace_and_restore(self):
        self.send('a.txt')
        self.send('a.txt', b'new text')
        self.assertEqual(self.content(), b'new text')
        self.client.delete('%s/artifact/%s' % (self.api, self.uuid))
        self.assertEqual(self.get().status_code, 410)
        self.assertEqual(self.send('a.txt', b'again').status_code, 200)
        self.assertEqual(self.content(), b'again')
        artifact = ArtifactMetaModel.objects.get()
        self.assertEqual((artifact.size, artifact.deleted, artifact.deleted_dt), (5, False, None))

    def test_logs_of_a_test(self):
        self.upload()
        test = TestModel.objects.get()
        linked = json.dumps([str(test.uuid)])
        for name, kind in (('k6.log', 'client_log'), ('server.log', 'server_log'), ('report.txt', '')):
            self.uuid = str(uuid.uuid1())
            self.assertEqual(self.send(name, kind=kind, linked_uuids=linked).status_code, 200)
        details = self.client.get('%s/job/%d/group/0/test/%d' % (self.api, test.job_id, test.id)).json()
        self.assertEqual([(a['kind'], a['filename']) for a in details['logs']],
                         [('server_log', 'server.log'), ('client_log', 'k6.log')])
        log = ArtifactMetaModel.objects.get(filename='k6.log')
        self.assertEqual((log.ttl_days, ArtifactMetaModel.objects.get(filename='report.txt').ttl_days), (90, 180))
        self.assertEqual((log.expires_dt - log.uploaded_dt).days, 90)
        self.assertFalse(ArtifactLogErrorsModel.objects.exclude(artifact__kind='').exists())  # only the log of a job is counted
        self.assertEqual(self.send('k6.log', kind='other').status_code, 400)
        self.assertEqual(self.send('k6.log', kind='client_log', ttl_days=7).status_code, 200)
        self.assertEqual(ArtifactMetaModel.objects.get(uuid=self.uuid).ttl_days, 7)
        with override_settings(ARTIFACTS_LOG_TTL_DAYS=30):
            self.uuid = str(uuid.uuid1())
            self.send('k6.log', kind='client_log')
            self.assertEqual(ArtifactMetaModel.objects.get(uuid=self.uuid).ttl_days, 30)

    def test_expired_logs_are_deleted(self):
        uuids = {}
        for name, kind in (('old.log', 'server_log'), ('new.log', 'client_log'), ('old.txt', '')):
            self.uuid = uuids[name] = str(uuid.uuid1())
            self.send(name, kind=kind)
        long_ago = timezone.now() - timedelta(days=1)
        ArtifactMetaModel.objects.filter(filename__startswith='old').update(expires_dt=long_ago)
        with patch('perftracker.models.artifact._gc_next', 0):
            self.uuid = str(uuid.uuid1())
            self.send('next.log', kind='server_log')  # a new log starts the cleanup
            self.assertEqual({a.filename for a in ArtifactMetaModel.objects.filter(deleted=True)}, {'old.log'})
            ArtifactMetaModel.objects.filter(filename='new.log').update(expires_dt=long_ago)
            self.send('next.log', kind='server_log')  # but not more often than once an hour
            self.assertEqual(ArtifactMetaModel.objects.filter(deleted=True).count(), 1)
        self.uuid = uuids['old.log']
        self.assertEqual(self.get().status_code, 410)
        out = io.StringIO()
        call_command('pt_artifacts_gc', stdout=out)
        self.assertEqual(out.getvalue(), 'deleted 1 expired artifacts\n')
        self.assertFalse(ArtifactMetaModel.objects.get(filename='old.txt').deleted)
        call_command('pt_artifacts_gc', '--all', stdout=out)
        self.assertTrue(ArtifactMetaModel.objects.get(filename='old.txt').deleted)


class KeepDataTest(PTTestCase):
    def setUp(self):
        super().setUp()
        self.login()

    def job(self, **kwargs):
        response = self.upload(**kwargs)
        self.assertEqual(response.status_code, 200, response.content)
        return JobModel.objects.latest('id')

    def edit(self, job, **kwargs):
        """What the edit dialog of the classic skin does"""
        url = '%s/job/%d' % (self.api, job.id)
        data = self.client.get(url).json()
        data.update({'is_edited': True, 'append': True, 'project_name': data['project']['name']}, **kwargs)
        response = self.client.put(url, json.dumps(data), content_type='application/json')
        job.refresh_from_db()
        return response

    def test_deleted_lock_keeps_the_host(self):
        host = HwFarmNodeModel.objects.create(name='s1', hostname='s1')
        lock = HwFarmNodeLockModel.objects.create(title='Mine')
        lock.hw_nodes.add(host)
        lock.save()
        lock.delete()
        host.refresh_from_db()
        self.assertIsNone(host.locked_by)

    def test_deleted_job_keeps_the_regression(self):
        jobs = [self.job(regression_tag='r', end='2024-05-0%dT10:00:00+00:00' % day) for day in (1, 2, 3)]
        jobs[0].delete()
        regression = RegressionModel.objects.get()
        self.assertEqual((regression.first_job, regression.last_job, regression.jobs), (jobs[1], jobs[2], 2))
        jobs[2].delete()
        jobs[1].delete()
        regression.refresh_from_db()
        self.assertEqual((regression.first_job, regression.last_job, regression.jobs), (None, None, 0))

    def test_deleted_project(self):
        self.job(regression_tag='r')
        self.project.delete()
        self.assertEqual((JobModel.objects.count(), RegressionModel.objects.count()), (0, 0))

    def test_failed_upload_changes_nothing(self):
        tests = [{'uuid': str(uuid.uuid1()), 'tag': tag, 'group': 'disk', 'scores': [1]} for tag in ('a', 'b')]
        job = self.job(tests=tests)
        bad_node = {'uuid': str(uuid.uuid1()), 'name': 'n', 'node_type': 'Host', 'cpus': 'many'}
        response = self.upload(uuid=str(job.uuid), job_title='New', tests=tests[:1], env_nodes=[bad_node])
        self.assertEqual(response.status_code, 400)
        job.refresh_from_db()
        self.assertEqual((job.title, job.tests_total, job.tests.count()), ('My job', 2, 2))
        self.assertEqual(self.edit(job, title='New', env_nodes=[bad_node]).status_code, 400)
        self.assertEqual((job.title, job.tests_total), ('My job', 2))

    def test_edit_keeps_the_regression_and_the_author(self):
        job = self.job(regression_tag='r', author='me')
        self.assertEqual(self.edit(job, title='New').status_code, 200)
        self.assertEqual((job.title, job.regression_linked.tag, job.author, job.tests_total), ('New', 'r', 'me', 1))
        self.client.patch('%s/job/%d' % (self.api, job.id), json.dumps({'job_id': job.id, 'link': False}),
                          content_type='application/json')
        self.edit(job, title='Newer')
        self.assertIsNone(job.regression_linked)

    def test_another_regression(self):
        job = self.job(regression_tag='old')
        self.upload(uuid=str(job.uuid), regression_tag='new')
        self.assertEqual(dict(RegressionModel.objects.values_list('tag', 'jobs')), {'old': 0, 'new': 1})

    def test_tests_of_another_job(self):
        tests = [{'uuid': str(uuid.uuid1()), 'tag': 'a', 'group': 'disk', 'scores': [1]}]
        job = self.job(tests=tests)
        response = self.upload(tests=tests)
        self.assertContains(response, 'belongs to another job', status_code=400)
        self.assertEqual((JobModel.objects.count(), job.tests.count()), (1, 1))
        for append in (False, True):  # its own tests are updated
            self.upload(uuid=str(job.uuid), tests=[dict(tests[0], scores=[5])], append=append)
            self.assertEqual([t.avg_score for t in job.tests.all()], [5])

    def test_long_texts(self):
        job = self.job(tests=[{'tag': 'a', 'scores': [1.5] * 5000, 'description': 'd' * 5000, 'cmdline': 'c' * 5000}])
        test = job.tests.get()
        self.assertEqual((test.samples, len(test.description), len(test.cmdline)), (5000, 5000, 5000))

    @skipUnless(connection.vendor == 'postgresql', 'SQLite does not check the length')
    def test_too_long_title(self):
        self.assertEqual(self.upload(job_title='x' * 600).status_code, 400)


class ComparisonTest(PTTestCase):
    def setUp(self):
        super().setUp()
        self.login()
        for _ in range(2):
            self.upload(tests=[{'tag': 'Reads', 'group': 'disk', 'category': str(n), 'scores': [n]} for n in (1, 2, 4, 8)])
        self.jobs = list(JobModel.objects.order_by('id').values_list('id', flat=True))

    def compare(self, project_id=None, **kwargs):
        return self.client.post('/api/v1.0/%d/comparison/' % (self.project.id if project_id is None else project_id),
                                json.dumps({'title': 'c', 'jobs': self.jobs, **kwargs}), content_type='application/json')

    def test_chart_types(self):
        for name, chart, axis in (('Auto', PTCmpChartType.XYLINE, 'value'), ('No charts', PTCmpChartType.NOCHART, 'category'),
                                  ('XY-line', PTCmpChartType.XYLINE, 'value'), ('XY-line + trend', PTCmpChartType.XYLINE, 'value'),
                                  ('Bar charts', PTCmpChartType.BAR, 'category'), ('Bar + trend', PTCmpChartType.BAR, 'category')):
            with self.subTest(name=name):
                cmp_id = self.compare(charts_type=name).json()['id']
                view = PTComparisonServSideView(ComparisonModel.objects.get(id=cmp_id))
                section, = [s for g in view.groups.values() for s in g.sections.values()]
                self.assertEqual((section.chart_type, section.x_axis_type), (chart, axis))
                self.assertEqual(self.client.get('%s/comparison/%d' % (self.url, cmp_id)).status_code, 200)

    def test_all_projects(self):
        response = self.compare(project_id=0)
        self.assertEqual(response.status_code, 200)
        self.assertEqual(ComparisonModel.objects.get().project, self.project)
        self.assertEqual(self.compare(project_id=0, jobs=[]).status_code, 400)

    def test_bad_requests(self):
        for jobs in ([10 ** 6], ['x'], [None]):
            with self.subTest(jobs=jobs):
                self.assertEqual(self.compare(jobs=jobs).status_code, 400)
        response = self.client.post(self.api + '/comparison/', 'not json', content_type='application/json')
        self.assertEqual(response.status_code, 400)

    def test_jobs_are_gone(self):
        path = '%s/comparison/%d' % (self.api, self.compare(baseline=self.jobs[0]).json()['id'])

        def edit(**data):
            return self.client.patch(path, json.dumps(data), content_type='application/json').status_code

        JobModel.objects.all().delete()
        self.assertEqual((edit(jobs=[]), edit(title='New'), edit(deleted=True)), (400, 200, 200))
        comparison = ComparisonModel.objects.get()
        self.assertEqual((comparison.title, comparison.deleted), ('New', True))
        self.assertEqual((edit(deleted=False), ComparisonModel.objects.get().deleted), (200, False))

    def test_labels_of_two_comparisons(self):
        urls = []
        for jobs in (self.jobs, self.jobs[::-1]):
            urls.append('%s/comparison/%d/group/0/section/7/properties' % (self.api, self.compare(jobs=jobs).json()['id']))

        def label(url, is_ok):
            data = {'7': {'serie': [[1, 2]], 'less_better': 0, 'chart_is_ok': is_ok}}
            self.assertEqual(self.client.put(url, json.dumps(data), content_type='application/json').status_code, 200)

        label(urls[0], 'True')
        label(urls[1], 'False')
        self.assertEqual([self.client.get(url).json()['7']['chart_is_ok'] for url in urls], [1, 0])
        label(urls[0], 'False')
        self.assertEqual(TrainDataModel.objects.count(), 2)


class TestGroupTest(TransactionTestCase):
    @skipUnless(connection.vendor == 'postgresql', 'SQLite has one writer at a time')
    def test_uploads_with_the_same_new_groups(self):
        project = ProjectModel.objects.create(name='Test project', nav_prio=1)
        barrier, answers = threading.Barrier(4), []

        clients = [Client() for _ in range(4)]
        for client in clients:
            client.get('/')  # loads the middleware, it can't be done in parallel

        def upload(client, groups):
            job = {'uuid': str(uuid.uuid1()), 'project_name': project.name, 'title': 'job',
                   'begin': '2024-04-30T10:00:00+00:00', 'end': '2024-04-30T11:00:00+00:00',
                   'tests': [{'tag': 't', 'group': g, 'scores': [1]} for g in groups]}
            try:
                barrier.wait(10)
                response = client.post('/api/v1.0/%d/job/' % project.id, json.dumps(job), content_type='application/json')
                answers.append(response.content.decode() if response.status_code != 200 else 'OK')
            finally:
                connection.close()

        groups = ['g%d' % n for n in range(20)]
        threads = [threading.Thread(target=upload, args=(client, groups[::1 - 2 * (n % 2)]))
                   for n, client in enumerate(clients)]
        for t in threads:
            t.start()
        for t in threads:
            t.join()
        self.assertEqual(answers, ['OK'] * 4)
        self.assertEqual(TestGroupModel.objects.filter(tag__in=groups).count(), 20)

    def test_migration_merges_the_duplicates(self):
        executor = MigrationExecutor(connection)
        self.addCleanup(lambda: MigrationExecutor(connection).migrate(MigrationExecutor(connection).loader.graph.leaf_nodes()))
        executor.migrate([('perftracker', '0062_job_current_test')])
        old = executor.loader.project_state([('perftracker', '0062_job_current_test')]).apps.get_model('perftracker', 'TestGroupModel')
        for tag, title in (('a', 'a'), ('a', 'Edited'), ('a', 'a'), ('b', 'b')):
            old.objects.create(tag=tag, title=title)
        executor = MigrationExecutor(connection)
        executor.migrate(executor.loader.graph.leaf_nodes())
        self.assertEqual(sorted(TestGroupModel.objects.values_list('tag', 'title')), [('a', 'Edited'), ('b', 'b')])


class LoginTest(PTTestCase):
    SECRET = 'MySecretPassword'

    def sign_in(self, password, **kwargs):
        data = {'action': 'login', 'encoded_email': base64.b64encode(b'admin').decode(),
                'encoded_password': base64.b64encode(password.encode()).decode(), **kwargs}
        return self.client.post('/api/v1.0/auth', json.dumps(data), content_type='application/json')

    def test_wrong_password(self):
        User.objects.create_superuser('admin', 'admin@example.com', 'x')
        with self.assertLogs('django.request', 'DEBUG') as logs:
            self.assertEqual(self.sign_in(self.SECRET).status_code, 401)
            page = self.client.post('/admin/login/', {'username': 'admin', 'password': self.SECRET})
            self.assertEqual(page.status_code, 200)
            self.client.cookies['sessionid'] = 'MySession'
            self.assertEqual(self.client.get('/api/v1.0/1/job/status/?ids=x').status_code, 400)
        text = '\n'.join(logs.output)
        self.assertIn('401', text)
        for secret in (self.SECRET, base64.b64encode(self.SECRET.encode()).decode(), 'MySession'):
            self.assertNotIn(secret, text)
        self.assertEqual(self.sign_in('x').json(), {'is_authenticated': True, 'username': 'admin'})

    def test_bad_requests(self):
        for body in ('{}', '[]', '1', '{"action": "login"}', b'\xff'):
            with self.subTest(body=body):
                self.assertEqual(self.client.post('/api/v1.0/auth', body, content_type='application/json').status_code, 400)
        self.assertEqual(self.sign_in('x', encoded_password='a').status_code, 400)

    def test_edits_need_a_login(self):
        self.upload()
        job = JobModel.objects.get()
        comparison = ComparisonModel.objects.create(project=self.project, title='x')
        problem = ProblemModel.objects.create(project=self.project, title='x')
        paths = [('/job/%d' % job.id, ('patch', 'put', 'delete')), ('/comparison/%d' % comparison.id, ('patch', 'put', 'delete')),
                 ('/problem/%d' % problem.id, ('patch',)), ('/artifact/%s' % uuid.uuid1(), ('patch', 'delete')),
                 ('/comparison/%d/group/0/section/0/properties' % comparison.id, ('put',))]
        for path, methods in paths:
            for method in methods:
                with self.subTest(path=path, method=method):
                    response = getattr(self.client, method)(self.api + path, '{"deleted": true}', content_type='application/json')
                    self.assertEqual(response.status_code, 401)
                    self.assertIn('Sign in', response.json()['message'])
        self.assertFalse(JobModel.objects.get().deleted or ComparisonModel.objects.get().deleted)
        self.assertEqual(self.upload(uuid=str(job.uuid)).status_code, 200)  # a client has no login

        self.login()
        self.assertEqual(self.client.delete('%s/job/%d' % (self.api, job.id)).status_code, 200)
        self.assertTrue(JobModel.objects.get().deleted)


class BadRequestTest(PTTestCase):
    def test_uploads(self):
        def a_test(**kwargs):
            return {'tests': [{'tag': 'a', 'group': 'g', 'scores': [1], **kwargs}]}

        url = self.api + '/job/'
        for body in ('[]', '1', '{"uuid": 5}', '{"uuid": "%s"}' % uuid.uuid1()):
            with self.subTest(body=body):
                self.assertEqual(self.client.post(url, body, content_type='application/json').status_code, 400)
        self.assertEqual(self.client.post(url, b'\xff\xfe', content_type='application/json').status_code, 415)
        inf, nan = float('inf'), float('nan')
        for data in ({'begin': '2024-04-30T10:00:00'}, {'end': '2024-04-30T10:00:00'}, {'begin': 'yesterday'}, {'links': [1]},
                     {'tests': ['x']}, {'tests': {'a': 1}}, {'env_nodes': ['x']}, a_test(scores=['a']), a_test(scores=[None]),
                     a_test(scores=[nan]), a_test(scores=[inf]), a_test(score=nan), a_test(scores=5), a_test(deviations=['a']),
                     a_test(status='FAILED', scores=[nan]), a_test(begin='2024-04-30T10:00:00', end='2024-04-30T10:00:00+00:00'),
                     a_test(duration_sec=inf), a_test(loops=inf), a_test(seq_num='x'), a_test(scores=[1e-300], deviations=[1e99])):
            with self.subTest(data=data):
                response = self.upload(**data)
                self.assertEqual(response.status_code, 400, response.content)
                self.assertTrue(response.content)
        self.assertEqual(JobModel.objects.count(), 0)
        self.assertEqual(self.upload(**a_test(scores=[1, 2.5], begin=None, end='')).status_code, 200)

    def test_upload_form(self):
        for data in ({}, {'job_file': SimpleUploadedFile('a.txt', b'{}')}, {'job_file': SimpleUploadedFile('a.json', b'\xff')}):
            with self.subTest(data=data):
                page = self.client.post(self.url + '/job/', {'job_title': '', **data}, follow=True)
                self.assertEqual(page.status_code, 200)
                self.assertEqual([m.level_tag for m in page.context['messages']], ['error'])

    def test_not_found(self):
        self.login()
        path = self.api + '/comparison/999/group/0/test/'
        for url in (path, path + '1', '%s/artifact_content/%s' % (self.url, uuid.uuid1())):
            with self.subTest(url=url), override_settings(ARTIFACTS_STORAGE_DIR='/nowhere'):
                self.assertEqual(self.client.get(url).status_code, 404)
        response = self.client.patch(self.api + '/job/999', '{"job_id": 999, "link": true}', content_type='application/json')
        self.assertEqual(response.status_code, 400)
        self.assertEqual(self.client.get('/redirect/').status_code, 200)

    def test_search_of_locks(self):
        for title, owner in (('Nightly run', 'Jenkins'), ('Repair', 'Bob')):
            HwFarmNodeLockModel.objects.create(title=title, owner=owner)
        for text, title in (('night', 'Nightly run'), ('bob', 'Repair')):
            rows = self.client.get(self.api + '/hw_lock/', {'search[value]': text}).json()['data']
            self.assertEqual([row['title'] for row in rows], [title])


class ListsTest(PTTestCase):
    def add_jobs(self, *names):
        for name in names:
            child = {'name': 'child', 'uuid': str(uuid.uuid1())}
            self.assertEqual(self.upload(job_title=name, env_nodes=[
                {'name': name, 'uuid': str(uuid.uuid1()), 'children': [child]}]).status_code, 200)

    def rows(self, path, **params):
        with CaptureQueriesContext(connection) as queries:
            response = self.client.get(self.api + path, {'length': 100, **params})
        self.assertEqual(response.status_code, 200, response.content)
        return response.json()['data'], len(queries)

    def test_sort_by_env(self):
        self.add_jobs('b', 'c', 'a')
        for direction, names in (('asc', 'abc'), ('desc', 'cba')):
            rows, _ = self.rows('/job/', **{'order[0][column]': 5, 'order[0][dir]': direction})
            self.assertEqual([[e['name'] for e in row['env_node']] for row in rows], [[name] for name in names])

    def test_number_of_queries(self):
        counts = []
        for names in ('ab', 'cdefgh'):
            self.add_jobs(*names)
            ids = list(JobModel.objects.order_by('id').values_list('id', flat=True))
            for first in ids:
                self.client.post(self.api + '/comparison/', json.dumps({'title': 'x', 'jobs': [first, ids[0]][:1 + (first != ids[0])]}),
                                 content_type='application/json')
            counts.append((self.rows('/job/')[1], self.rows('/comparison/')[1]))
        self.assertEqual(counts[0], counts[1])

    def test_pages_of_comparisons(self):
        for title in 'abc':
            ComparisonModel.objects.create(project=self.project, title=title)
        params = {'order[0][column]': 1, 'order[0][dir]': 'asc'}
        self.assertEqual([c['title'] for c in self.rows('/comparison/', start=1, length=1, **params)[0]], ['b'])
        self.assertEqual(len(self.client.get(self.api + '/comparison/').json()['data']), 3)


class JobOutputTest(PTTestCase):
    def setUp(self):
        super().setUp()
        self.uuid = str(uuid.uuid1())
        heartbeat = {'session': str(uuid.uuid4()), 'title': 'My job', 'begin': '2024-04-30T10:00:00+00:00'}
        self.job_id = self.client.post('%s/job/%s/heartbeat' % (self.api, self.uuid), json.dumps(heartbeat),
                                       content_type='application/json').json()['id']

    def append(self, first, *chunks, uuid=None):
        data = {'first': first, 'chunks': [{'stream': stream, 'time': '2024-04-30T10:00:01+00:00', 'text': text}
                                           for stream, text in chunks]}
        return self.client.post('%s/job/%s/output' % (self.api, uuid or self.uuid), json.dumps(data),
                                content_type='application/json')

    def read(self, query=''):
        return self.client.get('%s/job/%d/output/%s' % (self.api, self.job_id, query))

    def texts(self, query=''):
        return [(seq, stream, text) for seq, stream, _, text in self.read(query).json()['chunks']]

    def test_append_and_read(self):
        self.assertEqual(self.read().json(), {'chunks': [], 'next': -1, 'more': False, 'skipped': False, 'size': 0,
                                              'full': False})
        self.assertEqual(self.append(0, ('stdout', 'one\n'), ('stderr', 'bad\x00\n')).json(), {'next': 2, 'full': False})
        self.assertEqual(self.append(2, ('stdout', 'two\n')).json(), {'next': 3, 'full': False})
        self.assertEqual(self.texts(), [(0, 'stdout', 'one\n'), (1, 'stderr', 'bad\n'), (2, 'stdout', 'two\n')])
        answer = self.read('?after=0').json()
        self.assertEqual((answer['next'], answer['more'], answer['size']), (2, False, 12))
        self.assertEqual([chunk[0] for chunk in answer['chunks']], [1, 2])
        self.assertEqual(self.read('?after=2').json()['chunks'], [])
        self.assertEqual(self.read('?after=2').json()['next'], 2)

    def test_repeated_request_adds_nothing(self):
        self.append(0, ('stdout', 'one\n'), ('stdout', 'two\n'))
        # The answer of the first request was lost, and the client has one more chunk now
        self.assertEqual(self.append(0, ('stdout', 'one\n'), ('stdout', 'two\n'), ('stdout', 'three\n')).json()['next'], 3)
        self.assertEqual([text for _, _, text in self.texts()], ['one\n', 'two\n', 'three\n'])

    def test_tail(self):
        self.append(0, *[('stdout', '%d\n' % number) for number in range(10)])
        answer = self.read('?tail=3').json()
        self.assertEqual(([chunk[3] for chunk in answer['chunks']], answer['skipped'], answer['next']),
                         (['7\n', '8\n', '9\n'], True, 9))
        self.assertFalse(self.read('?tail=50').json()['skipped'])

    def test_download(self):
        self.append(0, ('stdout', 'one\n'), ('stderr', 'bad\n'), ('stdout', 'two\n'))
        self.assertEqual(b''.join(self.read('?download=1').streaming_content), b'one\nbad\ntwo\n')
        self.assertEqual(b''.join(self.read('?download=1&stream=stderr').streaming_content), b'bad\n')
        self.assertEqual(self.read('?stream=other').status_code, 400)

    def test_limit(self):
        with patch('perftracker.models.job_output.MAX_JOB_OUTPUT_CHARS', 6):
            self.assertEqual(self.append(0, ('stdout', 'one\n'), ('stdout', 'two\n'), ('stdout', 'three\n')).json(),
                             {'next': 3, 'full': True})
            self.assertEqual(self.append(3, ('stdout', 'four\n')).json(), {'next': 4, 'full': True})
            self.assertEqual([text for _, _, text in self.texts()], ['one\n', 'two\n'])
            self.assertTrue(self.read().json()['full'])

    def test_wrong_requests(self):
        self.assertEqual(self.append(0, ('stdout', 'one\n'), uuid=str(uuid.uuid1())).status_code, 404)
        self.assertEqual(self.append(0, ('other', 'one\n')).status_code, 400)
        self.assertEqual(self.append(-1, ('stdout', 'one\n')).status_code, 400)
        self.assertEqual(self.client.get('%s/job/%s/output' % (self.api, self.uuid)).status_code, 405)
        self.assertEqual(self.client.get('%s/job/%d/output/' % (self.api, self.job_id + 1)).status_code, 404)

    def test_deleted_with_the_job(self):
        from perftracker.models.job_output import JobOutputModel
        self.append(0, ('stdout', 'one\n'))
        JobModel.objects.get(id=self.job_id).delete()
        self.assertEqual(JobOutputModel.objects.count(), 0)


class SplitTagTest(TestCase):
    def test_flavours(self):
        from perftracker.results import pt_split_tag
        for tag, expected in (
                ('Deliver events, 8 workers, rate', ('Deliver events, rate', '8 workers', 8, 'worker')),
                ('Warmup: clients that connected, 400 tenants in DB', ('Warmup: clients that connected', '400 tenants in DB', 400, 'tenant')),
                ('Connect (64 threads)', ('Connect', '64 threads', 64, 'thread')),
                ('Read', ('Read', '', 0, ''))):
            with self.subTest(tag=tag):
                self.assertEqual(pt_split_tag(tag), expected)

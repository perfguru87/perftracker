import json
import uuid

from django.contrib.auth.models import User
from django.test import TestCase

from perftracker.models.comparison import PTCmpChartType
from perftracker.models.hw_farm_node import HwFarmNodeModel
from perftracker.models.hw_farm_node_lock import HwFarmNodeLockModel, HwFarmNodeLockTypeModel
from perftracker.models.job import JobModel
from perftracker.models.project import ProjectModel
from perftracker.models.regression import RegressionModel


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

        self.upload(tests=[test('%d events' % n) for n in range(6)])
        job = JobModel.objects.get()
        page = self.client.get('%s/job/%d' % (self.url, job.id))
        for tab in ('results', 'data', 'details'):
            self.assertContains(page, "id='tab_%s'" % tab)
        self.assertContains(page, 'title: "back\\\\slash\\\\"')  # escaped, or the script is broken
        self.assertContains(page, '/job/%d";' % job.id)  # the root of API

        group, = page.context['cmp_view'].groups.values()
        section, = group.sections.values()
        self.assertEqual(section.chart_type, PTCmpChartType.XYLINE)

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
        page = self.client.get('%s/hw_farm/%d' % (self.url, host_id))
        self.assertContains(page, '/job/%d' % job.id)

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

    def test_lock_types_with_the_same_name(self):
        self.login()
        HwFarmNodeLockTypeModel.objects.create(name='dup', bg_color='#111111', fg_color='#ffffff', order=2)
        first = HwFarmNodeLockTypeModel.objects.create(name='dup', bg_color='#222222', fg_color='#ffffff', order=1)
        self.assertEqual(self.lock('dup').status_code, 200)
        self.assertEqual(HwFarmNodeLockModel.objects.get().lock_type, first)

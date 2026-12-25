"""
The API that a runner of the tests uses, i.e. a suite with perftrackerlib: heartbeats, live results, the upload.

RunnerProtocolTest sends the requests on its own, RunnerClientTest runs the real client against a live server
"""

import json
import os
import tempfile
import time
import uuid
from unittest.mock import patch

from django.test import LiveServerTestCase, override_settings
from perftrackerlib import heartbeat
from perftrackerlib.client import ptArtifact, ptHost, ptProduct, ptRuntimeException, ptServer, ptSuite, ptTest, ptVM

from perftracker.models.job import JobModel
from perftracker.models.project import ProjectModel
from perftracker.tests.api.base import ApiTestCase


class RunnerProtocolTest(ApiTestCase):
    def setUp(self):
        super().setUp()
        self.uuid = str(uuid.uuid1())
        self.path = '/job/' + self.uuid
        self.session = str(uuid.uuid4())

    def beat(self, **kwargs):
        return self.send('post', self.path + '/heartbeat', {'session': self.session, 'title': 'My job',
                                                            'begin': '2024-04-30T10:00:00+00:00', **kwargs})

    @staticmethod
    def result(tag, **kwargs):
        return {'uuid': str(uuid.uuid1()), 'tag': tag, 'group': 'disk', 'scores': [1], **kwargs}

    def job(self):
        row, = self.rows('/job/')
        return row

    def test_whole_run(self):
        """All that a client sends from the start of a suite to its end, without a login"""
        first, second = self.result('read'), self.result('write')
        job_id = self.beat(progress_done=0, progress_total=2, current_test={'tag': 'read'}).json()['id']
        self.assertEqual(self.job()['status']['current_test']['tag'], 'read')
        self.assertEqual(self.send('patch', self.path, {'tests': [first]}).json(), {'id': job_id})
        self.beat(progress_done=1, progress_total=2)
        job = self.job()
        self.assertEqual((job['id'], job['status']['name'], job['status']['percent'], job['tests_total']), (job_id, 'RUNNING', 50, 1))

        self.assertContains(self.upload(uuid=self.uuid, tests=[first, second]), 'job %d has been updated' % job_id)
        self.beat(status='COMPLETED', progress_done=2, progress_total=2)
        job = self.job()
        self.assertEqual((job['id'], job['status']['name'], job['status']['percent'], job['tests_total']), (job_id, 'COMPLETED', 100, 2))

    def test_not_json(self):
        self.beat()
        for method, path in (('post', self.path + '/heartbeat'), ('patch', self.path)):
            for body in ('not json', '[]', '1', b'\xff'):
                with self.subTest(path=path, body=body):
                    self.assertEqual(self.send(method, path, body).status_code, 400)

    def test_wrong_uuid(self):
        bad = '/job/' + '-' * 36
        for method, path in (('post', bad + '/heartbeat'), ('patch', bad)):
            with self.subTest(path=path):
                self.assertContains(self.send(method, path, {}), 'is not valid', status_code=400)

    def test_uuid_in_upper_case(self):
        self.beat()
        self.path = self.path.upper().replace('/JOB/', '/job/')
        self.assertEqual(self.beat().status_code, 200)
        self.assertEqual(self.send('patch', self.path, {'tests': [self.result('read')]}).status_code, 200)
        self.assertEqual(self.job()['tests_total'], 1)

    def test_job_of_another_project(self):
        self.beat()
        self.api = self.add_other_project()
        self.assertEqual(self.send('patch', self.path, {'tests': [self.result('read')]}).status_code, 404)
        self.assertEqual(JobModel.objects.get().tests_total, 0)

    def test_no_new_results(self):
        self.beat()
        self.assertEqual(self.send('patch', self.path, {'tests': []}).status_code, 200)


class RunnerClientTest(LiveServerTestCase):
    """The version of perftrackerlib is in requirements.txt"""
    def setUp(self):
        self.project = ProjectModel.objects.create(name='Test project', nav_prio=1)
        self.api = '/api/v1.0/%d' % self.project.id
        # The client changes the signal handlers of its process, here it is the process of all tests
        self.enterContext(patch('perftrackerlib.heartbeat._install_hooks'))
        self.enterContext(patch.object(heartbeat, 'INTERVAL_SEC', 0.2))
        storage = tempfile.TemporaryDirectory()
        self.addCleanup(storage.cleanup)
        self.enterContext(override_settings(ARTIFACTS_STORAGE_DIR=storage.name))

    def suite(self, **kwargs):
        suite = ptSuite(**{'job_title': 'My job', 'project_name': self.project.name, 'pt_server_url': self.live_server_url,
                           'cmdline': 'suite.py', **kwargs})
        # A heartbeat must not come when the test has ended. It does nothing if the suite has finished
        self.addCleanup(suite.fini)
        return suite

    def job(self):
        row, = self.client.get(self.api + '/job/').json()['data']
        return self.client.get('%s/job/%d' % (self.api, row['id'])).json()

    def wait(self, condition, what):
        deadline = time.monotonic() + 15
        while not condition():
            self.assertLess(time.monotonic(), deadline, 'no %s: %s' % (what, self.job()))
            time.sleep(0.05)

    def test_run(self):
        suite = self.suite(suite_name='Suite', suite_ver='1', product_name='App', product_ver='2')
        suite.addLink('CI', 'https://ci.example.com/1')
        suite.start()
        self.assertEqual((self.job()['status']['name'], self.job()['tests_total']), ('RUNNING', 0))
        suite.setProgress(1, 4)
        self.wait(lambda: self.job()['status']['percent'] == 25, 'progress')
        suite.addTest(ptTest('read', group='disk', category='1 thread', scores=[1, 3]))
        self.wait(lambda: self.job()['tests_total'] == 1, 'live results')

        suite.addTest(ptTest('write', group='disk', scores=[5], errors=['timeout']))
        suite.upload()
        suite.complete()
        job = self.job()
        self.assertEqual((job['uuid'], job['title'], job['status']['name']), (str(suite.uuid), 'My job', 'COMPLETED'))
        self.assertEqual((job['suite_name'], job['suite_ver'], job['product_name'], job['product_ver'], job['cmdline']),
                         ('Suite', '1', 'App', '2', 'suite.py'))
        self.assertEqual((job['tests_total'], job['tests_errors'], json.loads(job['links'])),
                         (2, 1, {'CI': 'https://ci.example.com/1'}))
        tests = JobModel.objects.get().tests.order_by('seq_num')
        self.assertEqual([(t.tag, t.category, t.avg_score) for t in tests], [('read', '1 thread', 2), ('write', '', 5)])

    def test_ends(self):
        for end, status in (('abort', 'ABORTED'), ('cancel', 'CANCELLED')):
            with self.subTest(end=end):
                JobModel.objects.all().delete()
                getattr(self.suite(), end)('why')
                self.assertEqual((self.job()['status']['name'], self.job()['status']['message']), (status, 'why'))

    def test_exit_without_results(self):
        suite = self.suite()
        suite.start()
        suite.fini()
        self.assertEqual(self.job()['status']['name'], 'ABORTED')

    def test_append_and_replace(self):
        def run(tag, **kwargs):
            suite = self.suite(heartbeat=False, **kwargs)
            suite.addTest(ptTest(tag, group='disk', scores=[1]))
            suite.upload()
            return suite.uuid, sorted(JobModel.objects.get().tests.values_list('tag', flat=True))

        job_uuid, tags = run('read')
        self.assertEqual(tags, ['read'])
        self.assertEqual(run('write', uuid1=job_uuid, append=True)[1], ['read', 'write'])
        self.assertEqual(run('hash', uuid1=job_uuid, replace=True)[1], ['hash'])
        self.assertEqual(self.job()['status']['name'], 'COMPLETED')

    def test_environment(self):
        suite = self.suite(heartbeat=False)
        host = suite.addNode(ptHost('s1', cpus=8, ram_gb=32, hostname='s1.local', params='fast'))
        host.addNode(ptVM('vm1', virt_type='KVM VM', cpus=2, ram_gb=4))
        suite.addTest(ptTest('read', group='disk', scores=[1]))
        suite.upload()
        node, = self.job()['env_node']
        child, = node['children']
        self.assertEqual([(n['name'], n['node_type']['name'], n['cpus'], n['ram_mb']) for n in (node, child)],
                         [('s1', 'Host', 8, 32768), ('vm1', 'KVM VM', 2, 4096)])

    def test_planned_tests(self):
        suite = self.suite()
        suite.planTests('read', [1, 2, 3], group='disk')
        suite.addTest(ptTest('read', group='disk', category='1', scores=[1]))
        suite.upload()
        self.assertEqual(JobModel.objects.get().planned_tests, [{'tag': 'read', 'group': 'disk', 'categories': ['1', '2', '3']}])

    def test_refused_upload(self):
        with self.assertRaisesRegex(ptRuntimeException, "'Nope' doesn't exist"):
            self.suite(project_name='Nope').upload()
        suite = self.suite(heartbeat=False)
        suite.addTest(ptTest('read', group='disk', scores=[1], status='nope', validate=False))
        with self.assertRaisesRegex(ptRuntimeException, "invalid 'status' value 'nope'"):
            suite.upload()
        self.assertEqual(JobModel.objects.count(), 0)

    def test_artifact(self):
        suite = self.suite(heartbeat=False)
        suite.addTest(ptTest('read', group='disk', scores=[1]))
        suite.upload()

        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        path = os.path.join(folder.name, 'my.log')
        with open(path, 'w') as f:
            f.write('line\n' * 1000)
        artifact = ptArtifact(ptServer(self.live_server_url), description='My log', compression=True)
        self.assertEqual(artifact.upload(path).status_code, 200)
        info = artifact.info().json
        self.assertEqual((info['filename'], info['description'], info['compression']), ('my.log', 'My log', True))
        self.assertLess(info['size'], 5000)

        copy = path + '.copy'
        self.assertEqual(artifact.download(copy).status_code, 200)
        with open(copy) as f:
            self.assertEqual(f.read(), 'line\n' * 1000)

        artifact.link([suite.uuid])
        self.assertEqual([a['uuid'] for a in self.job()['artifacts']], [str(artifact.uuid)])
        # unlink() of perftrackerlib 0.2.1 sends an empty list, see ArtifactApiTest for this request

        artifact.description = 'New'
        self.assertEqual(artifact.update().status_code, 200)
        _, found = artifact.list()
        self.assertEqual([(str(a.uuid), a.description) for a in found], [(str(artifact.uuid), 'New')])

        # A client has no login, and only a user can delete a file
        self.assertEqual(artifact.delete().status_code, 401)
        self.assertFalse(artifact.info().json['deleted'])

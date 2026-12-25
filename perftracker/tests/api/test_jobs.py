"""/job/: the jobs, their tests, groups and tables. What a running client sends is in test_runner.py"""

from perftracker.models.job import JobModel
from perftracker.tests.api.base import ApiTestCase


class JobApiTest(ApiTestCase):
    def setUp(self):
        super().setUp()
        self.login()

    def test_get(self):
        job = self.add_job(suite_name='Suite', suite_ver='1.2', product_name='App', product_ver='3', cmdline='run.sh -x',
                           links={'CI': 'https://ci.example.com/1'})
        data = self.get_json('/job/%d' % job.id)
        self.assertEqual({key: data[key] for key in ('id', 'uuid', 'title', 'suite_name', 'suite_ver', 'product_name', 'product_ver',
                                                     'cmdline', 'duration', 'tests_total', 'tests_completed', 'tests_errors')},
                         {'id': job.id, 'uuid': str(job.uuid), 'title': 'My job', 'suite_name': 'Suite', 'suite_ver': '1.2',
                          'product_name': 'App', 'product_ver': '3', 'cmdline': 'run.sh -x', 'duration': 3600,
                          'tests_total': 1, 'tests_completed': 1, 'tests_errors': 0})
        self.assertEqual(data['project'], {'id': self.project.id, 'name': self.project.name})
        self.assertEqual((data['status']['name'], data['artifacts']), ('COMPLETED', []))

    def test_unknown_job(self):
        for method in ('get', 'put', 'delete'):
            with self.subTest(method=method):
                self.assertEqual(self.send(method, '/job/999', {}).status_code, 404)
        for path in ('/job/999/group/', '/job/999/tables', '/job/999/group/0/section/1'):
            with self.subTest(path=path):
                self.assertEqual(self.client.get(self.api + path).status_code, 404)

    def test_other_methods(self):
        job = self.add_job()
        self.assertEqual(self.send('post', '/job/%d' % job.id, {}).status_code, 501)

    def test_delete(self):
        jobs = [self.add_job(), self.add_job()]
        self.assertEqual(self.send('delete', '/job/%d' % jobs[0].id).status_code, 200)
        self.assertEqual([row['id'] for row in self.rows('/job/')], [jobs[1].id])
        self.assertEqual(self.get_json('/job/status/')['newest'], jobs[1].id)

    def test_put(self):
        job = self.add_job()
        path = '/job/%d' % job.id
        data = {**self.get_json(path), 'append': True, 'project_name': self.project.name, 'title': 'New'}
        self.assertEqual(self.send('put', path, data).status_code, 200)
        self.assertEqual((self.get_json(path)['title'], self.get_json(path)['tests_total']), ('New', 1))

        self.assertEqual(self.send('put', path, data, 'text/plain').status_code, 400)
        for body in ('not json', '[]', {**data, 'begin': 'yesterday'}):
            with self.subTest(body=body):
                self.assertEqual(self.send('put', path, body).status_code, 400)
        self.assertEqual(self.get_json(path)['title'], 'New')

    def test_list(self):
        for title, suite_ver in (('Nightly', '1'), ('Quick', '2-night'), ('Other', '3')):
            self.add_job(job_title=title, suite_ver=suite_ver)
        order = {'order[0][column]': 8, 'order[0][dir]': 'desc'}
        self.assertEqual([row['title'] for row in self.rows('/job/', **order)], ['Quick', 'Other', 'Nightly'])
        self.assertEqual([row['title'] for row in self.rows('/job/', start=1, length=1, **order)], ['Other'])
        page = self.get_json('/job/', **{'search[value]': 'NIGHT', 'draw': 5, **order})
        self.assertEqual([row['title'] for row in page['data']], ['Quick', 'Nightly'])
        self.assertEqual((page['draw'], page['recordsTotal'], page['recordsFiltered']), (5, 3, 2))

    def test_wrong_json_of_a_link(self):
        path = '/job/%d' % self.add_job(regression_tag='r').id
        self.assertStatuses(400, [('patch', path, data) for data in ([], b'\xff', {'job_id': 'x', 'link': False}, {'job_id': [], 'link': False})])


class JobTestsApiTest(ApiTestCase):
    """The tests of a job"""
    def setUp(self):
        super().setUp()
        self.job = self.add_job(tests=[
            {'tag': 'read', 'group': 'disk', 'category': '1 thread', 'scores': [10, 20], 'errors': 3, 'metrics': 'MB/s'},
            {'tag': 'write', 'group': 'disk', 'category': '1 thread', 'scores': [5], 'status': 'FAILED'},
            {'tag': 'hash', 'group': 'cpu', 'category': 'sha1', 'scores': [7]}])
        self.path = '/job/%d/group/' % self.job.id

    def tags(self, group=0, **params):
        return [row['tag'] for row in self.rows('%s%d/test/' % (self.path, group), **params)]

    def test_groups(self):
        groups = self.get_json(self.path)
        self.assertEqual(sorted((g['tag'], g['title']) for g in groups), [('cpu', 'cpu'), ('disk', 'disk')])

    def test_list(self):
        self.assertEqual(sorted(self.tags()), ['hash', 'read', 'write'])
        groups = {g['tag']: g['id'] for g in self.get_json(self.path)}
        self.assertEqual(self.tags(groups['cpu']), ['hash'])
        self.assertEqual(sorted(self.tags(groups['disk'])), ['read', 'write'])
        self.assertEqual(self.tags(10 ** 6), [])
        self.assertEqual(self.tags(**{'search[value]': 'SHA'}), ['hash'])  # in the category
        self.assertEqual(self.tags(**{'order[0][column]': 7, 'order[0][dir]': 'desc'}), ['read', 'hash', 'write'])

    def test_failed_tests_are_sorted_with_errors(self):
        first = self.tags(**{'order[0][column]': 9, 'order[0][dir]': 'desc'})
        self.assertEqual(first, ['read', 'write', 'hash'])
        self.assertEqual(self.tags(**{'order[0][column]': 9, 'order[0][dir]': 'asc'}), first[::-1])

    def test_get(self):
        test = self.job.tests.get(tag='read')
        data = self.get_json('%s0/test/%d' % (self.path, test.id))
        self.assertEqual({key: data[key] for key in ('id', 'uuid', 'group', 'tag', 'category', 'metrics', 'errors', 'status')},
                         {'id': test.id, 'uuid': str(test.uuid), 'group': 'disk', 'tag': 'read', 'category': '1 thread',
                          'metrics': 'MB/s', 'errors': 3, 'status': 'SUCCESS'})
        self.assertEqual((data['avg_score'], data['job']), (15, self.job.id))
        self.assertEqual(self.get_json('%s0/test/%d' % (self.path, 10 ** 6)), [])

    def test_section(self):
        tables = self.get_json('/job/%d/tables' % self.job.id)
        self.assertEqual(sorted(row[3] for table in tables.values() for row in table['table_data']),
                         sorted(['1 thread', '1 thread', 'sha1']))
        for section_id, table in tables.items():
            self.assertEqual(self.get_json('%s0/section/%s' % (self.path, section_id)), {section_id: table})


class JobResultsApiTest(ApiTestCase):
    """/results/ and /history/, the main cases are in NewSkinApiTest"""
    def test_nothing_to_show(self):
        for query in ('', '?jobs=', '?jobs=999'):
            with self.subTest(query=query):
                self.assertEqual(self.get_json('/results/' + query), {'jobs': [], 'groups': []})
        for query in ('', '?tests=', '?tests=999'):
            with self.subTest(query=query):
                self.assertEqual(self.get_json('/history/' + query), {'jobs': [], 'tags': {}})

    def test_history_of_a_project(self):
        test = self.add_job().tests.get()
        other = self.add_other_project()
        JobModel.objects.filter(id=self.add_job().id).update(project=other.rpartition('/')[2])
        self.assertEqual(self.get_json('/history/', tests=test.id)['tags'], {'latency': {'': [2]}})

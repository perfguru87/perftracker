"""/comparison/: the comparisons, their tests, tables, labels and the analysis of the charts"""

from perftracker.models.comparison import ComparisonModel
from perftracker.models.job import JobModel
from perftracker.models.train_data import TrainDataModel
from perftracker.tests.api.base import ApiTestCase


class ComparisonApiTest(ApiTestCase):
    def setUp(self):
        super().setUp()
        self.login()
        self.jobs = [self.add_job(suite_ver=str(score), tests=[
            {'tag': 'read', 'group': 'disk', 'category': '%d threads' % n, 'scores': [score * n]} for n in (1, 2)] + more)
            for score, more in ((10, []), (20, [{'tag': 'hash', 'group': 'cpu', 'scores': [7]}]))]
        self.ids = [job.id for job in self.jobs]
        self.id = self.send('post', '/comparison/', {'title': 'My comparison', 'jobs': self.ids}).json()['id']
        self.path = '/comparison/%d' % self.id


class ComparisonEditApiTest(ComparisonApiTest):
    def test_get(self):
        data = self.get_json(self.path)
        self.assertEqual((data['id'], data['title'], data['deleted'], data['baseline']), (self.id, 'My comparison', False, None))
        self.assertEqual([job['id'] for job in data['jobs']], self.ids)
        self.assertEqual((data['suite_ver'], data['tests_total']), ('10, 20', [2, 3]))

    def test_create_with_types(self):
        types = {'charts_type': 'Bar charts', 'tables_type': 'Hide all tables', 'tests_type': 'All tests', 'values_type': 'Max values'}
        response = self.send('post', '/comparison/', {'title': 'c', 'jobs': self.ids, 'baseline': self.ids[1], **types})
        self.assertEqual(response.status_code, 200, response.content)
        data = self.get_json('/comparison/%d' % response.json()['id'])
        self.assertEqual(data['baseline'], self.ids[1])
        self.assertTrue(all(data[key] for key in types), data)  # 0 is the default

        for key in types:
            with self.subTest(key=key):
                response = self.send('post', '/comparison/', {'title': 'c', 'jobs': self.ids, key: 'nope'})
                self.assertContains(response, 'Unknown type: nope', status_code=400)

    def test_wrong_json(self):
        for method, path in (('post', '/comparison/'), ('put', self.path)):
            for data in ('not json', {'jobs': self.ids}, {'title': 'c'}, {'title': 'c', 'jobs': self.ids[0]},
                         {'title': 'c', 'jobs': [10 ** 6]}, {'title': 'c', 'jobs': self.ids[:1], 'baseline': self.ids[1]}):
                with self.subTest(method=method, data=data):
                    self.assertEqual(self.send(method, path, data).status_code, 400)
        self.assertEqual(self.send('put', self.path, {'title': 'c', 'jobs': self.ids}, 'text/plain').status_code, 400)
        self.assertEqual(ComparisonModel.objects.get().title, 'My comparison')

    def test_put(self):
        self.assertEqual(self.send('put', self.path, {'title': 'New', 'jobs': self.ids[::-1]}).status_code, 200)
        data = self.get_json(self.path)
        self.assertEqual((data['title'], [job['id'] for job in data['jobs']]), ('New', self.ids[::-1]))

    def test_delete(self):
        self.assertEqual(self.send('delete', self.path).status_code, 200)
        self.assertEqual(self.rows('/comparison/'), [])
        self.assertTrue(self.get_json(self.path)['deleted'])  # it can be restored

    def test_unknown_comparison(self):
        for method in ('get', 'put', 'patch', 'delete'):
            with self.subTest(method=method):
                self.assertEqual(self.send(method, '/comparison/999', {}).status_code, 404)
        for path in ('/group/', '/tables', '/group/0/section/1'):
            with self.subTest(path=path):
                self.assertEqual(self.client.get(self.api + '/comparison/999' + path).status_code, 404)
        self.assertEqual(self.client.get(self.api + '/comparison/999/group/0/section/1/properties').status_code, 400)

    def test_other_methods(self):
        self.assertEqual(self.send('post', self.path, {}).status_code, 501)

    def test_wrong_values(self):
        self.assertStatuses(400, [(method, path, data) for method, path in (('post', '/comparison/'), ('put', self.path)) for data in
                                  (1, b'\xff', {'title': 5, 'jobs': self.ids}, {'title': 'x' * 513, 'jobs': self.ids}, {'title': 'a\0', 'jobs': self.ids})])


class ComparisonTestsApiTest(ComparisonApiTest):
    """The tests of the jobs side by side"""
    def test_groups(self):
        self.assertEqual(sorted(group['tag'] for group in self.get_json(self.path + '/group/')), ['cpu', 'disk'])

    def test_tests_of_each_job(self):
        first, second = self.get_json(self.path + '/group/0/test/')
        self.assertEqual((first['recordsTotal'], second['recordsTotal']), (2 + 3, 2 + 3))  # in the whole database
        self.assertEqual((len(first['data']), len(second['data'])), (2, 3))

    def test_the_same_test_of_each_job(self):
        test = self.jobs[0].tests.get(category='2 threads')
        tests = self.get_json('%s/group/0/test/%d' % (self.path, test.id))
        self.assertEqual([(t['job'], t['category'], t['avg_score']) for t in tests],
                         [(self.ids[0], '2 threads', 20), (self.ids[1], '2 threads', 40)])
        test = self.jobs[1].tests.get(tag='hash')
        self.assertEqual([t.get('tag') for t in self.get_json('%s/group/0/test/%d' % (self.path, test.id))], [None, 'hash'])
        self.assertEqual(self.get_json('%s/group/0/test/%d' % (self.path, 10 ** 6)), [])

    def test_tables(self):
        # The pages load the tables on demand, also the ones that the comparison hides
        response = self.send('put', self.path, {'title': 'c', 'jobs': self.ids, 'tables_type': 'Hide all tables'})
        self.assertEqual(response.status_code, 200, response.content)
        tables = self.get_json(self.path + '/tables')
        rows = {row[3]: (row[4], row[7]) for table in tables.values() for row in table['table_data']}
        self.assertEqual({title: rows[title] for title in ('1 threads', '2 threads')}, {'1 threads': (10, 20), '2 threads': (20, 40)})
        for section_id, table in tables.items():
            self.assertEqual(self.get_json('%s/group/0/section/%s' % (self.path, section_id)), {section_id: table})


class ChartLabelsApiTest(ComparisonApiTest):
    """What people say about a chart, and what the server thinks about it"""
    def label(self, data):
        return self.send('put', self.path + '/group/0/section/7/properties', data)

    def test_labels(self):
        self.assertEqual(self.get_json(self.path + '/group/0/section/7/properties'), {})
        data = {'serie': [[1, 2], [2, 4]], 'less_better': 0, 'chart_is_ok': 'True', 'function_type': 'Linear', 'outliers': 'Many',
                'deviation': 'False'}
        self.assertEqual(self.label({'7': data}).status_code, 200)
        self.assertEqual(self.get_json(self.path + '/group/0/section/7/properties'),
                         {'7': {'function_type': 2, 'outliers': 2, 'deviation': 0, 'anomaly': None, 'chart_is_ok': 1}})

    def test_wrong_labels(self):
        good = {'serie': [[1, 2]], 'less_better': 0, 'chart_is_ok': 'True'}
        for data in ('not json', {'7': {}}, {'7': {**good, 'serie': 'x'}}, {'7': {**good, 'serie': [['a', 'b']]}},
                     {'7': {'serie': [[1, 2]], 'less_better': 0}}, {'7': {**good, 'chart_is_ok': 'maybe'}}):
            with self.subTest(data=data):
                self.assertEqual(self.label(data).status_code, 400)
        self.assertEqual(TrainDataModel.objects.count(), 0)

    def test_analyze(self):
        result = self.send('post', self.path + '/analyze', {
            '1': [[n, 2 * n] for n in range(1, 9)], '2': [[n, 100 / n] for n in range(1, 9)]}).json()
        self.assertEqual({key: value['type'] for key, value in result.items()}, {'1': 'lin', '2': 'hyp'})
        self.assertEqual((result['1']['incline'], result['1']['confidence']), (2, 'high'))
        self.assertLess(result['2']['incline'], 0)

    def test_analyze_not_json(self):
        self.assertEqual(self.send('post', self.path + '/analyze', 'not json').status_code, 400)

    def test_wrong_values(self):
        point = {'less_better': 0, 'chart_is_ok': 'True'}
        self.assertStatuses(400, [('put', self.path + '/group/0/section/7/properties', data) for data in (
            1, b'\xff', {}, {'7': 1}, {'7': {**point, 'serie': [{'x': 1}]}})])
        self.assertStatuses(400, [('post', self.path + '/analyze', data) for data in (
            1, b'\xff', {}, {'1': []}, {'1': 5}, {'1': [[1, 2]]}, {'1': [['a', 'b']]}, {'1': [[1]]}, {'1': [1, 2]}, {'1': [{'x': 1}]})])

    def test_labels_without_jobs(self):
        JobModel.objects.all().delete()
        path = self.path + '/group/0/section/7/properties'
        self.assertStatuses(400, [('get', path, None), ('put', path, {'7': {}})])

"""/problem/. The main cases are in NewSkinApiTest"""

from perftracker.models.problem import ProblemModel
from perftracker.tests.api.base import ApiTestCase


class ProblemApiTest(ApiTestCase):
    def setUp(self):
        super().setUp()
        self.login()
        self.path = '/problem/%d' % self.send('post', '/problem/', {'title': 'Slow disk', 'description': 'Since May'}).json()['id']

    def test_get(self):
        problem = self.get_json(self.path)
        self.assertEqual([problem[key] for key in ('title', 'description', 'kind', 'status', 'author', 'links', 'tests')],
                         ['Slow disk', 'Since May', 'bug', 'open', 'admin', [], []])

    def test_project(self):
        other = self.add_other_project()
        self.assertEqual(self.client.get('/api/v1.0/0' + self.path).status_code, 200)
        self.assertEqual(self.client.get(other + self.path).status_code, 404)
        self.assertEqual(self.client.post('/api/v1.0/0/problem/', {'title': 'x'}, content_type='application/json').status_code, 404)

    def test_unknown_problem(self):
        for method in ('get', 'patch'):
            with self.subTest(method=method):
                self.assertEqual(self.send(method, '/problem/999', {'title': 'x'}).status_code, 404)

    def test_other_methods(self):
        for method, path in (('put', self.path), ('delete', self.path), ('put', '/problem/'), ('delete', '/problem/')):
            with self.subTest(method=method, path=path):
                self.assertEqual(self.send(method, path, {}).status_code, 405)
        self.assertEqual(ProblemModel.objects.count(), 1)

    def test_wrong_patch(self):
        for data in ('not json', [], {'status': 'x'}, {'title': ''}, {'tests': 'x'}, {'add_tests': [{'job': 0, 'tag': 'x'}]}):
            with self.subTest(data=data):
                self.assertEqual(self.send('patch', self.path, data).status_code, 400)
        self.assertEqual(self.get_json(self.path)['title'], 'Slow disk')

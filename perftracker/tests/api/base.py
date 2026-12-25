import json

from django.db import transaction
from django.test import Client

from perftracker.models.job import JobModel
from perftracker.models.project import ProjectModel
from perftracker.tests.test_server import PTTestCase


class ApiTestCase(PTTestCase):
    def send(self, method, path, data=None, content_type='application/json'):
        """The path is relative to the API of the project. The data is an object, or a text to send as it is"""
        if method == 'get':
            return self.client.get(self.api + path)
        body = data if isinstance(data, (str, bytes)) else json.dumps(data)
        return getattr(self.client, method)(self.api + path, body, content_type=content_type)

    def get_json(self, path, status=200, **params):
        response = self.client.get(self.api + path, params)
        self.assertEqual(response.status_code, status, response.content)
        return response.json()

    def rows(self, path, **params):
        """What a table of the pages shows"""
        return self.get_json(path, **params)['data']

    def add_job(self, **kwargs):
        response = self.upload(**kwargs)
        self.assertEqual(response.status_code, 200, response.content)
        return JobModel.objects.latest('id')

    def add_other_project(self):
        """Returns the root of its API"""
        return '/api/v1.0/%d' % ProjectModel.objects.create(name='Other project', nav_prio=2).id

    def assertStatuses(self, expected, requests):
        """requests - [(method, path, data)]. A crash of the server is the status 500 here, not an exception"""
        client = Client(raise_request_exception=False)
        client.cookies = self.client.cookies
        original, self.client = self.client, client
        try:
            statuses = []
            for method, path, data in requests:
                point = transaction.savepoint()
                statuses.append(self.send(method, path, data).status_code)
                # An error of the database must not break the next requests
                transaction.set_rollback(False)
                transaction.savepoint_rollback(point)
        finally:
            self.client = original
        self.assertEqual([(*request, status) for request, status in zip(requests, statuses)],
                         [(*request, expected) for request in requests])

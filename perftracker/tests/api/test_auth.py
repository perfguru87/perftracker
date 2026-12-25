"""/auth"""

import base64
import json

from django.contrib.auth.models import User

from perftracker.tests.api.base import ApiTestCase


class AuthApiTest(ApiTestCase):
    URL = '/api/v1.0/auth'
    ANONYMOUS = {'is_authenticated': False, 'username': 'AnonymousUser'}

    def act(self, action, **kwargs):
        return self.client.post(self.URL, json.dumps({'action': action, **kwargs}), content_type='application/json')

    def test_session(self):
        User.objects.create_user('bob', 'bob@example.com', 'x')
        bob = {'is_authenticated': True, 'username': 'bob'}
        self.assertEqual(self.client.get(self.URL).json(), self.ANONYMOUS)

        name, password = [base64.b64encode(text).decode() for text in (b'bob', b'x')]
        self.assertEqual(self.act('login', encoded_email=name, encoded_password=password).json(), bob)
        self.assertEqual(self.client.get(self.URL).json(), bob)

        self.assertEqual(self.act('logout').json(), self.ANONYMOUS)
        self.assertEqual(self.client.get(self.URL).json(), self.ANONYMOUS)

    def test_logout_without_login(self):
        self.assertEqual(self.act('logout').json(), self.ANONYMOUS)

    def test_edits_after_logout(self):
        job = self.add_job()
        self.login()
        self.act('logout')
        self.assertEqual(self.send('delete', '/job/%d' % job.id).status_code, 401)

    def test_other_methods(self):
        for method in ('put', 'patch', 'delete'):
            with self.subTest(method=method):
                self.assertEqual(getattr(self.client, method)(self.URL).status_code, 501)

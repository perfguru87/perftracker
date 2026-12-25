"""/artifact/ and /artifact_content/. The names, the packed files and the logs are in ArtifactTest"""

import json
import tempfile
import uuid

from django.core.files.uploadedfile import SimpleUploadedFile
from django.test import override_settings

from perftracker.tests.api.base import ApiTestCase


class ArtifactApiTest(ApiTestCase):
    def setUp(self):
        super().setUp()
        self.login()
        storage = tempfile.TemporaryDirectory()
        self.addCleanup(storage.cleanup)
        self.enterContext(override_settings(ARTIFACTS_STORAGE_DIR=storage.name))
        self.uuid = str(uuid.uuid1())
        self.path = '/artifact/' + self.uuid
        self.job = self.add_job()

    def store(self, name='a.txt', data=b'text', **kwargs):
        files = {'file': SimpleUploadedFile(name, data)} if data is not None else {}
        response = self.client.post(self.api + self.path, {'filename': name, **files, **kwargs})
        self.assertEqual(response.status_code, 200, response.content)
        return response.json()

    def attached(self):
        return [a['filename'] for a in self.get_json('/job/%d' % self.job.id)['artifacts']]

    def test_get(self):
        answer = self.store(description='My file', ttl_days=5)
        self.assertEqual(answer['uuid'], self.uuid)
        data = self.get_json(self.path)
        self.assertEqual([data[key] for key in ('uuid', 'filename', 'description', 'mime', 'size', 'ttl_days', 'deleted', 'links')],
                         [self.uuid, 'a.txt', 'My file', 'text/plain', 4, 5, False, []])

    def test_content(self):
        self.store()
        for api in (self.api, '/api/v1.0/0', self.url):  # the clients use the API, the pages use the last one
            with self.subTest(api=api):
                response = self.client.get('%s/artifact_content/%s' % (api, self.uuid))
                self.assertEqual((response.status_code, b''.join(response.streaming_content)), (200, b'text'))

    def test_change_without_a_file(self):
        self.store()
        self.assertEqual(self.send('patch', self.path, {'description': 'New', 'inline': True}).status_code, 200)
        self.store(data=None, name='b.txt')  # the client does it with POST
        data = self.get_json(self.path)
        self.assertEqual((data['filename'], data['description'], data['inline'], data['size']), ('b.txt', 'New', True, 4))

    def test_link_and_unlink(self):
        self.store()
        self.assertEqual(self.attached(), [])
        job_uuid = str(self.job.uuid)
        for _ in range(2):
            self.send('patch', self.path, {'linked_uuids': [job_uuid]})
            self.assertEqual((self.attached(), self.get_json(self.path)['links']), (['a.txt'], [job_uuid]))
        for _ in range(2):
            self.send('patch', self.path, {'unlinked_uuids': [job_uuid]})
            self.assertEqual((self.attached(), self.get_json(self.path)['links']), ([], []))
        # The client sends a form with a JSON in it. The old link is restored
        self.store(data=None, linked_uuids=json.dumps([job_uuid]))
        self.assertEqual(self.attached(), ['a.txt'])
        self.store(data=None, unlinked_uuids=json.dumps([job_uuid]))
        self.assertEqual(self.attached(), [])
        self.send('patch', self.path, {'linked_uuids': [job_uuid]})
        self.assertEqual(self.attached(), ['a.txt'])
        for key in ('linked_uuids', 'unlinked_uuids'):
            self.assertEqual(self.send('patch', self.path, {key: ['bad']}).status_code, 400)

    def test_pages_of_the_list(self):
        for name in ('1.txt', '2.txt', '3.txt'):
            self.path = '/artifact/%s' % uuid.uuid1()
            self.store(name)
        artifacts = self.client.get('/api/v1.0/0/artifact/?start=1&length=1').json()
        self.assertEqual([a['filename'] for a in artifacts], ['2.txt'])
        self.assertEqual(self.client.get(self.api + '/artifact/?start=x').status_code, 400)

    def test_delete(self):
        self.store()
        self.assertEqual(self.send('delete', self.path).status_code, 200)
        self.assertTrue(self.get_json(self.path)['deleted'])
        self.assertEqual(self.client.get('/api/v1.0/0/artifact/').json(), [])

    def test_unknown_artifact(self):
        for method, path in (('get', self.path), ('patch', self.path), ('delete', self.path), ('get', '/artifact_content/' + self.uuid)):
            with self.subTest(method=method, path=path):
                self.assertEqual(self.send(method, path, {}).status_code, 404)
        self.assertEqual(self.client.post(self.api + self.path, {'filename': 'a.txt'}).status_code, 400)  # no file

    def test_wrong_requests(self):
        for path in ('/artifact/abc', '/artifact_content/abc'):
            with self.subTest(path=path):
                self.assertEqual(self.client.get(self.api + path).status_code, 400)
        self.store()
        self.assertEqual(self.send('put', self.path, {}).status_code, 405)

    def test_disabled_storage(self):
        with override_settings(ARTIFACTS_STORAGE_DIR=None):
            for path in ('/artifact/', self.path, '/artifact_content/' + self.uuid):
                with self.subTest(path=path):
                    # The client understands this status, and goes on without the files
                    self.assertEqual(self.client.get(self.api + path).status_code, 501)

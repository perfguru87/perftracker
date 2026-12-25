import io
import json
import time
import uuid
from unittest.mock import patch
from urllib.error import HTTPError
from urllib.parse import parse_qsl, urlsplit

from django.test import override_settings

from perftracker import dashboards
from perftracker.models.dashboard import DashboardModel
from perftracker.models.job import JobModel
from perftracker.tests.test_server import PTTestCase

BEGIN, END = 1714471200000, 1714474800000


class FakeGrafana:
    """It has `boards` {uid: {dashboard, meta}}, and remembers the requests"""
    def __init__(self):
        self.boards, self.folders, self.asked, self.error = {}, [], [], None

    def urlopen(self, request, timeout):
        path = urlsplit(request.full_url).path
        self.asked.append('%s %s' % (request.method, path))
        assert request.full_url.startswith('http://grafana:3000/grafana/api/'), request.full_url
        assert request.get_header('Authorization') == 'Basic YWRtaW46c2VjcmV0'
        if isinstance(self.error, Exception):
            raise self.error
        status, answer = self.answer(request.method, path.removeprefix('/grafana/api'), json.loads(request.data or 'null'))
        if status >= 400:
            raise HTTPError(request.full_url, status, 'x', {}, io.BytesIO(json.dumps(answer).encode()))
        response = io.BytesIO(json.dumps(answer).encode())
        response.status = status
        return response

    def answer(self, method, path, data):
        if self.error:
            return self.error, {'message': 'refused'}
        if (method, path) == ('POST', '/folders'):
            exists = data['uid'] in self.folders
            self.folders.append(data['uid'])
            return (412 if exists else 200), {}
        if (method, path) == ('POST', '/dashboards/db'):
            assert data['overwrite'] is True and 'id' not in data['dashboard']
            assert data['folderUid'] in self.folders + ['mine']
            self.boards[data['dashboard']['uid']] = {'dashboard': data['dashboard'], 'meta': {'folderUid': data['folderUid']}}
            return 200, {}
        uid = path.removeprefix('/dashboards/uid/')
        if uid not in self.boards:
            return 404, {'message': 'Dashboard not found'}
        return 200, self.boards.pop(uid) if method == 'DELETE' else self.boards[uid]


@override_settings(GRAFANA_URL='http://grafana:3000/grafana/', GRAFANA_PASSWORD='secret', GRAFANA_PUBLIC_URL='/grafana')
class DashboardsTest(PTTestCase):
    def setUp(self):
        super().setUp()
        self.grafana = FakeGrafana()
        for p in (patch('perftracker.dashboards.urlopen', self.grafana.urlopen), patch('perftracker.dashboards._denied_until', 0),
                  patch('perftracker.dashboards._checked', {}), patch('perftracker.dashboards.threading.Thread')):
            self.thread = p.start()
            self.addCleanup(p.stop)

    def post(self, dashboard, content_type='application/json'):
        return self.client.post(self.api + '/dashboard/', json.dumps({'dashboard': dashboard}), content_type=content_type)

    def put(self, uid='my-product', **fields):
        response = self.post({'uid': uid, 'title': 'My product', 'panels': [], **fields})
        self.assertEqual(response.status_code, 200, response.content)
        return response.json()

    def job(self, **kwargs):
        self.assertContains(self.upload(**kwargs), 'created')
        return JobModel.objects.latest('id')

    def links(self, job):
        return self.client.get('%s/job/%d' % (self.api, job.id)).json()['dashboards']

    def test_upload(self):
        first = self.put(id=5, version=7)
        self.assertEqual((first['changed'], first['in_grafana'], first['message'], first['url']), (True, True, '', '/grafana/d/my-product'))
        self.assertEqual(self.grafana.boards['my-product']['dashboard'], {'uid': 'my-product', 'title': 'My product', 'panels': []})
        self.assertEqual(self.grafana.boards['my-product']['meta']['folderUid'], 'perftracker-suites')
        # The same one is not sent again, its number in the Grafana of the author does not matter
        self.grafana.asked.clear()
        self.assertEqual(self.put(id=6), {**first, 'changed': False})
        self.assertEqual(self.grafana.asked, ['GET /grafana/api/dashboards/uid/my-product'])
        # A new version replaces the old one, and stays in the folder where a person has moved it
        self.grafana.boards['my-product']['meta']['folderUid'] = 'mine'
        second = self.put(title='New')
        self.assertTrue(second['changed'] and second['in_grafana'] and second['hash'] != first['hash'])
        self.assertEqual(self.grafana.boards['my-product'], {'dashboard': {'uid': 'my-product', 'title': 'New', 'panels': []}, 'meta': {'folderUid': 'mine'}})
        # Grafana has lost it
        self.grafana.boards.clear()
        self.assertTrue(self.put(title='New')['in_grafana'])
        self.assertIn('my-product', self.grafana.boards)
        listed = self.client.get(self.api + '/dashboard/').json()['dashboards']
        self.assertEqual([(d['uid'], d['title']) for d in listed], [('my-product', 'New')])
        self.assertEqual(self.client.get(self.api + '/dashboard/my-product').json()['dashboard']['title'], 'New')

    def test_wrong_uploads(self):
        for wrong in (None, [], {}, {'uid': 'a'}, {'title': 'a'}, {'uid': 'a b', 'title': 'a'}, {'uid': 'a' * 41, 'title': 'a'},
                      {'uid': 1, 'title': 'a'}, {'uid': 'a', 'title': ' '}, {'uid': 'a', 'title': 'a' * 201}, {'uid': 'a', 'title': 'a\0'},
                      {'uid': 'perf-run', 'title': 'a'}, {'uid': 'a\n', 'title': 'a'}, {'uid': 'a', 'title': 'a', 'x': 'x' * 2 ** 20}):
            response = self.post(wrong)
            self.assertEqual(response.status_code, 400, wrong)
            self.assertTrue(response.json()['message'])
        # Another site can't send it with the browser of a user
        self.assertEqual(self.post({'uid': 'a', 'title': 'a'}, 'text/plain').status_code, 400)
        self.assertEqual(self.client.put(self.api + '/dashboard/').status_code, 405)
        with patch('perftracker.dashboards.MAX_COUNT', 1):
            self.put('one')
            self.assertEqual(self.post({'uid': 'two', 'title': 'a'}).status_code, 400)
            self.put('one', title='New')  # a new version of a known one
        self.assertEqual(DashboardModel.objects.count(), 1)

    def test_foreign_dashboards(self):
        """A dashboard that PerfTracker has not made is never replaced"""
        for meta in ({'provisioned': True, 'folderUid': 'perftracker-suites'}, {'folderUid': 'team'}, {'folderUid': ''}):
            self.grafana.boards['my-product'] = foreign = {'dashboard': {'title': 'Foreign'}, 'meta': meta}
            answer = self.put()
            self.assertEqual((answer['in_grafana'], answer['url']), (False, ''))
            self.assertIn('another dashboard', answer['message'])
            self.assertIs(self.grafana.boards['my-product'], foreign)

    def test_grafana_is_down(self):
        self.grafana.error = OSError('connection refused')
        answer = self.put()  # the suite goes on
        self.assertEqual((answer['changed'], answer['in_grafana'], answer['url']), (True, False, ''))
        self.assertIn('connection refused', answer['message'])
        job = self.job(dashboards=['my-product'])
        self.assertEqual(self.links(job), [])
        # The page has started a check. It works when Grafana is back
        self.grafana.error = None
        run = self.thread.call_args.kwargs['target']
        with patch('perftracker.dashboards.connection'):
            run()
        self.assertEqual(len(self.links(job)), 1)
        self.assertEqual(self.thread.call_count, 1)  # and the next page does not check it again
        self.assertEqual(DashboardModel.objects.get().error, '')

    def test_wrong_password(self):
        """Grafana locks the user after several wrong passwords, so they are not repeated"""
        self.grafana.error = 401
        for _ in range(3):
            self.assertIn('GRAFANA_PASSWORD', self.put()['message'])
        self.assertEqual(len(self.grafana.asked), 1)
        self.grafana.error = None
        with patch('perftracker.dashboards._denied_until', time.monotonic() - 1):
            self.assertTrue(self.put()['in_grafana'])

    @override_settings(GRAFANA_URL='')
    def test_no_grafana(self):
        answer = self.put()
        self.assertEqual((answer['changed'], answer['in_grafana'], answer['url'], answer['message']), (True, False, '', ''))
        self.assertEqual(self.links(self.job(dashboards=['my-product'])), [])
        self.assertEqual((self.grafana.asked, self.thread.call_count), ([], 0))

    def test_links_of_a_job(self):
        self.put()
        job = self.job(dashboards=['my-product', 'unknown', 'my-product'], links={'Grafana': 'http://g/d/perf-run?var-run=r1'})
        self.assertEqual(job.dashboards, ['my-product', 'unknown'])
        link, = self.links(job)
        self.assertEqual((link['uid'], link['title']), ('my-product', 'My product'))
        self.assertEqual(link['url'], '/grafana/d/my-product?var-run=r1&from=%d&to=%d' % (BEGIN, END))
        # Without other links the run is the begin of the uuid. The time of a running job goes on
        running = str(uuid.uuid1())
        self.client.post('%s/job/%s/heartbeat' % (self.api, running), json.dumps(
            {'status': 'RUNNING', 'session': str(uuid.uuid1()), 'job_title': 'x', 'title': 'x'}), content_type='application/json')
        self.upload(uuid=running, append=True, dashboards=['my-product'])
        query = dict(parse_qsl(urlsplit(self.links(JobModel.objects.get(uuid=running))[0]['url']).query))
        self.assertEqual((query['var-run'], query['to'], query['refresh']), (running[:8], 'now', '10s'))

    def test_dashboards_of_a_job(self):
        job_uuid = str(uuid.uuid1())

        def saved(**kwargs):
            self.assertEqual(self.upload(uuid=job_uuid, **kwargs).status_code, 200)
            return JobModel.objects.get(uuid=job_uuid).dashboards

        self.assertEqual(saved(dashboards=['a']), ['a'])
        self.assertEqual(saved(append=True, tests=[]), ['a'])  # new results keep them
        self.assertEqual(saved(is_edited=True), ['a'])
        self.assertIsNone(saved())
        for wrong in ('a', ['a b'], [1], [''], ['a'] * 21, {'a': 1}):
            self.assertEqual(self.upload(dashboards=wrong).status_code, 400, wrong)

    def test_links_of_a_comparison(self):
        self.login()
        self.put('each', title='Each')
        self.put('both', title='Both', templating={'list': [{'name': 'run'}, {'name': 'comparison'}]})
        jobs = [self.job(dashboards=d, links={'Grafana': 'http://g/?var-run=r%d' % n}).id
                for n, d in enumerate((['each', 'both'], ['both'], None))]
        cmp = self.client.post(self.api + '/comparison/', json.dumps({'title': 'c', 'jobs': jobs}), content_type='application/json').json()['id']

        def links(ids, more='&comparison=%d' % cmp):
            return self.client.get('%s/results/?jobs=%s%s' % (self.api, ','.join(map(str, ids)), more)).json().get('dashboards')

        each, both = links(jobs)
        time_range = '&from=%d&to=%d' % (BEGIN, END)
        self.assertEqual((each['title'], each['url']), ('Each', ''))
        self.assertEqual(each['jobs'], ['/grafana/d/each?var-run=r0' + time_range, '', ''])
        self.assertEqual(both['url'], '/grafana/d/both?var-run=r0&var-comparison=comparison-%d%%7Cr0%%7Cr1%%7Cr2%s' % (cmp, time_range))
        self.assertEqual([bool(url) for url in both['jobs']], [True, True, False])
        # Grafana knows only the saved comparison. The page of a job has no comparison
        self.assertEqual([d['url'] for d in links(jobs[:2])], ['', ''])
        self.assertIsNone(links(jobs, ''))

    def test_delete(self):
        self.put('one')
        self.put('two')
        self.assertEqual(self.client.delete(self.api + '/dashboard/one').status_code, 401)
        self.login()
        with self.captureOnCommitCallbacks(execute=True):
            self.assertEqual(self.client.delete(self.api + '/dashboard/one').status_code, 200)
        self.assertEqual(list(self.grafana.boards), ['two'])
        self.assertEqual(self.client.delete(self.api + '/dashboard/one').status_code, 404)
        # The admin site
        two = DashboardModel.objects.get()
        self.assertContains(self.client.get('/admin/perftracker/dashboardmodel/'), 'two')
        self.assertContains(self.client.get('/admin/perftracker/dashboardmodel/%d/change/' % two.id), 'My product')
        self.assertEqual(self.client.get('/admin/perftracker/dashboardmodel/add/').status_code, 403)
        with self.captureOnCommitCallbacks(execute=True):
            self.client.post('/admin/perftracker/dashboardmodel/%d/delete/' % two.id, {'post': 'yes'})
        self.assertEqual((DashboardModel.objects.count(), self.grafana.boards), (0, {}))

    def test_own_dashboards(self):
        """The reserved uids are the ones of compose/grafana/dashboards"""
        import glob
        own = {json.load(open(path))['uid'] for path in glob.glob('compose/grafana/dashboards/*.json')}
        if own:
            self.assertEqual(set(dashboards.OWN), own)

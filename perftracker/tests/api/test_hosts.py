"""/hw_farm/ and /hw_lock/: the hosts and their locks"""

from perftracker.models.hw_farm_node import HwFarmNodeModel
from perftracker.models.hw_farm_node_lock import HwFarmNodeLockModel, HwFarmNodeLockTypeModel
from perftracker.tests.api.base import ApiTestCase


class HostApiTest(ApiTestCase):
    def setUp(self):
        super().setUp()
        self.hosts = [HwFarmNodeModel.objects.create(**fields) for fields in (
            {'name': 's1', 'hostname': 's1.local', 'os': 'Debian 13', 'cpus_count': 8, 'vendor': 'HP', 'model': 'DL380', 'order': 2},
            {'name': 's2', 'hostname': 's2.local', 'os': 'Fedora', 'cpus_count': 64, 'purpose': 'database', 'order': 1},
            {'name': 'secret', 'hostname': 's3.local', 'hidden': True})]
        for host in self.hosts:
            host.projects.add(self.project)

    def names(self, **params):
        return [row['name'] for row in self.rows('/hw_farm/', **params)]

    def test_list(self):
        order = {'order[0][column]': 1, 'order[0][dir]': 'asc'}
        self.assertEqual(self.names(**order), ['s2', 's1'])
        self.assertEqual(self.names(start=1, length=1, **order), ['s1'])
        for text, names in (('debian', ['s1']), ('DATABASE', ['s2']), ('dl3', ['s1']), ('s2.local', ['s2']), ('nope', [])):
            with self.subTest(text=text):
                self.assertEqual(self.names(**{'search[value]': text}), names)

    def test_filter(self):
        self.assertEqual(self.names(**{'filter[0][column]': 'cpus_count', 'filter[0][value]': 64}), ['s2'])
        self.assertEqual(self.names(**{'filter[0][column]': 'cpus_count', 'filter[0][value]': 64,
                                       'filter[1][column]': 'os', 'filter[1][value]': 'Debian 13'}), [])
        lock = HwFarmNodeLockModel.objects.create(title='x')
        HwFarmNodeModel.objects.filter(name='s1').update(locked_by=lock)
        self.assertEqual(self.names(**{'filter[0][column]': 'locked_by'}), ['s2'])  # the free ones
        wrong = self.client.get(self.api + '/hw_farm/', {'filter[0][column]': 'cpus_count', 'filter[0][value]': 'many'})
        self.assertEqual(wrong.status_code, 400)

    def test_other_project(self):
        self.assertEqual(self.client.get(self.add_other_project() + '/hw_farm/').json()['data'], [])
        self.assertEqual(len(self.client.get('/api/v1.0/0/hw_farm/').json()['data']), 2)

    def test_get(self):
        host = self.get_json('/hw_farm/%d' % self.hosts[0].id)
        self.assertEqual((host['name'], host['cpus_count'], host['model'], host['locked_by']), ('s1', 8, 'DL380', None))
        self.assertFalse([key for key in host if 'passwd' in key or 'user' in key])
        self.assertEqual(self.get_json('/hw_farm/1000000'), [])


class HostLockApiTest(ApiTestCase):
    def setUp(self):
        super().setUp()
        self.hosts = [HwFarmNodeModel.objects.create(name=name, hostname=name) for name in ('s1', 's2')]
        HwFarmNodeLockTypeModel.objects.create(name='Manual tests', bg_color='#111111', fg_color='#eeeeee')

    def lock(self, *hosts, method='post', path='/hw_lock/', **kwargs):
        return self.send(method, path, {'title': 'Mine', 'planned_dur_hrs': 2, 'hw_nodes': [host.id for host in hosts],
                                        'lock_type': {'name': 'Manual tests'}, **kwargs})

    def add_lock(self, *hosts):
        self.login()
        self.assertEqual(self.lock(*hosts).status_code, 200)
        return '/hw_lock/%d' % HwFarmNodeLockModel.objects.latest('id').id

    def locked(self):
        return [host.name for host in HwFarmNodeModel.objects.exclude(locked_by=None).order_by('id')]

    def test_get(self):
        path = self.add_lock(self.hosts[0])
        lock = self.get_json(path)
        self.assertEqual((lock['title'], lock['planned_dur_hrs'], lock['end'], lock['active']), ('Mine', 2, None, True))
        self.assertEqual(lock['lock_type'], {'name': 'Manual tests', 'bg_color': '#111111', 'fg_color': '#eeeeee'})
        # Its hosts and the free ones, the dialog offers them all
        self.assertEqual({host['name']: bool(host['locked_by']) for host in lock['hw_nodes']}, {'s1': True, 's2': False})

    def test_list(self):
        self.add_lock(self.hosts[0])
        row, = self.rows('/hw_lock/')
        self.assertEqual((row['title'], row['active'], row['hw_nodes']), ('Mine', True, [self.hosts[0].id]))

    def test_locked_host(self):
        self.add_lock(self.hosts[0])
        self.assertEqual(self.lock(*self.hosts).status_code, 400)
        self.assertEqual((self.locked(), HwFarmNodeLockModel.objects.count()), (['s1'], 1))

    def test_put(self):
        path = self.add_lock(self.hosts[0])
        response = self.lock(self.hosts[1], method='put', path=path, title='New', planned_dur_hrs=5, lock_type={'name': 'nope'})
        self.assertEqual(response.status_code, 200)
        self.assertEqual(self.locked(), ['s2'])
        lock = self.get_json(path)
        self.assertEqual((lock['title'], lock['planned_dur_hrs'], lock['lock_type']['name']), ('New', 5, 'Default lock type'))

    def test_put_after_unlock(self):
        path = self.add_lock(self.hosts[0])
        self.assertEqual(self.send('delete', path).status_code, 200)
        self.assertFalse(self.get_json(path)['active'])
        self.assertEqual(self.lock(self.hosts[1], method='put', path=path, title='New').status_code, 200)
        # A lock that has ended can only be renamed
        self.assertEqual((self.get_json(path)['title'], self.locked()), ('New', []))

    def test_wrong_requests(self):
        path = self.add_lock(self.hosts[0])
        for method, url in (('post', '/hw_lock/'), ('put', path)):
            for wrong in ({'hw_nodes': 1}, {'hw_nodes': [10 ** 6]}, {'lock_type': 'x'}, {'lock_type': {}}, {'planned_dur_hrs': 'x'},
                          {'planned_dur_hrs': -1}, {'planned_dur_hrs': None}):
                with self.subTest(method=method, wrong=wrong):
                    self.assertEqual(self.lock(method=method, path=url, **wrong).status_code, 400)
            for data in ('not json', {}, {'title': 'x'}):
                with self.subTest(method=method, data=data):
                    self.assertEqual(self.send(method, url, data).status_code, 400)
        self.assertEqual(self.send('put', path, {}, 'text/plain').status_code, 400)
        self.assertEqual(self.send('patch', '/hw_lock/', {}).status_code, 400)
        self.assertEqual((self.locked(), HwFarmNodeLockModel.objects.get().title), (['s1'], 'Mine'))

    def test_unknown_lock(self):
        self.login()
        for method in ('get', 'put', 'delete'):
            with self.subTest(method=method):
                self.assertEqual(self.send(method, '/hw_lock/999', {}).status_code, 404)

    def test_login_is_required(self):
        path = self.add_lock(self.hosts[0])
        self.client.logout()
        for method in ('put', 'delete'):
            with self.subTest(method=method):
                self.assertEqual(self.lock(method=method, path=path, title='New').status_code, 401)
        self.assertEqual(self.locked(), ['s1'])
        self.assertEqual(self.get_json(path)['title'], 'Mine')

    def test_wrong_values(self):
        path = self.add_lock(self.hosts[0])
        good = {'title': 'x', 'planned_dur_hrs': 1, 'hw_nodes': [], 'lock_type': {'name': ''}}
        self.assertStatuses(400, [(method, url, data) for method, url in (('post', '/hw_lock/'), ('put', path)) for data in (
            1, b'\xff', {'title': 'x', 'planned_dur_hrs': 1}, {**good, 'hw_nodes': ['x']}, {**good, 'title': 'x' * 129},
            {**good, 'title': 5}, {**good, 'title': 'a\0'}, {**good, 'lock_type': {'name': 5}})])

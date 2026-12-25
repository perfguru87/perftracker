"""/regression/, and the link between a job and its regression"""

from perftracker.models.regression import RegressionModel
from perftracker.tests.api.base import ApiTestCase


class RegressionApiTest(ApiTestCase):
    def setUp(self):
        super().setUp()
        self.login()
        self.jobs = [self.add_job(regression_tag='v2', end='2024-05-0%dT10:00:00+00:00' % day) for day in (1, 2, 3)]
        self.regression = RegressionModel.objects.get()

    def link(self, job, link):
        return self.send('patch', '/job/%d' % job.id, {'job_id': job.id, 'link': link})

    def summary(self):
        row, = self.rows('/regression/')
        return row['jobs'], row['first_job']['id'], row['last_job']['id']

    def test_list(self):
        row, = self.rows('/regression/')
        self.assertEqual((row['id'], row['tag'], row['title']), (self.regression.id, 'v2', 'Test project regression'))
        self.assertEqual(row['project'], {'id': self.project.id, 'name': self.project.name})
        self.assertEqual(self.summary(), (3, self.jobs[0].id, self.jobs[2].id))

    def test_search_and_deleted(self):
        RegressionModel.objects.create(title='Nightly', tag='n', project=self.project, jobs=0)
        self.assertEqual([row['title'] for row in self.rows('/regression/', **{'search[value]': 'night'})], ['Nightly'])
        RegressionModel.objects.filter(tag='n').update(deleted=True)
        self.assertEqual([row['tag'] for row in self.rows('/regression/')], ['v2'])

    def test_get(self):
        data = self.get_json('/regression/%d' % self.regression.id)
        self.assertEqual((data['tag'], data['jobs']), ('v2', 3))
        self.assertEqual([job['id'] for job in data['jobs_list']], [job.id for job in reversed(self.jobs)])
        self.assertEqual(self.get_json('/regression/%d' % (self.regression.id + 1)), [])

    def test_unlink_and_link(self):
        self.assertEqual(self.link(self.jobs[2], False).status_code, 200)
        self.assertEqual(self.summary(), (2, self.jobs[0].id, self.jobs[1].id))
        # The page of the regression still shows the job, so that the user can link it again
        jobs = self.get_json('/regression/%d' % self.regression.id)['jobs_list']
        self.assertEqual([job['is_linked'] for job in jobs], [False, True, True])

        self.assertEqual(self.link(self.jobs[2], True).status_code, 200)
        self.assertEqual(self.summary(), (3, self.jobs[0].id, self.jobs[2].id))

    def test_wrong_links(self):
        path = '/job/%d' % self.jobs[0].id
        self.assertContains(self.link(self.jobs[0], True), 'already been in this status', status_code=400)
        for data in ('not json', {'job_id': self.jobs[0].id}, {'link': False}, {'job_id': 10 ** 6, 'link': False}):
            with self.subTest(data=data):
                self.assertEqual(self.send('patch', path, data).status_code, 400)
        self.assertEqual(self.summary()[0], 3)

    def test_deleted_job(self):
        self.send('delete', '/job/%d' % self.jobs[0].id)
        self.assertEqual(self.summary(), (2, self.jobs[1].id, self.jobs[2].id))

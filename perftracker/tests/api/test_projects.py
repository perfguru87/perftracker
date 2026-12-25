"""/project/, /home/ and the pseudo project 0, which means all projects"""

from perftracker.models.job import JobModel
from perftracker.models.project import ProjectModel
from perftracker.tests.api.base import ApiTestCase


class ProjectApiTest(ApiTestCase):
    def test_list(self):
        hidden = ProjectModel.objects.create(name='Hidden', nav_prio=2, nav_visible=False)
        # A client looks for the id of its project here, so the hidden ones are in the list too
        expected = [{'id': p.id, 'name': p.name} for p in (self.project, hidden)]
        for project_id in (0, self.project.id):
            projects = self.client.get('/api/v1.0/%d/project/' % project_id).json()
            self.assertEqual(sorted(projects, key=lambda p: p['id']), expected)

    def test_home(self):
        self.assertEqual(self.get_json('/home/'), [])

    def test_lists_of_a_project(self):
        self.login()
        job = self.add_job(regression_tag='r')
        self.send('post', '/comparison/', {'title': 'c', 'jobs': [job.id]})
        self.send('post', '/problem/', {'title': 'p'})
        other = self.add_other_project()
        for path, key in (('/job/', 'data'), ('/comparison/', 'data'), ('/regression/', 'data'), ('/problem/', 'problems')):
            for api, count in ((self.api, 1), ('/api/v1.0/0', 1), (other, 0)):
                with self.subTest(path=path, api=api):
                    self.assertEqual(len(self.client.get(api + path).json()[key]), count)

    def test_upload_to_an_unknown_project(self):
        self.assertContains(self.upload(project_name='Nope'), "Project 'Nope' doesn't exist", status_code=400)
        self.assertEqual(JobModel.objects.count(), 0)

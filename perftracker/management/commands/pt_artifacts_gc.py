from django.core.management.base import BaseCommand, CommandError

from perftracker.models.artifact import ArtifactMetaModel


class Command(BaseCommand):
    help = ("Deletes the logs of the tests that are older than their time to live (90 days by default). "
            "The server also does it by itself when new logs come")

    def add_arguments(self, parser):
        parser.add_argument('--all', action='store_true',
                            help="delete all expired artifacts, not only the logs of the tests")

    def handle(self, *args, **options):
        if not ArtifactMetaModel.pt_artifacts_enabled():
            raise CommandError("Artifacts management is not configured, set the ARTIFACTS_STORAGE_DIR setting")
        count = ArtifactMetaModel.pt_delete_expired(**({'kinds': None} if options['all'] else {}))
        self.stdout.write("deleted %d expired artifacts" % count)

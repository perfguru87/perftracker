# The default project was created with an explicit id, so the first attempt to add the second project failed

from django.core.management.color import no_style
from django.db import migrations


def reset_sequence(apps, schema_editor):
    project = apps.get_model('perftracker', 'ProjectModel')
    for sql in schema_editor.connection.ops.sequence_reset_sql(no_style(), [project]):
        schema_editor.execute(sql)


class Migration(migrations.Migration):

    dependencies = [
        ('perftracker', '0060_problems'),
    ]

    operations = [
        migrations.RunPython(reset_sequence, migrations.RunPython.noop),
    ]

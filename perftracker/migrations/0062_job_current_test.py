from django.db import migrations, models


class Migration(migrations.Migration):

    dependencies = [
        ('perftracker', '0061_project_sequence'),
    ]

    operations = [
        migrations.AddField(
            model_name='jobmodel',
            name='current_test',
            field=models.JSONField(blank=True, editable=False, help_text='The test that the client runs now', null=True),
        ),
    ]

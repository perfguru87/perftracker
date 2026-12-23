from django.db import migrations, models


class Migration(migrations.Migration):

    dependencies = [
        ('perftracker', '0058_job_status'),
    ]

    operations = [
        migrations.AddField(
            model_name='jobmodel',
            name='planned_tests',
            field=models.JSONField(blank=True, default=list, editable=False, help_text="What the job is going to test, for the X axis of its charts while it is running: [{'tag': 'Reads', 'group': 'Disk', 'categories': ['1 thread', '2 threads']}]"),
        ),
    ]

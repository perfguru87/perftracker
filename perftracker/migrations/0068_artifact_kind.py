from django.db import migrations, models


class Migration(migrations.Migration):

    dependencies = [
        ('perftracker', '0067_env_node_software'),
    ]

    operations = [
        migrations.AddField(
            model_name='artifactmetamodel',
            name='kind',
            field=models.CharField(blank=True, db_index=True, default='', max_length=16,
                                   help_text='What the file is: server_log or client_log of a test, empty for any other file'),
        ),
    ]

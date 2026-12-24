from django.db import migrations, models


class Migration(migrations.Migration):

    dependencies = [
        ('perftracker', '0066_env_node_disk_limits'),
    ]

    operations = [
        migrations.AddField(
            model_name='envnodemodel',
            name='software',
            field=models.JSONField(blank=True, default=dict,
                                   help_text='Installed software and its versions: {"PostgreSQL": "18.7"}'),
        ),
    ]

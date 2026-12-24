import django.db.models.deletion
from django.db import migrations, models


class Migration(migrations.Migration):

    dependencies = [
        ('perftracker', '0064_long_texts_and_deletes'),
    ]

    operations = [
        migrations.CreateModel(
            name='ArtifactLogErrorsModel',
            fields=[
                ('artifact', models.OneToOneField(on_delete=django.db.models.deletion.CASCADE, primary_key=True, related_name='log_errors', serialize=False, to='perftracker.artifactmetamodel')),
                ('uploaded_dt', models.DateTimeField(help_text='The artifact was uploaded at this time, another time means another file')),
                ('times', models.BinaryField(help_text='Sorted times of the lines with errors, 64-bit numbers of milliseconds')),
            ],
        ),
    ]

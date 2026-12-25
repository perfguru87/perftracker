import os

SECRET_KEY = os.environ['SECRET_KEY']
DEBUG = os.environ.get('DEBUG', 'False').lower() in ('1', 'true', 'yes')

# 'web' is the name VictoriaMetrics scrapes the server by, 'localhost' is used by the healthcheck
ALLOWED_HOSTS = os.environ.get('ALLOWED_HOSTS', '*').split(',') + ['web', 'localhost']

# Needed when TLS is terminated in front of perftracker, e.g. https://perftracker.example.com
CSRF_TRUSTED_ORIGINS = [o for o in os.environ.get('CSRF_TRUSTED_ORIGINS', '').split(',') if o]

TIME_ZONE = os.environ.get('TIME_ZONE', 'UTC')

# The same VictoriaMetrics that Grafana reads, see docker-compose.yml
METRICS_URL = os.environ.get('METRICS_URL', 'http://victoriametrics:8428')

# Grafana of docker-compose.yml, it gets the dashboards of the test suites
GRAFANA_URL = os.environ.get('GRAFANA_URL', '')
GRAFANA_USER = os.environ.get('GRAFANA_USER') or 'admin'
GRAFANA_PASSWORD = os.environ.get('GRAFANA_PASSWORD', '')
GRAFANA_PUBLIC_URL = os.environ.get('GRAFANA_PUBLIC_URL') or '/grafana'

DATABASES = {
    'default': {
        'ENGINE': 'django.db.backends.postgresql',
        'NAME': os.environ.get('DB_NAME', 'perftracker_db'),
        'USER': os.environ.get('DB_USER', 'perftracker_user'),
        'PASSWORD': os.environ['DB_PASSWORD'],
        'HOST': os.environ.get('DB_HOST', 'db'),
        'PORT': os.environ.get('DB_PORT', '5432')
    }
}

# Keep in sync with client_max_body_size in compose/nginx/perftracker.conf
DATA_UPLOAD_MAX_MEMORY_SIZE = 104857600
MAX_UPLOAD_SIZE = 104857600
ARTIFACTS_STORAGE_DIR = '/var/perftracker/artifacts'
STATIC_ROOT = '/usr/src/app/static'

LOGGING = {
    'version': 1,
    'disable_existing_loggers': False,
    'formatters': {
        'simple': {
            'format': '{asctime} {levelname} {name} {message}',
            'style': '{',
        },
    },
    'handlers': {
        'console': {
            'class': 'logging.StreamHandler',
            'formatter': 'simple',
        },
    },
    'root': {
        'handlers': ['console'],
        'level': 'INFO',
    },
    'loggers': {
        # Without this Django adds its own handlers, and with DEBUG=False they hide the tracebacks
        'django': {
            'handlers': ['console'],
            'level': 'INFO',
            'propagate': False,
        },
    },
}

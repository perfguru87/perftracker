"""
Settings of the demo image: everything is in one container, the data is in SQLite.
See the stage 'demo' in Dockerfile
"""

import os
import secrets

from perftracker_django.settings import *  # noqa: F401,F403
from perftracker_django.settings import BASE_DIR, MIDDLEWARE

DATA_DIR = os.environ.get('PERFTRACKER_DATA_DIR', '/var/perftracker')
os.makedirs(DATA_DIR, exist_ok=True)


def _get_secret_key():
    """ Every installation has its own key, it is generated on the first start """
    path = os.path.join(DATA_DIR, 'secret_key')
    if not os.path.exists(path):
        with open(os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), 'w') as f:
            f.write(secrets.token_urlsafe(48))
    with open(path) as f:
        return f.read()


SECRET_KEY = os.environ.get('SECRET_KEY') or _get_secret_key()
DEBUG = False

DATABASES = {
    'default': {
        'ENGINE': 'django.db.backends.sqlite3',
        'NAME': os.path.join(DATA_DIR, 'db.sqlite3'),
        'OPTIONS': {'timeout': 20},
    }
}

DATA_UPLOAD_MAX_MEMORY_SIZE = 104857600
MAX_UPLOAD_SIZE = 104857600
ARTIFACTS_STORAGE_DIR = os.path.join(DATA_DIR, 'artifacts')

# There is no nginx in the demo, so the server gives the static files itself
STATIC_ROOT = os.path.join(BASE_DIR, 'static')
_security = MIDDLEWARE.index('django.middleware.security.SecurityMiddleware')
MIDDLEWARE = MIDDLEWARE[:_security + 1] + ['whitenoise.middleware.WhiteNoiseMiddleware'] + MIDDLEWARE[_security + 1:]

LOGGING = {
    'version': 1,
    'disable_existing_loggers': False,
    'handlers': {'console': {'class': 'logging.StreamHandler'}},
    'root': {'handlers': ['console'], 'level': 'WARNING'},
    'loggers': {'django': {'handlers': ['console'], 'level': 'WARNING', 'propagate': False}},
}

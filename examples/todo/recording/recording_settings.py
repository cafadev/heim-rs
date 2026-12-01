"""The original to-do settings, pointed at a throwaway database for recording.

DEBUG is off so an unknown path answers Django's short 404 page, not the debug page.
MD5 hashing only makes Basic auth fast; it changes no answer.
"""

import os

from config.settings import *  # noqa: F403

DEBUG = False
DATABASES = {"default": {"ENGINE": "django.db.backends.sqlite3", "NAME": os.environ["TODO_DB"]}}
PASSWORD_HASHERS = ["django.contrib.auth.hashers.MD5PasswordHasher"]

#!/bin/sh
# Start the original Python to-do API on $PORT with a fresh throwaway SQLite database.
# Users: alice/alice and bob/bob are active, carol/carol is inactive.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
original=${DJANGO_HEIM:-$here/../../../../django-heim}
TODO_DB=$(mktemp -d)/db.sqlite3
export TODO_DB DJANGO_SETTINGS_MODULE=recording_settings PYTHONDONTWRITEBYTECODE=1
export PYTHONPATH="$here:$original:$original/examples/todo"
cd "$original/examples/todo"
python="$original/.venv/bin/python"
"$python" manage.py migrate -v0
"$python" manage.py shell -c '
from django.contrib.auth.models import User
for name, active in (("alice", True), ("bob", True), ("carol", False)):
    User.objects.create_user(name, password=name, is_active=active)
'
exec "$python" manage.py runserver --noreload --nothreading "127.0.0.1:$PORT"

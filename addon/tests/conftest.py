import json
import sqlite3
import sys
from pathlib import Path

ADDON_DIR = Path(__file__).resolve().parent.parent
FIXTURES = ADDON_DIR.parent / "fixtures" / "policy"
FIELDS = ("method", "scheme", "host", "port", "path", "status", "bytes", "rule", "reason", "sni")
sys.path.insert(0, str(ADDON_DIR))


def compiled(*rules, deny=(), inject=()):
    """A compiled policy from (match, host, ports[, methods[, paths]]) tuples and (host, header)
    injections."""
    injections = [{"host": h, "header": n} for h, n in inject]
    return json.dumps(
        {
            "version": 1,
            "allow": [rule_json(*rule) for rule in rules],
            "deny": [rule_json(*rule) for rule in deny],
            "inject": injections,
        }
    ).encode()


def rule_json(match, host, ports, methods=None, paths=None):
    ports = ports and list(ports)
    return {"match": match, "host": host, "ports": ports, "methods": methods, "paths": paths}


# The request database of docs/log.md: the columns besides the run and the time.
MIGRATION = ADDON_DIR.parent / "migrations" / "1_create_requests.sql"
RUN_ID = "test-run"


def new_db(path=":memory:"):
    """A connection to a database that sour would have created, with one run in it."""
    connection = sqlite3.connect(path, isolation_level=None)
    connection.executescript(MIGRATION.read_text())
    connection.execute(
        "INSERT INTO runs (run_id, kind, image, policy, started_at)"
        " VALUES (?, 'run', 'base', 'policy.toml', '2026-01-01T00:00:00Z')",
        (RUN_ID,),
    )
    return connection


def read_requests(connection):
    """The recorded events, each with the fields that it has."""
    connection.row_factory = sqlite3.Row
    rows = connection.execute("SELECT * FROM requests ORDER BY id").fetchall()
    events = []
    for row in rows:
        event = {k: v for k, v in dict(row).items() if v is not None and k not in ("id", "run_id", "ts")}
        assert set(event) - {"event"} <= set(FIELDS), event
        events.append(event)
    return events


def read_log(path):
    """The lines of the status file: `ready` and `error`."""
    return [json.loads(line) for line in Path(path).read_text().splitlines()]

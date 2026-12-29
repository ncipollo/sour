import json
import sys
from pathlib import Path

ADDON_DIR = Path(__file__).resolve().parent.parent
FIXTURES = ADDON_DIR.parent / "fixtures" / "policy"
sys.path.insert(0, str(ADDON_DIR))


def compiled(*rules, deny=(), inject=()):
    """A compiled policy from (match, host, ports) tuples and (host, header) injections."""
    allow = [{"match": m, "host": h, "ports": list(p)} for m, h, p in rules]
    denials = [{"match": m, "host": h, "ports": p and list(p)} for m, h, p in deny]
    injections = [{"host": h, "header": n} for h, n in inject]
    return json.dumps({"version": 1, "allow": allow, "deny": denials, "inject": injections}).encode()


# The log format of docs/log.md: event -> fields besides `ts` and `event`.
REQUEST = {"method", "scheme", "host", "port", "path"}
SCHEMA = {
    "ready": [{"policy_sha256", "port"}],
    "allow": [REQUEST | {"status", "bytes", "rule"}],
    "deny": [REQUEST | {"status", "reason"}, {"host", "port", "reason"}],
    "tls_failed": [{"host", "port", "sni"}],
    "blocked_protocol": [{"host", "port", "reason"}],
    "error": [{"reason"}],
}


def read_log(path):
    lines = [json.loads(line) for line in Path(path).read_text().splitlines()]
    for line in lines:
        assert set(line) - {"ts", "event"} in SCHEMA[line["event"]], line
    return lines

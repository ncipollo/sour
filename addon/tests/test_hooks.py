import asyncio
import hashlib
import ipaddress
import json
import sqlite3
import tempfile
import types
from unittest import mock

import pytest
from mitmproxy.test import tflow

from conftest import RUN_ID, compiled, new_db, read_requests
from sour_policy import (
    BlockedAddress,
    Policy,
    RequestDb,
    SecretClient,
    SecretUnavailable,
    SourPolicy,
    file_stamp,
)


@pytest.fixture
def addon():
    addon = SourPolicy()
    addon.policy = Policy(compiled(("ip", "203.0.113.7", [80, 443])))
    addon.db = RequestDb(new_db(), RUN_ID)
    return addon


def events(addon):
    return read_requests(addon.db.connection)


def everything_logged(addon):
    return json.dumps(events(addon))


def request_to(host, port=80, host_header=None, method="GET"):
    flow = tflow.tflow()
    flow.client_conn.sni = None
    flow.request.method = method
    flow.request.data.host = host
    flow.request.port = port
    flow.request.headers["host"] = host_header or (host if port == 80 else f"{host}:{port}")
    flow.request.authority = ""
    return flow


def run(hook, flow):
    asyncio.run(hook(flow))
    return flow


def test_allowed_request_is_logged_without_query_or_credentials(addon):
    flow = request_to("203.0.113.7")
    flow.request.path = "/a?token=secret"
    flow.request.headers["authorization"] = "Bearer secret"
    run(addon.requestheaders, flow)
    assert flow.response is None
    flow.response = tflow.tresp()
    addon.response(flow)
    (line,) = events(addon)
    assert (line["event"], line["path"], line["status"]) == ("allow", "/a", 200)
    assert "secret" not in everything_logged(addon)


@pytest.mark.parametrize("hook", ["requestheaders", "request", "http_connect"])
def test_unlisted_destination_gets_403(addon, hook):
    flow = run(getattr(addon, hook), request_to("203.0.113.8"))
    assert flow.response.status_code == 403
    assert b"203.0.113.8" in flow.response.content
    assert events(addon)[0]["event"] == "deny"


@pytest.mark.parametrize("hook", ["requestheaders", "request", "http_connect"])
def test_a_hook_that_raises_blocks_the_request(addon, hook):
    addon.policy.match = lambda *_: 1 / 0
    flow = run(getattr(addon, hook), request_to("203.0.113.7"))
    assert flow.response.status_code == 403
    assert events(addon)[0] == {**events(addon)[0], "event": "error",
                                "reason": f"{hook}: ZeroDivisionError"}


def test_nothing_is_allowed_before_the_policy_is_loaded(addon):
    addon.policy = None
    flow = run(addon.requestheaders, request_to("203.0.113.7"))
    assert flow.response.status_code == 403


def test_streamed_request_is_killed(addon):
    flow = request_to("203.0.113.8")
    flow.live = True
    flow.request.stream = True
    run(addon.requestheaders, flow)
    assert flow.error is not None and flow.response is None


@pytest.mark.parametrize("header", ["evil.test", "203.0.113.7:8080", "203.0.113.7@evil.test"])
def test_mismatched_host_header_is_denied(addon, header):
    flow = run(addon.requestheaders, request_to("203.0.113.7", host_header=header))
    assert flow.response.status_code == 403
    assert events(addon)[0]["reason"] == "Host header names another destination"


def test_mismatched_sni_is_denied(addon):
    flow = request_to("203.0.113.7")
    flow.client_conn.sni = "evil.test"
    assert run(addon.requestheaders, flow).response.status_code == 403
    assert events(addon)[0]["reason"] == "TLS server name differs from the destination"


def test_a_tunnel_reaches_only_its_destination(addon):
    connect = request_to("203.0.113.7", 443, method="CONNECT")
    assert run(addon.http_connect, connect).response is None

    other = request_to("203.0.113.7", 80)
    other.client_conn = connect.client_conn
    assert run(addon.requestheaders, other).response.status_code == 403

    nested = request_to("203.0.113.7", 443, method="CONNECT")
    nested.client_conn = connect.client_conn
    assert run(addon.http_connect, nested).response.status_code == 403


def test_names_are_checked_again_when_the_connection_looks_them_up(addon):
    async def connect():
        addon.guard_resolver(asyncio.get_running_loop())
        await asyncio.open_connection("localhost", 80)

    with pytest.raises(BlockedAddress):
        asyncio.run(connect())


def test_a_deny_beats_an_allow(addon):
    addon.policy = Policy(
        compiled(("subdomain", "google.com", [443]), deny=[("exact", "mail.google.com", None)])
    )
    connect = request_to("mail.google.com", 443, method="CONNECT")
    assert run(addon.http_connect, connect).response.status_code == 403
    assert events(addon)[-1]["reason"] == "denied by policy"

    data = type("Data", (), {"server": tflow.tflow().server_conn})()
    data.server.address = ("mail.google.com", 443)
    addon.server_connect(data)
    assert data.server.error
    assert events(addon)[-1]["reason"] == "denied by policy"


def test_only_the_listed_methods_get_through_and_get_the_header(addon):
    addon.policy = Policy(
        compiled(("ip", "203.0.113.7", [443], ["GET"]), inject=[("203.0.113.7", "X-Key")])
    )
    addon.secrets = FakeSecrets({("203.0.113.7", "X-Key"): "hunter2"})
    connect = request_to("203.0.113.7", 443, method="CONNECT")
    assert run(addon.http_connect, connect).response is None

    post = secure_request(method="POST")
    run(addon.requestheaders, post)
    run(addon.request, post)
    assert post.response.status_code == 403
    assert "x-key" not in post.request.headers
    assert events(addon)[-1]["reason"] == "method not in policy"

    get = run(addon.requestheaders, secure_request())
    assert get.response is None and get.request.headers["x-key"] == "hunter2"


def test_a_method_that_only_uppercases_to_a_listed_one_is_denied(addon):
    addon.policy = Policy(compiled(("ip", "203.0.113.7", [80], ["POST"])))
    flow = request_to("203.0.113.7")
    flow.request.data.method = "po\u017ft".encode()
    assert run(addon.requestheaders, flow).response.status_code == 403


@pytest.mark.parametrize(
    ("path", "reason"),
    [
        ("/admin", "denied by policy"),
        ("/%41dmin?x=1", "denied by policy"),
        ("/v1/%2e%2e/admin", "ambiguous path"),
        ("/other", "path not in policy"),
    ],
)
def test_paths_are_checked_as_sent(addon, path, reason):
    addon.policy = Policy(
        compiled(
            ("ip", "203.0.113.7", [80], None, ["/v1/*", "/admin"]),
            deny=[("ip", "203.0.113.7", None, None, ["/admin"])],
        )
    )
    flow = request_to("203.0.113.7")
    flow.request.data.path = path.encode()
    assert run(addon.requestheaders, flow).response.status_code == 403
    assert events(addon)[-1]["reason"] == reason


def test_outbound_connections_outside_the_policy_are_refused(addon):
    flow = tflow.tflow()
    data = type("Data", (), {"server": flow.server_conn})()
    data.server.address = ("evil.test", 443)
    addon.server_connect(data)
    assert data.server.error


@pytest.mark.parametrize("make", [tflow.ttcpflow, tflow.tudpflow])
def test_other_protocols_are_blocked(addon, make):
    flow = make()
    flow.live = True
    if make is tflow.ttcpflow:
        addon.tcp_start(flow)
        addon.tcp_message(flow)
    else:
        addon.udp_start(flow)
        addon.udp_message(flow)
    assert flow.error is not None and flow.server_conn.error
    assert flow.messages[-1].content == b""
    assert events(addon)[0]["event"] == "blocked_protocol"


class FakeSecrets:
    """Stands in for sour: the value for each (host, header), or an error to raise."""

    def __init__(self, values=None, error=None):
        self.values = dict(values or {})
        self.error = error
        self.asked = []

    async def fetch(self, host, header):
        self.asked.append((host, header))
        if self.error:
            raise SecretUnavailable(self.error)
        return self.values[(host, header)]


@pytest.fixture
def injecting(addon):
    addon.policy = Policy(
        compiled(
            ("ip", "203.0.113.7", [80, 443]),
            ("ip", "203.0.113.8", [443]),
            inject=[("203.0.113.7", "X-Key")],
        )
    )
    addon.secrets = FakeSecrets({("203.0.113.7", "X-Key"): "hunter2"})
    return addon


def secure_request(host="203.0.113.7", method="GET"):
    flow = request_to(host, 443, host_header=host, method=method)
    flow.request.scheme = "https"
    return flow


@pytest.mark.parametrize("hook", ["requestheaders", "request"])
def test_injects_over_tls_replacing_what_the_client_sent(injecting, hook):
    flow = secure_request()
    flow.request.headers.add("x-key", "placeholder")
    flow.request.headers.add("X-KEY", "placeholder")
    run(getattr(injecting, hook), flow)
    assert flow.request.headers.get_all("x-key") == ["hunter2"]
    assert "hunter2" not in everything_logged(injecting)


def test_http2_header_names_are_lowercase(injecting):
    flow = secure_request()
    flow.request.http_version = "HTTP/2.0"
    run(injecting.requestheaders, flow)
    assert (b"x-key", b"hunter2") in flow.request.headers.fields


@pytest.mark.parametrize(
    "flow",
    [
        request_to("203.0.113.7", 80),
        secure_request(method="TRACE"),
        secure_request(method="trace"),
        secure_request("203.0.113.8"),
    ],
    ids=["plain http", "trace", "lowercase trace", "another host"],
)
def test_does_not_inject(injecting, flow):
    run(injecting.requestheaders, flow)
    assert flow.response is None
    assert "x-key" not in flow.request.headers


def test_does_not_inject_into_connect_or_denied_requests(injecting):
    connect = run(injecting.http_connect, secure_request(method="CONNECT"))
    denied = secure_request()
    denied.client_conn.sni = "evil.test"
    run(injecting.requestheaders, denied)
    run(injecting.request, denied)
    assert denied.response.status_code == 403
    for flow in (connect, denied):
        assert "x-key" not in flow.request.headers


@pytest.mark.parametrize("hook", ["requestheaders", "request"])
def test_asks_for_the_value_each_time_it_injects(injecting, hook):
    for _ in range(2):
        run(getattr(injecting, hook), secure_request())
    assert injecting.secrets.asked == [("203.0.113.7", "X-Key")] * 2


def test_asks_once_for_a_request_that_both_hooks_see(injecting):
    flow = secure_request()
    run(injecting.requestheaders, flow)
    run(injecting.request, flow)
    assert injecting.secrets.asked == [("203.0.113.7", "X-Key")]
    assert flow.request.headers["x-key"] == "hunter2"


def test_a_new_value_is_used_at_once(injecting):
    first, second = secure_request(), secure_request()
    run(injecting.requestheaders, first)
    injecting.secrets.values[("203.0.113.7", "X-Key")] = "refreshed"
    run(injecting.requestheaders, second)
    assert first.request.headers["x-key"] == "hunter2"
    assert second.request.headers["x-key"] == "refreshed"


@pytest.mark.parametrize("hook", ["requestheaders", "request"])
def test_a_request_without_its_value_is_blocked_and_says_why(injecting, hook):
    injecting.secrets.error = "cannot inject: the command for header X-Key failed (exit status: 1)"
    flow = secure_request()
    flow.request.headers["x-key"] = "placeholder"
    run(getattr(injecting, hook), flow)
    assert flow.response.status_code == 403
    assert "x-key" not in flow.response.headers
    reasons = [e["reason"] for e in events(injecting) if e["event"] == "error"]
    assert reasons == ["cannot inject X-Key for 203.0.113.7: " + injecting.secrets.error]
    assert "allow" not in [e["event"] for e in events(injecting)]


def test_a_request_is_never_sent_after_a_failure_in_the_first_hook(injecting):
    injecting.secrets.error = "no"
    flow = secure_request()
    run(injecting.requestheaders, flow)
    injecting.secrets.error = None
    run(injecting.request, flow)
    assert flow.response.status_code == 403
    assert len(injecting.secrets.asked) == 1


def test_a_streamed_request_without_its_value_is_killed(injecting):
    injecting.secrets.error = "no"
    flow = secure_request()
    flow.live = True
    flow.request.stream = True
    run(injecting.requestheaders, flow)
    assert flow.error is not None and flow.response is None


def test_no_secrets_are_asked_for_plain_http_or_other_hosts(injecting):
    run(injecting.requestheaders, request_to("203.0.113.7", 80))
    run(injecting.requestheaders, secure_request("203.0.113.8"))
    assert injecting.secrets.asked == []


def test_the_policy_keeps_the_names_of_its_rules_as_written():
    policy = Policy(compiled(("exact", "a.test", [443]), inject=[("a.test", "X-Key")]))
    assert policy.injection_hosts == ["a.test"]


@pytest.mark.parametrize(
    "reply",
    [None, [], "hunter2", {}, {"value": 1}, {"value": ""}, {"value": "a\r\nHost: b"},
     {"value": "hunter2", "error": "x"}, {"error": 1}, {"error": "a\nb"}, {"other": "hunter2"}],
)
def test_a_reply_that_is_not_understood_is_refused_without_quoting_it(reply):
    with pytest.raises(SecretUnavailable) as error:
        SecretClient.value_of(reply)
    assert "hunter2" not in str(error.value)


def test_a_value_and_an_error_are_read_from_a_reply():
    assert SecretClient.value_of({"value": "Bearer a b"}) == "Bearer a b"
    with pytest.raises(SecretUnavailable, match="no token"):
        SecretClient.value_of({"error": "no token"})


def serve(tmp_path, answer):
    """A socket like sour's, answering each request line with `answer(line)`."""
    # A short path: a Unix socket's name is limited to about 100 bytes.
    path = tempfile.mkdtemp(prefix="sour-") + "/s.sock"

    async def handle(reader, writer):
        line = await reader.readline()
        reply = answer(line)
        if reply is not None:
            writer.write(reply)
            await writer.drain()
        writer.close()

    return path, handle


def ask(tmp_path, answer, timeout=None):
    async def main():
        path, handle = serve(tmp_path, answer)
        server = await asyncio.start_unix_server(handle, path)
        try:
            client = SecretClient(path)
            if timeout:
                with mock.patch("sour_policy.SECRET_TIMEOUT", timeout):
                    return await client.fetch("a.test", "X-Key")
            return await client.fetch("a.test", "X-Key")
        finally:
            server.close()

    return asyncio.run(main())


def test_the_client_asks_over_the_socket(tmp_path):
    seen = []

    def answer(line):
        seen.append(json.loads(line))
        return b'{"value": "Bearer hunter2"}\n'

    assert ask(tmp_path, answer) == "Bearer hunter2"
    assert seen == [{"host": "a.test", "header": "X-Key"}]


@pytest.mark.parametrize(
    "answer",
    [lambda line: b"not json\n", lambda line: b"", lambda line: b'{"value": 3}\n'],
    ids=["garbled", "closed", "wrong type"],
)
def test_the_client_fails_when_the_answer_is_no_good(tmp_path, answer):
    with pytest.raises(SecretUnavailable):
        ask(tmp_path, answer)


def test_the_client_fails_when_sour_is_gone(tmp_path):
    client = SecretClient(str(tmp_path / "missing.sock"))
    with pytest.raises(SecretUnavailable, match="cannot be reached"):
        asyncio.run(client.fetch("a.test", "X-Key"))


def test_the_client_gives_up_on_a_silent_sour(tmp_path):
    silent = lambda line: None  # noqa: E731
    with pytest.raises(SecretUnavailable):
        ask(tmp_path, silent, timeout=0.2)


@pytest.mark.parametrize("hook", ["requestheaders", "request", "http_connect"])
def test_a_request_that_cannot_be_recorded_stays_blocked(addon, hook):
    addon.db.connection.close()
    flow = request_to("203.0.113.8")
    # The hook reports the failure, and the request is blocked all the same.
    with pytest.raises(sqlite3.ProgrammingError):
        run(getattr(addon, hook), flow)
    assert flow.response is not None and flow.response.status_code == 403


def test_the_run_is_recorded_with_each_request(addon):
    run(addon.requestheaders, request_to("203.0.113.8"))
    rows = addon.db.connection.execute("SELECT run_id FROM requests").fetchall()
    assert rows == [(RUN_ID,)]


def test_a_database_of_another_version_is_refused():
    connection = new_db()
    connection.execute("PRAGMA user_version = 99")
    with pytest.raises(ValueError):
        RequestDb(connection, RUN_ID)


def test_the_policy_hash_is_kept_with_the_run(addon):
    addon.log("ready", policy_sha256="abc", port=1)
    (row,) = addon.db.connection.execute("SELECT policy_sha256 FROM runs").fetchall()
    assert row == ("abc",)
    assert events(addon) == []


def connect(host, port=443, client_of=None):
    flow = request_to(host, port, method="CONNECT")
    flow.request.authority = f"{host}:{port}"
    if client_of is not None:
        flow.client_conn = client_of.client_conn
    return flow


def tunnel_request(tunnel, host="unlisted.test", path="/a/info/refs?service=x"):
    flow = secure_request(host)
    flow.client_conn = tunnel.client_conn
    flow.request.path = path
    return flow


def test_an_unlisted_name_is_tunnelled_so_that_its_requests_can_be_recorded(addon):
    tunnel = run(addon.http_connect, connect("unlisted.test"))
    assert tunnel.response is None
    assert addon.recorded == {tunnel.client_conn.id}
    assert [(e["event"], e["method"], e["host"]) for e in events(addon)] == [
        ("deny", "CONNECT", "unlisted.test")
    ]


def test_requests_in_such_a_tunnel_are_refused_with_their_method_and_path(addon):
    tunnel = run(addon.http_connect, connect("unlisted.test"))
    flow = run(addon.requestheaders, tunnel_request(tunnel))
    assert flow.response.status_code == 403
    line = events(addon)[-1]
    assert (line["event"], line["method"], line["path"]) == ("deny", "GET", "/a/info/refs")
    assert (line["host"], line["reason"]) == ("unlisted.test", "not in policy")
    assert "service" not in str(line)


@pytest.mark.parametrize("hook", ["requestheaders", "request"])
def test_nothing_in_such_a_tunnel_is_allowed_whatever_it_names(injecting, hook):
    tunnel = run(injecting.http_connect, connect("unlisted.test"))
    flow = tunnel_request(tunnel, host="203.0.113.7")
    flow.request.headers["host"] = "203.0.113.7"
    run(getattr(injecting, hook), flow)
    assert flow.response.status_code == 403
    assert "differs from the CONNECT destination" in str(events(injecting))
    assert "x-key" not in flow.request.headers


@pytest.mark.parametrize(
    "target", [("203.0.113.9", 443), ("unlisted.test", 8443), ("[2001:db8::1]", 443)]
)
def test_only_names_on_port_443_are_tunnelled_for_recording(addon, target):
    flow = run(addon.http_connect, connect(*target))
    assert flow.response.status_code == 403
    assert not addon.recorded


def test_a_denied_name_is_refused_at_the_connect():
    addon = SourPolicy()
    addon.policy = Policy(compiled(("subdomain", "example.test", [443]), deny=[("exact", "bad.example.test", None)])
    )
    addon.db = RequestDb(new_db(), RUN_ID)
    flow = run(addon.http_connect, connect("bad.example.test"))
    assert flow.response.status_code == 403
    assert not addon.recorded
    assert events(addon)[-1]["reason"] == "denied by policy"


def test_a_connect_inside_a_recorded_tunnel_is_refused(addon):
    tunnel = run(addon.http_connect, connect("unlisted.test"))
    nested = run(addon.http_connect, connect("other.test", client_of=tunnel))
    assert nested.response.status_code == 403


def test_no_upstream_tls_is_established_for_a_recorded_tunnel(addon):
    tunnel = run(addon.http_connect, connect("unlisted.test"))
    server = types.SimpleNamespace(address=("unlisted.test", 443), sni=None)
    data = types.SimpleNamespace(
        context=types.SimpleNamespace(client=tunnel.client_conn, server=server),
        establish_server_tls_first=True,
    )
    addon.tls_clienthello(data)
    assert data.establish_server_tls_first is False


def test_the_tunnel_is_forgotten_when_the_client_leaves(addon):
    tunnel = run(addon.http_connect, connect("unlisted.test"))
    addon.client_disconnected(tunnel.client_conn)
    assert not addon.recorded and not addon.tunnels


# Reloading the policy.


def reloading(addon, tmp_path, data):
    """An addon whose policy came from a file in `tmp_path`."""
    path = tmp_path / "policy.compiled.json"
    path.write_bytes(data)
    addon.policy = Policy(data)
    addon.policy_file = str(path)
    addon.policy_sha = hashlib.sha256(data).hexdigest()
    addon.policy_stamp = file_stamp(addon.policy_file)
    return path


def replace(path, data):
    """Like sour: written aside and renamed into place."""
    aside = path.with_name(path.name + ".tmp")
    aside.write_bytes(data)
    aside.replace(path)


def sha(data):
    return hashlib.sha256(data).hexdigest()


OLD = compiled(("ip", "203.0.113.7", [443]))
NEW = compiled(("ip", "203.0.113.8", [443]))


def test_a_new_policy_replaces_the_old_and_is_logged(addon, tmp_path):
    path = reloading(addon, tmp_path, OLD)
    replace(path, NEW)
    addon.reload_policy()
    assert addon.policy.match("203.0.113.8", 443) is not None
    assert addon.policy.match("203.0.113.7", 443) is None
    assert addon.policy_sha == sha(NEW)
    [event] = events(addon)
    assert event == {"event": "policy_reload", "reason": f"{sha(OLD)[:12]} -> {sha(NEW)[:12]}"}
    row = addon.db.connection.execute("SELECT policy_sha256 FROM runs").fetchone()
    assert row[0] == sha(NEW)


def test_requests_after_a_reload_are_decided_by_the_new_policy(addon, tmp_path):
    path = reloading(addon, tmp_path, OLD)
    assert run(addon.requestheaders, request_to("203.0.113.7", 443)).response is None
    replace(path, NEW)
    addon.reload_policy()
    assert run(addon.requestheaders, request_to("203.0.113.7", 443)).response.status_code == 403
    assert run(addon.requestheaders, request_to("203.0.113.8", 443)).response is None


@pytest.mark.parametrize(
    "data",
    [
        b"",
        b"not json",
        b'{"version": 2, "allow": [], "deny": [], "inject": []}',
        b'{"version": 1, "allow": [], "deny": [], "inject": [], "extra": 1}',
        b'{"version": 1, "allow": [{"match": "bogus"}], "deny": [], "inject": []}',
        b"\xff\xfe",
    ],
)
def test_a_bad_file_leaves_the_old_policy_in_force(addon, tmp_path, data):
    path = reloading(addon, tmp_path, OLD)
    replace(path, data)
    addon.reload_policy()
    assert addon.policy.match("203.0.113.7", 443) is not None
    assert addon.policy_sha == sha(OLD)
    [event] = events(addon)
    assert event["event"] == "policy_reload_failed"
    assert run(addon.requestheaders, request_to("203.0.113.7", 443)).response is None


def test_a_file_that_is_gone_leaves_the_old_policy(addon, tmp_path):
    path = reloading(addon, tmp_path, OLD)
    path.unlink()
    addon.reload_policy()
    assert addon.policy_sha == sha(OLD)
    assert addon.policy.match("203.0.113.7", 443) is not None


def test_a_bad_file_is_reported_once_and_a_good_one_after_it_is_loaded(addon, tmp_path):
    path = reloading(addon, tmp_path, OLD)
    replace(path, b"not json")
    addon.reload_policy()
    addon.reload_policy()
    assert [e["event"] for e in events(addon)] == ["policy_reload_failed"]
    replace(path, NEW)
    addon.reload_policy()
    assert [e["event"] for e in events(addon)] == ["policy_reload_failed", "policy_reload"]


def test_the_same_policy_again_is_not_a_reload(addon, tmp_path):
    path = reloading(addon, tmp_path, OLD)
    replace(path, OLD)
    addon.reload_policy()
    addon.reload_policy()
    assert events(addon) == []


INJECTING = compiled(("ip", "203.0.113.7", [443]), inject=[("203.0.113.7", "X-Key")])


def test_new_inject_rules_need_a_way_to_ask_for_their_values(addon, tmp_path):
    path = reloading(addon, tmp_path, OLD)
    assert addon.secrets is None
    replace(path, INJECTING)
    addon.reload_policy()
    assert addon.policy_sha == sha(OLD)
    assert events(addon)[0]["event"] == "policy_reload_failed"


def test_new_inject_rules_are_used_after_a_reload(addon, tmp_path):
    path = reloading(addon, tmp_path, OLD)
    addon.secrets = FakeSecrets({("203.0.113.7", "X-Key"): "hunter2"})
    replace(path, INJECTING)
    addon.reload_policy()
    flow = secure_request()
    run(addon.requestheaders, flow)
    assert flow.request.headers["x-key"] == "hunter2"
    assert "hunter2" not in everything_logged(addon)


def test_the_policy_watcher_survives_errors(addon, tmp_path):
    path = reloading(addon, tmp_path, OLD)
    addon.db.connection.close()  # Logging now fails.
    replace(path, b"not json")

    async def watch():
        with mock.patch("sour_policy.RELOAD_INTERVAL", 0.01):
            task = asyncio.ensure_future(addon.watch_policy())
            await asyncio.sleep(0.1)
            alive = not task.done()
            task.cancel()
            return alive

    assert asyncio.run(watch())
    assert addon.policy_sha == sha(OLD)

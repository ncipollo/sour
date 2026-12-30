import asyncio
import io
import ipaddress
import json
import sqlite3
import types

import pytest
from mitmproxy.test import tflow

from conftest import RUN_ID, compiled, new_db, read_requests
from sour_policy import BlockedAddress, Policy, RequestDb, SourPolicy, read_values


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
    addon.policy = Policy(compiled(("ip", "203.0.113.7", [443], ["GET"])))
    addon.headers = [(ipaddress.ip_address("203.0.113.7"), "X-Key", "hunter2")]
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


@pytest.fixture
def injecting(addon):
    addon.policy = Policy(compiled(("ip", "203.0.113.7", [80, 443]), ("ip", "203.0.113.8", [443])))
    addon.headers = [(ipaddress.ip_address("203.0.113.7"), "X-Key", "hunter2")]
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


def test_reads_one_value_per_rule():
    assert read_values(io.BytesIO(b'["a b", "c"]'), 2) == ["a b", "c"]


@pytest.mark.parametrize(
    "data",
    [b"", b"hunter2", b'["hunter2"', b"\xffhunter2", b'"hunter2"', b"[]", b'["hunter2", "hunter2"]',
     b"[1]", b'[""]', b'["hunter2\\r\\nHost: a"]'],
)
def test_bad_values_are_rejected_without_quoting_them(data):
    with pytest.raises(ValueError) as error:
        read_values(io.BytesIO(data), 1)
    assert "hunter2" not in str(error.value)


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

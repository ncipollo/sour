import asyncio
import io
import json

import pytest
from mitmproxy.test import tflow

from conftest import compiled
from sour_policy import BlockedAddress, Policy, SourPolicy


@pytest.fixture
def addon():
    addon = SourPolicy()
    addon.policy = Policy(compiled(("ip", "203.0.113.7", [80, 443])))
    addon.log_file = io.StringIO()
    return addon


def events(addon):
    return [json.loads(line) for line in addon.log_file.getvalue().splitlines()]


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
    assert "secret" not in addon.log_file.getvalue()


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

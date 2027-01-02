"""Runs a real mitmdump with the addon, against servers on this machine."""

import http.client
import http.server
import json
import shutil
import socket
import sqlite3
import ssl
import socketserver
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

import pytest

from conftest import ADDON_DIR, RUN_ID, compiled, new_db, read_log, read_requests

MITMDUMP = shutil.which("mitmdump", path=str(Path(sys.executable).parent)) or shutil.which(
    "mitmdump"
)
pytestmark = pytest.mark.skipif(not MITMDUMP, reason="mitmdump is not installed")


class Server:
    """A local server that records every connection and request it receives."""

    def __init__(self, tls_context=None):
        self.connections = 0
        self.requests = []
        self.headers = []
        server = self

        class Handler(http.server.BaseHTTPRequestHandler):
            def do_GET(self):
                server.requests.append(self.path)
                server.headers.append(self.headers)
                self.send_response(200)
                self.send_header("content-length", "5")
                self.end_headers()
                self.wfile.write(b"hello")

            def do_POST(self):
                self.rfile.read(int(self.headers["content-length"]))
                self.do_GET()

            def log_message(self, *_):
                pass

        class Listener(http.server.ThreadingHTTPServer):
            def get_request(self):
                connection, address = super().get_request()
                server.connections += 1
                if tls_context:
                    connection = tls_context.wrap_socket(
                        connection, server_side=True, do_handshake_on_connect=False
                    )
                return connection, address

            def handle_error(self, *_):
                pass

        self.listener = Listener(("127.0.0.1", 0), Handler)
        self.port = self.listener.server_address[1]
        threading.Thread(target=self.listener.serve_forever, daemon=True).start()


@pytest.fixture(scope="module")
def upstream_cert(tmp_path_factory):
    directory = tmp_path_factory.mktemp("upstream")
    cert, key = directory / "cert.pem", directory / "key.pem"
    subprocess.run(
        ["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2",
         "-subj", "/CN=localhost", "-addext", "subjectAltName=DNS:localhost,IP:127.0.0.1",
         "-keyout", key, "-out", cert],
        check=True, capture_output=True,
    )
    return cert, key


def mitmdump_command(directory, policy, extra=()):
    path = directory / "policy.json"
    database = directory / "requests.db"
    if not database.exists():
        new_db(database).close()
    if policy is not None:
        path.write_bytes(policy)
    return [
        MITMDUMP, "--listen-host", "127.0.0.1", "--listen-port", "0",
        "--scripts", ADDON_DIR / "sour_policy.py",
        "--set", f"confdir={directory / 'conf'}",
        "--set", f"sour_policy={path}",
        "--set", f"sour_status={directory / 'log.jsonl'}",
        "--set", f"sour_db={database}",
        "--set", f"sour_run={RUN_ID}",
        "--set", "connection_strategy=lazy",
        "--set", "rawtcp=false",
        "--set", "onboarding=false",
        "--set", "stream_large_bodies=1m",
        "--set", "flow_detail=0",
        *extra,
    ]


SECRET = "hunter2-injected"


class Secrets:
    """Answers like sour does on its socket. Change `values`, or set `error`, between requests."""

    def __init__(self, values):
        self.values = dict(values)
        self.error = None
        self.asked = []
        # A short path: a Unix socket's name is limited to about 100 bytes.
        self.directory = tempfile.mkdtemp(prefix="sour-")
        self.path = f"{self.directory}/s.sock"
        secrets = self

        class Handler(socketserver.StreamRequestHandler):
            def handle(self):
                request = json.loads(self.rfile.readline())
                key = (request["host"], request["header"])
                secrets.asked.append(key)
                reply = {"error": secrets.error} if secrets.error else {"value": secrets.values[key]}
                self.wfile.write(json.dumps(reply).encode() + b"\n")

        self.server = socketserver.ThreadingUnixStreamServer(self.path, Handler)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def close(self):
        self.server.shutdown()
        self.server.server_close()
        shutil.rmtree(self.directory, ignore_errors=True)


@pytest.fixture
def proxy(tmp_path, upstream_cert):
    yield from start_proxy(tmp_path, upstream_cert)


def start_proxy(tmp_path, upstream_cert, trusted=True, inject=()):
    """A running proxy. `inject` lists (header, value) pairs for 127.0.0.1."""
    cert, key = upstream_cert
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(cert, key)
    plain, secure, hidden = Server(), Server(context), Server()
    policy = compiled(
        ("ip", "127.0.0.1", [plain.port, secure.port]),
        ("exact", "localhost", [plain.port, hidden.port]),
        inject=[("127.0.0.1", header) for header, _ in inject],
    )
    trust = ["--set", f"ssl_verify_upstream_trusted_ca={cert}"] if trusted else []
    secrets = Secrets({("127.0.0.1", header): value for header, value in inject})
    try:
        yield from run_proxy(tmp_path, policy, trust, (plain, secure, hidden), secrets)
    finally:
        secrets.close()


def run_proxy(tmp_path, policy, trust, upstream, secrets=None):
    """A running proxy in front of the given servers."""
    output = tmp_path / "mitmdump.log"
    asking = ["--set", f"sour_secrets={secrets.path}"] if secrets and secrets.values else []
    with output.open("wb") as captured:
        process = subprocess.Popen(
            mitmdump_command(tmp_path, policy, [*trust, *asking]),
            stdin=subprocess.DEVNULL, stdout=captured, stderr=subprocess.STDOUT,
        )
    log = tmp_path / "log.jsonl"
    deadline = time.monotonic() + 30
    while not (log.exists() and '"ready"' in log.read_text()):
        assert process.poll() is None and time.monotonic() < deadline, "mitmdump did not start"
        time.sleep(0.05)

    class Proxy:
        port = read_log(log)[0]["port"]
        ca = tmp_path / "conf" / "mitmproxy-ca-cert.pem"
        servers = upstream
        asked = secrets

        def curl(self, url, *args, trust_proxy=True):
            command = ["curl", "-sS", "--max-time", "20", "--noproxy", "",
                       "-x", f"http://127.0.0.1:{self.port}", "-w", "\n%{http_code} %{http_connect}"]
            if trust_proxy:
                command += ["--cacert", self.ca]
            return subprocess.run([*command, *args, url], capture_output=True, text=True)

        def events(self):
            with sqlite3.connect(tmp_path / "requests.db") as connection:
                return read_requests(connection)

    yield Proxy()
    process.terminate()
    process.wait(10)


def test_path_rules_apply_to_http_and_https(tmp_path, upstream_cert):
    cert, key = upstream_cert
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(cert, key)
    plain, secure = Server(), Server(context)
    policy = compiled(
        ("ip", "127.0.0.1", [plain.port, secure.port], None, ["/v1/*"]),
    )
    trust = ["--set", f"ssl_verify_upstream_trusted_ca={cert}"]
    for proxy in run_proxy(tmp_path, policy, trust, (plain, secure)):
        for url in (f"http://127.0.0.1:{plain.port}", f"https://127.0.0.1:{secure.port}"):
            assert proxy.curl(f"{url}/v1/a").stdout.startswith("hello")
            for path in ("/v2", "/v1/../v2", "/v1/%2e%2e/v2", "/v1/a%2fb"):
                assert "403 " in proxy.curl(url + path, "--path-as-is").stdout, path
        assert plain.requests == secure.requests == ["/v1/a"]


def test_allowed_http_and_https_succeed(proxy):
    plain, secure, _ = proxy.servers
    assert proxy.curl(f"http://127.0.0.1:{plain.port}/a?q=secret").stdout == "hello\n200 000"
    assert proxy.curl(f"https://127.0.0.1:{secure.port}/b").stdout == "hello\n200 200"
    allowed = [e for e in proxy.events() if e["event"] == "allow" and e.get("status") == 200]
    assert [(e["path"], e["bytes"]) for e in allowed] == [("/a", 5), ("/b", 5)]
    assert "secret" not in str(proxy.events())


def test_denied_hosts_get_403_without_a_connection(proxy):
    _, _, hidden = proxy.servers
    plain = proxy.curl(f"http://127.0.0.1:{hidden.port}/")
    assert "blocked by network policy" in plain.stdout and plain.stdout.endswith("403 000")
    tunnel = proxy.curl(f"https://127.0.0.1:{hidden.port}/")
    assert tunnel.returncode != 0 and tunnel.stdout.endswith("403")
    proxy.curl("http://mitm.it/")
    assert hidden.connections == 0
    assert [e["event"] for e in proxy.events()] == ["deny"] * 3


def test_a_name_that_resolves_to_loopback_is_denied(proxy):
    _, _, hidden = proxy.servers
    result = proxy.curl(f"http://localhost:{hidden.port}/")
    assert result.stdout.endswith("403 000")
    assert hidden.connections == 0
    assert proxy.events()[-1]["reason"] == "resolves to a non-public address"


def test_mismatched_host_header_is_denied(proxy):
    plain, secure, _ = proxy.servers
    for url in (f"http://127.0.0.1:{plain.port}/", f"https://127.0.0.1:{secure.port}/"):
        assert "403 " in proxy.curl(url, "-H", "Host: evil.test").stdout
    assert plain.requests == secure.requests == []


def tunnel_to(proxy, port):
    sock = socket.create_connection(("127.0.0.1", proxy.port), timeout=20)
    sock.sendall(f"CONNECT 127.0.0.1:{port} HTTP/1.1\r\n\r\n".encode())
    assert b" 200 " in sock.recv(4096)
    return sock


def test_mismatched_sni_is_denied(proxy):
    _, secure, _ = proxy.servers
    context = ssl.create_default_context(cafile=proxy.ca)
    context.check_hostname = False
    with context.wrap_socket(tunnel_to(proxy, secure.port), server_hostname="evil.test") as tls:
        tls.sendall(f"GET / HTTP/1.1\r\nHost: 127.0.0.1:{secure.port}\r\n\r\n".encode())
        response = http.client.HTTPResponse(tls)
        response.begin()
        assert response.status == 403
    assert secure.requests == []


def test_raw_tcp_through_connect_is_refused(proxy):
    received = []
    listener = socket.create_server(("127.0.0.1", 0))

    def accept():
        connection, _ = listener.accept()
        received.append(connection.recv(100))

    threading.Thread(target=accept, daemon=True).start()
    plain, _, _ = proxy.servers
    # The plain server's port is allowed, so only the protocol is at issue.
    with tunnel_to(proxy, plain.port) as sock:
        sock.sendall(b"SSH-2.0-test\r\n\x00\x01\x02\r\n\r\n")
        sock.settimeout(5)
        try:
            sock.recv(4096)
        except TimeoutError:
            pass
    assert plain.connections == 0 and received == []


def test_a_client_that_does_not_trust_the_ca_fails(proxy):
    _, secure, _ = proxy.servers
    result = proxy.curl(f"https://127.0.0.1:{secure.port}/", trust_proxy=False)
    assert result.returncode != 0 and "certificate" in result.stderr
    assert secure.requests == []


def test_a_rejected_handshake_is_logged(proxy):
    _, secure, _ = proxy.servers
    # Python rejects the certificate during the handshake. Some curl builds check it afterwards,
    # which the proxy cannot tell apart from a client that simply hangs up.
    with tunnel_to(proxy, secure.port) as sock, pytest.raises(ssl.SSLCertVerificationError):
        ssl.create_default_context().wrap_socket(sock, server_hostname="127.0.0.1")
    assert secure.requests == []
    deadline = time.monotonic() + 5
    while not any(e["event"] == "tls_failed" for e in proxy.events()):
        assert time.monotonic() < deadline
        time.sleep(0.05)


@pytest.mark.parametrize("policy", [None, b"not json", b'{"version": 2, "allow": []}'])
def test_a_bad_policy_stops_mitmdump(tmp_path, policy):
    result = subprocess.run(
        mitmdump_command(tmp_path, policy), stdin=subprocess.DEVNULL, capture_output=True,
        timeout=30,
    )
    assert result.returncode != 0
    assert '"ready"' not in (tmp_path / "log.jsonl").read_text()


def test_unsafe_options_stop_mitmdump(tmp_path):
    command = mitmdump_command(tmp_path, compiled(), ["--set", "ssl_insecure=true"])
    result = subprocess.run(command, stdin=subprocess.DEVNULL, capture_output=True, timeout=30)
    assert result.returncode != 0


@pytest.fixture
def injecting(tmp_path, upstream_cert):
    yield from start_proxy(tmp_path, upstream_cert, inject=[("X-Api-Key", SECRET)])


def assert_not_written(directory):
    for path in directory.rglob("*"):
        if path.is_file():
            assert SECRET.encode() not in path.read_bytes(), path


def test_the_server_gets_the_injected_header(injecting, tmp_path):
    plain, secure, _ = injecting.servers
    url = f"https://127.0.0.1:{secure.port}/"
    assert injecting.curl(url, "-H", "x-api-key: placeholder").stdout == "hello\n200 200"
    assert injecting.curl(url).stdout == "hello\n200 200"
    assert [h.get_all("x-api-key") for h in secure.headers] == [[SECRET], [SECRET]]
    assert injecting.curl(f"http://127.0.0.1:{plain.port}/").stdout == "hello\n200 000"
    assert plain.headers[0].get_all("x-api-key") is None
    assert_not_written(tmp_path)


def test_a_streamed_upload_gets_the_header(injecting, tmp_path):
    _, secure, _ = injecting.servers
    upload = tmp_path / "upload"
    upload.write_bytes(b"x" * (2 << 20))
    result = injecting.curl(
        f"https://127.0.0.1:{secure.port}/", "--data-binary", f"@{upload}",
        "-H", "X-Api-Key: placeholder", "-H", "Expect:",
    )
    assert result.stdout == "hello\n200 200"
    assert secure.headers[0].get_all("x-api-key") == [SECRET]


def test_nothing_is_sent_to_a_server_that_fails_verification(tmp_path, upstream_cert):
    untrusting = start_proxy(tmp_path, upstream_cert, trusted=False, inject=[("X-Api-Key", SECRET)])
    for proxy in untrusting:
        _, secure, _ = proxy.servers
        result = proxy.curl(f"https://127.0.0.1:{secure.port}/")
        assert result.stdout.endswith("502 200")
        assert secure.requests == []
    assert_not_written(tmp_path)


def test_a_fresh_value_is_asked_for_on_each_request(injecting):
    _, secure, _ = injecting.servers
    url = f"https://127.0.0.1:{secure.port}/"
    injecting.curl(url)
    injecting.asked.values[("127.0.0.1", "X-Api-Key")] = "refreshed"
    injecting.curl(url)
    assert [h.get_all("x-api-key") for h in secure.headers] == [[SECRET], ["refreshed"]]
    assert injecting.asked.asked == [("127.0.0.1", "X-Api-Key")] * 2


def test_a_request_without_its_value_never_reaches_the_server(injecting):
    _, secure, _ = injecting.servers
    injecting.asked.error = "cannot inject: the command for header X-Api-Key failed"
    result = injecting.curl(
        f"https://127.0.0.1:{secure.port}/", "-H", "X-Api-Key: placeholder"
    )
    assert result.stdout.endswith("403 200")
    assert secure.requests == []
    reasons = [e["reason"] for e in injecting.events() if e["event"] == "error"]
    assert reasons == [
        "cannot inject X-Api-Key for 127.0.0.1: cannot inject: the command for header X-Api-Key failed"
    ]


def test_a_proxy_told_nowhere_to_ask_stops(tmp_path):
    policy = compiled(("exact", "a.test", [443]), inject=[("a.test", "X-Key")])
    command = mitmdump_command(tmp_path, policy)
    result = subprocess.run(command, stdin=subprocess.DEVNULL, capture_output=True, timeout=30)
    assert result.returncode != 0
    assert '"ready"' not in (tmp_path / "log.jsonl").read_text()


def rewrite(path, data):
    """Like sour: written aside and renamed into place."""
    aside = path.with_name(path.name + ".tmp")
    aside.write_bytes(data)
    aside.replace(path)


def wait_for(condition):
    deadline = time.monotonic() + 15
    while not condition():
        assert time.monotonic() < deadline, "timed out"
        time.sleep(0.1)


def test_a_new_policy_applies_to_the_running_proxy(proxy, tmp_path):
    plain, secure, _ = proxy.servers
    url = f"http://127.0.0.1:{plain.port}/"
    assert proxy.curl(url).stdout == "hello\n200 000"
    path = tmp_path / "policy.json"
    rewrite(path, b"not json")
    wait_for(lambda: "policy_reload_failed" in [e["event"] for e in proxy.events()])
    assert proxy.curl(url).stdout == "hello\n200 000"  # The old policy is in force.
    rewrite(path, compiled(("ip", "127.0.0.1", [secure.port])))
    wait_for(lambda: proxy.curl(url).stdout.endswith("403 000"))
    assert [e["event"] for e in proxy.events()].count("policy_reload") == 1
    assert proxy.curl(f"https://127.0.0.1:{secure.port}/").stdout == "hello\n200 200"
    rewrite(path, compiled(("ip", "127.0.0.1", [plain.port, secure.port])))
    wait_for(lambda: proxy.curl(url).stdout == "hello\n200 000")

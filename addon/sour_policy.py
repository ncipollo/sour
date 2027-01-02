"""The mitmproxy addon that enforces a compiled sour policy.

mitmproxy logs an exception raised by a hook and then carries on with the request, so every hook
here fails closed. The matching rules are the ones in docs/policy.md, and the log format is in
docs/log.md.
"""

import asyncio
import collections
import functools
import hashlib
import inspect
import ipaddress
import json
import os
import re
import sqlite3
from datetime import datetime, timezone

from mitmproxy import ctx, http

BLOCKED = "sour: blocked by network policy"
DENIED = "denied by policy"
METHOD_DENIED = "method not in policy"
PATH_DENIED = "path not in policy"
AMBIGUOUS = "ambiguous path"
RESOLVES_DENIED = "resolves to a denied address"
RESOLVES_PRIVATE = "resolves to a non-public address"
DEFAULT_PORTS = {"http": 80, "https": 443}
LABEL = re.compile(r"[a-z0-9_-]{1,63}")
NAT64 = ipaddress.ip_network("64:ff9b::/96")
TOKEN = re.compile(r"[A-Za-z0-9!#$%&'*+.^_`|~-]+")  # Header names and methods.
HEADER_VALUE = re.compile(r"[ -~]+")
# These answer with the request they received, which would hand an injected value to the client.
ECHO_METHODS = {"CONNECT", "TRACE", "TRACK"}
# sour gives a command 30 seconds, and the rest is for the socket.
SECRET_TIMEOUT = 40
# How often the compiled policy is looked at, for a new one from sour.
RELOAD_INTERVAL = 0.5


# The version of `PRAGMA user_version` that this addon writes. See migrations/.
SCHEMA_VERSION = 1
BUSY_TIMEOUT_MS = 5000
FIELDS = ("method", "scheme", "host", "port", "path", "status", "bytes", "rule", "reason", "sni")


class RequestDb:
    """The request table of ~/.sour/requests.db, which sour created and migrated. Each write is a
    transaction of its own, kept short because it happens on the event loop. Errors are not caught:
    a request that cannot be recorded must not be let through."""

    def __init__(self, connection, run_id):
        version = connection.execute("PRAGMA user_version").fetchone()[0]
        if version != SCHEMA_VERSION:
            raise ValueError(f"the request database has schema version {version}")
        self.connection = connection
        self.run_id = run_id

    @classmethod
    def open(cls, path, run_id):
        connection = sqlite3.connect(path, timeout=BUSY_TIMEOUT_MS / 1000, isolation_level=None)
        connection.execute(f"PRAGMA busy_timeout = {BUSY_TIMEOUT_MS}")
        connection.execute("PRAGMA journal_mode = WAL")
        return cls(connection, run_id)

    def record(self, ts, event, fields):
        unknown = set(fields) - set(FIELDS)
        if unknown:
            raise ValueError(f"unknown fields {sorted(unknown)}")
        columns = ["run_id", "ts", "event", *fields]
        marks = ", ".join("?" for _ in columns)
        self.connection.execute(
            f"INSERT INTO requests ({', '.join(columns)}) VALUES ({marks})",
            [self.run_id, ts, event, *fields.values()],
        )

    def policy_loaded(self, sha256):
        self.connection.execute(
            "UPDATE runs SET policy_sha256 = ? WHERE run_id = ?", (sha256, self.run_id)
        )


class BlockedAddress(OSError):
    """A name led to an address that may not be contacted."""

    def __init__(self, reason):
        super().__init__(f"{BLOCKED}: the name {reason}")
        self.reason = reason


def parse_host(host):
    """Normalizes a host as it appears on the wire. Returns a name, an address, or None."""
    if not host.isascii() or "%" in host:
        return None
    try:
        if host.startswith("["):
            return ipaddress.IPv6Address(host[1:-1]) if host.endswith("]") else None
        if ":" in host:
            return ipaddress.IPv6Address(host)
        name = host.removesuffix(".").lower()
        if len(name) > 253 or not all(LABEL.fullmatch(part) for part in name.split(".")):
            return None
        last = name.rsplit(".", 1)[-1]
        # Resolvers read names ending in a number (127.1, 0x7f000001) as IPv4 addresses.
        if re.fullmatch(r"0x[0-9a-f]*|[0-9]+", last):
            return ipaddress.IPv4Address(name)
        return name
    except ValueError:
        return None


def embedded_ipv4(address):
    """The IPv4 address that an IPv6 address stands for, or the address itself."""
    if address.version == 6:
        if address.ipv4_mapped:
            return address.ipv4_mapped
        if address in NAT64:
            return ipaddress.IPv4Address(address.packed[-4:])
    return address


def is_public(address):
    address = embedded_ipv4(ipaddress.ip_address(address))
    if address.version == 6 and address.is_site_local:
        return False
    return address.is_global and not address.is_multicast


Rule = collections.namedtuple("Rule", "kind host ports methods paths")
# A path that a server could read in more than one way.
UNCLEAR = object()


def decode_path(path):
    """Percent-decodes once, or returns None for what has no single reading."""
    if not all("!" <= c <= "~" and c != "#" for c in path):
        return None
    first, *parts = path.split("%")
    decoded = [first]
    for part in parts:
        if not re.fullmatch(r"[0-9a-fA-F]{2}", part[:2]):
            return None
        byte = int(part[:2], 16)
        if byte == ord("/") or byte > 127:
            return None
        decoded += [chr(byte), part[2:]]
    return "".join(decoded)


def is_plain(path):
    """No dot segments, repeated slashes, backslashes, `;` parameters, leftover `%` or
    characters outside printable ASCII."""
    if not path.startswith("/") or not all(" " <= c <= "~" and c not in "\\;%" for c in path):
        return False
    rest = path[1:]
    return not rest or all(s not in ("", ".", "..") for s in rest.removesuffix("/").split("/"))


def read_path(target):
    """The decoded path of a request target, without the query. None if none is asked about."""
    if target is None:
        return None
    path = decode_path(target.partition("?")[0])
    return path if path is not None and is_plain(path) else UNCLEAR


def is_pattern(pattern):
    if type(pattern) is not str:
        return False
    literal = pattern[:-1] if pattern.endswith("/*") else pattern
    return is_plain(literal) and not any(c in literal for c in "*?#")


def path_covered(pattern, path):
    return path.startswith(pattern[:-1]) if pattern.endswith("*") else path == pattern


def path_denied(pattern, path):
    """Broader than `path_covered`: many servers ignore case or a trailing slash."""
    pattern, path = pattern.lower(), path.lower()
    other = path[:-1] if path.endswith("/") else path + "/"
    return path_covered(pattern, path) or path_covered(pattern, other)


def allows_path(rule, path):
    return rule.paths is None or path is None or any(path_covered(p, path) for p in rule.paths)


def denies_path(rule, path):
    """Without a path, only a rule for every path counts."""
    if rule.paths is None:
        return True
    return path is not None and any(path_denied(p, path) for p in rule.paths)


def reaches(rule, host, port):
    """Whether the rule is about this host and port."""
    if rule.ports is not None and port not in rule.ports:
        return False
    if rule.kind == "any":
        return isinstance(host, str)  # Names only, never an address.
    if rule.kind == "subdomain":
        return isinstance(host, str) and host.endswith("." + rule.host)
    return host == rule.host


class Policy:
    """The compiled policy. Anything unexpected in it is an error."""

    def __init__(self, data):
        document = json.loads(data)
        if set(document) != {"version", "allow", "deny", "inject"} or type(document["version"]) is not int:
            raise ValueError("not a compiled policy")
        if document["version"] != 1:
            raise ValueError("unsupported policy version")
        self.rules = [self._rule(rule) for rule in document["allow"]]
        self.denials = [self._rule(rule, any_port=True) for rule in document["deny"]]
        self.injections = [self._injection(rule) for rule in document["inject"]]
        # The names as the compiled policy spells them, which is how sour knows the rules.
        self.injection_hosts = [rule["host"] for rule in document["inject"]]

    @staticmethod
    def _rule(rule, any_port=False):
        if set(rule) != {"match", "host", "ports", "methods", "paths"}:
            raise ValueError("unexpected keys in a rule")
        kind, host, ports = rule["match"], parse_host(rule["host"]), rule["ports"]
        if kind == "any":
            # Only an `allow` rule may name every host.
            if any_port or rule["host"] != "*":
                raise ValueError("invalid host in a rule")
            host = "*"
        else:
            expected = {"exact": str, "subdomain": str, "ip": ipaddress._BaseAddress}
            if not isinstance(host, expected[kind]):
                raise ValueError("invalid host in a rule")
        every_port = any_port and ports is None
        if not every_port and (
            not ports or not all(type(p) is int and 0 < p < 65536 for p in ports)
        ):
            raise ValueError("invalid ports in a rule")
        methods = rule["methods"]
        if methods is not None and (
            type(methods) is not list
            or not methods
            or not all(TOKEN.fullmatch(m) and m == m.upper() != "CONNECT" for m in methods)
        ):
            raise ValueError("invalid methods in a rule")
        paths = rule["paths"]
        if paths is not None and (
            type(paths) is not list or not paths or not all(map(is_pattern, paths))
        ):
            raise ValueError("invalid paths in a rule")
        return Rule(kind, host, ports, methods, paths)

    @staticmethod
    def _injection(rule):
        if set(rule) != {"host", "header"}:
            raise ValueError("unexpected keys in an inject rule")
        host, header = parse_host(rule["host"]), rule["header"]
        if host is None or not TOKEN.fullmatch(header):
            raise ValueError("invalid inject rule")
        return host, header

    def match(self, host, port, method=None, path=None):
        """Returns the rule that allows the access, as text, or None to deny it.

        Without a method or a path, as for a CONNECT, the question is whether any could be
        allowed. `path` is the request target as sent.
        """
        host = parse_host(host)
        if method is not None:
            if not TOKEN.fullmatch(method):
                return None
            method = None if method.upper() == "CONNECT" else method.upper()
        path = read_path(path)
        if path is UNCLEAR:
            if self.has_path_rules(host, port):
                return None
            path = None
        denies = [r for r in self.denials if reaches(r, host, port) and denies_path(r, path)]
        if host is None or any(rule.methods is None for rule in denies):
            return None
        denied = {m for rule in denies for m in rule.methods or ()}
        for rule in self.rules:
            if not (reaches(rule, host, port) and allows_path(rule, path)):
                continue
            if method is not None:
                if method in denied or (rule.methods is not None and method not in rule.methods):
                    continue
            elif rule.methods is not None and denied.issuperset(rule.methods):
                continue
            return f"*.{rule.host}" if rule.kind == "subdomain" else str(rule.host)
        return None

    def has_path_rules(self, host, port):
        """Whether any rule for this parsed host and port names paths."""
        rules = self.rules + self.denials
        return any(rule.paths is not None and reaches(rule, host, port) for rule in rules)

    def denies(self, host, port, method=None, path=None):
        """Whether a `deny` rule covers a parsed host. Without a method or path, only one that
        covers every method or path counts. `path` has been through `read_path`."""
        return any(
            reaches(rule, host, port)
            and (rule.methods is None or method in rule.methods)
            and denies_path(rule, None if path is UNCLEAR else path)
            for rule in self.denials
        )

    def refusal(self, host, port, method=None, path=None):
        """Why an access that `match` rejected is not allowed."""
        parsed = parse_host(host)
        if read_path(path) is UNCLEAR and self.has_path_rules(parsed, port):
            return AMBIGUOUS
        if self.denies(parsed, port, method, read_path(path)):
            return DENIED
        if path is not None and self.match(host, port, method):
            return PATH_DENIED
        if method is not None:
            return METHOD_DENIED if self.match(host, port) else "not in policy"
        # A tunnel is also refused when method-limited denies leave nothing to allow.
        listed = any(reaches(rule, parsed, port) for rule in self.rules)
        denied = any(reaches(rule, parsed, port) for rule in self.denials)
        return DENIED if listed and denied else "not in policy"

    def address_refusal(self, address, port, method=None, path=None):
        """Why a resolved address may not be contacted, or None: it must not be denied, and be
        public or listed itself."""
        parsed = ipaddress.ip_address(address)
        for form in (parsed, embedded_ipv4(parsed)):
            unclear = read_path(path) is UNCLEAR and self.has_path_rules(form, port)
            if unclear or self.denies(form, port, method, read_path(path)):
                return RESOLVES_DENIED
        if is_public(address) or self.match(address, port, method, path) is not None:
            return None
        return RESOLVES_PRIVATE

    def lookup_refusal(self, results, port, method=None, path=None):
        """The first refusal among the results of `getaddrinfo`, or None."""
        refusals = (self.address_refusal(r[4][0], port, method, path) for r in results)
        return next(filter(None, refusals), None)


def file_stamp(path):
    """Changes whenever the file is replaced or rewritten. sour renames a new file into place."""
    try:
        stat = os.stat(path)
    except OSError:
        return None
    return stat.st_ino, stat.st_mtime_ns, stat.st_size


class SecretUnavailable(Exception):
    """A value cannot be had. The message is safe to log: it never holds a value."""


class SecretClient:
    """Asks sour for the value of an inject rule, each time a request needs it. One line each way
    over a Unix socket that only this user can open: see src/feature/secrets/server.rs."""

    def __init__(self, path):
        self.path = path

    async def fetch(self, host, header):
        try:
            return await asyncio.wait_for(self.ask(host, header), SECRET_TIMEOUT)
        except SecretUnavailable:
            raise
        except asyncio.TimeoutError:
            raise SecretUnavailable("sour did not answer in time") from None
        except (OSError, ValueError, EOFError):
            raise SecretUnavailable("sour cannot be reached") from None

    async def ask(self, host, header):
        reader, writer = await asyncio.open_unix_connection(self.path)
        try:
            writer.write(json.dumps({"host": host, "header": header}).encode() + b"\n")
            await writer.drain()
            reply = json.loads(await reader.readline())
        finally:
            writer.close()
        return self.value_of(reply)

    @staticmethod
    def value_of(reply):
        """The value in a reply. Nothing here may quote the reply, which can hold the value."""
        if type(reply) is not dict:
            raise SecretUnavailable("sour gave an answer that is not understood")
        if set(reply) == {"value"} and type(reply["value"]) is str:
            if not HEADER_VALUE.fullmatch(reply["value"]):
                raise SecretUnavailable("sour gave a value that is not a header value")
            return reply["value"]
        message = reply.get("error") if set(reply) == {"error"} else None
        if type(message) is str and HEADER_VALUE.fullmatch(message):
            raise SecretUnavailable(message[:200])
        raise SecretUnavailable("sour gave an answer that is not understood")


def wire_host(host):
    # mitmproxy decodes punycode names to Unicode; match what was actually sent.
    return host if host.isascii() else host.encode("idna").decode("ascii")


def access_method(request):
    """The method the policy is asked about: None for a CONNECT."""
    # Not `request.method`, whose Unicode uppercasing turns other characters into ASCII ones.
    method = request.data.method.decode("ascii", "replace").upper()
    return None if method == "CONNECT" else method


def access_path(request):
    """The request target the policy is asked about: None for a CONNECT, which has none."""
    if access_method(request) is None:
        return None
    return request.data.path.decode("ascii", "replace")


def block(flow):
    """Stops an HTTP request, with an explanation where that is possible."""
    request = flow.request
    if request.stream:
        # mitmproxy cannot answer a request whose body it is streaming.
        flow.kill()
        return
    message = f"{BLOCKED}: {request.host!r} port {request.port}\n"
    flow.response = http.Response.make(403, message, {"content-type": "text/plain"})


def stop(target):
    """Blocks whatever a failed hook was handling: a flow, or connection data."""
    if isinstance(target, http.HTTPFlow):
        if target.response is None or target.request.method == "CONNECT":
            block(target)
        elif target.killable:
            target.kill()
        return
    server = getattr(target, "server_conn", None) or getattr(target, "server", None)
    if server is None and hasattr(target, "context"):
        server = target.context.server
    if server is not None:
        server.error = BLOCKED
    for message in getattr(target, "messages", []):
        message.content = b""
    if getattr(target, "killable", False):
        target.kill()


def fail_closed(hook):
    def failed(self, target, error):
        try:
            # Only the type: messages can quote headers.
            self.log("error", reason=f"{hook.__name__}: {type(error).__name__}")
        finally:
            stop(target)

    if inspect.iscoroutinefunction(hook):

        async def wrapper(self, target):
            try:
                await hook(self, target)
            except Exception as error:
                failed(self, target, error)

    else:

        def wrapper(self, target):
            try:
                hook(self, target)
            except Exception as error:
                failed(self, target, error)

    return functools.wraps(hook)(wrapper)


class SourPolicy:
    def __init__(self):
        self.policy = None  # Until it is loaded, everything is denied.
        self.status_file = None  # Where sour learns that the proxy is ready, or why it is not.
        self.db = None
        self.tunnels = {}  # Client connection id -> the destination its CONNECT was allowed.
        self.recorded = set()  # Clients whose tunnel was accepted only to see what it requests.
        self.secrets = None  # Where the values to inject come from, if sour serves them.
        self.policy_file = None  # The compiled policy that sour rewrites when the policy changes.
        self.policy_sha = None  # Of the bytes that `self.policy` was made from.
        self.policy_stamp = None  # What the file looked like when it was last read.
        self.watcher = None

    def load(self, loader):
        loader.add_option("sour_policy", str, "", "Path of the compiled policy.")
        loader.add_option("sour_status", str, "", "Path of the file that reports readiness.")
        loader.add_option("sour_secrets", str, "", "Path of the socket that serves injected values.")
        loader.add_option("sour_db", str, "", "Path of the request database.")
        loader.add_option("sour_run", str, "", "The run that requests belong to.")

    def running(self):
        try:
            self.start()
        except BaseException as error:
            try:
                self.log("error", reason=f"cannot start: {type(error).__name__}: {error}")
            finally:
                print(f"sour: cannot start the policy addon: {error}", flush=True)
                # Exit at once, rather than serve without a policy.
                os._exit(1)

    def start(self):
        options = ctx.options
        self.status_file = open(options.sour_status, "a", encoding="utf-8")
        if options.sour_db:
            self.db = RequestDb.open(options.sour_db, options.sour_run)
        weakened = [
            name
            for name in ("ignore_hosts", "allow_hosts", "tcp_hosts", "udp_hosts",
                         "ssl_insecure", "rawtcp", "onboarding")
            if getattr(options, name)
        ]
        if weakened or list(options.mode) != ["regular"]:
            raise ValueError(f"unsafe proxy options: {weakened or options.mode}")
        self.policy_file = options.sour_policy
        self.policy_stamp = file_stamp(self.policy_file)
        with open(self.policy_file, "rb") as file:
            data = file.read()
        self.policy = Policy(data)
        self.policy_sha = hashlib.sha256(data).hexdigest()
        if options.sour_secrets:
            self.secrets = SecretClient(options.sour_secrets)
        elif self.policy.injections:
            raise ValueError("the policy injects headers but there is nowhere to ask for them")
        self.guard_resolver(asyncio.get_running_loop())
        addresses = ctx.master.addons.get("proxyserver").listen_addrs()
        if not addresses or not all(ipaddress.ip_address(a[0]).is_loopback for a in addresses):
            raise ValueError("the proxy is not listening on loopback only")
        self.log("ready", policy_sha256=self.policy_sha, port=addresses[0][1])
        self.watcher = asyncio.get_running_loop().create_task(self.watch_policy())

    async def watch_policy(self):
        """Loads a new compiled policy when sour writes one. It never ends, and nothing that goes
        wrong here may end it or change the policy in force."""
        while True:
            await asyncio.sleep(RELOAD_INTERVAL)
            try:
                self.reload_policy()
            except Exception:  # Not even the log can be written: the policy stays.
                pass

    def reload_policy(self):
        """Swaps in the policy in the file, if it changed and is valid. Otherwise the old one stays
        in force, and the failure is logged. The new one is built in full before it replaces the old
        one, so no request sees a half-loaded policy."""
        stamp = file_stamp(self.policy_file)
        if stamp == self.policy_stamp:
            return
        self.policy_stamp = stamp
        try:
            with open(self.policy_file, "rb") as file:
                data = file.read()
            sha = hashlib.sha256(data).hexdigest()
            if sha == self.policy_sha:
                return
            policy = Policy(data)
            if policy.injections and self.secrets is None:
                raise ValueError("the policy injects headers but there is nowhere to ask for them")
        except Exception as error:
            # Only what this addon wrote, or the type: a message can quote the file.
            reason = str(error) if isinstance(error, ValueError) else type(error).__name__
            self.log("policy_reload_failed", reason=reason[:200])
            return
        old, self.policy, self.policy_sha = self.policy_sha, policy, sha
        self.log("policy_reload", policy_sha256=sha, reason=f"{old[:12]} -> {sha[:12]}")

    def guard_resolver(self, loop):
        """Checks addresses at the moment they are looked up for a connection, so that a name
        cannot lead to the host or the local network."""
        resolve = loop.getaddrinfo

        async def guarded(host, port, **options):
            results = await resolve(host, port, **options)
            reason = self.policy.lookup_refusal(results, port)
            if reason:
                raise BlockedAddress(reason)
            return results

        loop.getaddrinfo = guarded

    def log(self, event, **fields):
        time = datetime.now(timezone.utc).isoformat(timespec="milliseconds")
        if event == "error":
            # Before the database, which may be what failed, so that sour hears why.
            self.report(time, event, fields)
        self.record(time, event, fields)
        if event == "ready":
            # Only once the database has taken the policy: sour starts the VM on this line.
            self.report(time, event, fields)

    def report(self, time, event, fields):
        if self.status_file is not None:
            line = {"ts": time, "event": event, **fields}
            self.status_file.write(json.dumps(line) + "\n")
            self.status_file.flush()

    def record(self, time, event, fields):
        if self.db is None:
            return
        if event == "ready":
            self.db.policy_loaded(fields["policy_sha256"])
            return
        if event == "policy_reload":
            # The run's row holds the policy in force, and this row says what replaced what.
            fields = dict(fields)
            self.db.policy_loaded(fields.pop("policy_sha256"))
        self.db.record(time, event, fields)

    def log_flow(self, event, flow, **fields):
        request = flow.request
        path = "" if request.method == "CONNECT" else re.split(r"[?#]", request.path)[0]
        self.log(
            event,
            method=request.method,
            scheme=None if request.method == "CONNECT" else request.scheme,
            host=request.host,
            port=request.port,
            path=path[:2048],
            **fields,
        )

    def refusal(self, flow):
        """Why the request's destination is not allowed, or None with the matching rule."""
        request = flow.request
        host, port = wire_host(request.host), request.port
        method, path = access_method(request), access_path(request)
        rule = self.policy and self.policy.match(host, port, method, path)
        if not rule:
            if not self.policy:
                return "not in policy", None
            return self.policy.refusal(host, port, method, path), None
        tunnel = self.tunnels.get(flow.client_conn.id)
        if request.method == "CONNECT":
            return ("CONNECT inside a tunnel" if tunnel else None), rule
        destination = (parse_host(host), port)
        if tunnel and tunnel != destination:
            return "differs from the CONNECT destination", None
        if not self.names_match(request, destination):
            return "Host header names another destination", None
        sni = flow.client_conn.sni
        if sni and parse_host(wire_host(sni)) != destination[0]:
            return "TLS server name differs from the destination", None
        return None, rule

    @staticmethod
    def names_match(request, destination):
        headers = request.headers.get_all("host")
        if len(headers) > 1:
            return False
        default = DEFAULT_PORTS.get(request.scheme)
        for authority in filter(None, [*headers, request.authority]):
            parts = re.fullmatch(r"(\[[^\]]*\]|[^:]*)(?::([0-9]{1,5}))?", authority)
            if not parts:
                return False
            named = (parse_host(wire_host(parts[1])), int(parts[2] or default or 0))
            if named != destination:
                return False
        return True

    async def decide(self, flow):
        """Allows or blocks a request, logging a denial. Returns whether it is allowed."""
        reason, rule = self.refusal(flow)
        if reason is None and flow.client_conn.id in self.recorded:
            # Nothing in a tunnel that was accepted for recording is ever allowed, whatever it names.
            reason, rule = "differs from the CONNECT destination", None
        if reason is None:
            # Only now that the name is allowed may it be looked up.
            try:
                loop = asyncio.get_running_loop()
                results = await loop.getaddrinfo(flow.request.host, flow.request.port)
                # The connection-level check in the resolver knows nothing of the request.
                method, path = access_method(flow.request), access_path(flow.request)
                reason = self.policy.lookup_refusal(results, flow.request.port, method, path)
            except BlockedAddress as blocked:
                reason = blocked.reason
            except OSError:
                pass  # Connecting will fail and report it.
        if reason is None:
            flow.metadata["sour_rule"] = rule
            return True
        flow.metadata.pop("sour_rule", None)
        flow.metadata["sour_denied"] = True
        self.log_flow("deny", flow, status=403, reason=reason)
        block(flow)
        return False

    async def inject(self, flow):
        """Adds the secret headers to an allowed request, replacing any the client sent. Each value
        is asked for now, so that one refreshed on the host is used. A request that cannot get
        one is blocked, and never goes out with a placeholder or an old value."""
        request = flow.request
        # mitmproxy connects with TLS, and verifies the server, for exactly the https requests.
        if request.scheme != "https" or request.method.upper() in ECHO_METHODS:
            return
        if flow.metadata.get("sour_injected"):
            return  # `requestheaders` came first, and the headers are still there.
        destination = parse_host(wire_host(request.host))
        rules = zip(self.policy.injections, self.policy.injection_hosts)
        for (host, header), name in rules:
            if host != destination:
                continue
            try:
                value = await self.secrets.fetch(name, header)
            except SecretUnavailable as error:
                self.refuse_injection(flow, name, header, error)
                return
            # HTTP/2 allows only lowercase names.
            request.headers[header.lower() if request.is_http2 else header] = value
        flow.metadata["sour_injected"] = True

    def refuse_injection(self, flow, host, header, error):
        self.log("error", reason=f"cannot inject {header} for {host}: {error}")
        flow.metadata.pop("sour_rule", None)
        flow.metadata["sour_denied"] = True
        # Without it, a request that was streamed would go on with what the client sent.
        block(flow)

    def records_paths(self, flow):
        """Whether a refused CONNECT is accepted locally, so that the requests in it can be
        recorded. Only for a name on port 443 that the policy does not list, and never inside a
        tunnel. Hosts that a `deny` rule covers are still refused at the CONNECT."""
        request = flow.request
        if self.policy is None or flow.client_conn.id in self.tunnels:
            return False
        if request.method != "CONNECT" or request.port != 443:
            return False
        if not isinstance(parse_host(wire_host(request.host)), str):
            return False  # An address, or a name that is not valid.
        return self.refusal(flow)[0] == "not in policy"

    @fail_closed
    async def http_connect(self, flow):
        if self.records_paths(flow):
            # No lookup and no upstream connection: every request inside is refused in `decide`.
            self.log_flow("deny", flow, reason="not in policy")
            destination = parse_host(wire_host(flow.request.host)), flow.request.port
            self.tunnels[flow.client_conn.id] = destination
            self.recorded.add(flow.client_conn.id)
            return
        if await self.decide(flow):
            destination = parse_host(wire_host(flow.request.host)), flow.request.port
            self.tunnels[flow.client_conn.id] = destination
            self.log_allowed(flow, None, None)

    @fail_closed
    async def requestheaders(self, flow):
        # Injected here already: a streamed request is sent before the `request` hook.
        if await self.decide(flow):
            await self.inject(flow)

    @fail_closed
    async def request(self, flow):
        if not flow.metadata.get("sour_denied") and await self.decide(flow):
            await self.inject(flow)

    @fail_closed
    def response(self, flow):
        length = flow.response.headers.get("content-length", "")
        if flow.response.raw_content is not None:
            size = len(flow.response.raw_content)
        else:
            size = int(length) if length.isdecimal() else None
        self.log_allowed(flow, flow.response.status_code, size)

    @fail_closed
    def error(self, flow):
        self.log_allowed(flow, None, None)

    def log_allowed(self, flow, status, size):
        rule = flow.metadata.pop("sour_rule", None)
        if rule is not None:
            self.log_flow("allow", flow, status=status, bytes=size, rule=rule)

    def client_disconnected(self, client):
        self.tunnels.pop(client.id, None)
        self.recorded.discard(client.id)

    @fail_closed
    def server_connect(self, data):
        """Every outbound connection passes here, however mitmproxy came to open it."""
        host, port = data.server.address[:2]
        if not (self.policy and self.policy.match(wire_host(host), port)):
            data.server.error = BLOCKED
            denied = self.policy and self.policy.denies(parse_host(wire_host(host)), port)
            reason = DENIED if denied else "connection not in policy"
            self.log("deny", host=host, port=port, reason=reason)

    @fail_closed
    def server_connect_error(self, data):
        error = data.server.error or ""
        for reason in (RESOLVES_DENIED, RESOLVES_PRIVATE):
            if reason in error:
                host, port = data.server.address[:2]
                self.log("deny", host=host, port=port, reason=reason)

    @fail_closed
    def tls_clienthello(self, data):
        if data.context.client.id in self.recorded:
            # The certificate comes from the name the client asked for. Nothing is contacted.
            data.establish_server_tls_first = False
        # Send the authorized name upstream, not whatever name the client asked for.
        data.context.server.sni = data.context.server.address[0]

    @fail_closed
    def tls_failed_client(self, data):
        # The connection just fails. It is never passed through without interception.
        host, port = (data.context.server.address or (None, None))[:2]
        self.log("tls_failed", host=host, port=port, sni=data.conn.sni)

    def refuse_protocol(self, flow, protocol):
        address = flow.server_conn.address or (None, None)
        self.log("blocked_protocol", host=address[0], port=address[1], reason=protocol)
        stop(flow)

    @fail_closed
    def tcp_start(self, flow):
        self.refuse_protocol(flow, "tcp")

    @fail_closed
    def udp_start(self, flow):
        self.refuse_protocol(flow, "udp")

    @fail_closed
    def dns_request(self, flow):
        self.refuse_protocol(flow, "dns")

    # mitmproxy does not check for a killed flow after tcp_start, so the data is dropped too.
    @fail_closed
    def tcp_message(self, flow):
        flow.messages[-1].content = b""

    @fail_closed
    def udp_message(self, flow):
        flow.messages[-1].content = b""


addons = [SourPolicy()]

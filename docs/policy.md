# Network policy

A policy file says which destinations a VM may reach. Everything it does not
list is denied, and there is no "allow all" switch.

```toml
version = 1

[[allow]]
host = "github.com"

[[allow]]
host = "*.githubusercontent.com"
ports = [443]
```

Check a file, and optionally a destination, with:

```sh
sour policy check policy.toml
sour policy check policy.toml --host example.com:80
sour policy check policy.toml --host api.github.com --method POST
```

The command exits 0 when the file is valid, whether the destination is allowed or
denied; it prints `allow` or `deny`. It exits 1 with a one-line message when the
file or the destination is invalid. The port defaults to 443. Without `--method`,
the answer is whether any method could be allowed.

## Format

| Key | Required | Meaning |
|---|---|---|
| `version` | yes | Must be `1`. |
| `allow` | no | A list of rules. With none, everything is denied. |
| `allow.host` | yes | A hostname, `*.` followed by a hostname, or an IP address. |
| `allow.ports` | no | Ports from 1 to 65535. Defaults to `[443]`. |
| `allow.methods` | no | HTTP [methods](#methods), such as `["GET", "HEAD"]`. Defaults to all. |
| `deny` | no | A list of [exceptions](#deny-rules) to the `allow` rules. |
| `deny.host` | yes | A hostname, `*.` followed by a hostname, or an IP address. |
| `deny.ports` | no | Ports from 1 to 65535. Defaults to **all ports**. |
| `deny.methods` | no | HTTP [methods](#methods). Defaults to all. |
| `inject` | no | A list of [headers to add](#injecting-secrets) to requests. |
| `inject.host` | yes | An exact hostname or IP address that some `allow` rule covers. |
| `inject.header` | yes | The header to set. |
| `inject.value` | yes | The header's value, with at least one reference to a secret. |
| `env` | no | A table of [environment variables](#environment-variables) to set in the VM. |

Unknown keys are errors. Plain HTTP on port 80 has to be listed explicitly.

## Matching rules

A destination is a host and a port. It is allowed when some `allow` rule lists the
port and covers the host, and no `deny` rule does.

Hosts, in the policy and in requests, are normalized like this:

1. An IPv6 address, with or without brackets, is compared by value.
2. Otherwise one trailing dot is removed and ASCII letters are lowercased.
3. What is left must be at most 253 characters of `.`-separated labels, each 1 to
   63 characters from `a-z`, `0-9`, `-` and `_`.
4. If the last label is a number (all digits, or `0x` followed by hex digits), the
   host must be a dotted-quad IPv4 address without leading zeros. This rejects
   spellings such as `127.1` or `2130706433`.

A destination that fails these steps is denied.

Internationalized names are accepted in the policy and by `--host`, and converted
to punycode. Requests are matched as they appear on the wire, so a host with
non-ASCII characters in a request is denied.

| Rule `host` | Covers |
|---|---|
| `example.com` | `example.com` only |
| `*.example.com` | names with one or more labels before `example.com`, not `example.com` itself |
| `203.0.113.7` | that address only |

A wildcard must be the whole leftmost label, and what follows it must have at
least two labels, so `*.com` is rejected. IP addresses are denied unless listed;
a name rule never covers an address. Matching is on the text of the request
only: no name is resolved.

## Deny rules

A `deny` rule carves an exception out of an `allow` rule, such as one host under a
wildcard:

```toml
version = 1

[[allow]]
host = "*.google.com"

[[deny]]
host = "mail.google.com"
```

- A matching `deny` always beats an `allow`, whatever their order or how specific
  they are.
- Without `ports` it covers every port, unlike `allow`, which defaults to 443.
- `host` follows the same rules as in `allow`, so `*.example.com` does not deny
  `example.com` itself.
- Denying an IP address also refuses a name that resolves to it, including its
  IPv4-mapped and NAT64 forms. Denying a name does not deny its addresses: another
  allowed name may lead to the same server.
- There is still no "allow all": anything no `allow` rule covers is denied.

## Methods

`methods` limits a rule to some HTTP methods, for example to make an API
read-only:

```toml
version = 1

[[allow]]
host = "api.github.com"
methods = ["GET", "HEAD"]
```

- Without `methods`, a rule covers every method. An empty list is an error.
- Names are compared without case. `HEAD` and `OPTIONS` are not implied by `GET`.
- A request is allowed when **some** `allow` rule covers its host, port and method,
  and **no** `deny` rule does.
- `CONNECT` cannot be listed. A tunnel is opened if any method could be allowed, and
  each request inside it is checked. A `deny` limited to some methods therefore does
  not block the tunnel.
- A denied request gets `403` and no [injected](#injecting-secrets) header.

This limits the method of a request, not what the server does with it:

- A WebSocket starts with a `GET`, and its messages are not inspected, so an API
  that accepts writes over a WebSocket is not read-only.
- Some APIs change data on a `GET`, or let a header such as
  `X-HTTP-Method-Override` replace the method. Prefer a key that is itself
  read-only.

## Addresses on the host and local network

The proxy runs on your Mac, so the policy addon also checks where a name leads. A
name that resolves to a loopback, link-local, private or otherwise non-public
address is denied unless that address is itself listed for the port:

```toml
[[allow]]
host = "registry.internal.example"

[[allow]]
host = "10.1.2.3" # where the name above points
```

This does not recognize your Mac's own public addresses, if it has any.

## Environment variables

`sour run` sets the variables in `[env]` in the VM, for example placeholders for tools that refuse to
start without a key:

```toml
version = 1

[env]
GITHUB_TOKEN = "placeholder"
```

- **Everything in the VM can read them.** Do not put real keys here: see
  [Injecting secrets](#injecting-secrets).
- Values are literal. There are no `env:` or `cmd:` references, and a value containing `${{` is
  rejected, as is one with a control character.
- Names match `[A-Za-z_][A-Za-z0-9_]*`. The proxy and CA bundle variables that `sour` sets cannot
  be replaced.
- They are set once the VM answers, before `sour: VM ready`, in shells started from then on. A
  program started without a shell does not get them.
- If they cannot be set, the run stops. They need the Tart guest agent: without it they are not set,
  and `VM ready` is never printed.

## Injecting secrets

A key stored in the VM can be read by anything running there. Instead, the proxy
on your Mac can add it to requests, so the VM never holds it.

```toml
version = 1

[[allow]]
host = "api.github.com"

[[inject]]
host = "api.github.com"
header = "Authorization"
value = "Bearer ${{cmd:gh auth token}}"
```

`value` is text around one or more references:

| Reference | Replaced with |
|---|---|
| `${{env:NAME}}` | The environment variable `NAME` of the `sour` process. |
| `${{cmd:...}}` | The output of the rest, run with `/bin/bash -c`, without trailing newlines. |

**A policy with `cmd:` runs code on your Mac, with your permissions.** Read a
policy someone else wrote as you would read their shell script before you
`sour run` it. `sour policy check` runs no commands and reads no variables.

A reference ends at the first `}}`, so a command cannot contain `}}`. A value
without a reference is rejected, to keep keys out of policy files. The text and
every referenced value must be printable ASCII on one line.

References are resolved once, when a run starts, and are not refreshed: a token
that expires during a run stays expired. If a variable is unset, a command fails
or a value is empty, the run does not start. A command cannot read from the
terminal through standard input; what it prints to standard error is shown.

### What the proxy does

- It sets the header on each allowed HTTPS request to the host, on every port the
  policy allows, replacing any header of that name the VM sent.
- It adds nothing to plain HTTP requests, or to `CONNECT`, `TRACE` or `TRACK`
  requests.
- It sends the header only after verifying the server's certificate.
- `inject.host` takes no wildcard, so a key cannot reach a subdomain you did not
  name. `Host`, `Content-Length` and connection headers (`Connection`,
  `Keep-Alive`, `Transfer-Encoding`, `TE`, `Trailer`, `Upgrade`, `Proxy-*`)
  cannot be set.

Some tools refuse to start without a key. Give them any placeholder inside the
VM with [`[env]`](#environment-variables), such as `GITHUB_TOKEN = "placeholder"`; the proxy
replaces what they send.

### Limits

- Responses are not changed. An API that echoes request headers back, or returns
  keys or new tokens, hands them to the VM.
- The VM cannot read the key, but it can use it: it can make any request the key
  permits to that host. Prefer keys with narrow permissions.
- While a run is active, other programs on your Mac that connect to the proxy get
  the header added too.

## Compiled policy

`sour` compiles the TOML into JSON, and proxy backends read only the JSON.

```json
{
  "version": 1,
  "allow": [
    { "match": "exact", "host": "github.com", "ports": [443], "methods": null },
    { "match": "subdomain", "host": "githubusercontent.com", "ports": [443], "methods": ["GET"] },
    { "match": "ip", "host": "2001:db8::1", "ports": [8443], "methods": null }
  ],
  "deny": [{ "match": "exact", "host": "gist.github.com", "ports": null, "methods": null }],
  "inject": [{ "host": "github.com", "header": "Authorization" }]
}
```

| Field | Meaning |
|---|---|
| `version` | `1`. A backend must refuse any other value. |
| `allow[].match` | `exact`, `subdomain` or `ip`. |
| `allow[].host` | The normalized name or address. For `subdomain`, the part after `*.`. |
| `allow[].ports` | Sorted, without duplicates. |
| `allow[].methods` | Uppercase, sorted, without duplicates, or `null` for every method. |
| `deny[]` | The same fields. `ports` is `null` for every port. |
| `inject[].host` | The normalized name or address. |
| `inject[].header` | The header name. |

The compiled policy holds no values, references or commands. A backend receives
the resolved values separately, one per `inject` entry in order. The `mitmdump`
backend reads them as a JSON array on standard input, so they are never in a
file, an argument list or an environment variable.

`fixtures/policy/` holds test cases shared by every implementation: for each
`<name>.toml`, the expected `<name>.compiled.json` and a `<name>.vectors.json`
list of `{ host, port, method, allowed }`, where `method` is optional.

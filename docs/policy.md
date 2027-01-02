# Network policy

A policy file says which destinations a VM may reach. Everything it does not
list is denied, unless it [allows every host](#allowing-every-host).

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
sour policy check policy.toml --host api.github.com --method POST --path /user
```

The command exits 0 when the file is valid, whether the destination is allowed or
denied; it prints `allow` or `deny`. It exits 1 with a one-line message when the
file or the destination is invalid. The port defaults to 443. Without `--method`
or `--path`, the answer is whether any method or path could be allowed.

## Format

| Key | Required | Meaning |
|---|---|---|
| `version` | yes | Must be `1`. |
| `extends` | no | A [shared policy](#extending-a-shared-policy) from a repository. |
| `extends_secrets` | no | `true` lets the shared policy have `inject` rules. Defaults to `false`. |
| `include` | no | [Other policy files](#splitting-a-policy) to merge into this one. |
| `allow` | no | A list of rules. With none, everything is denied. |
| `allow.host` | yes | A hostname, `*.` followed by a hostname, an IP address, or [`*`](#allowing-every-host). |
| `allow.ports` | no | Ports from 1 to 65535. Defaults to `[443]`. |
| `allow.methods` | no | HTTP [methods](#methods), such as `["GET", "HEAD"]`. Defaults to all. |
| `allow.paths` | no | [URL paths](#paths), such as `["/v1/*"]`. Defaults to all. |
| `deny` | no | A list of [exceptions](#deny-rules) to the `allow` rules. |
| `deny.host` | yes | A hostname, `*.` followed by a hostname, or an IP address. |
| `deny.ports` | no | Ports from 1 to 65535. Defaults to **all ports**. |
| `deny.methods` | no | HTTP [methods](#methods). Defaults to all. |
| `deny.paths` | no | [URL paths](#paths). Defaults to all. |
| `inject` | no | A list of [headers to add](#injecting-secrets) to requests. |
| `inject.host` | yes | An exact hostname or IP address that some `allow` rule covers. |
| `inject.header` | yes | The header to set. |
| `inject.value` | yes | The header's value, with at least one reference to a secret. |
| `env` | no | A table of [environment variables](#environment-variables) to set in the VM. |

Unknown keys are errors. Plain HTTP on port 80 has to be listed explicitly.

## Splitting a policy

A top-level `include` merges other files into the policy:

```toml
version = 1
include = ["github.toml", "shared/registries.toml"]

[[allow]]
host = "example.com"
```

- Paths are relative to the folder of the file given to `sour`.
- `include` must come before the first table, as TOML requires of top-level keys.
- Each included file needs `version = 1` and cannot include others.
- Their `allow`, `deny` and `inject` rules and `env` variables are added to the top
  file's. A `deny` in any file beats an `allow` in any other.
- The same `env` name in two files, or the same inject host and header, is an error.
- Errors name the file they are in.

**Review included files as carefully as the top one.** A `cmd:` reference in any of
them runs on your Mac.

## Extending a shared policy

A policy can build on one kept in a [configuration repository](repositories.md):

```toml
version = 1
extends = "owner/repo"

[[allow]]
host = "example.com"
```

The base is the policy file the repository's `sour.toml` names. It may `include` files from the
repository, but cannot use `extends` itself, and neither can a file you include. `extends` and
`extends_secrets` go above the first table.

Your rules (the file given to `sour` and what it includes) override the base:

| Item | What is replaced |
|---|---|
| `allow`, `deny` | If you have any rule for a host, **all** base rules for exactly that host are dropped. |
| `inject` | The base rule for the same host and header. |
| `env` | The base variable of the same name. |

- A `deny` of yours for a host also drops the base's `allow` for it, so it denies all of the host.
  To narrow what the base allows, write the `allow` rule you want instead.
- Hosts are compared as written patterns: `*.example.com` and `api.example.com` are different, so a
  base wildcard `deny` still beats your `allow` for a name under it.
- If your rules leave a base `inject` host with no `allow` rule, it is dropped with a notice.

**A push to the repository changes what your next run may reach**, with no change on your side. Pin
a commit with `extends = "owner/repo#<commit>"` to prevent that. A base with any `inject` rule is
refused unless you set `extends_secrets = true`, which lets the repository run `cmd:` references on
your Mac and send your secrets to hosts it chooses. A VM with push access to the repository, for
example through an injected token, can widen the policy of later runs.

`sour run` prints the repository and commit it used and writes them to `extends.txt` in the run
folder.

## Changing the policy during a run

`sour run` watches the policy file and the files it includes (for a config, the config, the
policy file it names and what that includes). When their contents change it loads, compiles and
checks the policy again, runs any new `cmd:` references, and swaps it into the running proxy. The
VM is not restarted, so you can tighten or loosen access without losing the session. A few seconds
after the save, the next request is decided by the new policy.

- A policy that does not load, compile or resolve its secrets is refused. The one in force stays,
  so an edit never opens access by failing. `sour` prints `sour: did not reload the policy, ...`
  and records a `policy_reload_failed` row. Fix the file and save again.
- Each successful reload is a `policy_reload` row in the [request log](log.md), with the old and new
  hash, and the run's `policy_sha256` becomes the new one. `sour` prints `sour: reloaded the policy`.
  Saving a file without changing it does nothing.
- Connections that are already open stay open, but every request on them is decided by the new
  policy. A stream that a new policy would not allow goes on until it ends.
- `[[inject]]` rules are resolved again on a reload, so a changed rule or a new one works at once.
  If a command fails, the reload is refused.
- `[env]` is set in the guest once, when the run starts. A change is reported and otherwise ignored.
- A repository the policy `extends` changes only when fetched (`--refresh`), so it is not watched;
  a reload uses the copy cached at the start.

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
| `*` | every name, but no IP address. Only in `allow` |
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
- Anything no `allow` rule covers is denied.

## Allowing every host

A rule whose host is `*` allows every name. Use `deny` rules for the exceptions:

```toml
version = 1

[[allow]]
host = "*"

[[deny]]
host = "amazon.com"

[[deny]]
host = "*.amazon.com"
```

**This gives up deny-by-default**: anything the VM can read can be sent anywhere that is not
denied. `sour run` prints a notice, also when the rule comes from a policy you extend.

- `ports` still defaults to `[443]`, and `methods` and `paths` work as in other rules.
- It covers names only. An IP address still needs its own rule, so a `deny` for a name cannot be
  sidestepped by address. It can be by another name for the same server, such as `amazon.co.uk`.
- A name that leads to your Mac or local network is still refused
  ([addresses](#addresses-on-the-host-and-local-network)).
- It does not count for [`inject`](#injecting-secrets): also name each host that gets a secret.
- `deny` cannot have `host = "*"`. `*.com` and other wildcards over one label are still rejected.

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

## Paths

`paths` limits a rule to some URL paths, for HTTP and HTTPS:

```toml
version = 1

[[allow]]
host = "api.github.com"
paths = ["/repos/ncipollo/sour", "/repos/ncipollo/sour/*"]

[[deny]]
host = "api.github.com"
paths = ["/repos/ncipollo/sour/actions/secrets/*"]
```

- An entry is an exact path, or a prefix ending in `/*`. `/v1/*` covers `/v1/` and
  everything below it, but not `/v1`. `*` means nothing elsewhere.
- Entries are written decoded, in printable ASCII: `/a b`, not `/a%20b`.
- The query string is ignored.
- `CONNECT` has no path. A `deny` with `paths` does not block the tunnel; each
  request inside it is checked.
- An `allow` path matches exactly. A `deny` path also ignores case and a trailing
  slash, so `/admin` denies `/Admin/`, and `/admin/*` denies `/admin`.

The request's path is percent-decoded once before it is compared. On a host and port
that any rule with `paths` covers, a path that a server could read in more than one
way is refused:

- `.` or `..` segments, and repeated slashes, however encoded
- encoded slashes (`%2F`), backslashes and `;`
- a `%` left after decoding, or not followed by two hex digits
- control characters, `#`, and anything outside ASCII

This also refuses some legitimate URLs, such as a GitLab project written as
`group%2Fproject`. Hosts without path rules are not affected.

A server may still have other names for one resource, such as a numeric ID. To
protect something, allow only the paths needed rather than denying the others.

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
- In a run that [saves the VM](usage.md#saving-a-vm) they are held in memory rather than written
  to the image, so they are gone if the guest restarts.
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
`sour run` it. `sour policy check` runs no `cmd:` references and reads no variables. For a policy
with `extends` it does run `git` or `gh`, to fetch the repository.

A reference ends at the first `}}`, so a command cannot contain `}}`. A value
without a reference is rejected, to keep keys out of policy files. The text and
every referenced value must be printable ASCII on one line.

`env:` references are read once, when a run starts. `cmd:` references run when a
request needs the value, so a token that is refreshed on your Mac reaches a
running VM without a restart. To keep that cheap, requests that need the same
command at the same time share one run, and its output (or its failure) is reused
for 10 seconds. A command that takes longer than 30 seconds fails.

Every command also runs once before the VM is created. If a variable is unset, a
command fails or a value is empty, the run does not start. Later, a request whose
command fails is blocked with a 403 (or closed, if the client is streaming the
request), the header is never sent with a placeholder or an earlier value, and an
`error` row in the request log says which header and host. `sour` prints the
failure on the terminal too. A command cannot read from the terminal through
standard input. What it prints to standard error is shown when it runs at the
start, and dropped when it runs during the run.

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
    { "match": "exact", "host": "github.com", "ports": [443], "methods": null, "paths": null },
    { "match": "subdomain", "host": "githubusercontent.com", "ports": [443], "methods": ["GET"], "paths": ["/a/*"] },
    { "match": "ip", "host": "2001:db8::1", "ports": [8443], "methods": null, "paths": null }
  ],
  "deny": [{ "match": "exact", "host": "gist.github.com", "ports": null, "methods": null, "paths": null }],
  "inject": [{ "host": "github.com", "header": "Authorization" }]
}
```

| Field | Meaning |
|---|---|
| `version` | `1`. A backend must refuse any other value. |
| `allow[].match` | `exact`, `subdomain`, `ip` or, in `allow` only, `any`. |
| `allow[].host` | The normalized name or address. For `subdomain`, the part after `*.`; for `any`, `*`. |
| `allow[].ports` | Sorted, without duplicates. |
| `allow[].methods` | Uppercase, sorted, without duplicates, or `null` for every method. |
| `allow[].paths` | Exact paths and `/*` prefixes, sorted, or `null` for every path. |
| `deny[]` | The same fields. `ports` is `null` for every port. |
| `inject[].host` | The normalized name or address. |
| `inject[].header` | The header name. |

The compiled policy holds no values, references or commands. A backend asks
for a value when a request needs it, by the `host` and `header` of the `inject`
entry. The `mitmdump` backend does so over a Unix socket in the run's folder
(`secrets.sock`, readable only by you), one JSON line each way, so a value is
never in a file, an argument list or an environment variable.

`fixtures/policy/` holds test cases shared by every implementation: for each
`<name>.toml`, the expected `<name>.compiled.json` and a `<name>.vectors.json`
list of `{ host, port, method, path, allowed }`, where `method` and `path` are
optional.

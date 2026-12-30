# sour: policy

A policy is a TOML file listing the destinations a VM may reach. Everything else is denied, and there
is no "allow all". Write it on the host.

```toml
version = 1

# Ports default to [443].
[[allow]]
host = "github.com"

# Subdomains only, not githubusercontent.com itself.
[[allow]]
host = "*.githubusercontent.com"

# Plain HTTP must be listed explicitly.
[[allow]]
host = "example.com"
ports = [80, 443]
```

## Check it

```sh
sour policy check policy.toml
sour policy check policy.toml --host example.com:80
sour policy check policy.toml --host api.github.com --method POST --path /user
```

| Flag | Default | Meaning |
|---|---|---|
| `--host <host[:port]>` | none | Also print `allow` or `deny` for this destination (port 443 if not given). |
| `--method <method>` | any | With `--host`: ask about this method. Without it, whether any method could be allowed. |
| `--path <path>` | any | With `--host`: ask about this URL path. |

It exits 0 when the file is valid, **even if the answer is `deny`**, so read the output. It exits 1
with a one-line message when the file or destination is invalid. It contacts nothing, runs no
commands and reads no variables.

## Format

| Key | Required | Meaning |
|---|---|---|
| `version` | yes | Must be `1`. |
| `include` | no | Other policy files to merge, below. |
| `allow` | no | A list of rules. With none, everything is denied. |
| `allow.host` | yes | A hostname, `*.` followed by a hostname, or an IP address. No scheme, port or path. |
| `allow.ports` | no | Ports from 1 to 65535. Defaults to `[443]`. |
| `allow.methods` | no | HTTP methods, such as `["GET", "HEAD"]`. Defaults to all. |
| `allow.paths` | no | URL paths, such as `["/v1/*"]`. Defaults to all. |
| `deny` | no | Exceptions to `allow`, below. |
| `deny.host` | yes | The same forms as `allow.host`. |
| `deny.ports` | no | Defaults to **all ports**. |
| `deny.methods` | no | Defaults to all. |
| `deny.paths` | no | Defaults to all. |
| `inject` | no | Headers added on the host: `sour info secrets`. |
| `env` | no | Environment variables to set in the VM, below. |

Unknown keys are errors.

## Deny rules

Carve an exception out of an `allow` rule. A matching `deny` always wins.

```toml
version = 1

[[allow]]
host = "*.google.com"

# Every port, unless `ports` is given.
[[deny]]
host = "mail.google.com"
```

## Methods

Limit a rule to some methods, for example to make an API read-only:

```toml
version = 1

[[allow]]
host = "api.github.com"
methods = ["GET", "HEAD"]
```

- Some `allow` rule must cover the method, and no `deny` rule may.
- `CONNECT` cannot be listed; each request inside a tunnel is checked.
- WebSocket messages are not checked, and an upgrade is a `GET`.

## Paths

```toml
version = 1

[[allow]]
host = "api.github.com"
paths = ["/repos/ncipollo/sour", "/repos/ncipollo/sour/*"]
```

- Exact paths, or prefixes ending in `/*` (`/v1/*` does not cover `/v1`). Query strings are ignored.
- A `deny` path also ignores case and a trailing slash.
- On hosts with path rules, ambiguous paths are refused: dot segments, `//`, `%2F`, `\`, `;`,
  double encoding and non-ASCII.

## Splitting a policy

```toml
version = 1
include = ["github.toml"]
```

- Paths are relative to the top file. Each file needs `version = 1` and cannot include others.
- Rules and variables are merged. A repeated `env` name, or inject host and header, is an error.
- A `cmd:` in an included file runs on the host too, so review every file.

## Environment variables in the VM

```toml
version = 1

[env]
GITHUB_TOKEN = "placeholder"
```

- **Everything in the VM can read them**, so never put a real key here: `sour info secrets`.
- Values are literal text. `${{env:...}}` and `${{cmd:...}}` do not work here and are rejected.
- The proxy and CA bundle variables that `sour` sets cannot be replaced.
- They are set before `sour: VM ready`, in shells started from then on. Run commands as
  `tart exec <vm> zsh -c '...'`. If they cannot be set, the run stops.
- With `--save` or `--save-as` they are held in memory, not saved in the image (`sour info run`).

## Matching

- A destination is allowed when an `allow` rule lists its port and covers its host, and no `deny`
  rule does.
- `example.com` covers only itself. `*.example.com` covers names below it, not `example.com`; list
  both if both are needed. `*.com` is rejected.
- An IP address is denied unless listed. A name rule never covers an address.
- Case and one trailing dot are ignored. No name is resolved to match a rule.
- A name that resolves to a loopback, private or link-local address is denied unless that address is
  also listed for the port.

To reach a server on the local network, list both the name and the address:

```toml
version = 1

[[allow]]
host = "registry.internal.example"

[[allow]]
host = "10.1.2.3"
```

## Finding what to allow

Tools often need more than one host, such as a download CDN. Start small, run, and read the `deny`
lines in the log: `sour info logs`. A running VM keeps the policy it started with, so edit the file
and start a new run.

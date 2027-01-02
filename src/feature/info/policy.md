# sour: policy

A policy is a TOML file listing the destinations a VM may reach. Everything else is denied, unless a
rule allows every host (below). Write it on the host.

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
| `--offline` | off | Use the cached copy of a repository the policy extends. |

It exits 0 when the file is valid, **even if the answer is `deny`**, so read the output. It exits 1
with a one-line message when the file or destination is invalid. It runs no `cmd:` and reads no
variables. Only a policy with `extends` makes it contact anything, to fetch that repository.

## Format

| Key | Required | Meaning |
|---|---|---|
| `version` | yes | Must be `1`. |
| `extends` | no | A repository whose policy this one builds on, below. |
| `extends_secrets` | no | `true` lets that policy have `[[inject]]` rules. |
| `include` | no | Other policy files to merge, below. |
| `allow` | no | A list of rules. With none, everything is denied. |
| `allow.host` | yes | A hostname, `*.` followed by a hostname, an IP address, or `*` (below). No scheme, port or path. |
| `allow.ports` | no | Ports from 1 to 65535. Defaults to `[443]`. |
| `allow.methods` | no | HTTP methods, such as `["GET", "HEAD"]`. Defaults to all. |
| `allow.paths` | no | URL paths, such as `["/v1/*"]`. Defaults to all. |
| `deny` | no | Exceptions to `allow`, below. |
| `deny.host` | yes | The same forms as `allow.host`, except `*`. |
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

## Allowing every host

```toml
version = 1

[[allow]]
host = "*"

[[deny]]
host = "amazon.com"

[[deny]]
host = "*.amazon.com"
```

- **This gives up deny-by-default. Do not add it, or extend a policy that has it, unless the user
  asks for open network access.** `sour run` prints a notice.
- It covers every name, on port 443 unless `ports` says otherwise. It covers no IP address, and a
  name that leads to the host or local network is still refused.
- A `deny` stops only the names it lists, not other names for the same server.
- It does not count for `[[inject]]`: also name each host that gets a secret.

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
- A host that no rule lists is refused with `403` inside the tunnel, and the request's method and path are recorded (`sour info logs`).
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

## Extending a shared policy

```toml
version = 1
extends = "owner/repo"     # or a clone URL; add #tag, #branch or #commit to pin
# extends_secrets = true   # only if that policy has [[inject]] rules

[[allow]]
host = "example.com"
```

The repository's `sour.toml` names its policy (`version = 1`, `policy = "policy.toml"`). Both keys
go above the first table.

- **A host you have any `allow` or `deny` rule for is yours**: every rule the repository has for
  exactly that host is dropped. So a `deny` alone for a host denies all of it; to narrow one, write
  the `allow` rule you want. `*.example.com` and `a.example.com` are different hosts, so the
  repository's wildcard `deny` still beats your `allow` for a name under it.
- Your `inject` rule replaces one for the same host and header, and your `env` value one of the
  same name.
- It is fetched on every run and check, and a failed fetch is an error. `--offline` uses the cached
  copy; ask the user before using it.
- **A push to the repository changes what the next run may reach.** Do not set `extends_secrets`
  without asking the user: it lets the repository run commands on the host and send secrets away.
- A VM that can push to the repository can widen the policy of later runs.
- The run folder's `extends.txt` has the commit used.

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
- An IP address is denied unless listed. A name rule, `*` included, never covers an address.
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
lines in the log: `sour info logs`. The whole loop, with git and Anthropic examples, is in
`sour info discover`. A running VM follows edits to the policy file, so edit the file while the run is
going (see below).

## Changing the policy during a run

`sour run` watches the policy file and the files it includes, and applies an edit within a few
seconds without restarting the VM. A policy that does not load, compile or resolve its secrets is
refused and the old one stays in force, so a bad edit never opens access. Each reload, and each
refusal, is a row in the request log (`policy_reload`, `policy_reload_failed`: `sour info logs`) and
a line on stderr. Requests on connections that are already open are decided by the new policy too.
`[[inject]]` rules are resolved again. `[env]` and a repository the policy `extends` do not change
until a new run.

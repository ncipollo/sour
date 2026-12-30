# Request log

The proxy records its decisions in a SQLite database, `~/.sour/requests.db`, which only you can
read. It is shared by every run and image build, and it is written while they run, so it can be
read at the same time (it uses WAL mode).

## `runs`

One row for each `sour run` and each image build.

| Column | Meaning |
|---|---|
| `run_id` | `<pid>-<random>` for a run, which is also the end of the VM's name `sour-run-<run_id>` and of the run folder's name. `image-build-<pid>-<random>` for a build. |
| `kind` | `run` or `image-build`. |
| `image` | The image the run cloned, or the image being built. |
| `saved_to` | The image written by `--save` or `--save-as`, if saving succeeded. |
| `policy` | The policy file, or for a build its definition file. |
| `policy_sha256` | The hash of the compiled policy that the proxy loaded. Null if it never did. |
| `started_at`, `ended_at` | UTC, ISO 8601. `ended_at` is null while the run is going, and for a run that was killed. |

## `requests`

One row per decision. `run_id` refers to `runs`.

| `event` | Other columns | Meaning |
|---|---|---|
| `allow` | `method`, `scheme`, `host`, `port`, `path`, `status`, `bytes`, `rule` | A request was let through. |
| `deny` | `method`, `scheme`, `host`, `port`, `path`, `status`, `reason` | A request was refused. |
| `deny` | `host`, `port`, `reason` | An outbound connection was refused. |
| `tls_failed` | `host`, `port`, `sni` | A client would not complete TLS with the proxy. |
| `blocked_protocol` | `host`, `port`, `reason` | Traffic that is not HTTP was refused. |
| `error` | `reason` | The addon failed. Whatever it was handling is blocked. |

Columns that do not apply are null. `ts` is UTC, ISO 8601. Indexes cover `host`, `path` and `run_id`.

- `path` has no query string and is cut at 2048 characters. A `CONNECT` has an empty `path` and a
  null `scheme`.
- An HTTPS request produces two `allow` rows: one for the `CONNECT`, written when it is allowed,
  and one for the request, written when the response ends.
- `status` and `bytes` are null for a `CONNECT`, and when no response arrived. `bytes` is also null
  for a streamed response without a `content-length`.
- `tls_failed` is written when a client rejects the proxy's certificate during the handshake. A
  client that checks it only afterwards, as some `curl` builds do, still fails, but leaves only
  the `CONNECT` row.
- `rule` is the policy `host` that matched, normalized.
- Bodies, headers, cookies and `Authorization` values are never recorded. Paths and hostnames are,
  so a secret placed in either one will appear.
- [Injected](policy.md#injecting-secrets) values are added to headers, so they are never recorded.
- The schema is versioned with `PRAGMA user_version`. The proxy refuses to start with a database
  of a version it does not know.
- A request that cannot be recorded, for example because the database stays locked, is refused.
- Earlier versions wrote `requests.jsonl` in each run folder. Those files are not imported.

## Unlisted hosts

A client that is refused at the `CONNECT` never sends its request, so the log would show only the
host. For an HTTPS destination that no rule lists, on port 443 and named by a hostname, the proxy
therefore accepts the `CONNECT` itself, completes TLS with the client, and refuses every request
inside with `403`. The log has a `deny` row for the `CONNECT` (`status` null) and one for each
request, with `method`, `path` and `reason` `not in policy`. This is always on.

- Nothing is looked up or connected. The certificate comes from the name the client asked for, and
  no connection to the real server is made. The `server_connect` hook still refuses any
  connection.
- Everything inside such a tunnel is refused, whatever its `Host` header, `:authority` or TLS
  server name, including a nested `CONNECT`. Nothing is injected. Traffic that is not HTTP is
  blocked, and a request that is streamed is killed.
- A client that rejects the proxy's certificate leaves only the `CONNECT` row and `tls_failed`;
  its path is unknown.
- Hosts that a `deny` rule covers, addresses, and ports other than 443 are still refused at the
  `CONNECT`, with no path recorded.
- The client sees the `403` inside the TLS tunnel, not on the `CONNECT`.

## What the proxy refuses

- Anything the [policy](policy.md) does not list, with `403`.
  For an HTTPS host that is not listed at all, the `CONNECT` is accepted on port 443 and TLS is
  completed with the proxy's certificate, so that each request inside can be recorded with its
  method and path, and then refused with `403`. See [Unlisted hosts](#unlisted-hosts).
- A `Host` header, HTTP/2 `:authority` or TLS server name that differs from the destination.
- A `CONNECT` inside a `CONNECT` tunnel.
- Raw TCP, UDP and DNS. TLS is always intercepted and never passed through, so an app that pins
  certificates does not work.

WebSocket upgrades on an allowed destination are allowed. The upgrade request is recorded;
individual messages are not inspected or recorded.

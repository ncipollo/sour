# sour: logs

To turn what a VM tried to reach into policy rules: `sour info discover`.

Each run has a folder, named by its start time (UTC) and run id, which stays after the VM is deleted. It
holds the proxy and Tart output:

```
~/.sour/runs/<YYYYMMDD-HHMMSS>-<pid>-<random>/
```

| File | Contents |
|---|---|
| `mitmdump.log` | The proxy's output. |
| `tart.log` | Tart's output. |

Requests are recorded in `~/.sour/requests.db`, a SQLite database shared by all runs, which can be read
while a run is going. `sour run` prints its run id when it ends; the VM `sour-run-<id>` has the
same id. Tables: `runs` (`run_id`, `kind`, `image`, `saved_to`, `policy`, `policy_sha256`,
`started_at`, `ended_at`) and `requests` (`run_id`, `ts`, `event`, `method`, `scheme`, `host`, `port`,
`path`, `status`, `bytes`, `rule`, `reason`, `sni`). `ended_at` is null for a run that is still going
or was killed.

```sh
db=~/.sour/requests.db
sqlite3 "$db" "SELECT r.image, q.host, q.port, q.reason, COUNT(*) FROM requests q JOIN runs r USING (run_id) WHERE q.event = 'deny' GROUP BY 1, 2, 3, 4"
sqlite3 "$db" "SELECT ts, method, host, path FROM requests WHERE run_id = '<id>' ORDER BY id"
```

## `sour logs`

Ask before writing SQL. `sour logs runs` lists runs with their image and policy; `sour logs summary`
groups requests by host, method and path with counts; `sour logs search` lists them. All take
`--json`, `--limit` (default 100; stderr says when output was cut) and filters `--run`, `--image`,
`--host` (exact, or `*.domain`), `--path` (exact, or a prefix ending in `/*`), `--method`,
`--outcome allowed|denied`, `--since` and `--until` (UTC). The image filter also matches the image
a run saved, and a reused name matches every run that used it. An HTTPS request shows once, not
once for its `CONNECT` too; `--connects` shows both. Escape sequences in hosts and paths are
escaped in text output.

```sh
sour logs summary --outcome denied --image dev --since 2026-12-30
sour logs search --run sour-run-1234-ab --host '*.github.com' --json
```

## Events

The `event` column of `requests`:

| `event` | Meaning |
|---|---|
| `allow` | A request was let through. HTTPS gives two rows: the `CONNECT` and the request. |
| `deny` | A request or connection was refused; see `reason`. |
| `tls_failed` | A client would not accept the proxy's certificate. |
| `blocked_protocol` | Traffic that is not HTTP was refused. |
| `policy_reload` | The policy changed during the run and the proxy took it; `reason` is `<old> -> <new>` (12 characters of each hash). |
| `policy_reload_failed` | A changed policy was refused, and the previous one stays in force; `reason` says why. |
| `error` | The policy addon failed, or could not get a value to inject (`cannot inject <header> for <host>: ...`); whatever it was handling was blocked. |

Columns include `ts`, `method`, `scheme`, `host`, `port`, `path`, `status`, `bytes` and `rule`, the
policy host that matched. Bodies, headers and query strings are not logged.

## Deny reasons

| `reason` | What to do |
|---|---|
| `not in policy` | For an HTTPS host, the row has the request's `method` and `path`, unless the client rejects the proxy's certificate. If the user wants it reachable, add an `[[allow]]` rule for the host and port and start a new run. |
| `denied by policy` | A `[[deny]]` rule covers it. Adding an `[[allow]]` rule will not help; ask the user. |
| `resolves to a denied address` | A listed name leads to an address a `[[deny]]` rule covers. |
| `method not in policy` | The host is allowed, but not this method. Ask the user before adding it to `methods`. |
| `path not in policy` | The host is allowed, but not this path. Ask the user before adding it to `paths`. |
| `ambiguous path` | A host with path rules was sent a path such as `/a/../b` or `%2F`. Send a plain path. |
| `connection not in policy` | The same: an outbound connection to an unlisted destination. |
| `resolves to a non-public address` | A listed name leads to a private address. List that address too, if intended. |
| `CONNECT inside a tunnel` | Not supported: nested proxying. |
| `differs from the CONNECT destination`, `Host header names another destination`, `TLS server name differs from the destination` | The client named two destinations. Fix the client; a rule will not help. |

Some denials are normal: macOS services contact Apple on their own. Allow only what the task needs.

## Something fails without a deny line

- No lines at all for a request: the program ignored the proxy. Run it through a shell
  (`tart exec <vm> zsh -c '...'`) so that it gets `HTTP_PROXY` and `HTTPS_PROXY`.
- A certificate error, or `tls_failed`: the client does not trust the system keychain or pins
  certificates. `/etc/sour/ca-bundle.pem` is the bundle to point it at; pinned apps do not work.
- SSH, UDP, DNS lookups and raw TCP never work. Clone git repositories over HTTPS.

# Decision log

The proxy writes one JSON object per line, appended and flushed per event. Every
line has `ts` (UTC, ISO 8601) and `event`.

| `event` | Other fields | Meaning |
|---|---|---|
| `ready` | `policy_sha256`, `port` | The addon loaded the policy and the proxy is listening. |
| `allow` | `method`, `scheme`, `host`, `port`, `path`, `status`, `bytes`, `rule` | A request was let through. |
| `deny` | `method`, `scheme`, `host`, `port`, `path`, `status`, `reason` | A request was refused. |
| `deny` | `host`, `port`, `reason` | An outbound connection was refused. |
| `tls_failed` | `host`, `port`, `sni` | A client would not complete TLS with the proxy. |
| `blocked_protocol` | `host`, `port`, `reason` | Traffic that is not HTTP was refused. |
| `error` | `reason` | The addon failed. Whatever it was handling is blocked. |

- `path` has no query string. A `CONNECT` has an empty `path` and a null `scheme`.
- An HTTPS request produces two `allow` lines: one for the `CONNECT`, written when
  it is allowed, and one for the request, written when the response ends.
- `status` and `bytes` are null for a `CONNECT`, and when no response arrived.
  `bytes` is also null for a streamed response without a `content-length`.
- `tls_failed` is written when a client rejects the proxy's certificate during the
  handshake. A client that checks it only afterwards, as some `curl` builds do,
  still fails, but leaves only the `CONNECT` line.
- `rule` is the policy `host` that matched, normalized.
- Bodies, headers, cookies and `Authorization` values are never logged. Paths and
  hostnames are, so a secret placed in either one will appear.
- [Injected](policy.md#injecting-secrets) values are added to headers, so they are
  never logged.

## What the proxy refuses

- Anything the [policy](policy.md) does not list, with `403`.
- A `Host` header, HTTP/2 `:authority` or TLS server name that differs from the
  destination.
- A `CONNECT` inside a `CONNECT` tunnel.
- Raw TCP, UDP and DNS. TLS is always intercepted and never passed through, so an
  app that pins certificates does not work.

WebSocket upgrades on an allowed destination are allowed. The upgrade request is
logged; individual messages are not inspected or logged.

# sour: logs

Each run has a folder, named by its start time (UTC) and run id, which stays after the VM is deleted:

```
~/Library/Application Support/sour/runs/<YYYYMMDD-HHMMSS>-<pid>-<random>/
```

| File | Contents |
|---|---|
| `requests.jsonl` | One JSON object per request or event. |
| `mitmdump.log` | The proxy's output. |
| `tart.log` | Tart's output. |

`sour run` prints the log's path to stderr when it ends. The file is written as events happen, so it
can be read during a run. The path contains a space, so quote it:

```sh
run_dir=$(ls -td "$HOME/Library/Application Support/sour/runs/"* | head -1)
grep '"event": "deny"' "$run_dir/requests.jsonl"
jq -r 'select(.event == "deny") | "\(.host):\(.port) \(.reason)"' "$run_dir/requests.jsonl" | sort | uniq -c
```

The first line picks the newest run. With several runs at once, match the folder to the VM's name:
`sour-run-<pid>-<random>` logs to `<time>-<pid>-<random>`.

## Events

| `event` | Meaning |
|---|---|
| `ready` | The proxy loaded the policy. |
| `allow` | A request was let through. HTTPS gives two lines: the `CONNECT` and the request. |
| `deny` | A request or connection was refused; see `reason`. |
| `tls_failed` | A client would not accept the proxy's certificate. |
| `blocked_protocol` | Traffic that is not HTTP was refused. |
| `error` | The policy addon failed; whatever it was handling was blocked. |

Fields include `ts`, `method`, `scheme`, `host`, `port`, `path`, `status`, `bytes` and `rule`, the
policy host that matched. Bodies, headers and query strings are not logged.

## Deny reasons

| `reason` | What to do |
|---|---|
| `not in policy` | If the user wants it reachable, add an `[[allow]]` rule for the host and port and start a new run. |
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

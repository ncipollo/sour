# sour: secrets

Anything running in the VM can read a key stored there. Instead, the proxy on the host can add it to
requests, so the VM never holds it.

**`cmd:` runs on the host**, with the user's permissions, when a run starts and whenever a request
needs the value (see Behaviour). Treat a policy with
`cmd:` like a shell script: read one you did not write, and every file it includes, before running it.
A policy that `extends` a repository takes its `[[inject]]` rules only with `extends_secrets = true`
(`sour info policy`).

```toml
version = 1

[[allow]]
host = "api.github.com"

[[inject]]
host = "api.github.com"
header = "Authorization"
value = "Bearer ${{cmd:gh auth token}}"
```

To read a variable of the `sour` process instead:

```toml
version = 1

[[allow]]
host = "api.anthropic.com"

[[inject]]
host = "api.anthropic.com"
header = "x-api-key"
value = "${{env:ANTHROPIC_API_KEY}}"
```

## Keys

| Key | Meaning |
|---|---|
| `inject.host` | An exact hostname or IP address that an `allow` rule covers. No wildcard. |
| `inject.header` | The header to set. `Host`, `Content-Length` and connection headers cannot be. |
| `inject.value` | Text with at least one reference. A literal key is rejected. |

| Reference | Replaced with |
|---|---|
| `${{env:NAME}}` | The environment variable `NAME` of the `sour` process. |
| `${{cmd:...}}` | The output of the command, run with `/bin/bash -c`, without trailing newlines. |

A command cannot contain `}}`, and cannot read from the terminal through standard input. The result
must be one line of printable ASCII.

## Behaviour

- `env:` references are read once, when the run starts.
- `cmd:` references run when a request needs the value, so a token refreshed on the host reaches the
  running VM. Requests at the same time share one run, and its output is reused for 10 seconds. A
  command that takes over 30 seconds fails. Its standard error is shown only when it first runs, at
  the start.
- Every command also runs once before the VM exists. An unset variable, a failed command or an empty
  value stops the run with `sour: cannot inject: ...`. `sour policy check` does not test references.
- If a command fails later in the run, the request is blocked (403), never sent with the placeholder
  or an old value, and `sour` prints `sour: cannot inject: ...`. The request log has an `error` row
  (`sour logs`, `sour info logs`). The next request after 10 seconds tries the command again.
- The header is set on allowed HTTPS requests to the host, replacing one of the same name. It is
  never added to plain HTTP.
- Tools that refuse to start without a key accept a placeholder in the VM. Set one in the policy,
  as `GITHUB_TOKEN = "placeholder"` under `[env]`: `sour info policy`.
- Values are never logged.

## Limits

- The VM cannot read the key but can use it for anything the key permits on that host. Prefer keys
  with narrow permissions.
- An API that echoes headers back, or returns new tokens, hands them to the VM.
- While a run is active, other programs on the host that connect to the proxy get the header too.

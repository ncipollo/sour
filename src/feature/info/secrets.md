# sour: secrets

Anything running in the VM can read a key stored there. Instead, the proxy on the host can add it to
requests, so the VM never holds it.

**`cmd:` runs on the host**, with the user's permissions, when a run starts. Treat a policy with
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

- References are resolved once, when the run starts. An expired token stays expired: start a new run.
- An unset variable, a failed command or an empty value stops the run before a VM exists, with
  `sour: cannot inject: ...`. `sour policy check` does not test references.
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

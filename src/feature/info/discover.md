# sour: discover what a VM tries to reach

Use this when a program in the VM needs the network and you do not yet know which hosts, methods and
paths it uses. Run it behind a restrictive policy, read what was refused, and add only what the task
needs. Every request is recorded in `~/.sour/requests.db`: `sour info logs`.

## The loop

1. Start with a policy that lists only what you already know, or nothing:

```toml
version = 1

[[allow]]
host = "api.github.com"
methods = ["GET"]
```

2. `sour run --policy policy.toml`, use the VM, and shut it down.
3. See what was refused, most often first:

```sh
sour logs summary --outcome denied --since 2026-12-30
```

   Narrow it to one run with `--run <id>` (printed when the run ends) or one image with `--image`.
   Use `--json` for a program to read. `sour logs runs` lists the runs.
4. Decide, for each line, whether the task needs it. **Ask the user before widening a policy.** Some
   denials are normal: macOS services contact Apple on their own, and the right answer is to leave
   them refused. Do not allow a host only because it appears.
5. Add `[[allow]]` (or `[[deny]]`) rules, then check what the file now says about the request:

```sh
sour policy check policy.toml --host github.com --method GET --path /ncipollo/sour.git/info/refs
```

6. Save the file: a running VM applies the edit within a few seconds (`sour: reloaded the policy`), or
   keeps the old policy and says why. Repeat until nothing the task needs is refused.

## From a request to a rule

| In the log | In the policy |
|---|---|
| `host`, `port` | `host = "..."`, and `ports = [...]` if it is not 443. |
| `method` | `methods = ["GET"]`. Without it every method is allowed. |
| `path` | `paths = [...]`: an exact path, or a prefix ending in `/*`. A wildcard in the middle is not supported. Without `paths`, every path is allowed. |

- A matching `[[deny]]` rule beats any `[[allow]]`. See `sour info policy`.
- Query strings are never logged, so a rule cannot depend on them.
- The `reason` column says what to change: `not in policy` needs a new rule; `method not in policy`
  and `path not in policy` mean the host is listed but this request is not; `denied by policy` is a
  `[[deny]]` rule, and adding an allow will not help.

## Git over HTTPS

A fetch or clone requests `/<owner>/<repo>.git/info/refs` and `/<owner>/<repo>.git/git-upload-pack`.
A push also requests `/<owner>/<repo>.git/git-receive-pack`. Allow reading a repository, but not
pushing to it:

```toml
version = 1

[[allow]]
host = "github.com"
methods = ["GET", "POST"]
paths = [
  "/ncipollo/sour.git/info/refs",
  "/ncipollo/sour.git/git-upload-pack",
]
```

`git-receive-pack` is not listed, so a push is refused and shows up in the log. Both fetch and push
start with `GET .../info/refs`, which only differs by its query string, which is not logged, so
a rule on `info/refs` cannot tell them apart: keep `git-receive-pack` out of the list to forbid
pushes. Check with `sour policy check policy.toml --host github.com --method POST --path
/ncipollo/sour.git/git-receive-pack`.

## Anthropic

The API is `api.anthropic.com` on port 443, for example `POST /v1/messages`:

```toml
version = 1

[[allow]]
host = "api.anthropic.com"
methods = ["POST"]
paths = ["/v1/messages"]
```

Confirm the paths with `sour logs summary --host api.anthropic.com` after a real run before relying
on this: a tool may use others, such as `/v1/messages/count_tokens`. Never put an API key in the
policy or the VM: `sour info secrets`.

## What will not show

- **Paths** for a client that rejects the proxy's certificate, such as one that pins certificates.
  The host appears as a `tls_failed` row, and nothing can be learned about the path.
- Traffic that ignores the proxy. Run the program through a shell with the proxy settings, or it
  leaves no rows at all.
- SSH, UDP, DNS and other raw TCP. These are refused and logged as `blocked_protocol` or not at all;
  they cannot be allowed by a rule.
- Paths of requests to a host listed with `deny`, which are refused when the connection is made.
- Paths on ports other than 443, and to addresses rather than names, for hosts that are not listed.

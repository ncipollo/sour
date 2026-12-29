# Network policy

A policy file says which destinations a VM may reach. Everything it does not
list is denied, and there is no "allow all" switch.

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
```

The command exits 0 when the file is valid, whether the destination is allowed or
denied; it prints `allow` or `deny`. It exits 1 with a one-line message when the
file or the destination is invalid. The port defaults to 443.

## Format

| Key | Required | Meaning |
|---|---|---|
| `version` | yes | Must be `1`. |
| `allow` | no | A list of rules. With none, everything is denied. |
| `allow.host` | yes | A hostname, `*.` followed by a hostname, or an IP address. |
| `allow.ports` | no | Ports from 1 to 65535. Defaults to `[443]`. |

Unknown keys are errors. Plain HTTP on port 80 has to be listed explicitly.

## Matching rules

A destination is a host and a port. It is allowed when some rule lists the port
and covers the host.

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
| `203.0.113.7` | that address only |

A wildcard must be the whole leftmost label, and what follows it must have at
least two labels, so `*.com` is rejected. IP addresses are denied unless listed;
a name rule never covers an address. Matching is on the text of the request
only: no name is resolved.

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

## Compiled policy

`sour` compiles the TOML into JSON, and proxy backends read only the JSON.

```json
{
  "version": 1,
  "allow": [
    { "match": "exact", "host": "github.com", "ports": [443] },
    { "match": "subdomain", "host": "githubusercontent.com", "ports": [443] },
    { "match": "ip", "host": "2001:db8::1", "ports": [8443] }
  ]
}
```

| Field | Meaning |
|---|---|
| `version` | `1`. A backend must refuse any other value. |
| `allow[].match` | `exact`, `subdomain` or `ip`. |
| `allow[].host` | The normalized name or address. For `subdomain`, the part after `*.`. |
| `allow[].ports` | Sorted, without duplicates. |

`fixtures/policy/` holds test cases shared by every implementation: for each
`<name>.toml`, the expected `<name>.compiled.json` and a `<name>.vectors.json`
list of `{ host, port, allowed }`.

# sour

Secure, disposable macOS VMs with a security policy over network access.

> **Status: early work.** Nothing here is usable yet. The plan is tracked in the
> [issues](https://github.com/ncipollo/sour/issues).

## The idea

`sour` will be a small CLI that runs a throwaway macOS VM whose only way out to the
network is a policy-enforcing proxy on the host:

- Each run clones a fresh VM from a local golden image and deletes it afterwards.
- All guest egress is blocked except to a proxy running on the host. `sour` is the VM's whole
  network, so this needs no root (see [docs/lockdown.md](docs/lockdown.md)).
- The proxy applies a deny-by-default domain allowlist and writes a JSON log of every request.

## Prerequisites and licensing

`sour` is MIT licensed (see [LICENSE](LICENSE)).

It drives [Tart](https://github.com/openai/tart) and
[mitmproxy](https://github.com/mitmproxy/mitmproxy) as tools you install yourself. None of
their code or binaries are included here. Tart is separately licensed under FSL-1.1-ALv2.

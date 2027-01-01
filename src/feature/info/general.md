# sour: general

`sour` runs a disposable macOS VM whose only way out to the network is a proxy on the host Mac that
enforces a deny-by-default list of destinations (a policy may opt into allowing every host). Each run clones a fresh VM from a local golden
image, logs every request, and deletes the VM afterwards. No root or `sudo` is needed on the host.

## Commands

| Command | Does | Details |
|---|---|---|
| `sour setup` | Install or upgrade Tart and mitmproxy | `sour info setup` |
| `sour doctor` | Check the prerequisites | `sour info setup` |
| `sour image build [config]` | Build the golden VM image | `sour info image` |
| `sour logs runs\|summary\|search` | Query what the proxy allowed and denied | `sour info logs` |
| `sour policy check <file>` | Validate a network policy | `sour info policy` |
| `sour run [config]` | Run a VM behind the policy | `sour info run` |
| `sour exec [vm] -- <command>` | Run a command in a running VM | `sour info run` |
| `sour volume create\|list\|delete` | Manage disks that outlive runs | `sour info volume` |
| `sour storage set\|show\|reset` | Keep images, VMs and volumes elsewhere | `sour info image` |
| `sour info [topic]` | Print this documentation (alias `sour instructions`) | |

## Workflow, from a fresh Mac

1. Install `sour`, run `sour setup` to get Tart and mitmproxy, then `sour doctor`: `sour info setup`.
2. Build the golden image, once: `sour info image`.
3. Write a policy file and check it, or keep it with the image in a `sour.toml` (`sour info config`): `sour info policy`. For API keys: `sour info secrets`.
4. Run a VM, work in it with `sour exec`, shut it down: `sour info run`.
5. Read what was allowed and denied: `sour info logs`. To find out what a VM needs
and write rules for it: `sour info discover`.

## Exit status

0 is success, 1 is any failure (with a `sour: ...` line on stderr) and 2 is bad arguments.

## Safety rules

- **Never publish a golden image**: do not push it to a registry or share it. The macOS license does
  not allow redistribution.
- **A `cmd:` reference in a policy runs a command on the host**, with the user's permissions. Read a
  policy you did not write before running it.
- Allowed destinations are a data path: anything the VM can read can be sent to them. Allow as
  little as possible, and ask the user before adding destinations they did not ask for.
- Do not work around the proxy. A destination that is not in the policy is meant to be unreachable.

## Limits

- Only HTTP and HTTPS work: no SSH (including git over SSH), raw TCP, UDP or DNS.
- Apps that pin certificates or ignore the system proxy do not work, including some Apple services.
- No host directories or audio are shared with the VM. The clipboard is not shared either, unless
  you pass `--clipboard` to `sour run`: then the VM can read whatever you copy (passwords, tokens)
  and send it to any allowed destination, and can put text on your clipboard that you may later
  paste into a terminal. It is a per-run flag; a config cannot turn it on.
- Apple allows at most two running macOS VMs per Mac.

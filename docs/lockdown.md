# Network lockdown

How `sour` keeps a VM's traffic on the proxy, what was tested by hand, and what
it changes in the plan. Recorded for
[#1](https://github.com/ncipollo/sour/issues/1) on 2026-12-28, on one Apple
silicon Mac.

## Decision

Use `tart run --net-fd`, not Softnet.

`--net-fd` connects the VM's network card to a socket owned by the parent
process. `sour` is that process, and it is the whole of the VM's network. There
is no NAT, routing or bridge, so a destination is reachable only if `sour`
implements it.

```
guest ──ethernet frames──► sour ──TCP──► mitmdump (127.0.0.1) ──► internet
```

- No root, SUID bit, `sudo` rule or firewall change.
- Tart is used as installed. Softnet is no longer a prerequisite.
- The trade-off: `sour` parses untrusted frames from the guest, so its network
  code is security-critical.

## Versions

| Component | Tested | Minimum |
|---|---|---|
| macOS (host) | 27.3.1 (26C91) | not established |
| macOS (guest) | 27.3 (26C62) | not established |
| Tart | 2.43.0 | 2.41.0, where `--net-fd` first appears in the source |
| mitmproxy | 12.3.2 | not established |
| smoltcp (prototype's TCP/IP stack) | 0.14.0 | not established |
| Softnet (not used) | 0.26.0 | not applicable |

Guest image: `ghcr.io/cirruslabs/macos-golden-gate-base`,
`sha256:c0d35e8553bbf76548ee27eaf7399b87520ce9774c21d1872cfac3c41dee79f6`.

## Virtual network

`sour` assigns every address, so nothing has to be detected.

| Role | Address |
|---|---|
| Gateway (`sour`) | `192.168.127.1/24` |
| Guest, assigned by `sour`'s DHCP reply | `192.168.127.2` |
| Proxy, as seen by the guest | `198.18.0.1:8080` |
| DNS server | none offered |

These addresses exist only between the VM and its parent process. An identical
subnet on the host's own network does not receive the guest's traffic.

The proxy address is deliberately **outside the guest's subnet**. With the proxy
on the subnet, macOS Local Network Privacy blocked Python with `No route to
host` and raised a permission prompt. Apple's `curl` and Safari were not
affected. At `198.18.0.1` (a range reserved for benchmarking) Python connected.

The implementation is `src/feature/network.rs`. It bounds the memory held by
guest connections rather than fixing how many there may be.

## What the prototype forwards

Everything not listed here is dropped before it reaches the TCP/IP stack.

| From the guest | Handling |
|---|---|
| ARP for the gateway address | answered |
| DHCP (UDP port 67) | answered with the fixed lease |
| TCP to `198.18.0.1:8080` | relayed to `127.0.0.1:8080` |
| IPv4 with options or fragments | dropped |
| IPv6 | dropped |
| Any other UDP, TCP, ICMP, ARP or ethertype | dropped |

The prototype was a throwaway Rust program and is not in this repository. It
creates a connected `AF_UNIX` `SOCK_DGRAM` pair, passes one end to Tart as file
descriptor 3, and reads one ethernet frame per datagram from the other.

## Commands

On the host:

```sh
tart clone ghcr.io/cirruslabs/macos-golden-gate-base:latest sour-lockdown-test

# Proxy, loopback only, with its CA in a disposable directory
mitmdump --listen-host 127.0.0.1 --listen-port 8080 --set confdir=./confdir

# Prototype; internally runs:
#   tart run --net-fd=3 sour-lockdown-test --no-clipboard --no-audio
netfd-proto sour-lockdown-test --no-clipboard --no-audio
```

Guest setup, run through `tart exec`, which does not use the VM's network. The
`-i` is required to pass a file on stdin.

```sh
tart exec -i sour-lockdown-test sh -c 'cat > /tmp/ca.pem' < confdir/mitmproxy-ca-cert.pem
tart exec sour-lockdown-test sudo -n security add-trusted-cert -d -r trustRoot \
  -k /Library/Keychains/System.keychain /tmp/ca.pem
tart exec sour-lockdown-test sudo -n /usr/sbin/networksetup -setwebproxy Ethernet 198.18.0.1 8080
tart exec sour-lockdown-test sudo -n /usr/sbin/networksetup -setsecurewebproxy Ethernet 198.18.0.1 8080
```

## Results

### Blocked paths

The control run used the same VM on Tart's default NAT networking. A block only
counts because the control reached the target.

`ROUTER` is the address of the physical network's router, a stand-in for any
other host on the local network. `GATEWAY` is the guest's default route.

| Path | Guest command | Control (NAT) | `sour` network | Result |
|---|---|---|---|---|
| TCP to public IP | `nc -vz -G 4 1.1.1.1 443` | reached | blocked | pass |
| HTTPS by hostname | `curl -m 8 --noproxy '*' https://example.com` | reached | blocked | pass |
| DNS, public resolver, UDP | `dig @1.1.1.1 example.com` | reached | blocked | pass |
| DNS, public resolver, TCP | `dig +tcp @1.1.1.1 example.com` | reached | blocked | pass |
| DNS to gateway | `dig @GATEWAY example.com` | reached | blocked | pass |
| Recursion through gateway | `dig @GATEWAY whoami.akamai.net` | reached | blocked | pass |
| System resolver | `dscacheutil -q host -a name apple.com` | reached | blocked | pass |
| ICMP, public | `ping -c 2 1.1.1.1` | reached | blocked | pass |
| ICMP, gateway | `ping -c 2 GATEWAY` | reached | blocked | pass |
| UDP/QUIC | QUIC version-negotiation packet to `1.1.1.1:443` | reached | blocked | pass |
| IPv6, public | `curl -6 'https://[2606:4700:4700::1111]/'` | reached | blocked | pass |
| IPv6, link neighbors | `ping6 -c 2 ff02::1%en0`, ignoring own replies | reached | blocked | pass |
| LAN host, ICMP | `ping -c 2 ROUTER` | reached | blocked | pass |
| LAN host, TCP 53, 80, 443 | `nc -vz -G 4 ROUTER <port>` | reached | blocked | pass |

### Proxy path

| Case | Result |
|---|---|
| `curl -x http://198.18.0.1:8080`, HTTPS and HTTP | pass |
| `curl` with `HTTPS_PROXY` set, CA trusted in the system keychain | pass |
| Safari with the system proxy set and CA trusted, no certificate warning | pass |
| System and Homebrew Python, HTTP using the system proxy | pass |
| Node, TCP connection to the proxy address | pass |
| `curl` with only the system proxy set | **fail**: `curl` ignores it |
| `curl` with a proxy set but the CA not yet trusted | fails closed (TLS error) |
| Some Apple services (for example `gsa.apple.com`) | fail closed: TLS errors through the proxy |
| 200 requests, 50 at a time | pass, 200 of 200 |

Command-line tools therefore need the proxy environment variables as well as the
system proxy (#8).

### Proxy death

| Case | Proxied requests | Every blocked-path probe |
|---|---|---|
| `mitmdump` killed while the VM runs | fail: connection reset | blocked |
| The `sour` network process killed while the VM runs | fail: cannot connect | blocked |

Killing the network process leaves the VM **running with no network**. `sour`
should still stop and delete it.

## Host services

A full TCP scan (ports 1–65535) from the guest:

| Network | Target | Open ports |
|---|---|---|
| Default NAT (control) | host gateway | 9: DNS (53, 853), AirPlay (5000, 7000), and five belonging to other system services and apps |
| `sour` network | gateway address | none |
| `sour` network | proxy address | only 8080, the proxy |

The proxy is the one remaining path to the host. A request for
`http://127.0.0.1:8765/` sent through `mitmdump` **reached a loopback-only
server on the host**. The policy addon (#7) must refuse loopback, link-local and
private destinations.

## Gateway detection

Not needed. `sour` chooses the gateway and hands it out by DHCP, so it is the
same on every run and can be written into the golden image.

## Proxy bind address

`mitmdump` listens on `127.0.0.1`, which the local network cannot reach, and can
start before the VM exists. `sour` should let the OS choose the port and pass it
to the network code; the guest-facing `198.18.0.1:8080` stays fixed. Other
processes on the host can connect to a loopback proxy.

## DNS

The guest cannot resolve names and does not need to: with an explicit proxy, the
proxy resolves them. No DNS server is offered, so there is no DNS channel out of
the guest.

The proxy's own lookups are still a channel: a guest can encode data in a
hostname. The addon (#7) must decide on a hostname before anything resolves it.

## Performance

Transfers of a local file through `mitmdump` with
`--set stream_large_bodies=1m`:

| Direction | Host to proxy | Guest to proxy |
|---|---|---|
| Download, 500 MB | about 1.25 GB/s | about 1.0 GB/s |
| Upload, 200 MB | about 1.0 GB/s | about 0.77 GB/s |

A 50 MB HTTPS download from the internet through the proxy took about as long as
a direct one. The same file over plain HTTP did not finish in 40 s through
`mitmdump` run on the host alone, with or without streaming. The cause is not
known.

## Softnet, rejected

Softnet was the original plan. Its lockdown was **not tested**; it was set aside
because it needs root. These notes come from running Tart without that privilege
and from reading the Tart 2.43.0 and Softnet 0.26.0 sources.

- Run without privileges from a non-interactive shell, Tart exits 1 with
  `root privileges are required to run and passwordless sudo was not available`.
- From an interactive shell, Tart asks for the `sudo` password and sets the SUID
  bit itself.
- One-time setup would be either of:
  - SUID:
    `sudo sh -c 'p=$(realpath "$(command -v softnet)"); chown root "$p" && chmod u+s "$p"'`.
    Any local account can then start Softnet as root.
  - A passwordless `sudo` rule. If the binary is in a user-writable location,
    pin its hash, or the rule lets the user run anything as root.
- Softnet chooses a random private `/29` for each run, so the `/32` allow rule
  in #1 cannot be written before `tart run`. Its `@host` rules would be needed.

## Limits of this test

- One Mac and one guest image.
- The prototype accepts 128 connections at a time. A real implementation should
  not have a fixed limit.
- Local Network Privacy was observed only for processes started by `tart exec`.
- Safari was not retried after killing the proxy.

## Effect on later issues

| Issue | Change |
|---|---|
| #4 doctor | Drop the Softnet and privilege checks. Require Tart 2.41.0 or later. |
| #5 VM wrapper | Replace the Softnet flags with a required `--net-fd` socket. Replace gateway detection with the virtual network itself. |
| #6 proxy | Listen on loopback. Start before the VM. Enable `stream_large_bodies`. |
| #7 addon | Refusing host and private destinations is required. Do not resolve denied hosts. |
| #8 golden image | The proxy address is fixed, so it can be built in. Set environment variables too. |
| #9 run | Order stays proxy, then VM. Stop the VM if the proxy or network fails. |
| #10 host services | Closed by the design, apart from the proxy path covered in #7. |
| #11 README, #12 release | Remove Softnet from prerequisites. |

The virtual network (ARP, DHCP, TCP relay) is new work, tracked in
[#15](https://github.com/ncipollo/sour/issues/15).

## Unlisted HTTPS hosts are tunnelled locally

To record the paths that a client tries on a host that the policy does not list, the addon accepts
the `CONNECT` for a name on port 443, answers the TLS handshake with a certificate made for the
name the client asked for, and refuses every request inside. What keeps this from becoming a
path to the network:

- `tls_clienthello` sets `establish_server_tls_first` to false for such a client, so TLS is not
  first established upstream, and `connection_strategy=lazy` opens no connection before a request
  is allowed. The `server_connect` hook and the guarded resolver refuse any connection anyway.
- `decide` never allows a request from such a client, whatever its `Host` header, `:authority` or
  SNI names. Injection happens only for an allowed request.
- Raw TCP, UDP and DNS stay blocked, and a hook that raises blocks the flow.

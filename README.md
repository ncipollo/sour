# sour

`sour` runs a disposable macOS VM whose only way out to the network is a proxy on your Mac that
enforces a deny-by-default list of destinations. Each run clones a fresh VM from a local golden
image, logs every request, and deletes the VM afterwards.

```
┌──────────── macOS VM ─┐       ┌───────────── your Mac ────────────────┐
│ apps, shells, agents  │──────►│ sour's virtual network ──► mitmproxy  │──► allowed
│ (untrusted)           │ frames│ (ARP, DHCP, TCP relay)     (policy)   │    destinations
└───────────────────────┘       └───────────────────────────────────────┘
```

It narrows what code in the VM can reach. It is not a guarantee against every way of getting data
out: read [what is enforced](#how-it-works-and-what-it-protects-against) and the
[known limits](#known-limits) first.

## Prerequisites

- A Mac with Apple silicon.
- [Tart](https://github.com/openai/tart) 2.41.0 or later and
  [mitmproxy](https://github.com/mitmproxy/mitmproxy) 12.0.0 or later. [`sour setup`](#sour-setup)
  installs both with [Homebrew](https://brew.sh), or follow their own instructions for
  [Tart](https://tart.run/quick-start/) and
  [mitmproxy](https://docs.mitmproxy.org/stable/overview/installation/).
- Disk space for the golden image: the download is about 34 GB for `base` and 70 GB for `xcode`
  (less for some older [macOS versions](docs/image.md#macos-versions)).

To keep the images on an external drive instead, see [`sour storage`](#sour-storage).

No root, `sudo` rule or firewall change is needed.

## Install

### From a release

Download the archive and its checksum from the
[latest release](https://github.com/ncipollo/sour/releases/latest), then:

```sh
shasum -a 256 -c sour-aarch64-apple-darwin.tar.gz.sha256
tar -xzf sour-aarch64-apple-darwin.tar.gz
xattr -d com.apple.quarantine sour 2>/dev/null   # see below
mv sour /usr/local/bin/                          # or anywhere on your PATH
```

The binary is not signed or notarized with an Apple developer identity, so macOS blocks a copy
downloaded with a browser until its quarantine attribute is removed. Do that only after the
checksum matches.

### With Cargo

With a [Rust toolchain](https://rustup.rs):

```sh
cargo install --git https://github.com/ncipollo/sour
```

`sour` is not on crates.io; the `sour` crate there is an unrelated project.

## Quick start

```sh
sour setup                        # install Tart and mitmproxy
sour doctor                       # check the prerequisites
sour image build                  # build the golden image, once

cat > policy.toml <<'POLICY'
version = 1

[[allow]]
host = "github.com"

[[allow]]
host = "*.githubusercontent.com"
POLICY

sour run --policy policy.toml
```

A VM window opens. Use it as you like, then shut it down from inside or press Ctrl-C in the
terminal. The VM is deleted and the path of the log is printed.

Every process `sour` starts dies with it, even after `kill -9`. A killed run cannot delete its VM,
which stays, stopped, until a run with `--remove-leftovers`.

## Usage

**Setting up an agent?** Point it at `sour info`, which documents installing, configuring and running
`sour` without a person at the keyboard.

### `sour info [topic]`

Prints that documentation; without a topic it lists them. `sour instructions` is the same command.
An unknown topic exits with status 2.

### `sour run --policy <file>`

Runs a throwaway VM until it shuts down, something fails, or you interrupt it. It is deleted
afterwards unless you [save it](#saving-a-vm).

| Flag | Default | Meaning |
|---|---|---|
| `--policy <file>` | required | The [network policy](docs/policy.md). |
| `--image <name>` | `sour-golden-base` | The golden image to clone. |
| `--volume <name[:ro]>` | none | Attach a [volume](#sour-volume) at `/Volumes/<name>`, read-only with `:ro`. Repeat for more. |
| `--headless` | off | Run without a window. Use `tart exec <vm> ...` to work in it. |
| `--keep-vm` | off | Stop the VM but do not delete it, for debugging. |
| `--remove-leftovers` | off | First delete VMs that crashed runs left behind. Without it they are only listed. |
| `--save` | off | [Save the VM](#saving-a-vm) over the image the run started from. |
| `--save-as <name>` | none | [Save the VM](#saving-a-vm) to a new image. |
| `--offline` | off | Use the cached copy of a [shared policy](docs/policy.md#extending-a-shared-policy). |

`sour run` prints these two lines on stderr, so that scripts know which VM to use with
`tart exec` and when:

```
sour: started VM sour-run-<pid>-<random>
sour: VM ready
```

The second appears once the Tart guest agent answers. An image without the agent runs as usual but
never prints it.

The VM is not created until the proxy has loaded the policy. If the proxy or the virtual network
fails, the VM is stopped. Exit status is 0 when the VM shut down cleanly, 1 for any failure,
including an interrupt, and 2 for bad arguments.

#### Saving a VM

A run is disposable unless you ask otherwise:

```sh
sour run --policy policy.toml --save              # replace the image the run started from
sour run --policy policy.toml --save-as sour-dev  # write a new image
```

The VM is saved only when it is **shut down from inside**, for example with Apple menu > Shut Down.
Ctrl-C, closing the VM window, a failure and `tart stop` all leave the images unchanged, and `sour`
exits 1. `--save-as` refuses a name that exists, and neither flag goes with `--keep-vm`.

**Everything from the run is kept**, including logins, tokens you typed and malicious files, and it
is there in every later run of that image, whatever that run's policy. Injected secrets stay on your
Mac, and the policy's `[env]` values are held in memory rather than saved. If two runs save to the
same image, the last one to finish wins.

### `sour volume`

A volume is a disk image on your Mac, or in the [storage location](#sour-storage), that outlives runs, for caches, checkouts and build output.

```sh
sour volume create cache --size 50G
sour run --policy policy.toml --volume cache
sour volume list
sour volume delete cache
```

The size is a limit in `M`, `G` or `T`; the image only takes up what is written. `delete` asks first
unless given `--yes`. One run at a time can use a volume. Creating one needs macOS 26 or later.

A volume carries whatever a run leaves on it, including anything malicious, into later runs, which
may have a broader policy. Keep separate volumes for separate levels of trust, or attach with `:ro`.
See [docs/volume.md](docs/volume.md).

### `sour storage`

Images, VMs and volumes are on the internal disk unless you choose another place, such as a folder on
an external APFS drive:

```sh
sour storage set /Volumes/Drive/sour   # saved for every later command
sour image build                       # builds on the drive
sour storage show
sour storage reset                     # back to the defaults
```

- `set` moves nothing. Images and volumes made before stay where they were, and are seen again after
  `reset`.
- When the location is not there, such as with the drive unplugged, `run`, `image build`, `doctor`,
  `setup` and `volume` fail and name it. They never fall back to the default.
- A saved location overrides `TART_HOME`.
- The CA, image passwords and run logs stay on your Mac, so a drive is not portable to another Mac.
  Image passwords are filed by image name, so building the same name in a second location replaces
  the password file of the first.

### `sour image build`

Builds the golden image. It asks before replacing one. See [docs/image.md](docs/image.md) for what
it changes and where the new account password is stored. **Never publish the image**: the macOS
license does not allow redistributing it.

| Flag | Default | Meaning |
|---|---|---|
| `--flavor <base\|xcode>` | `base` | The upstream image to start from. |
| `--os <version>` | `golden-gate` | [macOS version](docs/image.md#macos-versions): `sonoma`, `sequoia`, `tahoe` or `golden-gate`. Only `golden-gate` is tested. |
| `--name <name>` | `sour-golden-<flavor>` | Name of the local image. For another version, `sour-golden-<os>-<flavor>`. |
| `--yes` | off | Replace an existing image without asking. |
| `--file <file>` | none | Build from an [image definition](#image-definitions). Not with `--flavor`, `--os` or `--name`. |
| `--offline` | off | With `--file`: use the cached copy of a repository the definition extends. |

Exit status is 0 on success, 1 on failure and 2 for bad arguments.

#### Image definitions

A file can say what to install, so that nothing has to be installed by hand:

```toml
version = 1
name = "sour-golden-dev"
flavor = "base"                 # or "xcode"
os = "golden-gate"
packages = ["jq", "ripgrep"]    # Homebrew formulae or casks
scripts = ["setup.sh"]          # relative to this file, run in order

[[allow]]                       # applies only while building
host = "formulae.brew.sh"

[[allow]]
host = "ghcr.io"

[[allow]]
host = "pkg-containers.githubusercontent.com"
```

```sh
sour image build --file image.toml
sour run --image sour-golden-dev --policy policy.toml
```

The image is provisioned offline as usual, then booted again behind the proxy, where `brew install`
and each script run as `admin`. Only what the file's `allow` and `deny` rules permit can be reached,
and nothing can be [injected](#keeping-api-keys-out-of-the-vm), so private repositories do not work.
If a step fails, the existing image stays as it was. See [docs/image.md](docs/image.md#image-definitions).

A definition can [build on a shared one](docs/image.md#extending-a-shared-definition) from a git
repository with `extends = "owner/repo"`.

**A definition's scripts decide what every later run of the image starts with.** Read one you did
not write before building it.

### `sour setup`

Installs or upgrades Tart and mitmproxy with Homebrew, and skips what is already current. A tool
installed some other way is left alone, and the command fails if it is too old. Without Homebrew,
a missing tool makes it stop with instructions. If there is no `sour-golden-base` image, it asks
whether to build one. Do not run it while a VM is running. It takes no flags.

Exit status is 0 on success, including when you decline the image, and 1 on failure.

### `sour doctor`

Checks the host, Tart, mitmproxy, the golden image, the proxy CA, the number of running VMs and
`git`, which only [shared configuration](docs/repositories.md) needs.
Exit status is 1 if a required check fails.

| Flag | Default | Meaning |
|---|---|---|
| `--image <name>` | `sour-golden-base` | The golden image to look for. |

### `sour policy check <file>`

Validates a policy file.

| Flag | Default | Meaning |
|---|---|---|
| `--host <host[:port]>` | none | Also print `allow` or `deny` for this destination (port 443 if not given). |
| `--method <method>` | any | With `--host`: ask about this HTTP method. |
| `--path <path>` | any | With `--host`: ask about this URL path. |
| `--offline` | off | Use the cached copy of a [shared policy](docs/policy.md#extending-a-shared-policy). |

Exit status is 0 when the file is valid, whatever the answer, and 1 otherwise.

## Policy

Everything not listed is denied. Ports default to 443.

```toml
version = 1

[[allow]]
host = "example.com"
ports = [80, 443]

[[allow]]
host = "*.example.org"   # subdomains only, not example.org itself

[[deny]]
host = "private.example.org"   # an exception; every port unless `ports` is given
```

A matching `deny` rule always beats an `allow` rule. Either kind takes `methods`, such as
`["GET", "HEAD"]`, to cover only [those HTTP methods](docs/policy.md#methods), and `paths`, such
as `["/v1/*"]`, to cover only [those URL paths](docs/policy.md#paths).

A policy can be [split into files](docs/policy.md#splitting-a-policy) with
`include = ["github.toml"]`.

A policy can [build on a shared one](docs/policy.md#extending-a-shared-policy) from a git
repository with `extends = "owner/repo"`, and override it host by host.

The full format and matching rules are in [docs/policy.md](docs/policy.md).

### Keeping API keys out of the VM

The proxy can add a key from your Mac to HTTPS requests for a host, so the VM never holds it:

```toml
[[allow]]
host = "api.github.com"

[[inject]]
host = "api.github.com"
header = "Authorization"
value = "Bearer ${{cmd:gh auth token}}"   # or ${{env:GITHUB_TOKEN}}
```

`cmd:` **runs the command on your Mac** when a run starts, so only run policies you trust. The VM
can still use the key for anything the API allows, and sees it if the API echoes it back. See
[Injecting secrets](docs/policy.md#injecting-secrets).

### Environment variables in the VM

```toml
[env]
GITHUB_TOKEN = "placeholder"   # for tools that refuse to start without a key
```

`sour run` sets these in the VM's shells before it prints `sour: VM ready`. Everything in the VM can
read them, so use [injection](#keeping-api-keys-out-of-the-vm) for real keys. See
[Environment variables](docs/policy.md#environment-variables).

## Logs

Every request the proxy decides on, from every run and image build, is recorded in one SQLite
database, `~/.sour/requests.db`, readable only by you. The table `runs` has a row for each run with
its image, the image it saved, its policy and its times; `requests` has the rows below. Query it
with `sqlite3`:

```sh
sqlite3 ~/.sour/requests.db "SELECT host, port, reason, COUNT(*) FROM requests WHERE event = 'deny' GROUP BY 1, 2, 3"
```

Each run also has a folder in `~/.sour/runs/`, named by its start time (UTC) and run id, with
`mitmdump.log` and `tart.log`. It stays after the VM is deleted, and nothing deletes it
automatically. An install from before sour used `~/.sour` is moved there the first time any
command runs.

| `event` | Meaning |
|---|---|
| `allow` | A request was let through. |
| `deny` | A request or connection was refused. |
| `tls_failed` | A client would not accept the proxy's certificate. |
| `blocked_protocol` | Traffic that is not HTTP was refused. |
| `error` | The policy addon failed; whatever it was handling was blocked. |

Requests to HTTPS hosts that the policy does not list are recorded with their method and path
and still refused.

To work out what a VM needs and turn it into policy rules, see `sour info discover`.

Ask without writing SQL:

```sh
sour logs runs
sour logs summary --outcome denied
sour logs search --host '*.github.com' --json
```

Bodies, headers and query strings are not logged. Hostnames and paths are. See
[docs/log.md](docs/log.md).

## How it works and what it protects against

`tart run --net-fd` connects the VM's network card to `sour`, which is then the whole of the VM's
network. It answers ARP and DHCP and relays TCP from one address to mitmproxy on loopback. There is
no NAT, routing or DNS server. [docs/lockdown.md](docs/lockdown.md) lists what was tried against it
and what was blocked.

**Trusted:** your Mac, `sour`, Tart, mitmproxy and your policy.

**Not trusted:** everything in the guest, including anyone with administrator rights there.
Changing the guest's proxy settings removes its access rather than widening it.

**Enforced:**

- The guest reaches nothing on the internet, the local network or your Mac except through the proxy.
- The proxy lets through HTTP and HTTPS to destinations in the policy, and refuses names that lead
  to loopback, link-local or private addresses unless the address is listed too.
- Without a healthy proxy the guest has no network, and the VM is stopped.
- No host directories, clipboard or audio are shared with the VM.

## Known limits

- Apps that pin certificates or ignore the system proxy do not work. They fail closed rather than
  get around the proxy. This includes some Apple services.
- Only HTTP and HTTPS work: no SSH, raw TCP, UDP or DNS.
- Command-line tools get the proxy from environment variables set for shells. A program started
  without a shell may not see them, and then has no network.
- Rules apply to the whole VM, not to individual programs in it.
- Apple allows at most two running macOS VMs per Mac.
- [Volumes](#sour-volume) keep what a run writes, so runs that share one are not isolated from each
  other.
- The proxy is the one path to your Mac. `sour` also parses untrusted network frames from the
  guest, which makes that code security-critical.
- **Allowed domains are a data path.** Anything the guest can read can be sent to a domain you
  allowed. Allow as little as you can.
- The proxy does not recognize your Mac's own public addresses, if it has any.
- An [injected key](docs/policy.md#injecting-secrets) is hidden from the VM but usable by it, and
  an API that echoes credentials back exposes it.
- A policy with a `cmd:` reference, in it or in a file it includes, runs that command on your Mac.
- A policy that `extends` a repository changes whenever that repository does.
- Other programs running on your Mac can connect to the proxy while a run is active.
- Golden images are built locally and must not be redistributed.

## Releasing

A release is built when a version tag is pushed, and the tag has to equal the version in
`Cargo.toml`. Later versions are bumped with [sheepit](https://github.com/ncipollo/sheepit).

## License

`sour` is MIT licensed (see [LICENSE](LICENSE)). Tart is separately licensed under
FSL-1.1-ALv2 and mitmproxy under MIT. They are installed from their own
distributions, by you or by `sour setup`; none of their code or binaries
are included here.

# Usage and reference

## Prerequisites

- A Mac with Apple silicon.
- [Tart](https://github.com/openai/tart) 2.41.0 or later and
  [mitmproxy](https://github.com/mitmproxy/mitmproxy) 12.0.0 or later. [`sour setup`](#sour-setup)
  installs Tart with [Homebrew](https://brew.sh) and mitmproxy from PyPI into a Python virtual
  environment of its own. To install them yourself, follow the instructions for
  [Tart](https://tart.run/quick-start/) and
  [mitmproxy](https://docs.mitmproxy.org/stable/overview/installation/). mitmproxy has to run on a
  Python that has the `sqlite3` module: **the Homebrew cask does not**, so `sour` cannot use it.
  Use `pip`, or the environment that `sour setup` makes.
- Disk space for the golden image: the download is about 34 GB for `base` and 70 GB for `xcode`
  (less for some older [macOS versions](image.md#macos-versions)).

To keep the images on an external drive instead, see [`sour storage`](#sour-storage).

No root, `sudo` rule or firewall change is needed.

## Installing from a release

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

## `sour info [topic]`

Prints that documentation; without a topic it lists them. `sour instructions` is the same command.
An unknown topic exits with status 2.

## `sour run [config]`

Runs a throwaway VM until it shuts down, something fails, or you interrupt it. It is deleted
afterwards unless you [save it](#saving-a-vm).

| Flag | Default | Meaning |
|---|---|---|
| `config` | `./sour.toml` | The [config](config.md) whose `policy` section to use. Fails if no path is given and the working directory has no `sour.toml`. |
| `--policy <file>` | none | A [network policy](policy.md) file on its own, in place of a config. |
| `--image <name>` | `[run] image` of the [config](config.md#the-image-a-run-starts-from), else `sour-golden-base` | The golden image to clone. |
| `--volume <name[:ro]>` | none | Attach a [volume](#sour-volume) at `/Volumes/<name>`, read-only with `:ro`. Repeat for more. |
| `--headless` | off | Run without a window. Use `sour exec` to work in it. |
| `--clipboard` | off | Share the clipboard between the Mac and the VM, both ways. Needs a window, so it conflicts with `--headless`. Weakens isolation: see [what it protects against](#how-it-works-and-what-it-protects-against). |
| `--keep-vm` | off | Stop the VM but do not delete it, for debugging. |
| `--remove-leftovers` | off | First delete VMs that crashed runs left behind. Without it they are only listed. |
| `--save` | off | [Save the VM](#saving-a-vm) over the image the run started from. |
| `--save-as <name>` | none | [Save the VM](#saving-a-vm) to a new image. |
| `--offline` | off | Use the cached copy of a [shared policy](policy.md#extending-a-shared-policy). |

`sour run` prints these two lines on stderr, so that scripts know which VM to use with
`sour exec` and when:

```
sour: started VM sour-run-<pid>-<random>
sour: VM ready
```

The second appears once the Tart guest agent answers. An image without the agent runs as usual but
never prints it.

While it runs, edits to the policy file apply without a restart: see
[changing the policy during a run](policy.md#changing-the-policy-during-a-run).

The VM is not created until the proxy has loaded the policy. If the proxy or the virtual network
fails, the VM is stopped. Exit status is 0 when the VM shut down cleanly, 1 for any failure,
including an interrupt, and 2 for bad arguments.

### Saving a VM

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

## `sour exec [vm] -- <command>`

Runs a command in a running VM by way of `tart exec`, with the saved [storage](#sour-storage)
location, so `TART_HOME` need not be set by hand. Standard input, output, error and the exit status
pass through.

| Flag | Meaning |
|---|---|
| `vm` | The VM to use. Without it, the only running `sour run` VM; with none or several, it fails and lists them. |
| `-i`, `--interactive` | Keep standard input open, to pipe text in. |
| `-t`, `--tty` | Give the command a terminal. |

The command is not run in a shell, so the guest's proxy variables are missing unless you wrap it:

```sh
sour exec -- zsh -c 'curl -sS https://github.com'
pbpaste | sour exec -i -- pbcopy          # copy text to the VM's clipboard
sour exec -- pbpaste | pbcopy             # and back
```

Shutting the guest down this way can report `Transport became inactive`; judge by `sour run`'s exit
status.

## `sour volume`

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
See [docs/volume.md](volume.md).

## `sour storage`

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

## `sour image build`

Builds the golden image. It asks before replacing one. See [docs/image.md](image.md) for what
it changes and where the new account password is stored. **Never publish the image**: the macOS
license does not allow redistributing it.

| Flag | Default | Meaning |
|---|---|---|
| `--flavor <base\|xcode>` | `base` | The upstream image to start from. |
| `--os <version>` | `golden-gate` | [macOS version](image.md#macos-versions): `sonoma`, `sequoia`, `tahoe` or `golden-gate`. Only `golden-gate` is tested. |
| `--name <name>` | `sour-golden-<flavor>` | Name of the local image. For another version, `sour-golden-<os>-<flavor>`. |
| `--yes` | off | Replace an existing image without asking. |
| `config` | `./sour.toml`, see below | The [config](config.md) whose `image` section describes the image. Not with `--flavor`, `--os`, `--name` or `--file`. |
| `--file <file>` | none | Build from an [image definition](#image-definitions) file on its own. Not with `--flavor`, `--os` or `--name`. |
| `--offline` | off | Use the cached copy of a repository the config or definition extends. |

Without a path, `./sour.toml` is used when it has an `image` section and none of `--flavor`, `--os`,
`--name` or `--file` is given. Otherwise the default image is built. A config that is named has to
have an `image` section.

Exit status is 0 on success, 1 on failure and 2 for bad arguments.

### Image definitions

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

To keep the definition and the policy together, put both in a [`sour.toml`](config.md) and run
`sour image build` and `sour run` with no path.

The image is provisioned offline as usual, then booted again behind the proxy, where `brew install`
and each script run as `admin`. Only what the file's `allow` and `deny` rules permit can be reached,
and nothing can be [injected](policy.md#injecting-secrets), so private repositories do not work.
If a step fails, the existing image stays as it was. See [docs/image.md](image.md#image-definitions).

A definition can [build on a shared one](image.md#extending-a-shared-definition) from a git
repository with `extends = "owner/repo"`.

**A definition's scripts decide what every later run of the image starts with.** Read one you did
not write before building it.

## `sour setup`

Installs or upgrades Tart with Homebrew, and skips it if it is current. Tart installed some other
way is left alone, and the command fails if it is too old. Without Homebrew, a missing Tart makes it
stop with instructions. mitmproxy is installed from PyPI into `~/.sour/mitmproxy-venv`, which
`sour` runs in preference to any `mitmdump` on `PATH`. It needs a `python3` with `sqlite3`; the one
from Xcode's command line tools (`xcode-select --install`) has it. The Homebrew `mitmproxy` cask is
not used, because its bundled Python has no `sqlite3`. If there is no `sour-golden-base` image, it asks
whether to build one. Do not run it while a VM is running. It takes no flags.

Exit status is 0 on success, including when you decline the image, and 1 on failure.

## `sour doctor`

Checks the host, Tart, mitmproxy (its version, and that it can load the policy addon), the golden image, the proxy CA, the number of running VMs and
`git`, which only [shared configuration](repositories.md) needs.
If `./sour.toml` exists, doctor looks for the image that `sour run` would clone from it (`[run] image`), and
warns when the `image` section's own `name` has not been built. An unreadable `sour.toml` is a warning.
Exit status is 1 if a required check fails.

| Flag | Default | Meaning |
|---|---|---|
| `--image <name>` | `[run] image` of `./sour.toml`, else `sour-golden-base` | The golden image to look for. |

## `sour policy check <file>`

Validates a policy file.

| Flag | Default | Meaning |
|---|---|---|
| `--host <host[:port]>` | none | Also print `allow` or `deny` for this destination (port 443 if not given). |
| `--method <method>` | any | With `--host`: ask about this HTTP method. |
| `--path <path>` | any | With `--host`: ask about this URL path. |
| `--offline` | off | Use the cached copy of a [shared policy](policy.md#extending-a-shared-policy). |

Exit status is 0 when the file is valid, whatever the answer, and 1 otherwise.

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
[docs/log.md](log.md).

## How it works and what it protects against

`tart run --net-fd` connects the VM's network card to `sour`, which is then the whole of the VM's
network. It answers ARP and DHCP and relays TCP from one address to mitmproxy on loopback. There is
no NAT, routing or DNS server. [docs/lockdown.md](lockdown.md) lists what was tried against it
and what was blocked.

**Trusted:** your Mac, `sour`, Tart, mitmproxy and your policy.

**Not trusted:** everything in the guest, including anyone with administrator rights there.
Changing the guest's proxy settings removes its access rather than widening it.

**Enforced:**

- The guest reaches nothing on the internet, the local network or your Mac except through the proxy.
- The proxy lets through HTTP and HTTPS to destinations in the policy, and refuses names that lead
  to loopback, link-local or private addresses unless the address is listed too.
- Without a healthy proxy the guest has no network, and the VM is stopped.
- No host directories or audio are shared with the VM. The clipboard is not shared either, unless
  you pass `--clipboard` to `sour run`: then the VM can read whatever you copy (passwords, tokens)
  and send it to any allowed destination, and can put text on your clipboard that you may later
  paste into a terminal. It is a per-run flag; a config cannot turn it on.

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
- An [injected key](policy.md#injecting-secrets) is hidden from the VM but usable by it, and
  an API that echoes credentials back exposes it.
- A policy with a `cmd:` reference, in it or in a file it includes, runs that command on your Mac.
- A policy that `extends` a repository changes whenever that repository does.
- Other programs running on your Mac can connect to the proxy while a run is active.
- Golden images are built locally and must not be redistributed.

## Releasing

A release is built when a version tag is pushed, and the tag has to equal the version in
`Cargo.toml`. Later versions are bumped with [sheepit](https://github.com/ncipollo/sheepit).

## License

`sour` is MIT licensed (see [LICENSE](../LICENSE)). Tart is separately licensed under
FSL-1.1-ALv2 and mitmproxy under MIT. They are installed from their own
distributions, by you or by `sour setup`; none of their code or binaries
are included here.

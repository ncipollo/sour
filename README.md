# sour

`sour` runs a disposable macOS VM that can only reach the network destinations you allow. Use it to
run code you don't fully trust, such as a coding agent with permissions turned off, an unfamiliar
build script or a new dependency, without giving it your Mac or your network.

Each run clones a fresh VM from a local image, sends all of its traffic through a deny-by-default
proxy on your Mac, logs every request and deletes the VM afterwards.

It narrows what code in the VM can reach, but it is not a guarantee against data getting out:
anything in the VM can be sent to a destination you allow. Read the
[known limits](docs/usage.md#known-limits).

## Installation

You need a Mac with Apple silicon and a [Rust toolchain](https://rustup.rs).

```sh
cargo install sour-vm   # installs the `sour` command
```

Prebuilt binaries are also [available](docs/usage.md#installing-from-a-release).

## Setup

```sh
sour setup         # install Tart and mitmproxy
sour image build   # build the golden image, once
sour doctor        # check that everything is ready
```

The image that each run clones is a large download: about 34 GB, and you need 50 GB free.

To have programs installed in the image, describe it in a file and run
`sour image build --file image.toml`:

```toml
version = 1
name = "sour-golden-dev"
flavor = "base"                 # or "xcode"
packages = ["jq", "ripgrep"]    # Homebrew formulae or casks

[[allow]]                       # reachable only while building
host = "formulae.brew.sh"

[[allow]]
host = "ghcr.io"

[[allow]]
host = "pkg-containers.githubusercontent.com"
```

See [docs/image.md](docs/image.md) for more.

## Security policy

A policy is a TOML file that lists what the VM may reach. Everything else is denied.

- `[[allow]]` permits a `host`: a name, `*.` and a name for its subdomains, an IP address, or `*` for
  [every name](docs/policy.md#allowing-every-host).
- `[[deny]]` carves out an exception, and always wins over `allow`.
- Either can be narrowed with `ports`, `methods` and `paths`. `allow` defaults to port 443.
- `[[inject]]` adds an API key on your Mac, so that the VM never holds it.

```toml
version = 1

[[allow]]
host = "github.com"

[[allow]]
host = "*.githubusercontent.com"

[[allow]]
host = "api.github.com"
methods = ["GET", "HEAD"]   # read-only

[[inject]]
host = "api.github.com"
header = "Authorization"
value = "Bearer ${{cmd:gh auth token}}"   # runs on your Mac, when a request needs it
```

A running VM follows edits to the policy file within a few seconds; an invalid edit is refused and
the old policy stays in force.

Check a policy with `sour policy check policy.toml`. The full format is in
[docs/policy.md](docs/policy.md).

## Running

```sh
sour run                      # the policy in ./sour.toml
sour run --policy policy.toml # or a policy file on its own
```

Use the VM, then shut it down from inside or press Ctrl-C. The VM is deleted unless you pass
`--save` or `--save-as <name>`.

With no path, `sour run` reads the policy from `sour.toml` in the working directory. That file can
also hold the image, say which image runs start from (`[run] image`), and extend a shared repository for both: see [docs/config.md](docs/config.md).

Run `sour logs summary --outcome denied` to see what was blocked. See `sour help`,
`sour run --help` or the [reference](docs/usage.md) for everything else.

## Setting up with an agent

`sour` documents itself for agents. Ask yours to run `sour info` and set things up for you, for
example:

> Run `sour info`, then set up sour on this Mac and write a policy for this project.

`sour info` lists topics covering installation, images, policies, secrets, runs and logs, including
`sour info discover` for working out which destinations a task needs.

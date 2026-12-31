# sour: setup

## Requirements

- A Mac with Apple silicon.
- Tart 2.41.0 or later.
- mitmproxy 12.0.0 or later, on a Python that has the `sqlite3` module. The Homebrew cask does not,
  so `sour` cannot use it.
- A `python3` with `sqlite3` to install mitmproxy: Xcode's command line tools (`xcode-select --install`)
  or `brew install python`.
- Free disk space for the golden image: 50 GB for `base`, 100 GB for `xcode`.

## Install Tart and mitmproxy

```sh
sour setup </dev/null
```

It uses [Homebrew](https://brew.sh) to install Tart, and installs mitmproxy from PyPI into
`~/.sour/mitmproxy-venv`, which `sour` runs in preference to any `mitmdump` on `PATH`. It upgrades
both when it can. It takes no flags. **Do not run it while a VM is running**: it may replace the
tools in use.

- Tart installed without Homebrew is left alone. If it is too old, the command fails and says which
  version is needed.
- The Homebrew `mitmproxy` cask is left installed but unused.
- If Tart is missing and so is `brew`, it exits 1 before installing mitmproxy. Ask the user to install
  Homebrew: its installer asks for their password.
- If there is no `python3` with `sqlite3`, it exits 1 and says how to get one.
- If there is no `sour-golden-base` image, it then asks whether to build one. With `</dev/null` there
  is no answer, so it does not: build it with `sour info image`.

To install by hand instead:

```sh
brew install openai/tools/tart
mkdir -p -m 700 ~/.sour && chmod 700 ~/.sour
python3 -m venv ~/.sour/mitmproxy-venv
~/.sour/mitmproxy-venv/bin/python -m pip install mitmproxy
```

Without Homebrew, follow https://tart.run/quick-start/. Any other mitmproxy that runs on a Python with
`sqlite3` works too, if `mitmdump` is on `PATH` and there is no `~/.sour/mitmproxy-venv`. Do not use
the Homebrew cask (`brew install --cask mitmproxy`): its bundled Python has no `sqlite3`, so the
policy addon cannot load.

## Install sour

If you are reading this, `sour` is installed. To install it on another Mac, use a release from
https://github.com/ncipollo/sour/releases/latest, or with a Rust toolchain:

```sh
cargo install sour-vm
```

The crate is `sour-vm` and the command is `sour`; the `sour` crate on crates.io is an unrelated
project. Release binaries are not notarized; see
https://github.com/ncipollo/sour/blob/main/docs/usage.md#installing-from-a-release for verifying the
checksum and removing the quarantine attribute.

## Check

```sh
sour doctor
```

It prints one line per check: host, `tart`, `mitmdump` (its version, and a trial load of the policy
addon), golden image, proxy CA and running VMs. Each
starts with `ok`, `warn` or `FAIL`, and a problem ends with a hint in parentheses. It exits 1 if a
check fails.

Before the image is built, `golden image` is the one `FAIL` to expect; continue with
`sour info image`. A missing proxy CA is `ok`: it is created on first use.

If `mitmdump` fails with `cannot load the policy addon` (or `sour image build` fails with
`cannot create the proxy CA` and `ModuleNotFoundError` in `mitmdump.log`), that mitmproxy's Python
lacks a module, usually `sqlite3` in the Homebrew cask. Run `sour setup` to install one that works.

| Flag | Default | Meaning |
|---|---|---|
| `--image <name>` | `sour-golden-base` | The golden image to look for. |

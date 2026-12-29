# sour: setup

## Requirements

- A Mac with Apple silicon.
- Tart 2.41.0 or later.
- mitmproxy 12.0.0 or later.
- Free disk space for the golden image: 50 GB for `base`, 100 GB for `xcode`.

## Install Tart and mitmproxy

With [Homebrew](https://brew.sh). If `brew` is missing, ask the user to install it: its installer
asks for their password.

```sh
brew install openai/tools/tart
brew install --cask mitmproxy
```

Without Homebrew, follow https://tart.run/quick-start/ and
https://docs.mitmproxy.org/stable/overview/installation/. `tart` and `mitmdump` must be on `PATH`.

## Install sour

If you are reading this, `sour` is installed. To install it on another Mac, use a release from
https://github.com/ncipollo/sour/releases/latest, or with a Rust toolchain:

```sh
cargo install --git https://github.com/ncipollo/sour
```

The `sour` crate on crates.io is an unrelated project. Release binaries are not notarized; see the
README for verifying the checksum and removing the quarantine attribute.

## Check

```sh
sour doctor
```

It prints one line per check: host, `tart`, `mitmdump`, golden image, proxy CA and running VMs. Each
starts with `ok`, `warn` or `FAIL`, and a problem ends with a hint in parentheses. It exits 1 if a
check fails.

Before the image is built, `golden image` is the one `FAIL` to expect; continue with
`sour info image`. A missing proxy CA is `ok`: it is created on first use.

| Flag | Default | Meaning |
|---|---|---|
| `--image <name>` | `sour-golden-base` | The golden image to look for. |

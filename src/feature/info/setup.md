# sour: setup

## Requirements

- A Mac with Apple silicon.
- Tart 2.41.0 or later.
- mitmproxy 12.0.0 or later.
- Free disk space for the golden image: 50 GB for `base`, 100 GB for `xcode`.

## Install Tart and mitmproxy

```sh
sour setup </dev/null
```

It uses [Homebrew](https://brew.sh) to install what is missing and upgrade what is outdated, and
skips what is current. It takes no flags. **Do not run it while a VM is running**: it may replace the
tools in use.

- A tool that was installed without Homebrew is left alone. If it is too old, the command fails and
  says which version is needed.
- If a tool is missing and so is `brew`, it exits 1 and changes nothing. Ask the user to install
  Homebrew: its installer asks for their password.
- If there is no `sour-golden-base` image, it then asks whether to build one. With `</dev/null` there
  is no answer, so it does not: build it with `sour info image`.

To install by hand instead:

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

It prints one line per check: host, `tart`, `mitmdump`, golden image, proxy CA and running VMs. Each
starts with `ok`, `warn` or `FAIL`, and a problem ends with a hint in parentheses. It exits 1 if a
check fails.

Before the image is built, `golden image` is the one `FAIL` to expect; continue with
`sour info image`. A missing proxy CA is `ok`: it is created on first use.

| Flag | Default | Meaning |
|---|---|---|
| `--image <name>` | `sour-golden-base` | The golden image to look for. |

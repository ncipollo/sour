# The golden image

Each run clones a throwaway VM from a local golden image. `sour image build`
makes that image with `scripts/build-image.sh`, which is embedded in the binary.

**Never push the built image to a registry or share it.** The macOS license does
not allow redistributing it, and `sour` has no command that does so. The upstream
image is downloaded by you, from its public registry, when you build.

## Building

```sh
sour image build                  # sour-golden-base, about 34 GB to download
sour image build --flavor xcode   # sour-golden-xcode, about 70 GB to download
sour image build --os tahoe       # sour-golden-tahoe-base
sour image build --name my-image  # another local name
```

## macOS versions

| `--os` | macOS | Download: `base` / `xcode` | Free space needed: `base` / `xcode` | Tested |
|---|---|---|---|---|
| `golden-gate` (default) | 27 | 34 / 70 GB | 50 / 100 GB | `base`, with a 27.3 guest |
| `tahoe` | 26 | 27 / 70 GB | 60 / 150 GB | no |
| `sequoia` | 15 | 25 / 68 GB | 60 / 150 GB | no |
| `sonoma` | 14 | 22 / 63 GB | 60 / 150 GB | no |

The untested versions are built the same way, but nobody has yet run the build or
the [network lockdown](lockdown.md) checks on them.

To use an image other than `sour-golden-base`, name it:

```sh
sour doctor --image sour-golden-tahoe-base
sour run --image sour-golden-tahoe-base --policy policy.toml
```

## Image definitions

`sour image build --file image.toml` installs what the file lists. The keys are documented by
`sour info image` ([the page](../src/feature/info/image.md)).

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

### Extending a shared definition

A definition can build on one kept in a [configuration repository](repositories.md):

```toml
version = 1
extends = "owner/repo"
name = "sour-golden-dev"
packages = ["jq"]
```

The base is the definition the repository's `sour.toml` names. It cannot use `extends` itself, and
its scripts have to be inside the repository.

| Item | Result |
|---|---|
| `name`, `flavor`, `os` | Yours if set, else the base's. |
| `packages` | Both, installed with one `brew install`. |
| `scripts` | The base's, then yours, each relative to its own file. |
| `allow`, `deny` | If you have any rule for a host, all base rules for exactly that host are dropped. |

The repository is fetched at each build; `--offline` uses the cached copy. Every step of one build
uses the same commit, which is written to `extends.txt` in the build's folder. A changed base does
not change images already built. **The base's scripts decide what later runs start with**, so
extend only repositories you trust, or pin a commit.

The order is:

1. The file is checked and its scripts read, before anything is downloaded.
2. The usual build provisions the VM with no network.
3. The script calls the hidden `sour image install`, which starts the proxy with the file's rules,
   boots the VM headless on `sour`'s network and runs each step with `tart exec`.
4. The guest is shut down, and only then does the VM take the image's name.

The request log, `mitmdump.log` and `tart.log` are in a `runs/<time>-image-build/` folder.

## Storing images elsewhere

`sour storage set <directory>` saves a location in `~/Library/Application Support/sour/config.toml`.
From then on `TART_HOME` is `<directory>/tart` for everything `sour` starts, and volumes are in
`<directory>/volumes`. A `.sour-storage` file marks the directory, so that an empty folder left at a
drive's mount point is not mistaken for it. Use an APFS drive: Tart clones images with APFS.

## Saving a run to an image

`sour run --save` and `--save-as` turn the run's stopped VM into an image with `tart rename`. A
replaced image is renamed to `<name>-replaced` first and deleted once the VM has its name.

`tart run` exits 0 both when the guest shuts down and when the host stops the VM, so `sour` saves
only if `tart.log` says `guest has stopped the virtual machine`.

For a run that saves, the policy's `[env]` values are written to a `tmpfs` at
`/private/var/run/sour`. `/etc/sour/env.sh` gets one line that reads that file if it is there.

## Replacing an image

An existing image of the same name is replaced only after you confirm, or with
`--yes`. The new image is built aside and takes the name only once it is
complete, so a failed build leaves the old one in place.

The script can also be run from a checkout, with `sour` on `PATH` or named by
`SOUR_BIN`:

```sh
SOUR_BIN=target/release/sour scripts/build-image.sh --flavor base --os golden-gate
```

The VM boots on `sour`'s virtual network with no proxy behind it, so it has no
network access while it is provisioned. Only an [image definition](#image-definitions) adds a second
boot with a proxy. Everything is done through `tart exec`.

## What it changes

| Change | Where in the guest |
|---|---|
| The proxy CA **certificate** is trusted | System keychain, `/etc/sour/ca.pem` |
| A CA bundle: the system roots and the proxy CA | `/etc/sour/ca-bundle.pem` |
| HTTP and HTTPS proxy `198.18.0.1:8080` | Every network service |
| `HTTP_PROXY`, `HTTPS_PROXY`, `NO_PROXY` (both cases), `SSL_CERT_FILE`, `REQUESTS_CA_BUNDLE`, `NODE_EXTRA_CA_CERTS` | `/etc/sour/env.sh`, read from `/etc/zshenv` and `/etc/profile` |
| A random password for `admin`, its login keychain and auto-login | |

The environment variables are needed because command-line tools such as `curl`
ignore the system proxy. They reach shells; a program started some other way, for
example `tart exec <vm> curl ...`, does not get them.

The password is stored on the host, readable only by you, in
`~/Library/Application Support/sour/images/<name>.password`.

## Checking that no private key is inside

The CA private key stays in `~/Library/Application Support/sour/mitmproxy/` on
the host. Only `mitmproxy-ca-cert.pem` is copied to the guest. To check an image,
clone it, start the clone with `sour`'s network (`sour run`), and run in it:

```sh
# No private key in what the build wrote.
grep -l 'PRIVATE KEY' /etc/sour/*            # prints nothing
# No key to go with the certificate in the system keychain.
security find-identity /Library/Keychains/System.keychain | grep -i mitmproxy  # prints nothing
# No copy of the host's CA files anywhere.
sudo find / -name 'mitmproxy-ca*' 2>/dev/null                                   # prints nothing
```

## Rebuilding

Rebuild after deleting the data directory (which makes a new CA), and whenever
you want a newer upstream image: `tart pull` it first, then `sour image build`.

# sour: image

`sour image build` makes the golden image that each run clones. Build it once.

**Never publish the image**: do not push it to a registry or share it. The macOS license does not
allow redistributing it.

## Build

```sh
sour image build </dev/null                  # sour-golden-base
sour image build --flavor xcode </dev/null   # sour-golden-xcode, with Xcode
sour image build --os tahoe </dev/null       # sour-golden-tahoe-base, macOS 26
```

| Flag | Default | Meaning |
|---|---|---|
| `--flavor <base\|xcode>` | `base` | The upstream image to start from. |
| `--os <version>` | `golden-gate` | macOS version of the upstream image. |
| `--name <name>` | `sour-golden-<flavor>` | Name of the local image. For another version, `sour-golden-<os>-<flavor>`. |
| `--yes` | off | Replace an existing image without asking. |
| `config` | `./sour.toml`, see below | The config whose `image` section describes the image (`sour info config`). Not with `--flavor`, `--os`, `--name` or `--file`. |
| `--file <file>` | none | Build from an image definition file on its own (below). Not with `--flavor`, `--os` or `--name`. |
| `--offline` | off | Use the cached copy of a repository the config or definition extends. |

With no path, `./sour.toml` is used only if it has an `image` section and none of `--flavor`, `--os`,
`--name` or `--file` is given. Otherwise the default image is built. A config that is named must have
an `image` section.

| `--os` | macOS | Download: `base` / `xcode` | Free space needed: `base` / `xcode` | Tested |
|---|---|---|---|---|
| `golden-gate` (default) | 27 | 34 / 70 GB | 50 / 100 GB | `base`, with a 27.3 guest |
| `tahoe` | 26 | 27 / 70 GB | 60 / 150 GB | no |
| `sequoia` | 15 | 25 / 68 GB | 60 / 150 GB | no |
| `sonoma` | 14 | 22 / 63 GB | 60 / 150 GB | no |

Use `golden-gate` unless the user asks for another version, and tell them it is untested.

An already downloaded upstream image needs only 10 GB free. No window opens.

- **It takes a long time**, mostly the download. Run it in the background and wait for it to exit
  rather than under a short command timeout.
- **An existing image of that name** is kept unless you pass `--yes` or answer the prompt. With
  `</dev/null` there is no answer, so the command exits 1 and changes nothing. Pass `--yes` only if
  the user wants the image replaced.
- A failed build leaves the old image in place.

Success ends with `Built <name>.` and the path of the password file. Check with `sour doctor`. For an
image other than `sour-golden-base`, pass `--image <name>` to `sour doctor` and `sour run`.

## Installing programs: an image definition

`sour image build --file image.toml </dev/null` builds the image and then installs into it. The same
keys can go in the `image` section of a `sour.toml` (`sour info config`).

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

| Key | Default | Meaning |
|---|---|---|
| `version` | required | `1`. |
| `extends` | none | A repository whose definition this one builds on, below. |
| `name` | required | The local image name. May come from the extended definition. |
| `flavor`, `os` | `base`, `golden-gate` | As the flags. |
| `packages` | none | Installed first, with one `brew install`. Automatic `brew update` is off. |
| `scripts` | none | Files run in order as `admin` in its home, with `sudo -n` and the proxy variables. `bash` unless there is a `#!` line. |
| `[[allow]]`, `[[deny]]` | none | What may be reached while installing, as in a policy (`sour info policy`). |

- There is no `[[inject]]`, `[env]` or `include`, so private repositories do not work.
- Everything not allowed is denied. After a failure, find the `deny` rows in `~/.sour/requests.db`
  for the run id printed at the end (`sour info logs`), and ask the user before adding a destination.
- A failed step deletes the half-built image and keeps the old one.
- Scripts must not wait for input: standard input is empty.
- Use the image with `sour run --image <name> --policy policy.toml`. The run has its own policy.
- Read a definition you did not write: its scripts decide what later runs start with.

### Extending a shared definition

```toml
version = 1
extends = "owner/repo"      # or a clone URL; add #tag, #branch or #commit to pin
name = "sour-golden-dev"
packages = ["jq"]
```

The repository's `sour.toml` names its definition (`version = 1`, `image = "image.toml"`), which
cannot use `extends` itself.

- Your `name`, `flavor` and `os` replace its values. Packages from both are installed.
- Its scripts run first, then yours.
- A host you have any `allow` or `deny` rule for is yours: every rule it has for exactly that host
  is dropped, so a `deny` alone denies all of the host.
- It is fetched on every build, and a failed fetch is an error. `--offline` uses the cached copy.
  Images already built do not change when the repository does.
- **Its scripts decide what later runs start with.** Ask the user before extending a repository
  they did not name. The build folder's `extends.txt` has the commit used.

## Storing images elsewhere

```sh
sour storage set /Volumes/Drive/sour   # images, VMs and volumes go here from now on
sour storage show
sour storage reset                     # back to the default locations
```

Ask the user before changing it. The directory is created if its parent exists. Nothing is moved:
build the image again after `set`. A saved location overrides `TART_HOME`. The CA, image passwords
and run logs stay on the Mac, so the drive does not work on another Mac.

`the storage location <path> is not available` means the drive is not connected. Ask the user to
connect it; `sour` never falls back to the default by itself.

## What changes in the guest

- The user is `admin`. It gets a random password, stored on the host in
  `~/.sour/images/<name>.password`.
- The proxy's CA certificate is trusted. Its private key stays on the host.
- Every network service uses the HTTP and HTTPS proxy `198.18.0.1:8080`.
- Shells get `HTTP_PROXY`, `HTTPS_PROXY`, `NO_PROXY` and CA bundle variables from `/etc/sour/env.sh`.

The VM has no network access while it is provisioned. An image definition installs afterwards, in
a second boot behind the proxy.

## Problems

- `<name>-building exists`: another build is running, or one was killed. If none is running, remove
  it with `tart delete <name>-building`.
- `not enough disk space`: free space, or keep the images on a larger drive (below).
- Rebuild after deleting `~/.sour`, which makes a new CA. For a newer
  upstream image, `tart pull ghcr.io/cirruslabs/macos-<os>-<flavor>:latest` first.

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
  `~/Library/Application Support/sour/images/<name>.password`.
- The proxy's CA certificate is trusted. Its private key stays on the host.
- Every network service uses the HTTP and HTTPS proxy `198.18.0.1:8080`.
- Shells get `HTTP_PROXY`, `HTTPS_PROXY`, `NO_PROXY` and CA bundle variables from `/etc/sour/env.sh`.

The VM has no network access while it is provisioned.

## Problems

- `<name>-building exists`: another build is running, or one was killed. If none is running, remove
  it with `tart delete <name>-building`.
- `not enough disk space`: free space, or keep the images on a larger drive (below).
- Rebuild after deleting `~/Library/Application Support/sour`, which makes a new CA. For a newer
  upstream image, `tart pull ghcr.io/cirruslabs/macos-<os>-<flavor>:latest` first.

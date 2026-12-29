# sour: image

`sour image build` makes the golden image that each run clones. Build it once.

**Never publish the image**: do not push it to a registry or share it. The macOS license does not
allow redistributing it.

## Build

```sh
sour image build </dev/null                  # sour-golden-base
sour image build --flavor xcode </dev/null   # sour-golden-xcode, with Xcode
```

| Flag | Default | Meaning |
|---|---|---|
| `--flavor <base\|xcode>` | `base` | The upstream image to start from. |
| `--name <name>` | `sour-golden-<flavor>` | Name of the local image. |
| `--yes` | off | Replace an existing image without asking. |

| Flavor | Download | Free space needed |
|---|---|---|
| `base` | about 34 GB | 50 GB |
| `xcode` | about 70 GB | 100 GB |

An already downloaded upstream image needs only 10 GB free. No window opens.

- **It takes a long time**, mostly the download. Run it in the background and wait for it to exit
  rather than under a short command timeout.
- **An existing image of that name** is kept unless you pass `--yes` or answer the prompt. With
  `</dev/null` there is no answer, so the command exits 1 and changes nothing. Pass `--yes` only if
  the user wants the image replaced.
- A failed build leaves the old image in place.

Success ends with `Built <name>.` and the path of the password file. Check with `sour doctor`. For an
image other than `sour-golden-base`, pass `--image <name>` to `sour doctor` and `sour run`.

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
- `not enough disk space`: free space, or set `TART_HOME` to a larger volume.
- Rebuild after deleting `~/Library/Application Support/sour`, which makes a new CA. For a newer
  upstream image, `tart pull ghcr.io/cirruslabs/macos-golden-gate-<flavor>:latest` first.

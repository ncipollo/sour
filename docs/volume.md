# Volumes

How `sour` keeps data between runs. The commands are documented by `sour info volume`
([the page](../src/feature/info/volume.md)). Recorded for
[#42](https://github.com/ncipollo/sour/issues/42).

## Design

With a location saved by `sour storage set`, the images are in its `volumes/` directory instead.

Each volume is an ASIF image with one APFS volume, made by `diskutil image create blank`, and
attached with `tart run --disk`. Creating one needs no root.

```
~/Library/Application Support/sour/volumes/
  cache.asif   the image
  cache.size   the size asked for, so that listing need not read the image
  cache.lock   held while something is using the volume
```

- **The host never mounts or reads an image.** Its contents come from the guest.
- **One user at a time.** `sour` takes an exclusive lock and `tart` inherits it, so the volume stays
  taken for as long as the VM runs. If `sour` is killed, `tart` dies with it and the lock is released.
- **Clean shutdown.** With a writable volume, teardown asks the guest to shut down before
  `tart stop`.
- **No host directories** are shared, as before.

## Checked by hand

On one Apple silicon Mac (macOS 27.3.1), with Tart 2.43.0 and a macOS 27.3 guest, on
2026-12-29:

| Question | Result |
|---|---|
| Does a volume mount at `/Volumes/<name>` by itself, headless? | yes |
| Do two volumes both mount? | yes |
| Can `admin` write to a new volume as it is? | **no**: its root is `root:wheel`, mode 755 |
| With ownership off, can `admin` write, and a later clone read and write the same files? | yes, including a mode 600 file |
| Does `:ro` mount, and refuse writes? | yes, also as `root` |
| Does a write made just before `tart stop` survive? | **no**; a synced one does |
| Does it survive Ctrl-C of `sour run`, which shuts the guest down first? | yes |
| Is a busy volume refused by a second run and by `delete`? | yes |
| After `kill -9` of `sour`, do `tart` and `mitmdump` die and the volume come free? | yes |

So `sour` runs `diskutil disableOwnership` on each volume in the guest, and shuts the guest down
before stopping a VM with a writable volume.

`kill -9` of `sour` stops the VM without a clean shutdown, so recent writes to a volume can be lost.

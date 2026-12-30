# sour: volume

A volume is a disk image on the host that outlives runs, for caches, checkouts and build output.
`sour run --volume <name>` attaches it to the VM, where it is mounted at `/Volumes/<name>`.

```sh
sour volume create cache --size 50G
sour volume list
sour run --policy policy.toml --volume cache --volume repos:ro
sour volume delete cache --yes
```

| Command | Does |
|---|---|
| `sour volume create <name> --size <size>` | Make an empty APFS volume. Needs macOS 26 or later on the host. |
| `sour volume list` | Show each volume's size, space used on the host and whether a run has it. |
| `sour volume delete <name>` | Delete a volume and its data. Asks first; without a terminal, pass `--yes`. |

- A name is up to 64 of `a-z`, `0-9`, `-` and `_`, starting with a letter or digit.
- `<size>` is the most the volume can hold: a whole number of `M`, `G` or `T`. The image only takes
  up what is written to it.
- Add `:ro` to attach a volume read-only. Repeat `--volume` for more than one.
- One run at a time can use a volume, read-only or not.
- Images are in `~/Library/Application Support/sour/volumes/`, or in `volumes/` under the location
  saved with `sour storage set` (`sour info image`).

## In the VM

`sour: VM ready` appears once every volume is mounted. If one does not mount, the run stops.
File ownership is off on volumes, so the VM's user can use every file on them.

With a writable volume, ending a run with Ctrl-C or `SIGTERM` first shuts the guest down, which can
take up to a minute, so that it can finish writing. `kill -9` skips this: the VM stops at once,
recent writes can be lost, and the volume is free again.

## Safety

- A volume carries files, including anything malicious, from one run into later ones, which may have
  a broader policy. Use separate volumes for separate levels of trust, or attach with `:ro`.
- What is on a volume was written by the guest. Do not mount an image on the host.

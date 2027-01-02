# sour: run

`sour run [config]` clones the golden image, starts the VM behind the proxy, and **blocks
until the VM shuts down**, something fails, or `sour` is signalled. Then it deletes the VM. The VM is
not created until the proxy has loaded the policy.

| Flag | Default | Meaning |
|---|---|---|
| `config` | `./sour.toml` | The config whose `policy` section to use (`sour info config`). An error if no path is given and there is no `sour.toml` in the working directory. |
| `--policy <file>` | none | A network policy file on its own, in place of a config (`sour info policy`). |
| `--image <name>` | `[run] image` of the config, else `sour-golden-base` | The golden image to clone (`sour info config`). |
| `--volume <name[:ro]>` | none | Attach a volume at `/Volumes/<name>`; repeat for more (`sour info volume`). |
| `--headless` | off | Run without a window. |
| `--clipboard` | off | Share the clipboard between the Mac and the VM, both ways. Needs a window, so it conflicts with `--headless`. |
| `--keep-vm` | off | Stop the VM but do not delete it, for debugging. |
| `--remove-leftovers` | off | First delete VMs that crashed runs left behind. Without it they are only listed. |
| `--save` | off | Replace the image the run started from with this VM (below). |
| `--save-as <name>` | none | Write this VM to a new image (below). |
| `--offline` | off | Use the cached copy of a repository the config or policy extends (`sour info config`, `sour info policy`). |

## For a person

```sh
sour run --policy policy.toml
```

A VM window opens. Shut the VM down from inside, or press Ctrl-C in the terminal.

## For an agent

Run `sour` in the background. Once it has started the VM it prints `sour: started VM <name>` on
stderr, and once `tart exec` can reach the guest it prints `sour: VM ready`.

```sh
sour run --policy policy.toml --headless 2>sour.err &
pid=$!

# Wait for the guest. The loop stops if sour exits.
until grep -q '^sour: VM ready$' sour.err; do
  kill -0 "$pid" 2>/dev/null || break
  sleep 2
done
vm=$(sed -n 's/^sour: started VM //p' sour.err)
sleep 10   # let the login session settle
echo "$vm"
```

If `sour` exited, the reason is in `sour.err`. `VM ready` never appears for an image without the
Tart guest agent, so put a time limit on the wait. If each command you issue starts a new shell,
save `$pid` and `$vm` and set them again in later commands.

### Run commands in the VM

Use `sour exec`, not `tart` directly: it uses the saved storage location, so plain `tart` is not
needed with `TART_HOME`. Without a VM name it picks the only running `sour run` VM, and fails
listing them if there are none or several. Give the name first to choose one: `sour exec "$vm" -- ...`.
Standard input, output, error and the exit status pass through. `-i` (`--interactive`) keeps standard
input open and `-t` (`--tty`) gives the command a terminal.

It does not start a shell, so wrap commands in one to get the proxy variables:

```sh
sour exec -- zsh -c 'curl -sS https://github.com'
sour exec -i -- zsh -s < script.sh                      # run a script from the host
sour exec -i -- zsh -c 'cat > /tmp/in.txt' < in.txt     # copy a file in
sour exec -- cat /tmp/out.txt > out.txt                 # copy a file out
pbpaste | sour exec -i -- pbcopy                        # text to the VM's clipboard
```

The user is `admin`, and `sudo -n` works without a password. No host directory is shared with the
VM. A request to a destination that is not in the policy gets status 403; for HTTPS, `curl` reports
`CONNECT tunnel failed, response 403`.

### Stop the VM

```sh
sour exec "$vm" -- sudo -n /sbin/shutdown -h now
wait "$pid"   # 0: the VM shut down cleanly
```

The shutdown command itself may report `Transport became inactive` as the guest goes away. Judge by
`sour`'s exit status, not that command's.

`kill -TERM "$pid"` also cleans up, but `sour` exits 1. Wait for it to finish. **Do not use
`kill -9`**: the VM and proxy stop with `sour`, but the VM's disk is left on the Mac until a run with
`--remove-leftovers`.

## Saving the VM

Without `--save` or `--save-as` nothing in the VM survives the run. Ask the user before using either:
**everything from the run is kept**, including logins and malicious files, for every later run of
that image, whatever its policy.

```sh
sour run --policy policy.toml --headless --save-as sour-dev 2>sour.err &
```

Only a shutdown from inside the guest saves: `sour exec "$vm" -- sudo -n /sbin/shutdown -h now`. Then
`sour: saved the VM to the image <name>` is printed. Ctrl-C, a signal, `tart stop`, closing the
window or a failure leave the images unchanged and `sour` exits 1.

- `--save-as` needs a name no image has: letters, digits, `.`, `_` and `-`.
- `--save` replaces the image. Neither flag goes with `--keep-vm`.
- Injected secrets stay on the host. `[env]` values are held in memory in the guest, not saved, and
  so are gone if you restart the guest during such a run.
- `cannot save the VM`: the VM was kept under the name in the message. Rename it to keep it.

## Afterwards

`sour.err` ends with `sour: log kept at <path>`: see `sour info logs`.

Edits to the policy file, and to the files it includes, apply to the running VM within a few
seconds, with no restart: `sour: reloaded the policy`. A policy that is invalid, or whose secrets
cannot be read, is refused and the old one stays in force: `sour: did not reload the policy, ...`.
See `sour info policy`. Changes to `[env]` and to a repository the policy extends need a new run.

## Problems

- `prerequisite checks failed`: run `sour doctor`.
- `the VM failed: ...`: `tart`'s last message. Apple allows two running macOS VMs per Mac.
- `left over from an earlier run`: add `--remove-leftovers`, which only removes VMs whose run is gone.
- With `--keep-vm`, delete the VM yourself with `tart delete <vm>`. Do not start it with a plain
  `tart run`, which gives it unrestricted network access.
- `the proxy stopped` or `the network failed`: the VM was stopped. See `mitmdump.log` in the run folder.

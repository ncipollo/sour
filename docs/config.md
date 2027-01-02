# The config

A `sour.toml` holds both the [image](image.md) and the [network policy](policy.md) in one file, so
that a project can keep the whole setup together.

```toml
version = 1

policy = "policy.toml"       # a policy file
image = "image.toml"         # an image definition
```

Each section can name a file in the format its command already reads, hold the same settings
itself, or do both.

## Using it

```sh
sour run                     # the policy of ./sour.toml
sour run team/sour.toml      # the policy of another config
sour image build             # the image of ./sour.toml, if there is one
sour image build team/sour.toml
```

The path comes right after the subcommand. Without one, `sour run` uses `sour.toml` in the working
directory and fails if it is not there. Only that folder is searched, not its parents.

`sour image build` with no path uses `./sour.toml` only when it has an `image` section and no
`--flavor`, `--os`, `--name` or `--file` was given. Otherwise it builds the default image, as before.
A config that is named has to have the section the command uses.

`--policy <file>` and `--file <file>` still read a single file in its own format. They cannot be
combined with a config path.

## Sections

A section is a path, or a table:

```toml
version = 1

[policy]
file = "policy.toml"         # optional; relative to this file
[[policy.allow]]             # anything a policy file can hold
host = "api.github.com"

[image]
name = "sour-golden-dev"
packages = ["jq"]
scripts = ["setup.sh"]       # relative to this file
```

The keys of a table are those of the policy or image file, without `version`. Unknown keys are
errors.

When a section has both a `file` and settings of its own, the settings go on top:

| Item | Result |
|---|---|
| Values such as `name`, `flavor`, `os` | The section's if set, else the file's. |
| `packages` | Both. |
| `scripts` | The file's, then the section's, each relative to its own file. |
| `allow`, `deny` | If the section has any rule for a host, the file's rules for exactly that host are dropped. |
| `inject` | Both; the section's replaces the file's for the same host and header. |
| `env` | Both; the section's wins for a name in both. |
| `include` | Both. Includes in the section are relative to the config. |

## The image a run starts from

```toml
version = 1

[run]
image = "sour-mini"          # what `sour run` clones when --image is not given
```

`sour run` clones `--image` if given, else `[run] image` of the config it reads, else
`sour-golden-base`. It is separate from the `image` section, whose `name` is what `sour image build`
creates, so it can name an image made another way, such as a copy saved with `--save-as`. An image
that does not exist is an error naming it; there is no fallback. Only your own config sets it:
`extends` does not bring it, and `--policy` reads no config. The image is read when the run starts.
`--save` replaces the configured image.

## Extending a shared config

```toml
version = 1
extends = "owner/repo"       # or owner/repo#v1
extends_secrets = false      # true lets its policy have [[inject]] rules

[image]
name = "sour-golden-dev"
packages = ["ripgrep"]
```

A top-level `extends` builds both sections on a [configuration repository](repositories.md): its
`sour.toml` names a policy file and an image definition, and they become the base of the policy and
the image. A section that is not in your config is the repository's alone.

- The repository is checked out once, so the policy and the image use the same commit. It is
  recorded in `extends.txt` in the run's folder.
- If the repository names only a policy, or only an image, the other section is left as it is.
- A section with an `extends` of its own uses that repository for that section instead.
- The base cannot use `extends` itself, and its files have to be inside the repository.
- The rules for merging are those of [`extends` in a policy](policy.md#extending-a-shared-policy) and
  [in an image definition](image.md#extending-a-shared-definition).

`--offline` uses the cached copy. **What the repository holds decides what runs start with and what
the image installs**, so extend only repositories you trust, or pin a commit.

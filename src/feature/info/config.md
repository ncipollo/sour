# sour: config

A `sour.toml` holds the policy and the image definition in one file. `sour run [CONFIG]` reads its
`policy`, and `sour image build [CONFIG]` reads its `image`.

```toml
version = 1

policy = "policy.toml"
image = "image.toml"
```

## Which file

| Command | Path given | No path |
|---|---|---|
| `sour run [CONFIG]` | That config | `./sour.toml`; an error if it is not there |
| `sour image build [CONFIG]` | That config | `./sour.toml`, if it has an `image` section and no `--flavor`, `--os`, `--name` or `--file` is given; else the default image |

The path comes right after the subcommand. Only the working directory is searched. `--policy <file>`
and `sour image build --file <file>` read one file in its own format instead, and cannot be combined
with a config path. A config that is named must have the section the command uses.

## Sections

A section is a path, or a table with an optional `file` and the keys of the policy or image file
(without `version`):

```toml
version = 1

[policy]
file = "policy.toml"
[[policy.allow]]
host = "api.github.com"

[image]
name = "sour-golden-dev"
packages = ["jq"]
scripts = ["setup.sh"]
```

Paths are relative to the config. With both a `file` and settings, the settings go on top: values
the section sets win, `packages` and `env` are added together, `scripts` run the file's first, and
`allow` and `deny` rules for a host replace the file's rules for that host. Unknown keys are errors.

## run

```toml
version = 1

[run]
image = "sour-mini"
```

`sour run` clones `--image` if given, else `[run] image`, else `sour-golden-base`. It is not the
`image` section's `name` (what `sour image build` creates), so it can name a saved image. A missing
image is an error naming it. It is read from your config only: `extends` does not bring it, and
`--policy` reads no config. `--save` replaces the configured image. `sour doctor` reads `./sour.toml` the same way, and warns if
the `image` section's own `name` is not built yet.

## extends

```toml
version = 1
extends = "owner/repo#v1"
extends_secrets = false
```

A top-level `extends` applies to both sections: the repository's `sour.toml` names a policy file and
an image definition, and they are the base of each. The repository is checked out once. A repository
with only one of them leaves the other section alone, and a section with its own `extends` uses that.
`extends_secrets = true` lets the repository's policy have `[[inject]]` rules, which run `cmd:`
references on the host.

**The repository decides what the image installs and what runs start with. Extend only repositories
you trust, or pin a commit.** `--offline` uses the cached copy.

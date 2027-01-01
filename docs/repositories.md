# Configuration repositories

A git repository can hold configuration to share between machines and projects.

## Naming a repository

| Form | Meaning |
|---|---|
| `owner/repo` | That repository on GitHub. Cloned with `gh` if it is installed and can, else with `git` over HTTPS. |
| `https://…`, `ssh://…`, `user@host:path`, `file://…` | A clone URL. |

Add `#<tag, branch or commit>` to pin one, as in `owner/repo#v1`. Without it, the default branch is
used.

## The entry file

The repository has a `sour.toml` at its root:

```toml
version = 1
policy = "policy.toml"   # optional
image = "image.toml"     # optional
```

Both paths are relative to the root and lead to files in the usual formats. A
[config](config.md) with a top-level `extends` uses both of them, from one checkout of the
repository.

## Cache and refresh

Repositories are cached in `~/.sour/repos/` and refreshed each time they
are used. If the refresh fails, the command fails, because an old copy may allow more than the
current one; `--offline` uses the cached copy on purpose. Nothing is ever prompted for: set up
access to private repositories with `gh auth login`, an `ssh` agent or a `git` credential helper.
Submodules are not fetched.

## What a repository can reach

Every file read from a repository has to be inside it, symlinks included, so it cannot pull in files
from your Mac.

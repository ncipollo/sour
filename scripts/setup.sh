#!/bin/bash
# Installs or upgrades the tools sour needs. See `sour info setup`.
#
# Normally started by `sour setup`. Tart comes from Homebrew, and is left alone if it was installed
# some other way. mitmproxy goes into a Python virtual environment of sour's own, because the
# Homebrew cask bundles a Python without `sqlite3`, which the policy addon needs.
set -euo pipefail

readonly TART_FORMULA=openai/tools/tart
readonly MITMPROXY_CASK=mitmproxy
# Keep in step with `managed_mitmdump` in src/feature/data_dir.rs.
readonly MITMPROXY_VENV="$HOME/.sour/mitmproxy-venv"

die() {
    echo "setup: $*" >&2
    exit 1
}

on_path() {
    command -v "$1" >/dev/null 2>&1
}

# The full name of an installed tart formula, whichever tap it is from.
tart_formula() {
    brew list --formula --full-name | grep -E '(^|/)tart$' | head -n 1 || true
}

has_mitmproxy_cask() {
    brew list --cask | grep -qx "$MITMPROXY_CASK"
}

# Upgrades an installed formula or cask if Homebrew has a newer version.
upgrade() {
    local kind=$1 package=$2 outdated status=0
    # `brew outdated` also exits 1 when the package it names is outdated.
    outdated=$(brew outdated "--$kind" --quiet "$package") || status=$?
    if [ -n "$outdated" ]; then
        echo "Upgrading $package."
        brew upgrade "--$kind" "$package" || die "cannot upgrade $package"
    elif [ "$status" -eq 0 ]; then
        echo "$package is up to date."
    else
        die "cannot tell whether $package is up to date"
    fi
}

set_up_tart() {
    local installed
    installed=$(tart_formula)
    if [ -n "$installed" ]; then
        upgrade formula "$installed"
    elif on_path tart; then
        echo "tart was not installed with Homebrew; leaving it alone."
    else
        echo "Installing $TART_FORMULA."
        brew install "$TART_FORMULA" || die "cannot install $TART_FORMULA"
    fi
}

# A python3 that has what the addon and a virtual environment need.
python_for_mitmproxy() {
    on_path python3 && python3 -c 'import sqlite3, venv, ensurepip' >/dev/null 2>&1 &&
        command -v python3
}

# sour refuses to use ~/.sour unless only the user can access it, and `python3 -m venv` would
# otherwise create it with the umask. The chmod covers one that already exists.
private_sour_dir() {
    (umask 077 && mkdir -p "$HOME/.sour") || die "cannot create $HOME/.sour"
    chmod 700 "$HOME/.sour" || die "cannot make $HOME/.sour private"
}

set_up_mitmproxy() {
    local python
    private_sour_dir
    if on_path brew && has_mitmproxy_cask; then
        echo "The $MITMPROXY_CASK cask is installed, but sour does not use it; its Python has no sqlite3."
    fi
    # A virtual environment whose Python was removed or upgraded has to be made again.
    if ! "$MITMPROXY_VENV/bin/python" -c 'import sqlite3' >/dev/null 2>&1; then
        python=$(python_for_mitmproxy) ||
            die "cannot find a python3 with sqlite3 for mitmproxy. Run \`xcode-select --install\` or \`brew install python\`, then run \`sour setup\` again"
        echo "Creating $MITMPROXY_VENV."
        "$python" -m venv --clear "$MITMPROXY_VENV" || die "cannot create $MITMPROXY_VENV"
    fi
    echo "Installing mitmproxy into $MITMPROXY_VENV."
    "$MITMPROXY_VENV/bin/python" -m pip install --quiet --upgrade mitmproxy ||
        die "cannot install mitmproxy"
}

# Without Homebrew nothing can be changed, so that is only a problem if tart is missing.
without_homebrew() {
    on_path tart ||
        die "Homebrew is needed to install: tart. Install it from https://brew.sh and run \`sour setup\` again"
    echo "Homebrew was not found; leaving tart alone."
}

main() {
    if on_path brew; then
        brew update --quiet || echo "setup: cannot update Homebrew; using what it already knows" >&2
        export HOMEBREW_NO_AUTO_UPDATE=1
        set_up_tart
    else
        without_homebrew
    fi
    set_up_mitmproxy
}

main "$@"

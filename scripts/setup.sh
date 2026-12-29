#!/bin/bash
# Installs or upgrades the tools sour needs, with Homebrew. See `sour info setup`.
#
# Normally started by `sour setup`. A tool that was installed some other way is left alone, so that
# there are never two copies of it.
set -euo pipefail

readonly TART_FORMULA=openai/tools/tart
readonly MITMPROXY_CASK=mitmproxy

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

set_up_mitmproxy() {
    if has_mitmproxy_cask; then
        upgrade cask "$MITMPROXY_CASK"
    elif on_path mitmdump; then
        echo "mitmproxy was not installed with Homebrew; leaving it alone."
    else
        echo "Installing $MITMPROXY_CASK."
        brew install --cask "$MITMPROXY_CASK" || die "cannot install $MITMPROXY_CASK"
    fi
}

# Without Homebrew nothing can be changed, so that is only a problem if a tool is missing.
without_homebrew() {
    local tool missing=
    for tool in tart mitmdump; do
        on_path "$tool" || missing="$missing $tool"
    done
    [ -z "$missing" ] ||
        die "Homebrew is needed to install:$missing. Install it from https://brew.sh and run \`sour setup\` again"
    echo "Homebrew was not found; leaving the installed tools alone."
}

main() {
    if ! on_path brew; then
        without_homebrew
        return
    fi
    brew update --quiet || echo "setup: cannot update Homebrew; using what it already knows" >&2
    export HOMEBREW_NO_AUTO_UPDATE=1
    set_up_tart
    set_up_mitmproxy
}

main "$@"

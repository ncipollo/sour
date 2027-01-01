#!/bin/bash
# Builds the golden image that `sour run` clones. See docs/image.md.
#
# Normally started by `sour image build`. It can also be run on its own, with `sour` on PATH or
# named by SOUR_BIN. It never pushes an image anywhere.
set -euo pipefail

readonly PROXY_HOST=198.18.0.1
readonly PROXY_PORT=8080
readonly UPSTREAM=ghcr.io/cirruslabs/macos
readonly DEFAULT_OS=golden-gate
# Free space needed beyond the download, for the unpacked image and what provisioning writes.
readonly CACHED_SPACE_GB=10
readonly BOOT_TIMEOUT_SECONDS=300

SOUR=${SOUR_BIN:-sour}
flavor=base
os=$DEFAULT_OS
name=
definition=
definition_option=--file
base_commit=
assume_yes=0
building=
boot_pid=

usage() {
    cat <<USAGE
Usage: build-image.sh [--flavor base|xcode] [--os VERSION] [--name NAME] [--yes]
                      [--definition FILE | --config FILE] [--base-commit SHA]

  --flavor  Upstream image to start from (default: base)
  --os      macOS version: sonoma, sequoia, tahoe or golden-gate (default: golden-gate)
  --name    Name of the local image (default: sour-golden-<flavor>, or
            sour-golden-<os>-<flavor> for a version other than golden-gate)
  --yes     Replace an existing image without asking
  --definition
            Image definition whose packages and scripts to install
  --config  Config whose image section to install, in place of --definition
  --base-commit
            Commit of the repository the definition or config extends
USAGE
}

die() {
    echo "build-image: $*" >&2
    exit 1
}

usage_error() {
    echo "build-image: $*" >&2
    usage >&2
    exit 2
}

parse_arguments() {
    while [ $# -gt 0 ]; do
        case $1 in
        --flavor)
            [ $# -ge 2 ] || usage_error "--flavor needs a value"
            flavor=$2
            shift 2
            ;;
        --os)
            [ $# -ge 2 ] || usage_error "--os needs a value"
            os=$2
            shift 2
            ;;
        --name)
            [ $# -ge 2 ] || usage_error "--name needs a value"
            name=$2
            shift 2
            ;;
        --definition)
            [ $# -ge 2 ] || usage_error "--definition needs a value"
            definition=$2
            shift 2
            ;;
        --config)
            [ $# -ge 2 ] || usage_error "--config needs a value"
            definition=$2
            definition_option=--config
            shift 2
            ;;
        --base-commit)
            [ $# -ge 2 ] || usage_error "--base-commit needs a value"
            base_commit=$2
            shift 2
            ;;
        --yes)
            assume_yes=1
            shift
            ;;
        -h | --help)
            usage
            exit 0
            ;;
        *) usage_error "unknown argument: $1" ;;
        esac
    done
    case $flavor in
    base | xcode) ;;
    *) usage_error "unknown flavor: $flavor" ;;
    esac
    case $os in
    sonoma | sequoia | tahoe | golden-gate) ;;
    *) usage_error "unknown macOS version: $os" ;;
    esac
    local default_name=sour-golden-$os-$flavor
    [ "$os" != "$DEFAULT_OS" ] || default_name=sour-golden-$flavor
    name=${name:-$default_name}
    case $name in
    -* | sour-run-* | *[!A-Za-z0-9._-]*) usage_error "unusable image name: $name" ;;
    esac
}

vm_exists() {
    tart list --source local --quiet | grep -qxF -- "$1"
}

# The saved storage location, which `sour storage set` chooses, takes the place of TART_HOME.
use_storage_location() {
    local home
    home=$("$SOUR" storage tart-home) || die "cannot use the storage location"
    [ -z "$home" ] || export TART_HOME="$home"
}

free_space_gb() {
    local directory=${TART_HOME:-$HOME/.tart}
    [ -d "$directory" ] || directory=$HOME
    df -Pk "$directory" | awk 'NR == 2 { print int($4 / 1048576) }'
}

# Says how much will be downloaded and stops early if it cannot fit.
check_space() {
    local download required free
    # Compressed sizes from the registry; older versions unpack to larger disks.
    case $os-$flavor in
    sonoma-base) download=22 required=60 ;;
    sequoia-base) download=25 required=60 ;;
    tahoe-base) download=27 required=60 ;;
    golden-gate-base) download=34 required=50 ;;
    sonoma-xcode) download=63 required=150 ;;
    sequoia-xcode) download=68 required=150 ;;
    tahoe-xcode) download=70 required=150 ;;
    golden-gate-xcode) download=70 required=100 ;;
    esac
    if tart list --source oci --quiet | grep -qxF -- "$source_image"; then
        required=$CACHED_SPACE_GB
        echo "$source_image is already downloaded."
    else
        echo "This downloads about $download GB: $source_image"
    fi
    free=$(free_space_gb)
    [ "$free" -ge "$required" ] ||
        die "not enough disk space: $required GB needed, $free GB free"
    echo "Disk space: $free GB free, $required GB needed."
}

confirm_replace() {
    vm_exists "$name" || return 0
    [ "$assume_yes" -eq 0 ] || return 0
    local answer=
    printf 'The image %s exists. Replace it? [y/N] ' "$name"
    read -r answer || true
    case $answer in
    y | Y | yes) ;;
    *) die "left $name unchanged" ;;
    esac
}

cleanup() {
    local status=$?
    trap - EXIT INT TERM
    if [ -n "$building" ] && vm_exists "$building"; then
        tart stop "$building" >/dev/null 2>&1 || true
        tart delete "$building" || echo "build-image: remove it with: tart delete $building" >&2
    fi
    [ -z "$boot_pid" ] || wait "$boot_pid" 2>/dev/null || true
    exit "$status"
}

boot_running() {
    kill -0 "$boot_pid" 2>/dev/null
}

# Boots the VM on sour's virtual network, never on tart's default NAT.
boot() {
    "$SOUR" image boot "$building" &
    boot_pid=$!
    local deadline=$((SECONDS + BOOT_TIMEOUT_SECONDS))
    until tart exec "$building" true >/dev/null 2>&1; do
        boot_running || die "the VM stopped while booting"
        [ "$SECONDS" -lt "$deadline" ] || die "the guest agent did not answer"
        sleep 2
    done
    # The agent answers before the login session has settled.
    sleep 10
}

shut_down() {
    tart exec "$building" sudo -n /sbin/shutdown -h now >/dev/null 2>&1 || true
    local deadline=$((SECONDS + BOOT_TIMEOUT_SECONDS))
    while boot_running; do
        [ "$SECONDS" -lt "$deadline" ] || die "the VM did not shut down"
        sleep 2
    done
    wait "$boot_pid" || die "the VM did not shut down cleanly"
    boot_pid=
}

# Runs inside the guest. The variables come first on the same stream, so that neither shows up in
# the arguments of a process on the host.
guest_script() {
    printf 'NEW_PASSWORD=%q\nPROXY_HOST=%q\nPROXY_PORT=%q\n' "$1" "$PROXY_HOST" "$PROXY_PORT"
    printf "CA_PEM='%s'\n" "$(cat "$2")"
    cat <<'GUEST'
set -euo pipefail
export PATH=/usr/bin:/bin:/usr/sbin:/sbin

sudo -n mkdir -p /etc/sour
printf '%s\n' "$CA_PEM" | sudo -n tee /etc/sour/ca.pem >/dev/null
cat /etc/ssl/cert.pem /etc/sour/ca.pem | sudo -n tee /etc/sour/ca-bundle.pem >/dev/null
sudo -n security add-trusted-cert -d -r trustRoot \
    -k /Library/Keychains/System.keychain /etc/sour/ca.pem

networksetup -listallnetworkservices | tail -n +2 | sed 's/^\*//' | while read -r service; do
    sudo -n networksetup -setwebproxy "$service" "$PROXY_HOST" "$PROXY_PORT"
    sudo -n networksetup -setsecurewebproxy "$service" "$PROXY_HOST" "$PROXY_PORT"
done

proxy=http://$PROXY_HOST:$PROXY_PORT
sudo -n tee /etc/sour/env.sh >/dev/null <<ENV
export HTTP_PROXY=$proxy HTTPS_PROXY=$proxy
export http_proxy=$proxy https_proxy=$proxy
export NO_PROXY=localhost,127.0.0.1,::1 no_proxy=localhost,127.0.0.1,::1
export SSL_CERT_FILE=/etc/sour/ca-bundle.pem
export REQUESTS_CA_BUNDLE=/etc/sour/ca-bundle.pem
export NODE_EXTRA_CA_CERTS=/etc/sour/ca.pem
ENV
sudo -n chmod 755 /etc/sour
sudo -n chmod 644 /etc/sour/*
for profile in /etc/zshenv /etc/profile; do
    grep -qsF /etc/sour/env.sh "$profile" ||
        echo '. /etc/sour/env.sh' | sudo -n tee -a "$profile" >/dev/null
done

sudo -n dscl . -passwd "/Users/$USER" admin "$NEW_PASSWORD"
security set-keychain-password -o admin -p "$NEW_PASSWORD" "$HOME/Library/Keychains/login.keychain-db"
sudo -n sysadminctl -autologin set -userName "$USER" -password "$NEW_PASSWORD" 2>/dev/null
if dscl . -authonly "$USER" admin >/dev/null 2>&1; then
    echo "the default password still works" >&2
    exit 1
fi
GUEST
}

provision() {
    local ca=$1 passwords="$HOME/.sour/images" password
    password=$(openssl rand -hex 16)
    (umask 077 && mkdir -p "$passwords" && printf '%s\n' "$password" >"$passwords/$name.password.new")
    guest_script "$password" "$ca" | tart exec -i "$building" bash -s ||
        die "provisioning failed"
}

# Boots the VM a second time, behind the proxy, for what the definition installs.
apply_definition() {
    [ -n "$definition" ] || return 0
    "$SOUR" image install "$building" "$definition_option" "$definition" --image "$name" \
        ${base_commit:+--base-commit "$base_commit"} ||
        die "the image definition could not be applied"
}

install_image() {
    local passwords="$HOME/.sour/images"
    if vm_exists "$name"; then
        tart delete "$name"
    fi
    tart rename "$building" "$name"
    building=
    mv "$passwords/$name.password.new" "$passwords/$name.password"
    echo "Built $name."
    echo "Its account password is in: $passwords/$name.password"
}

main() {
    parse_arguments "$@"
    use_storage_location
    source_image=$UPSTREAM-$os-$flavor:latest
    check_space
    confirm_replace
    local ca
    ca=$("$SOUR" image ensure-ca) || die "cannot create the proxy CA"

    building=$name-building
    ! vm_exists "$building" ||
        die "$building exists; another build is running, or remove it with: tart delete $building"
    trap cleanup EXIT INT TERM
    tart clone "$source_image" "$building"
    boot
    provision "$ca"
    shut_down
    apply_definition
    install_image
}

main "$@"

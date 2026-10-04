#!/bin/sh
# Hornero one-line installer for Ubuntu/Debian with systemd.
#
#   curl -fsSL https://github.com/PMolina00/hornero/releases/latest/download/install.sh | sudo sh
#
# Re-running it upgrades the binary and the templates and keeps the configuration and the data.
# Optional environment variables:
#   HORNERO_VERSION   release tag to install (e.g. v0.2.0-rc.1); default: the latest stable release
#   HORNERO_PORT      HTTP port of the panel on a first install; default: 8080
#   HORNERO_BASE_URL  where the release assets live (a mirror or a local test server); overrides HORNERO_VERSION
set -eu

REPO="PMolina00/hornero"
BIN_PATH="/usr/local/bin/hornero"
SHARE_DIR="/usr/share/hornero"
DATA_HOME="/var/lib/hornero"
CONFIG_DIR="/etc/hornero"
ENV_FILE="$CONFIG_DIR/hornero.env"
UNIT_FILE="/etc/systemd/system/hornero.service"
SERVICE_USER="hornero"

info() { printf '\033[1;34m==>\033[0m %s\n' "$*"; }
warn() { printf '\033[1;33mWARN:\033[0m %s\n' "$*" >&2; }
fail() { printf '\033[1;31mERROR:\033[0m %s\n' "$*" >&2; exit 1; }

require_root() {
    [ "$(id -u)" -eq 0 ] || fail "Run the installer as root (… | sudo sh)."
}

require_supported_os() {
    [ -r /etc/os-release ] || fail "Cannot read /etc/os-release; only Ubuntu and Debian are supported."
    # shellcheck disable=SC1091
    . /etc/os-release
    case "${ID:-}" in
        ubuntu | debian) OS_ID=$ID ;;
        *) fail "Unsupported distribution '${ID:-unknown}'; only Ubuntu and Debian are supported for now." ;;
    esac
    OS_CODENAME=${VERSION_CODENAME:-}
    [ -n "$OS_CODENAME" ] || fail "VERSION_CODENAME is missing from /etc/os-release."
    command -v systemctl > /dev/null 2>&1 && [ -d /run/systemd/system ] || fail "systemd is required."
}

detect_arch() {
    case "$(uname -m)" in
        x86_64 | amd64) ARCH=x86_64 ;;
        aarch64 | arm64) ARCH=aarch64 ;;
        *) fail "Unsupported CPU architecture '$(uname -m)'; Hornero runs on x86_64 and aarch64." ;;
    esac
}

apt_install() {
    DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends "$@"
}

# Docker's own apt repository, verified by its signing key, as documented at https://docs.docker.com/engine/install/.
install_docker() {
    if command -v docker > /dev/null 2>&1; then
        info "Docker is already installed."
    else
        info "Installing Docker from the official Docker apt repository…"
        apt-get update
        apt_install ca-certificates curl
        install -m 0755 -d /etc/apt/keyrings
        curl -fsSL "https://download.docker.com/linux/$OS_ID/gpg" -o /etc/apt/keyrings/docker.asc
        chmod a+r /etc/apt/keyrings/docker.asc
        printf 'deb [arch=%s signed-by=/etc/apt/keyrings/docker.asc] https://download.docker.com/linux/%s %s stable\n' \
            "$(dpkg --print-architecture)" "$OS_ID" "$OS_CODENAME" > /etc/apt/sources.list.d/docker.list
        apt-get update
        apt_install docker-ce docker-ce-cli containerd.io
    fi
    systemctl enable --now docker > /dev/null
}

create_service_user() {
    if ! id "$SERVICE_USER" > /dev/null 2>&1; then
        info "Creating the system user '$SERVICE_USER'…"
        useradd --system --home-dir "$DATA_HOME" --no-create-home --shell /usr/sbin/nologin "$SERVICE_USER"
    fi
    getent group docker > /dev/null 2>&1 || fail "The 'docker' group does not exist; install Docker Engine from its apt repository (not the snap)."
    usermod -aG docker "$SERVICE_USER"
    warn "'$SERVICE_USER' is in the 'docker' group: access to Docker is equivalent to root on this host."
    install -d -m 0700 -o "$SERVICE_USER" -g "$SERVICE_USER" "$DATA_HOME"
}

release_base_url() {
    if [ -n "${HORNERO_BASE_URL:-}" ]; then
        printf '%s' "${HORNERO_BASE_URL%/}"
    elif [ -n "${HORNERO_VERSION:-}" ]; then
        printf 'https://github.com/%s/releases/download/%s' "$REPO" "$HORNERO_VERSION"
    else
        printf 'https://github.com/%s/releases/latest/download' "$REPO"
    fi
}

download_and_verify() {
    asset="hornero-$ARCH-linux.tar.gz"
    base=$(release_base_url)
    WORK_DIR=$(mktemp -d)
    trap 'rm -rf "$WORK_DIR"' EXIT
    info "Downloading $asset from $base…"
    curl -fsSL "$base/$asset" -o "$WORK_DIR/$asset" || fail "Download failed: $base/$asset"
    curl -fsSL "$base/SHA256SUMS" -o "$WORK_DIR/SHA256SUMS" || fail "Download failed: $base/SHA256SUMS"
    grep -q " $asset\$" "$WORK_DIR/SHA256SUMS" || fail "SHA256SUMS has no entry for $asset."
    (cd "$WORK_DIR" && grep " $asset\$" SHA256SUMS | sha256sum -c --status) \
        || fail "Checksum mismatch for $asset: the download is corrupt or was tampered with."
    info "Checksum verified."
    tar -xzf "$WORK_DIR/$asset" -C "$WORK_DIR"
    PACKAGE_DIR="$WORK_DIR/hornero-$ARCH-linux"
    [ -x "$PACKAGE_DIR/hornero" ] || fail "The archive does not contain the hornero binary."
}

install_files() {
    info "Installing $BIN_PATH and the templates in $SHARE_DIR/templates…"
    install -m 0755 "$PACKAGE_DIR/hornero" "$BIN_PATH"
    install -d -m 0755 "$SHARE_DIR"
    rm -rf "$SHARE_DIR/templates"
    cp -r "$PACKAGE_DIR/templates" "$SHARE_DIR/templates"
    chmod -R u=rwX,go=rX "$SHARE_DIR/templates"
    for doc in LICENSE NOTICE; do install -m 0644 "$PACKAGE_DIR/$doc" "$SHARE_DIR/$doc"; done
}

write_config() {
    install -d -m 0750 -o root -g "$SERVICE_USER" "$CONFIG_DIR"
    if [ -f "$ENV_FILE" ]; then
        info "Keeping the existing configuration in $ENV_FILE."
        return
    fi
    port=${HORNERO_PORT:-8080}
    case "$port" in
        '' | *[!0-9]*) fail "HORNERO_PORT must be a number between 1 and 65535." ;;
    esac
    [ "$port" -ge 1 ] && [ "$port" -le 65535 ] || fail "HORNERO_PORT must be a number between 1 and 65535."
    # Readable by the service only: secrets such as JWT_SECRET or ADMIN_PASSWORD may be added here later.
    umask 027
    cat > "$ENV_FILE" << EOF
# Hornero configuration (see README → Configuración). Restart after editing: systemctl restart hornero
PORT=$port
TEMPLATES_DIR=$SHARE_DIR/templates
RUST_LOG=hornero=info
EOF
    chown root:"$SERVICE_USER" "$ENV_FILE"
    chmod 0640 "$ENV_FILE"
}

write_unit() {
    cat > "$UNIT_FILE" << EOF
[Unit]
Description=Hornero game server manager
Documentation=https://github.com/$REPO
After=network-online.target docker.service
Wants=network-online.target
Requires=docker.service

[Service]
Type=simple
User=$SERVICE_USER
Group=$SERVICE_USER
SupplementaryGroups=docker
WorkingDirectory=$DATA_HOME
EnvironmentFile=$ENV_FILE
ExecStart=$BIN_PATH
Restart=on-failure
RestartSec=5
UMask=0077
NoNewPrivileges=true
ProtectSystem=strict
ReadWritePaths=$DATA_HOME
ProtectHome=true
PrivateTmp=true
PrivateDevices=true
ProtectKernelTunables=true
ProtectKernelModules=true
ProtectControlGroups=true
RestrictSUIDSGID=true
LockPersonality=true
RestrictNamespaces=true

[Install]
WantedBy=multi-user.target
EOF
    chmod 0644 "$UNIT_FILE"
}

start_service() {
    systemctl daemon-reload
    systemctl enable hornero > /dev/null
    systemctl restart hornero
    # shellcheck disable=SC1090
    port=$(. "$ENV_FILE" && printf '%s' "${PORT:-8080}")
    info "Waiting for Hornero on port $port…"
    tries=0
    until curl -fsS "http://127.0.0.1:$port/api/health" > /dev/null 2>&1; do
        tries=$((tries + 1))
        if [ "$tries" -ge 30 ] || ! systemctl is-active --quiet hornero; then
            journalctl -u hornero -n 30 --no-pager >&2 || true
            fail "Hornero did not start; see the log above (journalctl -u hornero)."
        fi
        sleep 1
    done
    HTTP_PORT=$port
}

print_summary() {
    credentials="$DATA_HOME/data/initial_credentials.txt"
    printf '\n'
    info "Hornero is running: http://<server-ip>:$HTTP_PORT"
    if [ -f "$credentials" ]; then
        printf '    First login: user "admin", password in %s\n' "$credentials"
        printf '    Read it with: sudo cat %s   (delete the file after your first login)\n' "$credentials"
    fi
    printf '    Logs: journalctl -u hornero -f    Config: %s\n' "$ENV_FILE"
    printf '    Open port %s/tcp and the game ports in your firewall and, on a cloud VM, in the provider security rules.\n' "$HTTP_PORT"
    printf '    (Oracle Cloud: add ingress rules to the VCN security list; its Ubuntu images also reject ports with iptables.)\n'
    if [ "$ARCH" = aarch64 ]; then
        warn "On ARM64 only templates with an arm64 image (e.g. Minecraft) can run for now; x86_64-only games such as Valheim need the FEX-Emu layer, which is still in development."
    fi
}

main() {
    require_root
    require_supported_os
    detect_arch
    command -v curl > /dev/null 2>&1 || { apt-get update && apt_install ca-certificates curl; }
    install_docker
    create_service_user
    download_and_verify
    install_files
    write_config
    write_unit
    start_service
    print_summary
}

main "$@"

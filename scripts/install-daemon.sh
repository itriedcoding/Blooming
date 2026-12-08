#!/usr/bin/env bash
# Blooming node daemon installer for Debian and Ubuntu.
# Usage: sudo bash install-daemon.sh --panel-url URL --node-id UUID --token TOKEN
set -euo pipefail
umask 077

PANEL_URL="${BLOOMING_PANEL_URL:-}"
NODE_ID="${BLOOMING_NODE_UUID:-}"
TOKEN="${BLOOMING_TOKEN:-}"
DATA_DIR="${BLOOMING_DATA_DIR:-/var/lib/blooming}"
SFTP_PORT="${BLOOMING_SFTP_PORT:-2022}"
DAEMON_PORT="${BLOOMING_DAEMON_PORT:-8443}"
FROM_SOURCE=0
CONFIG_FILE="/etc/blooming/config.toml"
REPO_RAW="${BLOOMING_REPO_RAW:-https://raw.githubusercontent.com/itriedcoding/Blooming/main}"
RELEASE_BASE="${BLOOMING_RELEASE_BASE:-https://github.com/itriedcoding/Blooming/releases/latest/download}"
SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]:-$0}")" 2>/dev/null && pwd || true)"
REPO_ROOT=""
if [[ -n "$SCRIPT_DIR" && -f "$SCRIPT_DIR/../Cargo.toml" ]]; then
  REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
fi

log()  { printf '\033[1m==>\033[0m %s\n' "$*"; }
warn() { printf '\033[33mwarning:\033[0m %s\n' "$*" >&2; }
die()  { printf '\033[31merror:\033[0m %s\n' "$*" >&2; exit 1; }

usage() {
  cat <<'EOF'
Blooming node daemon installer

  --panel-url <url>   Panel base URL, e.g. https://panel.example.com
  --node-id <uuid>    Node UUID from Admin -> Nodes
  --token <token>     Daemon token, shown once when the node is created
  --data-dir <path>   Server data directory (default /var/lib/blooming)
  --from-source       Build from this checkout instead of a release
  --help              Show this help

The daemon needs Docker, cgroups v2 and the Docker socket. It is installed on
the host, not inside a container.
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --panel-url) PANEL_URL="${2:?--panel-url requires a value}"; shift 2 ;;
    --node-id) NODE_ID="${2:?--node-id requires a value}"; shift 2 ;;
    --token) TOKEN="${2:?--token requires a value}"; shift 2 ;;
    --data-dir) DATA_DIR="${2:?--data-dir requires a value}"; shift 2 ;;
    --from-source) FROM_SOURCE=1; shift ;;
    --help|-h) usage; exit 0 ;;
    *) die "unknown argument: $1" ;;
  esac
done

[[ "${EUID}" -eq 0 ]] || die "run as root (sudo bash install-daemon.sh)"
[[ -n "$PANEL_URL" ]] || die "--panel-url is required"
[[ -n "$NODE_ID" ]] || die "--node-id is required"
[[ -n "$TOKEN" ]] || die "--token is required"
[[ "$PANEL_URL" =~ ^https?://[^[:space:]]+$ ]] || die "--panel-url must be an http(s) URL"
[[ "$NODE_ID" =~ ^[0-9a-fA-F-]{36}$ ]] || warn "node id does not look like a UUID; continuing"
[[ "$TOKEN" =~ ^[A-Za-z0-9._:+~/-]+$ ]] || die "token contains unsupported characters"
[[ "$DATA_DIR" =~ ^/[A-Za-z0-9_./-]+$ ]] || die "--data-dir must be an absolute path"

[[ -r /etc/os-release ]] || die "cannot detect the distribution"
# shellcheck disable=SC1091
. /etc/os-release
case "${ID:-}${ID_LIKE:-}" in
  *debian*|*ubuntu*) ;;
  *) die "supported distributions: Debian 12+ and Ubuntu 22.04/24.04 (detected ${PRETTY_NAME:-unknown})" ;;
esac
command -v systemctl >/dev/null || die "systemd is required"

log "Installing system packages"
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
apt-get install -y -qq curl ca-certificates openssl jq >/dev/null

if ! command -v docker >/dev/null 2>&1; then
  log "Installing Docker"
  apt-get install -y -qq docker.io >/dev/null
  systemctl enable --now docker >/dev/null
else
  systemctl enable --now docker >/dev/null 2>&1 || true
fi
docker info >/dev/null 2>&1 || die "Docker is not running; start docker.service and retry"

DOCKER_VERSION="$(docker version --format '{{.Server.Version}}' 2>/dev/null || true)"
DOCKER_MAJOR="${DOCKER_VERSION%%.*}"
if [[ "$DOCKER_MAJOR" =~ ^[0-9]+$ ]] && (( DOCKER_MAJOR < 24 )); then
  warn "Docker ${DOCKER_VERSION} detected; Docker 24+ is recommended (Ubuntu 24.04 ships 24.0.7)."
fi

CGROUP_TYPE="$(stat -fc %T /sys/fs/cgroup 2>/dev/null || echo unknown)"
if [[ "$CGROUP_TYPE" != "cgroup2fs" ]]; then
  warn "cgroups v2 not detected (found ${CGROUP_TYPE}). Ubuntu 24.04 and Debian 12"
  warn "use cgroup2fs by default; if this host was upgraded, add"
  warn "  systemd.unified_cgroup_hierarchy=1"
  warn "to the kernel command line and reboot. Resource accounting will be degraded."
fi

log "Creating directories"
install -d -m 0700 /etc/blooming /etc/blooming/tls
install -d -m 0750 "$DATA_DIR" "$DATA_DIR/servers" "$DATA_DIR/backups" "$DATA_DIR/install"
install -d -m 0750 /var/log/blooming

DISPLAY_HOST="$(hostname -f 2>/dev/null || hostname)"
cat > "$CONFIG_FILE" <<EOF
# Blooming daemon configuration. Contains a secret; keep mode 0600.
uuid = "${NODE_ID}"
token = "${TOKEN}"
panel_url = "${PANEL_URL}"
bind = "0.0.0.0:${DAEMON_PORT}"
data_dir = "${DATA_DIR}"
docker_socket = "/var/run/docker.sock"
tls_cert = "/etc/blooming/tls/cert.pem"
tls_key = "/etc/blooming/tls/key.pem"
sftp_enabled = true
sftp_bind = "0.0.0.0:${SFTP_PORT}"
backup_dir = "${DATA_DIR}/backups"
EOF
chmod 0600 "$CONFIG_FILE"

build_from_source() {
  [[ -n "$REPO_ROOT" ]] || die "--from-source requires running the script from a git checkout"
  if ! command -v cargo >/dev/null 2>&1; then
    log "Installing Rust toolchain"
    curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal >/dev/null
    export PATH="/root/.cargo/bin:${PATH}"
  fi
  log "Building blooming-daemon (this takes a few minutes)"
  ( cd "$REPO_ROOT" && cargo build --release -p blooming-daemon )
  install -m 0755 "$REPO_ROOT/target/release/blooming-daemon" /usr/local/bin/blooming-daemon
  install_daemon_updater "$REPO_ROOT"
}

verify_release_asset() {
  local dir="$1" asset="$2"
  curl -fsSL "${RELEASE_BASE}/SHA256SUMS.txt" -o "${dir}/SHA256SUMS.txt" \
    || die "could not download SHA256SUMS.txt for ${asset}"
  grep -qE "^[0-9a-f]{64}  (\./)?${asset}$" "${dir}/SHA256SUMS.txt" \
    || die "SHA256SUMS.txt does not contain ${asset}"
  ( cd "$dir" && grep -E "^[0-9a-f]{64}  (\./)?${asset}$" SHA256SUMS.txt | sha256sum -c - >/dev/null ) \
    || die "checksum verification failed for ${asset}"
}

install_from_release() {
  local tmp asset="blooming-daemon-x86_64-unknown-linux-gnu.tar.gz"
  tmp="$(mktemp -d)"
  log "Downloading release binary"
  if ! curl -fsSL "${RELEASE_BASE}/${asset}" -o "$tmp/${asset}"; then
    rm -rf "$tmp"
    warn "no release asset available at ${RELEASE_BASE}"
    build_from_source
    return
  fi
  verify_release_asset "$tmp" "$asset"
  tar -xzf "$tmp/${asset}" -C "$tmp"
  install -m 0755 "$tmp/blooming-daemon" /usr/local/bin/blooming-daemon
  install_daemon_updater "$tmp"
  rm -rf "$tmp"
}

install_daemon_updater() {
  local source_dir="${1:-}"
  local unit
  log "Installing the automatic daemon updater"
  install -d -m 0755 /usr/local/lib/blooming

  if [[ -n "$source_dir" && -f "$source_dir/daemon-update" ]]; then
    install -m 0755 "$source_dir/daemon-update" /usr/local/lib/blooming/daemon-update
  elif [[ -n "$source_dir" && -f "$source_dir/scripts/daemon-update.sh" ]]; then
    install -m 0755 "$source_dir/scripts/daemon-update.sh" /usr/local/lib/blooming/daemon-update
  else
    curl -fsSL "${REPO_RAW}/scripts/daemon-update.sh" -o /usr/local/lib/blooming/daemon-update \
      || die "could not download the daemon updater"
    chmod 0755 /usr/local/lib/blooming/daemon-update
  fi

  for unit in service timer; do
    if [[ -n "$source_dir" && -f "$source_dir/blooming-daemon-update.${unit}" ]]; then
      install -m 0644 "$source_dir/blooming-daemon-update.${unit}" \
        "/etc/systemd/system/blooming-daemon-update.${unit}"
    elif [[ -n "$source_dir" && -f "$source_dir/deploy/systemd/blooming-daemon-update.${unit}" ]]; then
      install -m 0644 "$source_dir/deploy/systemd/blooming-daemon-update.${unit}" \
        "/etc/systemd/system/blooming-daemon-update.${unit}"
    else
      curl -fsSL "${REPO_RAW}/deploy/systemd/blooming-daemon-update.${unit}" \
        -o "/etc/systemd/system/blooming-daemon-update.${unit}" \
        || die "could not download the daemon updater ${unit}"
    fi
  done

  systemctl daemon-reload
  systemctl enable --now blooming-daemon-update.timer >/dev/null
}

if [[ "$FROM_SOURCE" -eq 1 ]]; then
  build_from_source
else
  install_from_release
fi
[[ -x /usr/local/bin/blooming-daemon ]] || die "blooming-daemon binary was not installed"

log "Installing systemd unit"
if [[ -n "$REPO_ROOT" && -f "$REPO_ROOT/deploy/systemd/blooming-daemon.service" ]]; then
  install -m 0644 "$REPO_ROOT/deploy/systemd/blooming-daemon.service" /etc/systemd/system/blooming-daemon.service
else
  curl -fsSL "${REPO_RAW}/deploy/systemd/blooming-daemon.service" -o /etc/systemd/system/blooming-daemon.service \
    || die "could not download the systemd unit; copy deploy/systemd/blooming-daemon.service manually"
fi

systemctl daemon-reload
systemctl enable --now blooming-daemon >/dev/null

log "Waiting for the daemon to answer on :${DAEMON_PORT}"
READY=0
for _ in $(seq 1 30); do
  if [[ -f /etc/blooming/tls/cert.pem ]]; then
    if echo | timeout 3 openssl s_client -connect "127.0.0.1:${DAEMON_PORT}" >/dev/null 2>&1; then
      READY=1
      break
    fi
  fi
  sleep 1
done

if [[ "$READY" -ne 1 ]]; then
  systemctl --no-pager status blooming-daemon || true
  journalctl -u blooming-daemon -n 60 --no-pager || true
  die "blooming-daemon did not start; inspect the log above"
fi

FINGERPRINT="$(echo | openssl s_client -connect "127.0.0.1:${DAEMON_PORT}" 2>/dev/null \
  | openssl x509 -noout -fingerprint -sha256 2>/dev/null | cut -d= -f2 || true)"

echo
log "Daemon installed"
cat <<EOF

  Node UUID      ${NODE_ID}
  Panel          ${PANEL_URL}
  API            https://${DISPLAY_HOST}:${DAEMON_PORT}
  SFTP           ${DISPLAY_HOST}:${SFTP_PORT}
  Data dir       ${DATA_DIR}
  Config         ${CONFIG_FILE}

  TLS fingerprint (SHA-256)
    ${FINGERPRINT:-unavailable}

  Paste this fingerprint into Admin -> Nodes -> this node -> TLS pinning.
  Leave it blank and disable verification only for a first trusted-network test.

  Service        systemctl status blooming-daemon
  Logs           journalctl -u blooming-daemon -f

Firewall: allow ${DAEMON_PORT}/tcp only from the panel host, and ${SFTP_PORT}/tcp
for administrators. Do not expose the API to the public internet. Example:

  ufw allow from <panel-ip> to any port ${DAEMON_PORT} proto tcp
  ufw allow ${SFTP_PORT}/tcp
EOF

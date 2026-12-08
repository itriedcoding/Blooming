#!/usr/bin/env bash
# Upgrade Blooming components from GitHub releases (or a local checkout).
# Usage: sudo bash upgrade.sh [--panel] [--daemon] [--version 1.2.3] [--from-source]
set -euo pipefail

UPGRADE_PANEL=0
UPGRADE_DAEMON=0
VERSION="${BLOOMING_VERSION:-latest}"
FROM_SOURCE=0
STAMP="$(date -u +%Y%m%d%H%M%S)"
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
Blooming upgrade

  --panel              Upgrade the panel only
  --daemon             Upgrade the daemon only
  --version <version>  Release version, e.g. 1.2.3 (default: latest)
  --from-source        Rebuild from the current checkout
  --help               Show this help

With no --panel/--daemon, every component installed on this host is upgraded.
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --panel) UPGRADE_PANEL=1; shift ;;
    --daemon) UPGRADE_DAEMON=1; shift ;;
    --version) VERSION="${2:?--version requires a value}"; shift 2 ;;
    --from-source) FROM_SOURCE=1; shift ;;
    --help|-h) usage; exit 0 ;;
    *) die "unknown argument: $1" ;;
  esac
done

[[ "${EUID}" -eq 0 ]] || die "run as root"
[[ "$VERSION" == "latest" || "$VERSION" =~ ^v?[0-9]+\.[0-9]+\.[0-9]+$ ]] || die "invalid version: $VERSION"

if [[ "$VERSION" != "latest" ]]; then
  RELEASE_BASE="https://github.com/itriedcoding/Blooming/releases/download/v${VERSION#v}"
fi

if [[ "$UPGRADE_PANEL" -eq 0 && "$UPGRADE_DAEMON" -eq 0 ]]; then
  [[ -f /etc/systemd/system/blooming-panel.service ]] && UPGRADE_PANEL=1
  [[ -f /etc/systemd/system/blooming-daemon.service ]] && UPGRADE_DAEMON=1
  [[ "$UPGRADE_PANEL" -eq 1 || "$UPGRADE_DAEMON" -eq 1 ]] || die "no Blooming services found on this host"
fi

wait_for_panel() {
  for _ in $(seq 1 40); do
    if curl -fsS --max-time 2 -o /dev/null "http://127.0.0.1:${PANEL_PORT:-3000}/api/health" 2>/dev/null \
       || curl -fsS --max-time 2 -o /dev/null "http://127.0.0.1:${PANEL_PORT:-3000}/" 2>/dev/null; then
      return 0
    fi
    sleep 1
  done
  return 1
}

rollback() {
  local component="$1"
  if [[ -f "/usr/local/bin/${component}.bak-${STAMP}" ]]; then
    warn "rolling back ${component}"
    install -m 0755 "/usr/local/bin/${component}.bak-${STAMP}" "/usr/local/bin/${component}"
    systemctl restart "$component" >/dev/null 2>&1 || true
  fi
}

ensure_nodejs() {
  local node_major=0
  if command -v node >/dev/null 2>&1; then
    node_major="$(node -p 'process.versions.node.split(".")[0]' 2>/dev/null || echo 0)"
  fi
  if [[ "$node_major" -lt 20 ]]; then
    log "Installing Node.js 22 from NodeSource"
    curl -fsSL https://deb.nodesource.com/setup_22.x -o /tmp/nodesource_setup.sh \
      || die "could not download the NodeSource setup script"
    bash /tmp/nodesource_setup.sh >/dev/null
    rm -f /tmp/nodesource_setup.sh
    apt-get install -y -qq nodejs >/dev/null
    node_major="$(node -p 'process.versions.node.split(".")[0]' 2>/dev/null || echo 0)"
  fi
  [[ "$node_major" -ge 20 ]] || die "Node.js 20+ is required to build the frontend (found ${node_major})"
  command -v npm >/dev/null || die "npm is required to build the frontend"
}

upgrade_panel() {
  log "Upgrading the panel"
  local tmp
  tmp="$(mktemp -d)"
  if [[ "$FROM_SOURCE" -eq 1 ]]; then
    [[ -n "$REPO_ROOT" ]] || die "--from-source needs a checkout"
    export PATH="/root/.cargo/bin:${PATH}"
    ( cd "$REPO_ROOT" && cargo build --release -p blooming-panel )
    ensure_nodejs
    ( cd "$REPO_ROOT" && npm --prefix panel/frontend ci && npm --prefix panel/frontend run build )
    install -m 0755 "$REPO_ROOT/target/release/blooming-panel" /usr/local/bin/blooming-panel.new
    rm -rf /opt/blooming/frontend.new && mkdir -p /opt/blooming/frontend.new
    cp -a "$REPO_ROOT/panel/frontend/dist/." /opt/blooming/frontend.new/
  else
    curl -fsSL "${RELEASE_BASE}/blooming-panel-x86_64-unknown-linux-gnu.tar.gz" -o "$tmp/panel.tgz" \
      || die "could not download the panel release asset"
    tar -xzf "$tmp/panel.tgz" -C "$tmp"
    install -m 0755 "$tmp/blooming-panel" /usr/local/bin/blooming-panel.new
    if [[ -d "$tmp/frontend" ]]; then
      rm -rf /opt/blooming/frontend.new && mkdir -p /opt/blooming/frontend.new
      cp -a "$tmp/frontend/." /opt/blooming/frontend.new/
    fi
  fi
  rm -rf "$tmp"

  [[ -f /usr/local/bin/blooming-panel ]] && cp -a /usr/local/bin/blooming-panel "/usr/local/bin/blooming-panel.bak-${STAMP}"
  mv /usr/local/bin/blooming-panel.new /usr/local/bin/blooming-panel
  if [[ -d /opt/blooming/frontend.new ]]; then
    rm -rf /opt/blooming/frontend.old
    [[ -d /opt/blooming/frontend ]] && mv /opt/blooming/frontend /opt/blooming/frontend.old
    mv /opt/blooming/frontend.new /opt/blooming/frontend
    chown -R blooming:blooming /opt/blooming/frontend
  fi
  systemctl restart blooming-panel
  if ! wait_for_panel; then
    rollback blooming-panel
    die "the panel did not become healthy; the previous binary was restored"
  fi
  log "Panel upgraded"
}

upgrade_daemon() {
  log "Upgrading the daemon"
  local tmp
  tmp="$(mktemp -d)"
  if [[ "$FROM_SOURCE" -eq 1 ]]; then
    [[ -n "$REPO_ROOT" ]] || die "--from-source needs a checkout"
    export PATH="/root/.cargo/bin:${PATH}"
    ( cd "$REPO_ROOT" && cargo build --release -p blooming-daemon )
    install -m 0755 "$REPO_ROOT/target/release/blooming-daemon" /usr/local/bin/blooming-daemon.new
  else
    curl -fsSL "${RELEASE_BASE}/blooming-daemon-x86_64-unknown-linux-gnu.tar.gz" -o "$tmp/daemon.tgz" \
      || die "could not download the daemon release asset"
    tar -xzf "$tmp/daemon.tgz" -C "$tmp"
    install -m 0755 "$tmp/blooming-daemon" /usr/local/bin/blooming-daemon.new
  fi
  rm -rf "$tmp"

  [[ -f /usr/local/bin/blooming-daemon ]] && cp -a /usr/local/bin/blooming-daemon "/usr/local/bin/blooming-daemon.bak-${STAMP}"
  mv /usr/local/bin/blooming-daemon.new /usr/local/bin/blooming-daemon
  systemctl restart blooming-daemon
  sleep 2
  if ! systemctl is-active --quiet blooming-daemon; then
    rollback blooming-daemon
    die "the daemon failed to start; the previous binary was restored"
  fi
  log "Daemon upgraded"
}

if [[ "$UPGRADE_PANEL" -eq 1 ]]; then
  PANEL_PORT="$(sed -n 's/^BIND_ADDR=.*:\([0-9]\{2,5\}\)".*/\1/p' /etc/blooming/panel.env 2>/dev/null | tail -1 || true)"
  upgrade_panel
fi
if [[ "$UPGRADE_DAEMON" -eq 1 ]]; then
  upgrade_daemon
fi

log "Upgrade complete"
echo "Database migrations are applied automatically by the panel on boot."

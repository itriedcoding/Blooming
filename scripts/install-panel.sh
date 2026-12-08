#!/usr/bin/env bash
# Blooming panel installer for Debian and Ubuntu.
# Usage: sudo bash install-panel.sh [--domain panel.example.com] [--port 3000] [--from-source]
set -euo pipefail
umask 077

DOMAIN=""
PANEL_PORT="${BLOOMING_PANEL_PORT:-3000}"
FROM_SOURCE=0
ADMIN_EMAIL="${BLOOMING_ADMIN_EMAIL:-admin@example.com}"
ADMIN_USER="${BLOOMING_ADMIN_USERNAME:-admin}"
ENV_FILE="/etc/blooming/panel.env"
FRONTEND_DIR="/opt/blooming/frontend"
PUBLIC_REPO="https://github.com/itriedcoding/Blooming"
RAW_BASE="${BLOOMING_REPO_RAW:-https://raw.githubusercontent.com/itriedcoding/Blooming/main}"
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
Blooming panel installer

  --domain <host>   Configure Nginx for this hostname (HTTP first; run certbot after)
  --port <port>     Panel listen port behind the proxy (default 3000)
  --from-source     Build the panel and frontend from this checkout instead of a release
  --help            Show this help

Environment overrides: BLOOMING_ADMIN_EMAIL, BLOOMING_ADMIN_USERNAME,
BLOOMING_PANEL_PORT, BLOOMING_VERSION, BLOOMING_RELEASE_BASE.
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --domain) DOMAIN="${2:?--domain requires a hostname}"; shift 2 ;;
    --port) PANEL_PORT="${2:?--port requires a number}"; shift 2 ;;
    --from-source) FROM_SOURCE=1; shift ;;
    --help|-h) usage; exit 0 ;;
    *) die "unknown argument: $1" ;;
  esac
done

[[ "${EUID}" -eq 0 ]] || die "run as root (sudo bash install-panel.sh)"
[[ -r /etc/os-release ]] || die "cannot detect the distribution (/etc/os-release missing)"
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
apt-get install -y -qq curl ca-certificates openssl postgresql redis-server jq >/dev/null

systemctl enable --now postgresql >/dev/null 2>&1 || warn "could not start postgresql"
systemctl enable --now redis-server >/dev/null 2>&1 || warn "could not start redis-server"

log "Creating service account and directories"
if ! id blooming >/dev/null 2>&1; then
  useradd --system --home-dir /var/lib/blooming --shell /usr/sbin/nologin blooming
fi
install -d -o blooming -g blooming -m 0750 /var/lib/blooming
install -d -o blooming -g blooming -m 0755 /opt/blooming "$FRONTEND_DIR"
install -d -m 0750 /etc/blooming

env_value() {
  [[ -f "$ENV_FILE" ]] || return 0
  sed -n "s/^$1=//p" "$ENV_FILE" | tail -1 | sed -e 's/^"//' -e 's/"$//'
}

EXISTING_URL="$(env_value DATABASE_URL || true)"
DB_PASS=""
if [[ -z "$EXISTING_URL" ]]; then
  log "Provisioning PostgreSQL database"
  DB_PASS="$(openssl rand -hex 24)"
  sudo -u postgres psql -v ON_ERROR_STOP=1 -tAc "SELECT 1 FROM pg_roles WHERE rolname='blooming'" | grep -q 1 \
    || sudo -u postgres psql -v ON_ERROR_STOP=1 -c "CREATE ROLE blooming LOGIN PASSWORD '${DB_PASS}'" >/dev/null
  sudo -u postgres psql -v ON_ERROR_STOP=1 -c "ALTER ROLE blooming WITH PASSWORD '${DB_PASS}'" >/dev/null
  sudo -u postgres psql -v ON_ERROR_STOP=1 -tAc "SELECT 1 FROM pg_database WHERE datname='blooming'" | grep -q 1 \
    || sudo -u postgres createdb -O blooming blooming
  DATABASE_URL="postgres://blooming:${DB_PASS}@127.0.0.1:5432/blooming"
else
  DATABASE_URL="$EXISTING_URL"
  log "Reusing existing database configuration"
fi

APP_KEY="$(env_value APP_KEY || true)"
[[ -n "$APP_KEY" ]] || APP_KEY="$(openssl rand -base64 32)"
ADMIN_PASSWORD="$(env_value BOOTSTRAP_ADMIN_PASSWORD || true)"
NEW_ADMIN_PASSWORD=0
if [[ -z "$ADMIN_PASSWORD" ]]; then
  ADMIN_PASSWORD="$(openssl rand -hex 10)Aa1!"
  NEW_ADMIN_PASSWORD=1
fi
SAVED_EMAIL="$(env_value BOOTSTRAP_ADMIN_EMAIL || true)"
[[ -n "$SAVED_EMAIL" ]] && ADMIN_EMAIL="$SAVED_EMAIL"
SAVED_USER="$(env_value BOOTSTRAP_ADMIN_USERNAME || true)"
[[ -n "$SAVED_USER" ]] && ADMIN_USER="$SAVED_USER"

APP_SCHEME="http"
[[ -n "$DOMAIN" ]] && APP_SCHEME="https"
# Bind to loopback only: the panel must be reached through the reverse proxy
# (or an SSH tunnel) so cookies and credentials never travel in clear text.
BIND_HOST="127.0.0.1"
if [[ -n "$DOMAIN" ]]; then
  APP_URL="https://${DOMAIN}"
else
  APP_URL="http://127.0.0.1:${PANEL_PORT}"
fi

log "Writing ${ENV_FILE}"
cat > "$ENV_FILE" <<EOF
APP_URL="${APP_URL}"
DATABASE_URL="${DATABASE_URL}"
REDIS_URL="redis://127.0.0.1:6379"
APP_KEY="${APP_KEY}"
BIND_ADDR="${BIND_HOST}:${PANEL_PORT}"
FRONTEND_DIR="${FRONTEND_DIR}"
BOOTSTRAP_ADMIN_EMAIL="${ADMIN_EMAIL}"
BOOTSTRAP_ADMIN_USERNAME="${ADMIN_USER}"
BOOTSTRAP_ADMIN_PASSWORD="${ADMIN_PASSWORD}"
SESSION_LIFETIME_HOURS="720"
TRUST_PROXY="$([[ -n "$DOMAIN" ]] && echo true || echo false)"
RUST_LOG="blooming_panel=info,tower_http=warn"
EOF
chmod 0600 "$ENV_FILE"

build_from_source() {
  [[ -n "$REPO_ROOT" ]] || die "--from-source requires running the script from a git checkout"
  log "Building from source (this takes a few minutes)"
  if ! command -v cargo >/dev/null 2>&1; then
    log "Installing Rust toolchain"
    curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal >/dev/null
    export PATH="/root/.cargo/bin:${PATH}"
  fi
  local node_major=0
  if command -v node >/dev/null 2>&1; then
    node_major="$(node -p 'process.versions.node.split(".")[0]' 2>/dev/null || echo 0)"
  fi
  if [[ "$node_major" -lt 20 ]]; then
    log "Installing Node.js 22 from NodeSource (Ubuntu 24.04 ships Node.js 18)"
    curl -fsSL https://deb.nodesource.com/setup_22.x -o /tmp/nodesource_setup.sh \
      || die "could not download the NodeSource setup script"
    bash /tmp/nodesource_setup.sh >/dev/null
    rm -f /tmp/nodesource_setup.sh
    apt-get install -y -qq nodejs >/dev/null
    node_major="$(node -p 'process.versions.node.split(".")[0]' 2>/dev/null || echo 0)"
  fi
  [[ "$node_major" -ge 20 ]] || die "Node.js 20+ is required to build the frontend (found ${node_major})"
  command -v npm >/dev/null || die "npm is required to build the frontend"
  ( cd "$REPO_ROOT" && cargo build --release -p blooming-panel )
  install -m 0755 "$REPO_ROOT/target/release/blooming-panel" /usr/local/bin/blooming-panel
  ( cd "$REPO_ROOT" && npm --prefix panel/frontend ci && npm --prefix panel/frontend run build )
  rm -rf "$FRONTEND_DIR"
  install -d -o blooming -g blooming -m 0755 "$FRONTEND_DIR"
  cp -a "$REPO_ROOT/panel/frontend/dist/." "$FRONTEND_DIR/"
  install_updater "$REPO_ROOT"
}

install_updater() {
  local source_dir="${1:-}"
  local unit
  log "Installing the automatic panel updater"
  install -d -m 0755 /usr/local/lib/blooming

  if [[ -n "$source_dir" && -f "$source_dir/panel-update" ]]; then
    install -m 0755 "$source_dir/panel-update" /usr/local/lib/blooming/panel-update
  elif [[ -n "$source_dir" && -f "$source_dir/scripts/panel-update.sh" ]]; then
    install -m 0755 "$source_dir/scripts/panel-update.sh" /usr/local/lib/blooming/panel-update
  else
    curl -fsSL "${RAW_BASE}/scripts/panel-update.sh" -o /usr/local/lib/blooming/panel-update \
      || die "could not download the panel updater"
    chmod 0755 /usr/local/lib/blooming/panel-update
  fi

  for unit in service timer path; do
    if [[ -n "$source_dir" && -f "$source_dir/blooming-panel-update.${unit}" ]]; then
      install -m 0644 "$source_dir/blooming-panel-update.${unit}" \
        "/etc/systemd/system/blooming-panel-update.${unit}"
    elif [[ -n "$source_dir" && -f "$source_dir/deploy/systemd/blooming-panel-update.${unit}" ]]; then
      install -m 0644 "$source_dir/deploy/systemd/blooming-panel-update.${unit}" \
        "/etc/systemd/system/blooming-panel-update.${unit}"
    else
      curl -fsSL "${RAW_BASE}/deploy/systemd/blooming-panel-update.${unit}" \
        -o "/etc/systemd/system/blooming-panel-update.${unit}" \
        || die "could not download the panel updater ${unit}"
    fi
  done

  systemctl daemon-reload
  systemctl enable --now blooming-panel-update.timer >/dev/null
  systemctl enable --now blooming-panel-update.path >/dev/null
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
  local tmp asset="blooming-panel-x86_64-unknown-linux-gnu.tar.gz"
  tmp="$(mktemp -d)"
  log "Downloading release binary"
  if ! curl -fsSL "${RELEASE_BASE}/${asset}" -o "$tmp/${asset}"; then
    rm -rf "$tmp"
    warn "no release asset available at ${RELEASE_BASE}"
    FROM_SOURCE=1
    build_from_source
    return
  fi
  verify_release_asset "$tmp" "$asset"
  tar -xzf "$tmp/${asset}" -C "$tmp"
  install -m 0755 "$tmp/blooming-panel" /usr/local/bin/blooming-panel
  if [[ -d "$tmp/frontend" ]]; then
    rm -rf "$FRONTEND_DIR"
    install -d -o blooming -g blooming -m 0755 "$FRONTEND_DIR"
    cp -a "$tmp/frontend/." "$FRONTEND_DIR/"
  else
    warn "release archive has no frontend directory; the panel will start without a UI"
  fi
  install_updater "$tmp"
  rm -rf "$tmp"
}

if [[ "$FROM_SOURCE" -eq 1 ]]; then
  build_from_source
else
  install_from_release
fi
[[ -x /usr/local/bin/blooming-panel ]] || die "blooming-panel binary was not installed"
chown -R blooming:blooming /opt/blooming "$FRONTEND_DIR"

log "Installing systemd unit"
if [[ -n "$REPO_ROOT" && -f "$REPO_ROOT/deploy/systemd/blooming-panel.service" ]]; then
  install -m 0644 "$REPO_ROOT/deploy/systemd/blooming-panel.service" /etc/systemd/system/blooming-panel.service
else
  curl -fsSL "${RAW_BASE}/deploy/systemd/blooming-panel.service" -o /etc/systemd/system/blooming-panel.service \
    || die "could not download the systemd unit; copy deploy/systemd/blooming-panel.service manually"
fi

configure_nginx() {
  command -v nginx >/dev/null 2>&1 || apt-get install -y -qq nginx >/dev/null
  mkdir -p /var/www/html
  local cert_dir="/etc/letsencrypt/live/${DOMAIN}"
  if [[ -f "${cert_dir}/fullchain.pem" && -f "${cert_dir}/privkey.pem" ]]; then
    log "Writing TLS Nginx configuration for ${DOMAIN}"
    cat > /etc/nginx/sites-available/blooming.conf <<EOF
map \$http_upgrade \$connection_upgrade {
    default upgrade;
    ''      close;
}

server {
    listen 80;
    listen [::]:80;
    server_name ${DOMAIN};
    location /.well-known/acme-challenge/ { root /var/www/html; }
    location / { return 301 https://\$host\$request_uri; }
}

server {
    listen 443 ssl http2;
    listen [::]:443 ssl http2;
    server_name ${DOMAIN};
    ssl_certificate     ${cert_dir}/fullchain.pem;
    ssl_certificate_key ${cert_dir}/privkey.pem;

    client_max_body_size 0;
    proxy_buffering off;

    location / {
        proxy_pass http://127.0.0.1:${PANEL_PORT};
        proxy_http_version 1.1;
        proxy_set_header Host \$host;
        proxy_set_header X-Real-IP \$remote_addr;
        proxy_set_header X-Forwarded-For \$proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto \$scheme;
        proxy_set_header Upgrade \$http_upgrade;
        proxy_set_header Connection \$connection_upgrade;
        proxy_read_timeout 3600s;
        proxy_send_timeout 3600s;
    }
}
EOF
  else
    log "Writing HTTP Nginx configuration for ${DOMAIN} (run certbot for TLS)"
    cat > /etc/nginx/sites-available/blooming.conf <<EOF
server {
    listen 80;
    listen [::]:80;
    server_name ${DOMAIN};
    location /.well-known/acme-challenge/ { root /var/www/html; }

    client_max_body_size 0;

    location / {
        proxy_pass http://127.0.0.1:${PANEL_PORT};
        proxy_http_version 1.1;
        proxy_set_header Host \$host;
        proxy_set_header X-Real-IP \$remote_addr;
        proxy_set_header X-Forwarded-For \$proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto \$scheme;
        proxy_set_header Upgrade \$http_upgrade;
        proxy_set_header Connection "upgrade";
        proxy_read_timeout 3600s;
    }
}
EOF
  fi
  ln -sfn /etc/nginx/sites-available/blooming.conf /etc/nginx/sites-enabled/blooming.conf
  rm -f /etc/nginx/sites-enabled/default
  nginx -t >/dev/null || die "nginx configuration test failed"
  systemctl enable --now nginx >/dev/null
  systemctl reload nginx
}

if [[ -n "$DOMAIN" ]]; then
  log "Configuring reverse proxy"
  configure_nginx
fi

log "Starting blooming-panel"
systemctl daemon-reload
systemctl enable --now blooming-panel >/dev/null

HEALTH_URL="http://127.0.0.1:${PANEL_PORT}/api/health"
READY=0
for _ in $(seq 1 40); do
  if curl -fsS --max-time 2 "$HEALTH_URL" >/dev/null 2>&1 \
     || curl -fsS --max-time 2 -o /dev/null "http://127.0.0.1:${PANEL_PORT}/" 2>/dev/null; then
    READY=1
    break
  fi
  sleep 1
done

if [[ "$READY" -ne 1 ]]; then
  systemctl --no-pager status blooming-panel || true
  journalctl -u blooming-panel -n 40 --no-pager || true
  die "blooming-panel did not become healthy; inspect the log above"
fi

echo
log "Panel installed"
cat <<EOF

  URL          ${APP_URL}
  Admin email  ${ADMIN_EMAIL}
  Admin user   ${ADMIN_USER}
EOF
if [[ "$NEW_ADMIN_PASSWORD" -eq 1 ]]; then
  cat <<EOF
  Password     ${ADMIN_PASSWORD}

  Store this password now. It is also in ${ENV_FILE} so the panel can
  bootstrap while the user table is empty. Change it after signing in.
EOF
else
  echo "  Password     unchanged (see ${ENV_FILE})"
fi
cat <<EOF

  Service      systemctl status blooming-panel
  Logs         journalctl -u blooming-panel -f
  Config       ${ENV_FILE}

Next steps:
  1. Sign in and open Admin -> Nodes to create a node.
  2. Run the generated install command on that node.
EOF
if [[ -n "$DOMAIN" && ! -f "/etc/letsencrypt/live/${DOMAIN}/fullchain.pem" ]]; then
  cat <<EOF

TLS: obtain a certificate, then re-run this installer to switch to HTTPS:
  apt-get install -y certbot python3-certbot-nginx
  certbot --nginx -d ${DOMAIN}
  bash install-panel.sh --domain ${DOMAIN}
EOF
fi

if [[ -z "$DOMAIN" ]]; then
  cat <<EOF

No --domain was given, so the panel listens on 127.0.0.1:${PANEL_PORT} only.
Reach it through an SSH tunnel from your workstation:

  ssh -N -L ${PANEL_PORT}:127.0.0.1:${PANEL_PORT} root@<this-host>
  open http://127.0.0.1:${PANEL_PORT}

For a public panel, re-run with --domain and enable TLS (certbot).
EOF
fi

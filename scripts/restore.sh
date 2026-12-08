#!/usr/bin/env bash
# Restore a Blooming backup produced by backup.sh.
# Usage: sudo bash restore.sh /var/backups/blooming/blooming-2026-12-07T12-00-00 [--yes]
set -euo pipefail
umask 077

SOURCE="${1:-}"
ASSUME_YES=0
ENV_FILE="/etc/blooming/panel.env"

log()  { printf '\033[1m==>\033[0m %s\n' "$*"; }
warn() { printf '\033[33mwarning:\033[0m %s\n' "$*" >&2; }
die()  { printf '\033[31merror:\033[0m %s\n' "$*" >&2; exit 1; }

usage() {
  echo "Usage: sudo bash restore.sh <backup-directory> [--yes]"
  echo "The --yes flag skips the interactive confirmation. The database is replaced."
}

if [[ "$SOURCE" == "--help" || "$SOURCE" == "-h" ]]; then usage; exit 0; fi
[[ -n "$SOURCE" ]] || { usage; exit 1; }
shift || true
while [[ $# -gt 0 ]]; do
  case "$1" in
    --yes|-y) ASSUME_YES=1; shift ;;
    *) die "unknown argument: $1" ;;
  esac
done

[[ "${EUID}" -eq 0 ]] || die "run as root"
[[ -d "$SOURCE" ]] || die "backup directory not found: $SOURCE"
[[ -f "${SOURCE}/database.dump" ]] || die "missing ${SOURCE}/database.dump"
command -v pg_restore >/dev/null 2>&1 || die "pg_restore not found; install postgresql-client"

[[ -f "$ENV_FILE" ]] || die "${ENV_FILE} is missing; install the panel first so credentials exist"
DATABASE_URL="$(sed -n 's/^DATABASE_URL=//p' "$ENV_FILE" | tail -1 | sed -e 's/^"//' -e 's/"$//')"
[[ -n "$DATABASE_URL" ]] || die "DATABASE_URL is not set in ${ENV_FILE}"

if [[ -f "${SOURCE}/SHA256SUMS" ]]; then
  log "Verifying archive checksums"
  ( cd "$SOURCE" && sha256sum -c SHA256SUMS --quiet ) || die "checksum verification failed"
fi

echo
echo "This will replace the Blooming database and configuration with:"
echo "  ${SOURCE}"
echo "Node server volumes under /var/lib/blooming/servers are NOT touched."
echo
if [[ "$ASSUME_YES" -ne 1 ]]; then
  read -r -p "Type 'restore' to continue: " CONFIRM
  [[ "$CONFIRM" == "restore" ]] || { echo "aborted"; exit 1; }
fi

log "Stopping services"
systemctl stop blooming-panel 2>/dev/null || true

log "Restoring PostgreSQL"
pg_restore --clean --if-exists --no-owner --no-privileges -d "$DATABASE_URL" "${SOURCE}/database.dump"

if [[ -f "${SOURCE}/config.tar.gz" ]]; then
  log "Restoring configuration"
  tar -xzf "${SOURCE}/config.tar.gz" -C /
  chmod 0600 "$ENV_FILE" 2>/dev/null || true
  chmod 0600 /etc/blooming/config.toml 2>/dev/null || true
fi

if [[ -f "${SOURCE}/node-backups.tar.gz" ]]; then
  log "Restoring node backup archives"
  install -d -m 0750 /var/lib/blooming
  tar -xzf "${SOURCE}/node-backups.tar.gz" -C /var/lib/blooming
  chown -R blooming:blooming /var/lib/blooming/backups 2>/dev/null || true
  chmod -R go-rwx /var/lib/blooming/backups 2>/dev/null || true
fi

log "Starting services"
if [[ -f /etc/systemd/system/blooming-panel.service ]]; then
  systemctl start blooming-panel
  READY=0
  for _ in $(seq 1 40); do
    if curl -fsS --max-time 2 -o /dev/null "http://127.0.0.1:3000/api/health" 2>/dev/null \
       || curl -fsS --max-time 2 -o /dev/null "http://127.0.0.1:3000/" 2>/dev/null; then
      READY=1
      break
    fi
    sleep 1
  done
  [[ "$READY" -eq 1 ]] || { journalctl -u blooming-panel -n 50 --no-pager; die "panel did not start after restore"; }
fi

if [[ -f /etc/systemd/system/blooming-daemon.service ]]; then
  log "Restarting the daemon"
  systemctl restart blooming-daemon
fi

log "Restore complete"
echo "Sign in and verify servers, then run scripts/healthcheck.sh."

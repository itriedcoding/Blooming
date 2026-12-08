#!/usr/bin/env bash
# Back up the Blooming panel database, configuration and node backup archives.
# Usage: sudo bash backup.sh [--dest /var/backups/blooming] [--retention-days 14]
set -euo pipefail
umask 077

DEST="${BLOOMING_BACKUP_DIR:-/var/backups/blooming}"
RETENTION_DAYS="${BLOOMING_BACKUP_RETENTION_DAYS:-14}"
ENV_FILE="/etc/blooming/panel.env"
STAMP="$(date -u +%Y-%m-%dT%H-%M-%SZ)"
OUT=""

log()  { printf '\033[1m==>\033[0m %s\n' "$*"; }
warn() { printf '\033[33mwarning:\033[0m %s\n' "$*" >&2; }
die()  { printf '\033[31merror:\033[0m %s\n' "$*" >&2; exit 1; }

while [[ $# -gt 0 ]]; do
  case "$1" in
    --dest) DEST="${2:?--dest requires a path}"; shift 2 ;;
    --retention-days) RETENTION_DAYS="${2:?--retention-days requires a number}"; shift 2 ;;
    --help|-h)
      echo "Usage: sudo bash backup.sh [--dest /var/backups/blooming] [--retention-days 14]"
      exit 0 ;;
    *) die "unknown argument: $1" ;;
  esac
done

[[ "${EUID}" -eq 0 ]] || die "run as root"
[[ "$RETENTION_DAYS" =~ ^[0-9]+$ ]] || die "--retention-days must be a number"
command -v pg_dump >/dev/null 2>&1 || die "pg_dump not found; install postgresql-client"

mkdir -p "$DEST"
chmod 0700 "$DEST"
OUT="${DEST}/blooming-${STAMP}"
mkdir -p "$OUT"

log "Dumping PostgreSQL"
if [[ -f "$ENV_FILE" ]]; then
  DATABASE_URL="$(sed -n 's/^DATABASE_URL=//p' "$ENV_FILE" | tail -1 | sed -e 's/^"//' -e 's/"$//')"
fi
if [[ -n "${DATABASE_URL:-}" ]]; then
  pg_dump -Fc --no-owner --no-privileges "$DATABASE_URL" -f "${OUT}/database.dump"
else
  warn "DATABASE_URL not found in ${ENV_FILE}; falling back to the local postgres superuser"
  sudo -u postgres pg_dump -Fc blooming -f "${OUT}/database.dump"
fi

log "Archiving configuration"
if [[ -d /etc/blooming ]]; then
  tar -czf "${OUT}/config.tar.gz" -C / etc/blooming
fi

log "Archiving node backup archives"
if [[ -d /var/lib/blooming/backups ]] && [[ -n "$(ls -A /var/lib/blooming/backups 2>/dev/null || true)" ]]; then
  tar -czf "${OUT}/node-backups.tar.gz" -C /var/lib/blooming backups
else
  warn "no node backup archives found at /var/lib/blooming/backups"
fi

{
  echo "blooming-backup"
  echo "created_at=${STAMP}"
  echo "hostname=$(hostname -f 2>/dev/null || hostname)"
  echo "panel_version=$(/usr/local/bin/blooming-panel --version 2>/dev/null || echo unknown)"
  echo "daemon_version=$(/usr/local/bin/blooming-daemon --version 2>/dev/null || echo unknown)"
  echo "database=$(basename "${DATABASE_URL:-local}")"
} > "${OUT}/MANIFEST"

( cd "$OUT" && sha256sum ./* > SHA256SUMS )
chmod -R go-rwx "$OUT"

log "Pruning backups older than ${RETENTION_DAYS} days"
find "$DEST" -mindepth 1 -maxdepth 1 -type d -name 'blooming-*' \
  -mtime "+${RETENTION_DAYS}" -print -exec rm -rf {} + 2>/dev/null || true

SIZE="$(du -sh "$OUT" | awk '{print $1}')"
log "Backup complete: ${OUT} (${SIZE})"
echo "Verify with: (cd ${OUT} && sha256sum -c SHA256SUMS)"

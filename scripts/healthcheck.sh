#!/usr/bin/env bash
# Verify a Blooming installation. Exits non-zero if any check fails.
# Usage: bash healthcheck.sh [--panel-url http://127.0.0.1:3000] [--daemon-host 127.0.0.1]
set -uo pipefail

PANEL_URL="${BLOOMING_PANEL_URL:-http://127.0.0.1:3000}"
DAEMON_HOST=""
DAEMON_PORT="8443"
CHECK_DAEMON="auto"
FAILED=0
PASSED=0

ok()   { PASSED=$((PASSED + 1)); printf '  \033[32mok\033[0m    %s\n' "$*"; }
bad()  { FAILED=$((FAILED + 1)); printf '  \033[31mfail\033[0m  %s\n' "$*"; }
warn() { printf '  \033[33mwarn\033[0m  %s\n' "$*"; }
head() { printf '\n\033[1m%s\033[0m\n' "$*"; }

while [[ $# -gt 0 ]]; do
  case "$1" in
    --panel-url) PANEL_URL="${2:?}"; shift 2 ;;
    --daemon-host) DAEMON_HOST="${2:?}"; CHECK_DAEMON=yes; shift 2 ;;
    --daemon-port) DAEMON_PORT="${2:?}"; shift 2 ;;
    --skip-daemon) CHECK_DAEMON=no; shift ;;
    --help|-h)
      echo "Usage: bash healthcheck.sh [--panel-url URL] [--daemon-host HOST] [--daemon-port PORT] [--skip-daemon]"
      exit 0 ;;
    *) printf 'unknown argument: %s\n' "$1" >&2; exit 2 ;;
  esac
done

head "Panel"
if command -v curl >/dev/null 2>&1; then
  STATUS="$(curl -sS -o /dev/null -w '%{http_code}' --max-time 5 "${PANEL_URL}/api/health" 2>/dev/null || echo 000)"
  if [[ "$STATUS" == "000" ]]; then
    bad "${PANEL_URL} is unreachable"
  elif [[ "$STATUS" -ge 200 && "$STATUS" -lt 400 ]]; then
    ok "${PANEL_URL}/api/health -> ${STATUS}"
  else
    STATUS2="$(curl -sS -o /dev/null -w '%{http_code}' --max-time 5 "${PANEL_URL}/" 2>/dev/null || echo 000)"
    if [[ "$STATUS2" -ge 200 && "$STATUS2" -lt 400 ]]; then
      warn "health endpoint returned ${STATUS}; frontend answered ${STATUS2}"
    else
      bad "panel answered ${STATUS} on /api/health and ${STATUS2} on /"
    fi
  fi
else
  bad "curl is not installed"
fi

if command -v systemctl >/dev/null 2>&1 && systemctl list-unit-files blooming-panel.service >/dev/null 2>&1; then
  if systemctl is-active --quiet blooming-panel; then
    ok "blooming-panel.service is active"
  else
    bad "blooming-panel.service is not active"
  fi
fi

head "Database and cache"
if command -v pg_isready >/dev/null 2>&1; then
  if pg_isready -q -h 127.0.0.1; then
    ok "PostgreSQL is accepting connections"
  else
    bad "PostgreSQL is not accepting connections"
  fi
else
  warn "pg_isready not available; install postgresql-client"
fi

if command -v redis-cli >/dev/null 2>&1; then
  if [[ "$(redis-cli -h 127.0.0.1 ping 2>/dev/null || true)" == "PONG" ]]; then
    ok "Redis responds to PING"
  else
    warn "Redis did not respond; the panel falls back to in-process caching"
  fi
fi

head "Daemon"
if [[ "$CHECK_DAEMON" == "auto" ]]; then
  if [[ -f /etc/systemd/system/blooming-daemon.service ]]; then CHECK_DAEMON=yes; else CHECK_DAEMON=no; fi
fi
if [[ "$CHECK_DAEMON" == "yes" ]]; then
  if [[ -z "$DAEMON_HOST" ]]; then
    DAEMON_HOST="$(sed -n 's/^bind = "[^"]*:\([0-9]*\)".*/127.0.0.1/p' /etc/blooming/config.toml 2>/dev/null | head -1)"
    DAEMON_HOST="${DAEMON_HOST:-127.0.0.1}"
  fi
  if command -v systemctl >/dev/null 2>&1; then
    if systemctl is-active --quiet blooming-daemon; then
      ok "blooming-daemon.service is active"
    else
      bad "blooming-daemon.service is not active"
    fi
  fi
  if echo | timeout 5 openssl s_client -connect "${DAEMON_HOST}:${DAEMON_PORT}" >/dev/null 2>&1; then
    ok "TLS handshake on ${DAEMON_HOST}:${DAEMON_PORT}"
    FINGERPRINT="$(echo | openssl s_client -connect "${DAEMON_HOST}:${DAEMON_PORT}" 2>/dev/null \
      | openssl x509 -noout -fingerprint -sha256 2>/dev/null | cut -d= -f2 || true)"
    [[ -n "$FINGERPRINT" ]] && printf '        fingerprint %s\n' "$FINGERPRINT"
  else
    bad "TLS handshake failed on ${DAEMON_HOST}:${DAEMON_PORT}"
  fi
  API_STATUS="$(curl -ks -o /dev/null -w '%{http_code}' --max-time 5 "https://${DAEMON_HOST}:${DAEMON_PORT}/api/system" 2>/dev/null || echo 000)"
  if [[ "$API_STATUS" == "401" || "$API_STATUS" == "200" ]]; then
    ok "daemon API answers (${API_STATUS})"
  else
    bad "daemon API did not answer correctly (${API_STATUS})"
  fi
fi

head "Disk"
for path in / /var/lib/blooming; do
  [[ -e "$path" ]] || continue
  USED="$(df -P "$path" | awk 'NR==2 {gsub("%","",$5); print $5}')"
  if [[ -z "$USED" ]]; then
    warn "could not read disk usage for ${path}"
  elif [[ "$USED" -ge 90 ]]; then
    bad "${path} is ${USED}% full"
  elif [[ "$USED" -ge 80 ]]; then
    warn "${path} is ${USED}% full"
  else
    ok "${path} is ${USED}% full"
  fi
done

printf '\n\033[1mSummary\033[0m\n  %d checks passed, %d failed\n' "$PASSED" "$FAILED"
[[ "$FAILED" -eq 0 ]] || exit 1

#!/usr/bin/env bash
# Blooming Daemon automatic updater.
#
# Runs as root from blooming-daemon-update.timer on node hosts. Downloads the
# latest stable daemon release, verifies SHA256SUMS.txt, swaps the binary,
# restarts blooming-daemon and rolls back when the health endpoint fails.
#
# Modes:
#   daemon-update             automatic install when a newer stable release exists
#   daemon-update --check     check only; never changes installed files
set -euo pipefail
umask 077

DAEMON_BIN="${BLOOMING_DAEMON_BIN:-/usr/local/bin/blooming-daemon}"
STATE_DIR="${BLOOMING_DAEMON_STATE_DIR:-/var/lib/blooming}"
STATUS_FILE="${BLOOMING_DAEMON_UPDATE_STATUS_PATH:-${STATE_DIR}/daemon-update-status.json}"
LOCK_FILE="${BLOOMING_DAEMON_UPDATE_LOCK:-${STATE_DIR}/daemon-update.lock}"
BACKUP_DIR="${STATE_DIR}/daemon-update-backup"
REPO="${BLOOMING_RELEASE_REPO:-itriedcoding/Blooming}"
RELEASE_API_URL="${BLOOMING_RELEASE_API:-https://api.github.com/repos/${REPO}/releases/latest}"
# Releases are chosen from the list endpoint, not `/latest`, so a published
# release without its archive and SHA256SUMS.txt is skipped instead of offered
# as an update that cannot install. An explicit BLOOMING_RELEASE_API override
# is queried as given and may return a single release object or a list.
RELEASE_LIST_URL="${RELEASE_API_URL}"
if [[ "$RELEASE_API_URL" == */latest ]]; then
  RELEASE_LIST_URL="${RELEASE_API_URL%/latest}?per_page=30"
fi
RELEASE_DOWNLOAD_BASE="${BLOOMING_RELEASE_DOWNLOAD_BASE:-}"
ASSET="blooming-daemon-x86_64-unknown-linux-gnu.tar.gz"
HEALTH_URL="${BLOOMING_DAEMON_HEALTH_URL:-}"

MODE="auto"
LATEST=""
CURRENT=""
RELEASE_URL=""
MESSAGE=""
ERROR=""
AVAILABLE=false

log() { printf '==> %s\n' "$*" >&2; }
warn() { printf 'warning: %s\n' "$*" >&2; }

if [[ "${1:-}" == "--check" ]]; then
  MODE="check"
elif [[ -n "${1:-}" ]]; then
  printf 'error: unknown argument: %s\n' "$1" >&2
  exit 2
fi

mkdir -p "$STATE_DIR" "$(dirname -- "$STATUS_FILE")"
exec 9>"$LOCK_FILE"
if ! flock -n 9; then
  log "another daemon update is already running"
  exit 0
fi

current_version() {
  local output
  output="$("$DAEMON_BIN" --version 2>/dev/null || true)"
  output="${output##* }"
  output="${output#v}"
  if [[ "$output" =~ ^[0-9]+\.[0-9]+\.[0-9]+([.-][0-9A-Za-z.-]+)?$ ]]; then
    printf '%s' "$output"
  else
    printf 'unknown'
  fi
}

write_status() {
  local state="$1"
  local now
  now="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
  jq -n \
    --arg state "$state" \
    --arg current "$CURRENT" \
    --arg latest "$LATEST" \
    --arg release_url "$RELEASE_URL" \
    --arg message "$MESSAGE" \
    --arg error "$ERROR" \
    --arg now "$now" \
    --arg mode "$MODE" \
    --argjson available "$AVAILABLE" \
    '{
      state: $state,
      current_version: $current,
      latest_version: $latest,
      available: $available,
      auto: true,
      mode: $mode,
      message: $message,
      error: $error,
      release_url: $release_url,
      checked_at: $now,
      updated_at: $now
    }' > "${STATUS_FILE}.tmp"
  chmod 0644 "${STATUS_FILE}.tmp"
  mv -f "${STATUS_FILE}.tmp" "$STATUS_FILE"
}

fail() {
  ERROR="$1"
  MESSAGE="$1"
  log "update failed: $1"
  write_status failed || true
  exit 1
}

version_gt() {
  local candidate="$1" installed="$2"
  [[ "$candidate" != "$installed" ]] || return 1
  [[ "$(printf '%s\n%s\n' "$candidate" "$installed" | sort -V | tail -n1)" == "$candidate" ]]
}

health_url() {
  if [[ -n "$HEALTH_URL" ]]; then
    printf '%s' "$HEALTH_URL"
    return
  fi
  local port="8443"
  if [[ -f /etc/blooming/config.toml ]]; then
    local candidate
    candidate="$(sed -n 's/^bind = ".*:\([0-9][0-9]*\)"$/\1/p' /etc/blooming/config.toml | tail -1)"
    [[ -n "$candidate" ]] && port="$candidate"
  fi
  printf 'https://127.0.0.1:%s/health' "$port"
}

wait_for_daemon() {
  local url
  url="$(health_url)"
  for _ in $(seq 1 40); do
    if curl -fsSk --max-time 3 -o /dev/null "$url"; then
      return 0
    fi
    sleep 1
  done
  return 1
}

restore_backup() {
  if [[ -f "${BACKUP_DIR}/blooming-daemon" ]]; then
    warn "restoring the previous daemon binary"
    install -m 0755 "${BACKUP_DIR}/blooming-daemon" "$DAEMON_BIN"
    systemctl restart blooming-daemon >/dev/null 2>&1 || true
  fi
}

if [[ ! -x "$DAEMON_BIN" ]]; then
  fail "daemon binary not found at ${DAEMON_BIN}"
fi

CURRENT="$(current_version)"
MESSAGE="Checking the latest stable daemon release."
write_status checking

release_file="$(mktemp)"
http_code="$(curl -sSL --retry 3 --retry-delay 2 --connect-timeout 10 \
  --max-time 30 -H 'Accept: application/vnd.github+json' \
  -o "$release_file" -w '%{http_code}' "$RELEASE_LIST_URL")" \
  || { rm -f "$release_file"; fail "GitHub release lookup failed (could not reach GitHub)"; }
release_json="$(cat "$release_file")"
rm -f "$release_file"

case "$http_code" in
  200) ;;
  404)
    MESSAGE="No stable Blooming daemon release has been published yet."
    write_status no_release
    log "$MESSAGE"
    exit 0
    ;;
  403)
    detail="$(jq -r '.message // empty' <<<"$release_json" 2>/dev/null || true)"
    fail "GitHub release lookup was rate-limited${detail:+: $detail}"
    ;;
  *)
    fail "GitHub release lookup failed (HTTP ${http_code})"
    ;;
esac

# Keep only published, non-prerelease releases that carry both the daemon
# archive and its checksum file, then take the newest of those.
release_json="$(jq -c --arg asset "$ASSET" --arg sums 'SHA256SUMS.txt' '
  (if type == "array" then . else [.] end)
  | map(select((.draft // false) == false and (.prerelease // false) == false))
  | map(select(
      ([.assets[]?.name] | index($asset)) != null
      and ([.assets[]?.name] | index($sums)) != null))
  | sort_by(.published_at // .created_at // "")
  | reverse
  | .[0] // empty
' <<<"$release_json")" || release_json=""

if [[ -z "$release_json" ]]; then
  MESSAGE="No stable Blooming daemon release with downloadable assets is available yet."
  write_status no_release
  log "$MESSAGE"
  exit 0
fi

RELEASE_TAG="$(jq -r '.tag_name // empty' <<<"$release_json")"
RELEASE_URL="$(jq -r '.html_url // empty' <<<"$release_json")"
LATEST="${RELEASE_TAG#v}"
if [[ ! "$LATEST" =~ ^[0-9]+\.[0-9]+\.[0-9]+([.-][0-9A-Za-z.-]+)?$ ]]; then
  fail "latest release has an invalid version tag"
fi

if ! version_gt "$LATEST" "$CURRENT"; then
  MESSAGE="Blooming daemon ${CURRENT} is up to date."
  write_status up_to_date
  log "$MESSAGE"
  exit 0
fi

AVAILABLE=true

if [[ "$MODE" == "check" ]]; then
  MESSAGE="Blooming daemon ${LATEST} is available."
  write_status update_available
  log "$MESSAGE"
  exit 0
fi

MESSAGE="Downloading Blooming daemon ${LATEST}."
write_status downloading

tmp="$(mktemp -d)"
cleanup() { rm -rf "$tmp"; }
trap cleanup EXIT

release_base="${RELEASE_DOWNLOAD_BASE:-https://github.com/${REPO}/releases/download/${RELEASE_TAG}}"
curl -fsSL --retry 3 --retry-delay 2 --connect-timeout 10 --max-time 300 \
  "${release_base}/${ASSET}" -o "${tmp}/${ASSET}" \
  || fail "could not download the daemon release asset"
curl -fsSL --retry 3 --retry-delay 2 --connect-timeout 10 --max-time 60 \
  "${release_base}/SHA256SUMS.txt" -o "${tmp}/SHA256SUMS.txt" \
  || fail "could not download SHA256SUMS.txt"

if ! grep -qE "^[0-9a-f]{64}  (\./)?${ASSET}$" "${tmp}/SHA256SUMS.txt"; then
  fail "SHA256SUMS.txt does not contain ${ASSET}"
fi
( cd "$tmp" && grep -E "^[0-9a-f]{64}  (\./)?${ASSET}$" SHA256SUMS.txt | sha256sum -c - >/dev/null ) \
  || fail "release checksum verification failed"

tar -xzf "${tmp}/${ASSET}" -C "$tmp" \
  || fail "release archive could not be extracted"
[[ -x "${tmp}/blooming-daemon" ]] || fail "release archive has no daemon binary"

MESSAGE="Installing Blooming daemon ${LATEST}."
write_status installing

install -d -m 0750 "$BACKUP_DIR"
install -m 0755 "$DAEMON_BIN" "${BACKUP_DIR}/blooming-daemon"
install -m 0755 "${tmp}/blooming-daemon" "${DAEMON_BIN}.new"

if ! mv -f "${DAEMON_BIN}.new" "$DAEMON_BIN"; then
  restore_backup
  fail "could not replace the daemon binary"
fi

if ! systemctl restart blooming-daemon; then
  restore_backup
  fail "the daemon service could not be restarted"
fi
if ! wait_for_daemon; then
  restore_backup
  fail "the updated daemon did not become healthy; the previous version was restored"
fi

CURRENT="$LATEST"
AVAILABLE=false
MESSAGE="Blooming daemon ${LATEST} is installed."
write_status success
log "$MESSAGE"

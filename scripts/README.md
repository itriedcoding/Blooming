# Blooming scripts

Operational scripts for **Ubuntu 24.04 LTS** (primary target), Ubuntu 22.04 and Debian 12.
Run them as root. Every script is idempotent unless it says otherwise, and every
file it writes containing a credential is created with mode `0600`.

| Script | Purpose |
| --- | --- |
| `install-panel.sh` | Panel host: PostgreSQL, Redis, service user, binary, systemd, optional Nginx |
| `install-daemon.sh` | Node host: Docker, TLS config, data directories, binary, systemd |
| `upgrade.sh` | Replace panel/daemon binaries from a release (or rebuild) with rollback |
| `panel-update.sh` | Root updater used by the panel update timer and sidebar controls |
| `daemon-update.sh` | Root updater used by the daemon update timer on node hosts |
| `backup.sh` | Dump PostgreSQL and archive `/etc/blooming` and node backup archives |
| `restore.sh` | Restore a backup directory (prompts before replacing the database) |
| `healthcheck.sh` | Verify panel, database, Redis, daemon TLS/API and disk headroom |

## Ubuntu 24.04 notes

- `install-panel.sh` provisions PostgreSQL 16 and Redis 7 from the distribution.
- Ubuntu ships Node.js 18. When a source build is needed, `install-panel.sh` and
  `upgrade.sh --panel --from-source` add the NodeSource 22 repository and install
  Node.js 22 automatically.
- `install-daemon.sh` installs Docker 24.0.7 from `docker.io`. The Compose plugin
  is a separate package (`docker-compose-v2`) and is only needed for the Docker
  panel deployment, not for the daemon.
- Until the first stable release is published, installers fall back to building
  from source. Budget 2 GB RAM or swap for the panel build. Automatic updates
  also wait for a published stable release.

## Install

```bash
# panel
sudo bash install-panel.sh --domain panel.example.com

# node
sudo bash install-daemon.sh \
  --panel-url https://panel.example.com \
  --node-id 8f2a3c1e-6a4d-4a1c-9f1e-2c7b5a9d0e11 \
  --token blm_1c9d...
```

Both installers accept `--from-source` when run from a checkout. Without it they
download `blooming-panel-x86_64-unknown-linux-gnu.tar.gz` or
`blooming-daemon-x86_64-unknown-linux-gnu.tar.gz` from the latest GitHub release
and fall back to building from source if no asset is available.

The panel installer stores its configuration in `/etc/blooming/panel.env` and
prints the bootstrap administrator password once. The daemon installer writes
`/etc/blooming/config.toml` and prints the TLS fingerprint that must be pinned in
the node record.

## Upgrade

```bash
sudo bash upgrade.sh --panel
sudo bash upgrade.sh --daemon --version 1.2.0
```

The script keeps a timestamped copy of the previous binary and restores it if
the service does not become healthy. Panel migrations run automatically on boot.

## Automatic updates

`install-panel.sh` and `upgrade.sh --panel` install `panel-update.sh`, the
six-hour `blooming-panel-update.timer`, and the request-driven
`blooming-panel-update.path`. The updater verifies the release checksum, swaps
the binary and frontend, restarts the panel, and rolls back when the health
check fails. Status is written to `/var/lib/blooming/update-status.json` and
shown in the panel sidebar.

`install-daemon.sh` and `upgrade.sh --daemon` install `daemon-update.sh` and
the six-hour `blooming-daemon-update.timer` on node hosts. It updates only the
daemon binary, checks the local TLS `/health` endpoint, and restores
`/var/lib/blooming/daemon-update-backup/blooming-daemon` if the restart fails.

```bash
# panel host
sudo /usr/local/lib/blooming/panel-update --check
sudo /usr/local/lib/blooming/panel-update
journalctl -u blooming-panel-update -f

# node host
sudo /usr/local/lib/blooming/daemon-update --check
sudo /usr/local/lib/blooming/daemon-update
journalctl -u blooming-daemon-update -f
```

## Release assets

Installers prefer the archives from the latest GitHub release and only build
from source when no asset is available. Publish both archives from **Actions →
Release → Run workflow** with a semver version, or push a `v*` tag. The workflow
builds `blooming-panel-x86_64-unknown-linux-gnu.tar.gz` (with the panel updater
and units), `blooming-daemon-x86_64-unknown-linux-gnu.tar.gz` (with the daemon
updater and units), the docs archive and `SHA256SUMS.txt`. Pre-releases are not used by `/releases/latest/download`;
point `BLOOMING_RELEASE_BASE` at the versioned release to test one.

## Backup

```bash
sudo bash backup.sh --dest /mnt/backups --retention-days 14
```

Creates `/mnt/backups/blooming-<timestamp>/` with:

- `database.dump` — PostgreSQL custom-format dump
- `config.tar.gz` — `/etc/blooming`
- `node-backups.tar.gz` — `/var/lib/blooming/backups`, when present
- `MANIFEST`, `SHA256SUMS`

This does **not** archive server volumes. Back those up from each server's
Backup page or with infrastructure snapshots. Restore only with
`restore.sh <directory>`; the script verifies checksums, requires typed
confirmation and refuses to continue without a database URL.

Suggested cron entry (03:30 daily):

```
# copy scripts/ to /opt/blooming/scripts first
30 3 * * * root bash /opt/blooming/scripts/backup.sh --dest /mnt/backups --retention-days 14 >> /var/log/blooming-backup.log 2>&1
```

## Health

```bash
bash healthcheck.sh
bash healthcheck.sh --panel-url https://panel.example.com --daemon-host node-01
```

Exit code `0` means every check passed. Warnings (Redis down, disk above 80%)
do not fail the check; a failed panel, database or daemon does.

## Notes

- The panel binary serves the SPA from `FRONTEND_DIR` (`/opt/blooming/frontend`).
- The daemon must run on the host: it needs the Docker socket and cgroups.
- `install-daemon.sh` never edits firewall rules. Open `8443/tcp` to the panel
  host and `2022/tcp` for SFTP administrators yourself.
- `restore.sh` replaces the database. It leaves `/var/lib/blooming/servers`
  intact so container data is not silently destroyed.

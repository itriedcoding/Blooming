# Blooming

**A lightweight, self-hosted game server control panel — a from-scratch Pterodactyl alternative written in Rust.**

Blooming manages Docker game servers across one or many nodes. The panel owns users, permissions, eggs, allocations and the desired state of every server; a small Rust daemon turns that state into containers. There is no PHP stack, no queue worker, no cron process and no database on the node.

[![CI](https://github.com/itriedcoding/Blooming/actions/workflows/ci.yml/badge.svg)](https://github.com/itriedcoding/Blooming/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-white.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.82%2B-white.svg)](rust-toolchain.toml)
[![Node](https://img.shields.io/badge/node-20%2B-white.svg)](panel/frontend/package.json)
[![Docs](https://img.shields.io/badge/docs-GitHub%20Pages-white.svg)](https://itriedcoding.github.io/Blooming/)

**Documentation:** [itriedcoding.github.io/Blooming](https://itriedcoding.github.io/Blooming/)

![Blooming dashboard](docs/assets/screenshots/dashboard.png)

## Why another panel

| Concern | Blooming | Typical Pterodactyl install |
| --- | --- | --- |
| Panel runtime | One Rust binary + static frontend | PHP-FPM, Nginx, Laravel, queue worker, cron |
| Node daemon | One Rust binary, no local database | Go daemon with local state |
| Console & stats | One Docker stats stream per open console | Persistent per-server sockets and polling |
| Eggs | Import/export preserves the original JSON | Native format with import/export |
| Idle processes | panel + daemon | panel, PHP pool, queue worker, cron, daemon |
| Deployment | systemd, Docker Compose, or both | multi-service installer |

Blooming implements the same architecture independently. It is not affiliated with Pterodactyl or its authors.

## Features

**Servers**
- Full lifecycle: install, start, stop, restart, kill, reinstall, suspend and unsuspend.
- Live console over WebSocket with xterm.js, scrollback and command history.
- Per-server CPU, memory, disk, network and uptime telemetry from the Docker API.
- Resource limits (memory, swap, disk, CPU quota, IO weight, PID limit), extra allocations and SFTP access.
- Cross-node transfers with a verified volume archive and destination reconciliation.

**Files & data**
- File manager: browse, upload with progress, download, edit, rename, chmod, delete, compress and extract archives.
- Per-server SFTP endpoint authenticated against the panel; usernames are the server short UUID.
- Backups with SHA-256 checksums, download, delete and in-place restore.
- Cron schedules with ordered power, command and backup tasks, online-only guards and next-run tracking.

**Eggs**
- Import a single egg, an array, a Pterodactyl collection, a GitHub raw URL, or upload many files at once.
- Validation reports every problem at once; duplicate detection uses a stable content hash; `force` re-imports deliberately.
- Typed normalized fields plus the original document, so export round-trips unknown fields.
- Category and collection management, an in-browser egg editor and raw JSON preview.
- Real runtime support: startup placeholders, `config.files` parsers (`properties`, `yaml`, `json`, `xml`, file), install scripts, done markers and stop commands.

**Administration**
- Users, root administrators, per-server subusers and granular permissions.
- Nodes with encrypted daemon tokens, token rotation, TLS fingerprint pinning, maintenance mode and health status.
- Allocation management including bulk port ranges.
- Panel settings, maintenance mode, registration and default limits.
- Audit log for administrative mutations and CSV export; per-server activity feed for power, files, backups and console access.
- Bulk start, stop, restart and kill actions for selected servers, with per-server results.
- Automatic panel and node-daemon updates from checksummed stable releases, with a sidebar status card and on-demand panel controls for root administrators, plus rollback when either service fails its health check.

## Screenshots

| Admin overview | Nodes |
| --- | --- |
| ![Admin overview](docs/assets/screenshots/admin-overview.png) | ![Nodes](docs/assets/screenshots/nodes.png) |

| Egg library | Server startup |
| --- | --- |
| ![Egg library](docs/assets/screenshots/egg-library.png) | ![Server startup](docs/assets/screenshots/server-startup.png) |

| Admin servers | Account |
| --- | --- |
| ![Admin servers](docs/assets/screenshots/admin-servers.png) | ![Account](docs/assets/screenshots/account.png) |

> These screenshots come from the bundled demo dataset (`seed-demo`). The demo node has no daemon attached in this environment, so nodes read **offline** and live telemetry is zero. Console, SFTP and container actions require a real Linux node running Docker.

## Architecture

```mermaid
flowchart LR
  B[Browser<br/>React + xterm.js] -- HTTPS + WebSocket --> P[blooming-panel<br/>Axum + SQLx]
  P -- REST + pinned TLS --> D[blooming-daemon<br/>Docker Engine API]
  P --- PG[(PostgreSQL)]
  P -. optional .- R[(Redis)]
  D -- containers, cgroups v2, SFTP --> C[Game servers]
```

- The **panel** is the source of truth. It never talks to Docker.
- The **daemon** keeps no database. It receives desired state, reconciles containers, streams console output and reports status back.
- Background jobs use PostgreSQL `SELECT … FOR UPDATE SKIP LOCKED`, so multiple panel instances can share the queue. Redis is optional; the panel falls back to in-process caching and rate limiting.
- Restart either side and the platform reconciles itself.

More detail: [architecture](docs/architecture.md) · [docs site](docs/index.html).

## Quick start

Blooming targets **Ubuntu 24.04 LTS** (PostgreSQL 16, Redis 7, Docker 24.0.7, Nginx 1.24) and **Debian 12**; CI runs on Ubuntu 24.04. Ubuntu 22.04 is also supported by the installers.

### Panel with Docker Compose

On Ubuntu 24.04, install Docker and the Compose plugin first (the distribution ships them as separate packages):

```bash
sudo apt-get update
sudo apt-get install -y docker.io docker-compose-v2 git curl openssl
sudo systemctl enable --now docker
docker compose version
```

```bash
git clone https://github.com/itriedcoding/Blooming.git blooming
cd blooming

export POSTGRES_PASSWORD="$(openssl rand -hex 24)"
export APP_KEY="$(openssl rand -base64 32)"
export BOOTSTRAP_ADMIN_PASSWORD="$(openssl rand -base64 18)"
export APP_URL="https://panel.example.com"

docker compose -f deploy/docker-compose.yml up -d --build
docker compose -f deploy/docker-compose.yml logs -f panel
```

The stack runs PostgreSQL 16, Redis 7 and the panel, and refuses to start without the three required secrets. The daemon is intentionally **not** containerised: it needs the host Docker socket.

### Node daemon

Create a node in **Admin → Nodes**, then run the installer on the node host (Ubuntu 24.04 LTS / Debian 12):

```bash
curl -fsSL https://raw.githubusercontent.com/itriedcoding/Blooming/main/scripts/install-daemon.sh \
  -o install-daemon.sh
sudo bash install-daemon.sh \
  --panel-url https://panel.example.com \
  --node-id <node-uuid> \
  --token blm_...
```

The installer creates `/etc/blooming/config.toml` (mode `0600`), a self-signed TLS certificate, the SFTP endpoint on `:2022` and a systemd unit. Paste the printed SHA-256 fingerprint into the node record so the panel pins it. It installs Docker from the distribution when Docker is missing (24.0.7 on Ubuntu 24.04).

### Panel on a host

Ubuntu 24.04 provisions PostgreSQL 16 and Redis 7 through the installer, which also configures Nginx 1.24 when `--domain` is set. Hosts that only ship Node.js 18 get Node.js 22 from NodeSource automatically for the source build.

```bash
curl -fsSL https://raw.githubusercontent.com/itriedcoding/Blooming/main/scripts/install-panel.sh \
  -o install-panel.sh
sudo bash install-panel.sh --domain panel.example.com
```

The installer provisions PostgreSQL and Redis, writes `/etc/blooming/panel.env`, installs the binary and compiled frontend, enables `blooming-panel.service` and applies migrations on first start. Re-run it after issuing a TLS certificate with Certbot.

### From source

Requirements: Rust 1.82+, Node.js 20+ (22 recommended; Ubuntu 24.04 ships 18), PostgreSQL 14+.

On Ubuntu 24.04 LTS:

```bash
sudo apt-get update
sudo apt-get install -y build-essential pkg-config libssl-dev git curl ca-certificates postgresql redis-server
curl -fsSL https://deb.nodesource.com/setup_22.x | sudo -E bash -
sudo apt-get install -y nodejs
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
source "$HOME/.cargo/env"
node --version   # v22.x
cargo --version
```

```bash
git clone https://github.com/itriedcoding/Blooming.git blooming
cd blooming
npm --prefix panel/frontend ci
npm --prefix panel/frontend run build
cargo build --release -p blooming-panel -p blooming-daemon

cp .env.example .env
# edit .env: APP_URL, DATABASE_URL, APP_KEY, bootstrap admin
cargo run -p blooming-panel
```

The panel applies migrations at startup and serves the built frontend from `FRONTEND_DIR` on the same port as the API and WebSocket.

### Demo dataset

For UI work or a quick look without a node:

```bash
cargo run -p blooming-panel -- seed-demo
```

It loads the nine real eggs under `tests/fixtures/eggs/`, creates a local node with allocations and three demo servers, and prints the administrator credentials (`admin` / `BloomingDemo123!` unless `DEMO_ADMIN_PASSWORD` is set). Demo data is development-only.

## Releases

Publish the panel and daemon binaries from **Actions → Release → Run workflow**: enter a version such as `1.0.0` (a leading `v` is accepted) and optionally mark it as a pre-release. The workflow builds the x86_64 Linux binaries, compiled frontend, documentation archive and `SHA256SUMS.txt`, then creates the GitHub release. Pushing a `v*` tag runs the same workflow.

The installers read `/releases/latest/download`; pre-releases are not returned by that URL, so test them with `BLOOMING_RELEASE_BASE=https://github.com/itriedcoding/Blooming/releases/download/vX.Y.Z`.

## Automatic updates

Each host gets the updater for the service it runs:

- **Panel hosts:** `blooming-panel-update.timer` and `blooming-panel-update.path`. The updater checks every six hours or when a root administrator uses **Check** / **Install** in the sidebar. It verifies `SHA256SUMS.txt`, swaps the binary and compiled frontend, restarts `blooming-panel`, and waits for `/api/health`. The previous build stays in `/var/lib/blooming/update-backup` and is restored if the new panel is unhealthy.
- **Node hosts (the Wings-equivalent daemon):** `blooming-daemon-update.timer`. It performs the same stable-release and checksum checks, swaps `blooming-daemon`, restarts the unit, waits for the local TLS `/health` endpoint, and restores the previous binary from `/var/lib/blooming/daemon-update-backup` on failure. Docker containers keep running while the daemon restarts.

Both updaters fail closed when the checksum is missing or wrong, and neither follows a pre-release from `/releases/latest`.

```bash
# panel host: read-only check, then install immediately
sudo /usr/local/lib/blooming/panel-update --check
sudo /usr/local/lib/blooming/panel-update
cat /var/lib/blooming/update-status.json
journalctl -u blooming-panel-update -n 50 --no-pager

# node host: read-only check, then install immediately
sudo /usr/local/lib/blooming/daemon-update --check
sudo /usr/local/lib/blooming/daemon-update
cat /var/lib/blooming/daemon-update-status.json
journalctl -u blooming-daemon-update -n 50 --no-pager
```

To opt out, disable the units for that host: `blooming-panel-update.timer` and `blooming-panel-update.path` on the panel, or `blooming-daemon-update.timer` on a node. Re-run the matching installer or `upgrade.sh` to restore them.

## Configuration

### Panel environment

| Variable | Required | Default | Purpose |
| --- | --- | --- | --- |
| `APP_URL` | yes | — | Public panel origin. Drives cookie security and same-origin checks. |
| `DATABASE_URL` | yes | — | PostgreSQL connection string. |
| `APP_KEY` | yes | — | 32-byte base64 or 64-char hex key encrypting node tokens at rest. |
| `BIND_ADDR` | no | `0.0.0.0:3000` | HTTP listen address. |
| `REDIS_URL` | no | — | Shared cache and rate limits; in-process fallback when absent. |
| `FRONTEND_DIR` | no | — | Directory containing the compiled SPA. |
| `BOOTSTRAP_ADMIN_EMAIL` | no | — | Creates the first administrator when the user table is empty. |
| `BOOTSTRAP_ADMIN_USERNAME` | no | `admin` | Bootstrap username. |
| `BOOTSTRAP_ADMIN_PASSWORD` | no | — | Bootstrap password; change it after signing in. |
| `SESSION_LIFETIME_HOURS` | no | `720` | Session lifetime. |
| `TRUST_PROXY` | no | `false` | Trust `X-Forwarded-For` from a reverse proxy. |

Generate a key with `openssl rand -base64 32`. Never commit `.env` or reuse the example values.

### Daemon configuration (`/etc/blooming/config.toml`)

| Key | Default | Purpose |
| --- | --- | --- |
| `uuid` | — | Node UUID created by the panel. |
| `token` | — | One-time `blm_...` node token. |
| `panel_url` | — | Panel base URL for callbacks and SFTP authentication. |
| `bind` | `0.0.0.0:8443` | HTTPS API/WebSocket listener. |
| `data_dir` | `/var/lib/blooming` | Server volumes and install logs. |
| `docker_socket` | `/var/run/docker.sock` | Local Docker Engine socket. |
| `tls_cert` / `tls_key` | `/etc/blooming/tls/*.pem` | Generated on first boot when absent. |
| `sftp_enabled` | `true` | Enable the SFTP endpoint. |
| `sftp_bind` | `0.0.0.0:2022` | SFTP listen address. |
| `backup_dir` | `data_dir/backups` | Backup archives. |
| `stop_timeout` | `30` | Graceful stop window in seconds. |
| `verify_panel_tls` | `true` | Verify the panel certificate for callbacks. |
| `max_servers` | `4096` | Safety limit on accepted servers. |

## Egg compatibility

Blooming reads Pterodactyl eggs without conversion. The parser accepts both JSON objects and string-encoded `config.files` / `config.startup` / `config.logs` sections, scalar defaults, array or object docker images, variable extensions such as `field_type`, and unknown metadata.

Placeholders resolve in startup commands and `config.files`:

- `{{VAR}}` and `{{ VAR }}` from the server environment.
- `{{server.build.default.port}}`, `{{server.build.default.ip}}`.
- `{{server.build.memory}}`, `{{server.build.disk}}`, `{{server.build.cpu}}`.
- `{{server.build.env.VAR}}`.

Export overlays the editable typed fields on the preserved raw document, so fields Blooming does not understand survive a round trip. The repository ships nine real eggs from `parkervcp/eggs` as fixtures and exercises them in CI.

## Security model

- **Passwords:** Argon2id hashes, verified in constant time.
- **Sessions:** opaque server-side tokens in an `HttpOnly`, `SameSite=Strict`, `Secure` cookie when `APP_URL` is HTTPS. Sessions can be listed and revoked.
- **CSRF:** non-GET browser requests are rejected unless `Origin` matches `APP_URL` or the request's own trusted host. API keys use `identifier.secret` bearer credentials and never rely on cookies.
- **Node auth:** daemon tokens are hashed for lookup and encrypted with ChaCha20-Poly1305 for outbound calls; TLS fingerprints can be pinned per node.
- **Authorization:** every server route resolves ownership, subuser permissions or administrator status before touching data. Administrative mutations write audit records.
- **Containers:** each server gets its own volume, cgroup limits, no-new-privileges and a minimal capability set; the daemon refuses paths that escape the server directory and blocks zip-slip extraction.
- **Uploads & paths:** streamed uploads with body limits, denylist enforcement and canonicalised path checks.

Blooming has not undergone a third-party security audit. Treat the default installation as a starting point and review it for your threat model.

## Project layout

```text
blooming/
├── panel/backend/        Axum panel, SQLx migrations, jobs, egg engine
├── panel/frontend/       React + TypeScript SPA (Vite, Tailwind, Radix)
├── daemon/               Rust node daemon (Docker API, console, SFTP, backups)
├── deploy/               systemd units, Nginx/Caddy configs, Compose stack
├── scripts/              install, upgrade, backup, restore, healthcheck
├── docs/                 Static documentation site and screenshots
├── tests/fixtures/eggs/  Real Pterodactyl eggs used by compatibility tests
└── .github/workflows/    CI and release pipelines
```

## Development

```bash
# backend: format, lint, test
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# frontend
npm --prefix panel/frontend ci
npm --prefix panel/frontend run dev     # Vite on :3000, proxies /api to :3001
npm --prefix panel/frontend run build   # typecheck + production build
```

The Vite dev server expects the panel on `http://127.0.0.1:3001`; override with `BLOOMING_API_URL` and set `BIND_ADDR=127.0.0.1:3001`.

Current verification status:

- `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass (36 tests).
- Ten of those tests are egg-compatibility tests against the nine real fixtures.
- `npm run build` (TypeScript strict + Vite) passes; the production bundle is served by the panel.
- The panel was run against PostgreSQL with the demo dataset, and the screenshots in this README were captured from it.

## Operations

| Task | Command |
| --- | --- |
| Health check | `curl -fsS https://panel.example.com/api/health` |
| Panel logs | `journalctl -u blooming-panel -f` |
| Daemon logs | `journalctl -u blooming-daemon -f` |
| Upgrade | `sudo bash scripts/upgrade.sh --panel` / `--daemon` |
| Check panel updates | `sudo /usr/local/lib/blooming/panel-update --check` |
| Check daemon updates | `sudo /usr/local/lib/blooming/daemon-update --check` |
| Back up panel + config | `sudo bash scripts/backup.sh --dest /mnt/backups` |
| Restore | `sudo bash scripts/restore.sh <backup-dir>` |
| Rotate a node token | **Admin → Nodes → Configuration → Rotate token**, reinstall the daemon |

Migrations are additive and run automatically at panel startup; take a database backup before upgrading across releases.

## API

The panel exposes a versioned REST API under `/api` with a consistent envelope (`{ "data": … }`, collection metadata in `meta`) and structured errors (`{ "errors": [{ "code", "status", "detail" }] }`). Authenticate with the session cookie or a scoped API key:

```bash
curl -fsS https://panel.example.com/api/client/servers \
  -H "Authorization: Bearer <identifier>.<secret>"
```

The full route reference is in the [API documentation](docs/api.html). Server WebSockets proxy the daemon at `/api/client/servers/{uuid}/console/ws`.

## Documentation

The site is live at **https://itriedcoding.github.io/Blooming/**, deployed from the static files in [`docs/`](docs/) by [`pages.yml`](.github/workflows/pages.yml). Forks must enable **Settings → Pages → Source: GitHub Actions** once before their first deployment.

- [Introduction](https://itriedcoding.github.io/Blooming/)
- [Installation](https://itriedcoding.github.io/Blooming/installation.html)
- [Architecture](https://itriedcoding.github.io/Blooming/architecture.html)
- [Egg compatibility](https://itriedcoding.github.io/Blooming/eggs.html)
- [Daemon](https://itriedcoding.github.io/Blooming/daemon.html)
- [API reference](https://itriedcoding.github.io/Blooming/api.html)
- [Releases](https://itriedcoding.github.io/Blooming/releases.html)
- [FAQ](https://itriedcoding.github.io/Blooming/faq.html)
- Source architecture notes: [`docs/architecture.md`](docs/architecture.md)

## Limitations

- The daemon is Linux-only: it requires Docker and cgroups v2. Control-plane features work without a node, but console, SFTP, files, backups and container actions need one.
- The daemon targets a sub-50 MB idle footprint by design; this repository does not include a published benchmark.
- No email delivery, password reset by email, or two-factor authentication in this release.
- Frontend and daemon were built and type-checked here; the full container lifecycle must be exercised on a real Docker host before production use.

## License

MIT — see [LICENSE](LICENSE).

Blooming is an independent project. Pterodactyl is a trademark of its respective owners; egg files retain their original authors' licensing.

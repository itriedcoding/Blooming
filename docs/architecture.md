# Blooming Architecture

Blooming is a two-component game server control plane in the shape of Pterodactyl:
a central **panel** that owns users, nodes, eggs and desired state, and a
lightweight **daemon** on every node that turns that desired state into Docker
containers. All persistent state lives in PostgreSQL; the daemon keeps no
database, no SQLite, no embedded KV store. Restarting a daemon is safe: the
panel re-synchronises every server on startup and whenever a node reconnects.

```
                       HTTPS + WebSocket (bearer node token)
  ┌──────────────┐  ───────────────────────────────────────▶  ┌────────────────┐
  │   Browser    │                                            │  blooming-node  │
  │ React + Vite │◀── session cookie / API key + WS ──┐       │  (Rust, axum)  │
  └──────────────┘                                   │       └───────┬────────┘
                                                     │               │ Docker Engine API
                                          ┌──────────┴─────────┐     │
                                          │   blooming-panel    │     ▼
                                          │  Rust, axum, sqlx  │  ┌──────────────┐
                                          │  PostgreSQL, Redis │  │  Containers  │
                                          └────────────────────┘  │  cgroups v2  │
                                                                  │  namespaces  │
                                                                  └──────────────┘
```

## Design rules

- **Desired state, not imperative commands.** Node sync pushes the complete set
  of server definitions. The daemon reconciles: create directories, write
  `environment.conf`, recreate containers when limits or ports change, stop
  containers that disappeared.
- **Stateless daemon.** Every piece of metadata is behind the panel API. The
  daemon only holds per-server state that can be reconstructed (container id,
  install logs, cached disk usage).
- **No polling loops per server.** Console and statistics are WebSocket streams
  fed by one Docker attach/stats stream per running server. The panel caches
  aggregated node stats for 3 seconds in Redis.
- **Eggs are data, never code paths.** An egg is a validated JSON document with
  a declarative runtime contract. Adding support for a new game never touches
  the daemon's source.
- **Everything is auditable.** Administrative mutations write `audit_logs`;
  server lifecycle events write `server_activities`.

## Repository layout

| Path | Purpose |
| --- | --- |
| `panel/backend` | Rust/Axum control plane, REST + WebSocket API, job worker, scheduler |
| `panel/backend/migrations` | PostgreSQL schema (SQLx migrations, applied on boot) |
| `panel/frontend` | React/TypeScript/Vite admin and client UI |
| `daemon` | Rust node daemon: Docker lifecycle, files, backups, SFTP, installation |
| `docs` | Static documentation website (no build step) |
| `deploy` | systemd units, Nginx/Caddy reverse proxy configuration, Docker compose |
| `scripts` | Install, upgrade, backup and restore scripts |
| `tests/fixtures` | Real Pterodactyl egg JSON used by compatibility tests |

## Runtime ports

| Service | Default | Notes |
| --- | --- | --- |
| Panel HTTP | `3000` | Serve behind Nginx/Caddy on 443 |
| Daemon HTTPS | `8443` | TLS terminated by the daemon itself (self-signed, pinned) |
| Daemon SFTP | `2022` | SFTP-compatible file access to one server volume |
| PostgreSQL | `5432` | Panel only |
| Redis | `6379` | Panel only, optional at runtime |

## Data model

```
users ──< sessions, api_keys, servers (owner), server_subusers, notifications
nodes ──< allocations ──1 servers
egg_categories/egg_collections ──< eggs ──< servers
servers ──< server_variables, server_activities, backups, schedules ──< schedule_tasks, schedule_runs
servers ──< server_webhooks ──< server_webhook_deliveries
servers ──< server_metric_samples, server_alert_rules, server_alert_events
servers ──< server_command_history, server_command_snippets, server_startup_presets, server_policies
database_hosts ──< server_databases
tickets ──< ticket_replies; ticket_canned_responses
jobs, audit_logs, settings, resource_plans, announcements, user_two_factor
servers ──1 primary allocation (servers.allocation_id), allocations.server_id for secondaries
```

Notable invariants enforced by the schema:

- `allocations(node_id, ip, port)` is unique, and `servers.allocation_id` is
  unique, so a port can never be handed to two servers.
- Deleting a node with servers is rejected (`on delete restrict`); servers must
  be transferred or deleted first.
- Deleting an egg with servers is rejected; the egg must be detached by
  deleting/recreating those servers.
- An egg row keeps the complete original JSON in `raw` plus a `content_hash`.
  Duplicate detection compares hashes, and **export is generated from `raw`**,
  so unknown fields survive a round trip.

## Panel → daemon contract

Base URL: `{scheme}://{fqdn}:{port}/api`. Authentication on every request:

```
Authorization: Bearer <node daemon token>
```

Errors use the panel error envelope:

```json
{ "errors": [ { "code": "NotFound", "status": "404", "detail": "server not found" } ] }
```

### System

| Method | Path | Body | Response |
| --- | --- | --- | --- |
| GET | `/system` | – | `{ version, docker_version, hostname, os, kernel, cpu_cores, memory_bytes, disk_bytes, disk_free_bytes, servers, uptime_seconds, cgroups_v2 }` |
| GET | `/system/images` | – | `[{ reference, id, size, tags }]` |

### Server state

A `ServerConfig` is the complete desired state:

```json
{
  "uuid": "0a1b...",
  "uuid_short": "a1b2c3d4",
  "name": "Survival",
  "suspended": false,
  "image": "ghcr.io/parkervcp/yolks:java_21",
  "startup": "java -Xms128M -Xmx1024M -jar server.jar nogui",
  "environment": { "SERVER_JARFILE": "server.jar", "SERVER_MEMORY": "1024" },
  "limits": {
    "memory_mb": 1024, "swap_mb": 0, "disk_mb": 5120, "cpu_percent": 200,
    "io_weight": 500, "pids_limit": 256, "oom_disabled": false, "cpu_pinning": null
  },
  "allocations": [ { "ip": "0.0.0.0", "port": 25565 } ],
  "backup_limit": 3,
  "egg": {
    "name": "Paper",
    "startup": "java ... {{SERVER_JARFILE}}",
    "config": { "files": {}, "startup": { "done": "Done" }, "stop": "stop", "logs": {} },
    "scripts": { "installation": { "script": "...", "container": "image", "entrypoint": "bash" } },
    "file_denylist": [],
    "features": []
  }
}
```

`POST /servers/sync` accepts `{ "servers": [ServerConfig] }` and returns
`{ "added": [], "updated": [], "removed": [] }`. Reconciliation rules:

1. New UUID → create volume, write `.blooming/environment.conf`, create the
   container in `created` state (not started).
2. Existing UUID → update the volume metadata. If image, startup, environment,
   limits or allocations changed, remove and recreate the container; if it was
   running, start it again after recreation.
3. UUID missing from the payload → remove its container but keep its volume,
   unless `DELETE /servers/{uuid}?purge=true` was used.

| Method | Path | Body | Response |
| --- | --- | --- | --- |
| POST | `/servers/sync` | `{ servers }` | reconciliation summary |
| PUT | `/servers/{uuid}` | `ServerConfig` | `204` |
| DELETE | `/servers/{uuid}?purge=true` | – | `204` |
| GET | `/servers/{uuid}` | – | `{ state, container_id, created_at }` |
| GET | `/servers/stats` | – | map of uuid → `ServerStats` |
| POST | `/servers/{uuid}/power` | `{ "action": "start\|stop\|restart\|kill" }` | `202` |
| POST | `/servers/{uuid}/command` | `{ "command": "say hi" }` | `204` |
| POST | `/servers/{uuid}/install` | – | `202` (async) |
| GET | `/servers/{uuid}/install` | – | `{ status, log }` |

`ServerStats`:

```json
{ "state": "running", "cpu_percent": 12.4, "memory_bytes": 734003200,
  "memory_limit_bytes": 1073741824, "disk_bytes": 2130012,
  "network_rx_bytes": 881, "network_tx_bytes": 502,
  "uptime_seconds": 1823, "container_id": "..." }
```

`state` is one of `installing | offline | starting | running | stopping | stopped`.
`GET /servers/stats` uses one-shot Docker stats calls with a 1 s timeout per
container and never blocks on a single hung container.

Installation is a background task inside the daemon. Progress is reported to
the panel by the daemon:

`POST {panel_url}/api/remote/servers/{uuid}/install`
```json
{ "status": "installing|success|failed", "log": "tail of install output", "error": null }
```

### Console and stats sockets

`GET /servers/{uuid}/ws` upgrades to WebSocket (bearer header). Messages are
JSON text frames:

- server → client: `{ "event": "console", "data": "line" }`,
  `{ "event": "status", "data": "running" }`,
  `{ "event": "stats", "data": ServerStats }`
- client → server: `{ "event": "command", "data": "say hello" }`

The socket replays the last 100 console lines from an in-memory ring buffer on
connect. Panel proxies these frames to the browser unchanged.

### Files

All paths are absolute inside the server volume, `/` being its root.

| Method | Path | Body | Notes |
| --- | --- | --- | --- |
| GET | `/servers/{uuid}/files?path=/` | – | `[{ name, size, directory, mode, modified_at, mimetype }]` |
| GET | `/servers/{uuid}/files/contents?path=/server.properties` | – | text, max 8 MiB |
| POST | `/servers/{uuid}/files/write` | `{ path, content }` | create or overwrite |
| POST | `/servers/{uuid}/files/mkdir` | `{ path, name }` | |
| POST | `/servers/{uuid}/files/rename` | `{ from, to }` | |
| POST | `/servers/{uuid}/files/delete` | `{ files: ["/a", "/b"] }` | recursive |
| POST | `/servers/{uuid}/files/chmod` | `{ path, mode }` | octal string |
| POST | `/servers/{uuid}/files/compress` | `{ files, name }` | `.tar.gz` |
| POST | `/servers/{uuid}/files/decompress` | `{ path, destination }` | zip-slip safe |
| POST | `/servers/{uuid}/files/upload?path=/&name=x.jar` | raw bytes | streamed, no buffering |
| GET | `/servers/{uuid}/files/download?path=/world.zip` | – | streamed |

Every path is canonicalised and must remain under
`{data_dir}/servers/{uuid}`. The egg `file_denylist` is enforced on write,
rename, delete, upload and decompress.

### Backups

| Method | Path | Body |
| --- | --- | --- |
| GET | `/servers/{uuid}/backups` | – |
| POST | `/servers/{uuid}/backups` | `{ backup_uuid, name, ignored_files }` |
| GET | `/servers/{uuid}/backups/{backup}` | – |
| POST | `/servers/{uuid}/backups/{backup}/restore` | – |
| DELETE | `/servers/{uuid}/backups/{backup}` | – |
| GET | `/servers/{uuid}/backups/{backup}/download` | – |

Backup creation streams the volume through gzip+tar into
`{data_dir}/backups/{server_uuid}/{backup_uuid}.tar.gz`, hashing SHA-256 while
writing, then reports to the panel:

`POST {panel_url}/api/remote/servers/{uuid}/backup`
```json
{ "backup_uuid": "...", "status": "completed", "bytes": 1234, "checksum": "sha256:...", "error": null }
```

Restore stops the server, extracts into a staging directory, verifies each
entry stays inside the volume, swaps the directory atomically and restarts if
it was running.

### Transfer

- `GET /servers/{uuid}/transfer/export` → streamed `.tar.gz` of the volume.
- `POST /servers/{uuid}/transfer/import` → streamed archive body extracted into a
  fresh volume, rejecting path traversal.

The panel worker orchestrates: stop source, export → import, sync target node,
update the database, purge the source volume.

## Daemon configuration

`/etc/blooming/config.toml`:

```toml
uuid = "8f2a3c1e-..."
token = "blm_..."
panel_url = "https://panel.example.com"
bind = "0.0.0.0:8443"
data_dir = "/var/lib/blooming"
docker_socket = "/var/run/docker.sock"
tls_cert = "/etc/blooming/tls/cert.pem"
tls_key = "/etc/blooming/tls/key.pem"
sftp_enabled = true
sftp_bind = "0.0.0.0:2022"
backup_dir = "/var/lib/blooming/backups"
```

If `tls_cert`/`tls_key` are absent the daemon generates a self-signed
certificate on first boot and writes both files with `0600`. The panel records
the certificate fingerprint when a node is created; `verify_tls=true` rejects a
mismatched fingerprint before any request body is sent.

## Egg runtime

The panel parses an egg into typed fields plus `raw`. Runtime uses:

- `docker_images` — map label → image. The chosen image is stored per server.
- `scripts.installation` — `{ script, container, entrypoint }`. The install
  container runs with the server's environment, the volume mounted at
  `/mnt/server`, a 512 MiB `/tmp`, `no-new-privileges`, and a PID limit. It is
  **not** privileged.
- `startup` — rendered with `{{VARIABLE}}` substitution, then executed by the
  runtime container's `cmd`.
- `config.files` — declarative post-install edits evaluated at every boot:
  ```json
  { "server.properties": { "parser": "properties", "find": { "server-port": "{{SERVER_PORT}}" } } }
  ```
  Parsers: `file` (literal `find`/`replace`), `properties`, `yaml`, `json`,
  `xml`. Values support `{{VARIABLE}}` and `{{SERVER_PORT}}`.
- `config.startup.done` — substring surfacing as "running" once seen on stdout.
- `config.stop` — command sent on graceful stop, followed by SIGTERM after the
  configured timeout, then SIGKILL.
- `file_denylist` — paths that can never be written or deleted through the API
  or SFTP.

Environment variables presented to the container:

`SERVER_MEMORY`, `SERVER_PORT`, `SERVER_IP`, `SERVER_UUID`, plus every egg
variable. The panel materialises egg variables into `server_variables`, so the
daemon receives a flat `environment` map.

## Security model

- Browser authentication: Argon2id password hashes, opaque session tokens
  (SHA-256 at rest, `HttpOnly`, `SameSite=Strict`, `Secure` when `APP_URL` is
  HTTPS), revocable per device.
- API authentication: `Authorization: Bearer <identifier>.<secret>`; only the
  SHA-256 of the secret is stored. Keys are scoped to a user and inherits their
  server permissions.
- RBAC: `root_admin` (everything, including admins and settings), `is_admin`
  (nodes, eggs, all servers, users read), otherwise owner/subuser permission
  checks on each server route.
- CSRF: state-changing requests require `Content-Type: application/json` and,
  when `Origin` is present, a same-origin match. Session cookies are
  `SameSite=Strict`. WebSocket upgrades validate `Origin` too.
- Rate limiting: login (8/min/IP) and SFTP authentication (20/min per node and
  username) through Redis counters with an in-process fallback.
- Node transport: TLS with certificate fingerprint pinning. Docker socket is
  only ever opened by the daemon process on localhost; it is never exposed over
  the network, and the panel never talks to Docker.
- Containers: no `--privileged`, `no-new-privileges`, dropped capabilities,
  PID limit, memory+swap limit, CPU quota, bind mount limited to the server
  volume. Install containers are network-isolated per task and removed on exit.
- Eggs are untrusted input: strict JSON schema validation, no shell execution
  on the panel, scripts only run inside a container, and every referenced
  path is confined to the volume.
- Audit trail for admin actions; server activity log for lifecycle events.

## Performance budget

| Component | Idle target | Mechanism |
| --- | --- | --- |
| `blooming-panel` | < 60 MB RSS | single process, pooled DB, no ORM, 16 MiB body cap |
| `blooming-daemon` | < 50 MB RSS | no per-server tasks while idle, one stats task per server only while a console/stats socket is open |
| Frontend bundle | < 450 KB gzip initial | route-level code splitting, no UI framework runtime |

Console and stats sockets are ref-counted: the first subscriber opens the
Docker stream, the last one closes it. The dashboard fetches one aggregated
stats call per node, cached for 3 seconds, instead of one call per server.

## Failure behaviour

- Panel unreachable: the daemon keeps containers running and retries callbacks
  with exponential backoff (5 s → 5 min). No data is lost.
- Daemon unreachable: panel marks the node `offline` on health checks, keeps
  the desired state in PostgreSQL, and re-syncs on recovery.
- Install failure: the server stays `installing` with `install_status=failed`
  and the full install log attached; the administrator can reinstall.
- Job worker crash: jobs are claimed with `SELECT … FOR UPDATE SKIP LOCKED` and
  `locked_at`; a reaper returns stuck jobs to `pending` after 15 minutes.

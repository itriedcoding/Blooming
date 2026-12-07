-- Ferrite Panel initial schema.
-- Targets PostgreSQL 14+. All timestamps are UTC.

-- ---------------------------------------------------------------------------
-- Identity
-- ---------------------------------------------------------------------------

create table users (
    id              uuid primary key default gen_random_uuid(),
    uuid            uuid not null unique default gen_random_uuid(),
    username        text not null unique,
    email           text not null unique,
    name_first      text not null default '',
    name_last       text not null default '',
    password_hash   text not null,
    is_admin        boolean not null default false,
    root_admin      boolean not null default false,
    suspended       boolean not null default false,
    server_limit    integer not null default 5,
    memory_limit_mb integer,
    disk_limit_mb   integer,
    cpu_limit       integer,
    created_at      timestamptz not null default now(),
    updated_at      timestamptz not null default now(),
    constraint users_username_check check (username ~ '^[a-zA-Z0-9_.-]{3,32}$')
);

create table sessions (
    id          uuid primary key default gen_random_uuid(),
    user_id     uuid not null references users(id) on delete cascade,
    token_hash  text not null unique,
    ip          text not null default '',
    user_agent  text not null default '',
    created_at  timestamptz not null default now(),
    expires_at  timestamptz not null
);
create index sessions_user_idx on sessions(user_id);
create index sessions_expiry_idx on sessions(expires_at);

create table api_keys (
    id           uuid primary key default gen_random_uuid(),
    user_id      uuid not null references users(id) on delete cascade,
    name         text not null,
    key_type     text not null default 'account' check (key_type in ('account', 'application')),
    identifier   text not null unique,
    token_hash   text not null,
    permissions  jsonb not null default '[]'::jsonb,
    last_used_at timestamptz,
    expires_at   timestamptz,
    created_at   timestamptz not null default now()
);
create index api_keys_user_idx on api_keys(user_id);

-- ---------------------------------------------------------------------------
-- Nodes and allocations
-- ---------------------------------------------------------------------------

create table nodes (
    id                uuid primary key default gen_random_uuid(),
    name              text not null unique,
    description       text not null default '',
    location          text not null default '',
    fqdn              text not null,
    scheme            text not null default 'https' check (scheme in ('https', 'http')),
    port              integer not null default 8443,
    daemon_token_enc  text not null,
    daemon_token_hash text not null,
    fingerprint       text,
    verify_tls        boolean not null default true,
    memory_mb         bigint not null default 0,
    disk_mb           bigint not null default 0,
    cpu_cores         integer not null default 0,
    maintenance       boolean not null default false,
    daemon_version    text,
    last_seen_at      timestamptz,
    created_at        timestamptz not null default now(),
    updated_at        timestamptz not null default now()
);

create table allocations (
    id         uuid primary key default gen_random_uuid(),
    node_id    uuid not null references nodes(id) on delete cascade,
    ip         text not null default '0.0.0.0',
    port       integer not null check (port between 1 and 65535),
    alias      text,
    server_id  uuid,
    created_at timestamptz not null default now(),
    unique (node_id, ip, port)
);
create index allocations_server_idx on allocations(server_id);

-- ---------------------------------------------------------------------------
-- Eggs
-- ---------------------------------------------------------------------------

create table egg_categories (
    id          uuid primary key default gen_random_uuid(),
    name        text not null unique,
    description text not null default '',
    created_at  timestamptz not null default now()
);

create table egg_collections (
    id          uuid primary key default gen_random_uuid(),
    name        text not null unique,
    description text not null default '',
    source_url  text,
    created_at  timestamptz not null default now()
);

create table eggs (
    id            uuid primary key default gen_random_uuid(),
    uuid          uuid not null unique default gen_random_uuid(),
    name          text not null,
    description     text not null default '',
    author        text not null default '',
    category_id   uuid references egg_categories(id) on delete set null,
    collection_id uuid references egg_collections(id) on delete set null,
    features      jsonb not null default '[]'::jsonb,
    docker_images jsonb not null default '{}'::jsonb,
    file_denylist jsonb not null default '[]'::jsonb,
    startup       text not null,
    config        jsonb not null default '{}'::jsonb,
    scripts       jsonb not null default '{}'::jsonb,
    variables     jsonb not null default '[]'::jsonb,
    meta          jsonb not null default '{}'::jsonb,
    raw           jsonb not null,
    content_hash  text not null,
    source        text not null default 'upload',
    source_url    text,
    created_at    timestamptz not null default now(),
    updated_at    timestamptz not null default now()
);
create index eggs_name_idx on eggs (lower(name));
create index eggs_hash_idx on eggs(content_hash);
create index eggs_category_idx on eggs(category_id);

-- ---------------------------------------------------------------------------
-- Servers
-- ---------------------------------------------------------------------------

create table servers (
    id              uuid primary key default gen_random_uuid(),
    uuid            uuid not null unique default gen_random_uuid(),
    uuid_short      char(8) not null unique,
    name            text not null,
    description     text not null default '',
    owner_id        uuid not null references users(id) on delete cascade,
    node_id         uuid not null references nodes(id) on delete restrict,
    egg_id          uuid not null references eggs(id) on delete restrict,
    allocation_id   uuid not null unique references allocations(id) on delete restrict,
    memory_mb       integer not null default 512,
    swap_mb         integer not null default 0,
    disk_mb         integer not null default 2048,
    io_weight       integer not null default 500,
    cpu_percent     integer not null default 100,
    cpu_pinning     text,
    pids_limit      integer not null default 256,
    oom_disabled    boolean not null default false,
    image           text not null,
    startup         text not null,
    environment     jsonb not null default '{}'::jsonb,
    status          text not null default 'installing'
                    check (status in ('installing', 'offline', 'starting', 'running', 'stopping', 'suspended')),
    suspended       boolean not null default false,
    install_status  text not null default 'pending'
                    check (install_status in ('pending', 'installing', 'success', 'failed')),
    install_log     text not null default '',
    container_id    text,
    backup_limit    integer not null default 3,
    transfer_status text,
    last_started_at timestamptz,
    created_at      timestamptz not null default now(),
    updated_at      timestamptz not null default now()
);
create index servers_owner_idx on servers(owner_id);
create index servers_node_idx on servers(node_id);
create index servers_egg_idx on servers(egg_id);

alter table allocations
    add constraint allocations_server_fk foreign key (server_id) references servers(id) on delete set null;

create table server_variables (
    id             uuid primary key default gen_random_uuid(),
    server_id      uuid not null references servers(id) on delete cascade,
    env_variable   text not null,
    name           text not null default '',
    description    text not null default '',
    value          text not null default '',
    default_value  text not null default '',
    user_viewable  boolean not null default true,
    user_editable  boolean not null default true,
    rules          text not null default '',
    sort           integer not null default 0,
    unique (server_id, env_variable)
);

create table server_subusers (
    id          uuid primary key default gen_random_uuid(),
    server_id   uuid not null references servers(id) on delete cascade,
    user_id     uuid not null references users(id) on delete cascade,
    permissions text[] not null default '{}',
    created_at  timestamptz not null default now(),
    unique (server_id, user_id)
);

create table server_activities (
    id         bigserial primary key,
    server_id  uuid not null references servers(id) on delete cascade,
    user_id    uuid references users(id) on delete set null,
    event      text not null,
    metadata   jsonb not null default '{}'::jsonb,
    ip         text not null default '',
    created_at timestamptz not null default now()
);
create index activities_server_idx on server_activities(server_id, created_at desc);

-- ---------------------------------------------------------------------------
-- Backups, schedules, jobs, audit, settings
-- ---------------------------------------------------------------------------

create table backups (
    id           uuid primary key default gen_random_uuid(),
    uuid         uuid not null unique default gen_random_uuid(),
    server_id    uuid not null references servers(id) on delete cascade,
    name         text not null,
    bytes        bigint not null default 0,
    checksum     text not null default '',
    status       text not null default 'pending'
                 check (status in ('pending', 'running', 'completed', 'failed', 'restoring', 'deleted')),
    error        text not null default '',
    created_at   timestamptz not null default now(),
    completed_at timestamptz
);
create index backups_server_idx on backups(server_id, created_at desc);

create table schedules (
    id          uuid primary key default gen_random_uuid(),
    server_id   uuid not null references servers(id) on delete cascade,
    name        text not null,
    cron_minute text not null default '0',
    cron_hour   text not null default '0',
    cron_day    text not null default '*',
    cron_month  text not null default '*',
    cron_weekday text not null default '*',
    active      boolean not null default true,
    only_online boolean not null default false,
    next_run_at timestamptz,
    last_run_at timestamptz,
    created_at  timestamptz not null default now(),
    updated_at  timestamptz not null default now()
);
create index schedules_next_idx on schedules(active, next_run_at);

create table schedule_tasks (
    id          uuid primary key default gen_random_uuid(),
    schedule_id uuid not null references schedules(id) on delete cascade,
    action      text not null check (action in ('start', 'stop', 'restart', 'kill', 'command', 'backup')),
    payload     text not null default '',
    time_offset integer not null default 0,
    sequence    integer not null default 0
);
create index schedule_tasks_schedule_idx on schedule_tasks(schedule_id, sequence);

create table jobs (
    id           bigserial primary key,
    queue        text not null default 'default',
    kind         text not null,
    payload      jsonb not null default '{}'::jsonb,
    status       text not null default 'pending'
                 check (status in ('pending', 'running', 'completed', 'failed')),
    attempts     integer not null default 0,
    available_at timestamptz not null default now(),
    locked_at    timestamptz,
    error        text,
    created_at   timestamptz not null default now(),
    updated_at   timestamptz not null default now()
);
create index jobs_pending_idx on jobs(status, available_at);

create table audit_logs (
    id          bigserial primary key,
    actor_id    uuid references users(id) on delete set null,
    actor_name  text not null default '',
    event       text not null,
    target_type text not null default '',
    target_id   text not null default '',
    metadata    jsonb not null default '{}'::jsonb,
    ip          text not null default '',
    created_at  timestamptz not null default now()
);
create index audit_created_idx on audit_logs(created_at desc);

create table settings (
    key        text primary key,
    value      jsonb not null,
    updated_at timestamptz not null default now()
);

insert into settings (key, value) values
    ('panel_name', '"Ferrite"'),
    ('maintenance_mode', 'false'),
    ('maintenance_message', '"The panel is undergoing scheduled maintenance."'),
    ('allow_registration', 'false'),
    ('default_server_limit', '5'),
    ('sftp_port', '2022')
on conflict (key) do nothing;

insert into egg_categories (name, description) values
    ('Minecraft', 'Minecraft servers and proxies'),
    ('Bots', 'Discord and chat bots'),
    ('Applications', 'Node.js, Python and generic workloads'),
    ('Databases', 'Database servers'),
    ('Voice', 'Voice and communication servers'),
    ('Other', 'Everything else')
on conflict (name) do nothing;

-- Feature pack for 1.0.3: databases, monitoring, automation, support,
-- system administration and account security.

-- ---------------------------------------------------------------------------
-- Managed databases
-- ---------------------------------------------------------------------------

create table database_hosts (
    id            uuid primary key default gen_random_uuid(),
    name          text not null unique,
    host          text not null,
    port          integer not null default 3306 check (port between 1 and 65535),
    username      text not null default '',
    password_enc  text not null default '',
    max_databases integer not null default 100 check (max_databases >= 0),
    node_id       uuid references nodes(id) on delete set null,
    maintenance   boolean not null default false,
    created_at    timestamptz not null default now(),
    updated_at    timestamptz not null default now()
);

create table server_databases (
    id           uuid primary key default gen_random_uuid(),
    uuid         uuid not null unique default gen_random_uuid(),
    server_id    uuid not null references servers(id) on delete cascade,
    host_id      uuid not null references database_hosts(id) on delete restrict,
    name         text not null,
    username     text not null,
    password_enc text not null,
    remote       text not null default '%',
    created_at   timestamptz not null default now(),
    unique (host_id, name),
    unique (host_id, username)
);
create index server_databases_server_idx on server_databases(server_id);

-- ---------------------------------------------------------------------------
-- Monitoring: samples, alert rules and alert events
-- ---------------------------------------------------------------------------

create table server_metric_samples (
    id           bigserial primary key,
    server_id    uuid not null references servers(id) on delete cascade,
    cpu_percent  double precision not null default 0,
    memory_bytes bigint not null default 0,
    disk_bytes   bigint not null default 0,
    recorded_at  timestamptz not null default now()
);
create index metric_samples_server_idx on server_metric_samples(server_id, recorded_at desc);

create table server_alert_rules (
    id                uuid primary key default gen_random_uuid(),
    server_id         uuid not null references servers(id) on delete cascade,
    metric            text not null check (metric in ('cpu', 'memory', 'disk')),
    threshold         integer not null check (threshold between 1 and 100),
    enabled           boolean not null default true,
    last_triggered_at timestamptz,
    created_at        timestamptz not null default now(),
    updated_at        timestamptz not null default now(),
    unique (server_id, metric)
);

create table server_alert_events (
    id              bigserial primary key,
    server_id       uuid not null references servers(id) on delete cascade,
    rule_id         uuid references server_alert_rules(id) on delete set null,
    metric          text not null,
    value           double precision not null,
    threshold       integer not null,
    message         text not null,
    acknowledged_at timestamptz,
    acknowledged_by uuid references users(id) on delete set null,
    created_at      timestamptz not null default now()
);
create index alert_events_server_idx on server_alert_events(server_id, created_at desc);

-- ---------------------------------------------------------------------------
-- Automation: command history, snippets, startup presets, webhooks, policies
-- ---------------------------------------------------------------------------

create table server_command_history (
    id         bigserial primary key,
    server_id  uuid not null references servers(id) on delete cascade,
    user_id    uuid references users(id) on delete set null,
    command    text not null,
    created_at timestamptz not null default now()
);
create index command_history_server_idx on server_command_history(server_id, created_at desc);

create table server_command_snippets (
    id         uuid primary key default gen_random_uuid(),
    server_id  uuid not null references servers(id) on delete cascade,
    name       text not null,
    command    text not null,
    created_by uuid references users(id) on delete set null,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    unique (server_id, name)
);

create table server_startup_presets (
    id          uuid primary key default gen_random_uuid(),
    server_id   uuid not null references servers(id) on delete cascade,
    name        text not null,
    environment jsonb not null default '{}'::jsonb,
    image       text not null default '',
    created_by  uuid references users(id) on delete set null,
    created_at  timestamptz not null default now(),
    updated_at  timestamptz not null default now(),
    unique (server_id, name)
);

create table server_webhooks (
    id                uuid primary key default gen_random_uuid(),
    server_id         uuid not null references servers(id) on delete cascade,
    url               text not null,
    secret            text not null default '',
    events            text[] not null default '{power}',
    enabled           boolean not null default true,
    last_status       integer,
    last_error        text not null default '',
    last_delivered_at timestamptz,
    created_at        timestamptz not null default now(),
    updated_at        timestamptz not null default now()
);
create index server_webhooks_server_idx on server_webhooks(server_id);

create table server_policies (
    server_id          uuid primary key references servers(id) on delete cascade,
    backup_keep_count  integer not null default 5 check (backup_keep_count >= 0),
    backup_keep_days   integer not null default 0 check (backup_keep_days >= 0),
    updated_at         timestamptz not null default now()
);

-- ---------------------------------------------------------------------------
-- Support tickets
-- ---------------------------------------------------------------------------

create table tickets (
    id            uuid primary key default gen_random_uuid(),
    uuid          uuid not null unique default gen_random_uuid(),
    user_id       uuid not null references users(id) on delete cascade,
    server_id     uuid references servers(id) on delete set null,
    subject       text not null,
    category      text not null default 'general'
                  check (category in ('general', 'technical', 'billing', 'abuse')),
    priority      text not null default 'normal'
                  check (priority in ('low', 'normal', 'high', 'urgent')),
    status        text not null default 'open'
                  check (status in ('open', 'pending', 'resolved', 'closed')),
    assigned_to   uuid references users(id) on delete set null,
    created_at    timestamptz not null default now(),
    updated_at    timestamptz not null default now(),
    last_reply_at timestamptz
);
create index tickets_user_idx on tickets(user_id, created_at desc);
create index tickets_status_idx on tickets(status, updated_at desc);

create table ticket_replies (
    id          bigserial primary key,
    ticket_id   uuid not null references tickets(id) on delete cascade,
    user_id     uuid references users(id) on delete set null,
    author_name text not null default '',
    is_staff    boolean not null default false,
    body        text not null,
    created_at  timestamptz not null default now()
);
create index ticket_replies_ticket_idx on ticket_replies(ticket_id, created_at);

-- ---------------------------------------------------------------------------
-- Announcements and notifications
-- ---------------------------------------------------------------------------

create table announcements (
    id         uuid primary key default gen_random_uuid(),
    title      text not null,
    body       text not null,
    level      text not null default 'info' check (level in ('info', 'warning', 'critical')),
    active     boolean not null default true,
    starts_at  timestamptz not null default now(),
    ends_at    timestamptz,
    created_by uuid references users(id) on delete set null,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);
create index announcements_active_idx on announcements(active, starts_at desc);

create table announcement_dismissals (
    announcement_id uuid not null references announcements(id) on delete cascade,
    user_id         uuid not null references users(id) on delete cascade,
    dismissed_at    timestamptz not null default now(),
    primary key (announcement_id, user_id)
);

create table notifications (
    id         bigserial primary key,
    user_id    uuid not null references users(id) on delete cascade,
    kind       text not null default 'system',
    title      text not null,
    body       text not null default '',
    link       text,
    read_at    timestamptz,
    created_at timestamptz not null default now()
);
create index notifications_user_idx on notifications(user_id, created_at desc);

create table notification_preferences (
    user_id    uuid primary key references users(id) on delete cascade,
    events     jsonb not null default '{}'::jsonb,
    updated_at timestamptz not null default now()
);

-- ---------------------------------------------------------------------------
-- Resource plans
-- ---------------------------------------------------------------------------

create table resource_plans (
    id           uuid primary key default gen_random_uuid(),
    name         text not null unique,
    description  text not null default '',
    memory_mb    integer not null default 1024 check (memory_mb >= 0),
    disk_mb      integer not null default 5120 check (disk_mb >= 0),
    cpu_percent  integer not null default 100 check (cpu_percent >= 0),
    server_limit integer not null default 5 check (server_limit >= 0),
    created_at   timestamptz not null default now(),
    updated_at   timestamptz not null default now()
);

alter table users add column plan_id uuid references resource_plans(id) on delete set null;

-- ---------------------------------------------------------------------------
-- Two factor authentication
-- ---------------------------------------------------------------------------

create table user_two_factor (
    user_id        uuid primary key references users(id) on delete cascade,
    secret_enc     text not null,
    enabled        boolean not null default false,
    recovery_codes jsonb not null default '[]'::jsonb,
    confirmed_at   timestamptz,
    last_used_at   timestamptz,
    created_at     timestamptz not null default now(),
    updated_at     timestamptz not null default now()
);

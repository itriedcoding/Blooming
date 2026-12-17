-- Additional features: webhook delivery log, schedule run history, backup locks
-- and canned ticket replies.

create table server_webhook_deliveries (
    id           bigserial primary key,
    webhook_id   uuid not null references server_webhooks(id) on delete cascade,
    server_id    uuid not null references servers(id) on delete cascade,
    event        text not null,
    payload      jsonb not null default '{}'::jsonb,
    status       integer,
    error        text not null default '',
    duration_ms  integer not null default 0,
    delivered_at timestamptz not null default now()
);
create index webhook_deliveries_webhook_idx on server_webhook_deliveries(webhook_id, delivered_at desc);
create index webhook_deliveries_server_idx on server_webhook_deliveries(server_id, delivered_at desc);

create table schedule_runs (
    id         bigserial primary key,
    schedule_id uuid not null references schedules(id) on delete cascade,
    server_id  uuid not null references servers(id) on delete cascade,
    status     text not null check (status in ('success', 'failed')),
    error      text not null default '',
    tasks_run  integer not null default 0,
    started_at timestamptz not null default now(),
    finished_at timestamptz
);
create index schedule_runs_schedule_idx on schedule_runs(schedule_id, started_at desc);

alter table backups add column locked boolean not null default false;

create table ticket_canned_responses (
    id         uuid primary key default gen_random_uuid(),
    title      text not null,
    body       text not null,
    created_by uuid references users(id) on delete set null,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);
create unique index ticket_canned_responses_title_idx on ticket_canned_responses(lower(title));

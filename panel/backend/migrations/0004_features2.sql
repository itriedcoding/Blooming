-- Blooming 1.1.0: tags, notes, suspension reasons, favorites, invite codes,
-- API key IP allowlists and node metric history.

alter table servers add column notes text not null default '';
alter table servers add column admin_notes text not null default '';
alter table servers add column suspension_reason text;

create table server_tags (
    server_id uuid not null references servers(id) on delete cascade,
    tag text not null,
    primary key (server_id, tag)
);
create index server_tags_tag_idx on server_tags(tag);

create table user_server_favorites (
    user_id uuid not null references users(id) on delete cascade,
    server_id uuid not null references servers(id) on delete cascade,
    created_at timestamptz not null default now(),
    primary key (user_id, server_id)
);

create table invite_codes (
    id uuid primary key default gen_random_uuid(),
    code text not null unique,
    max_uses integer,
    uses integer not null default 0,
    expires_at timestamptz,
    created_by uuid references users(id) on delete set null,
    created_at timestamptz not null default now()
);

alter table api_keys add column allowed_ips text[] not null default '{}';

create table node_metric_samples (
    id bigserial primary key,
    node_id uuid not null references nodes(id) on delete cascade,
    servers_total integer not null default 0,
    servers_running integer not null default 0,
    cpu_percent double precision not null default 0,
    memory_bytes bigint not null default 0,
    disk_bytes bigint not null default 0,
    recorded_at timestamptz not null default now()
);
create index node_metric_samples_node_idx on node_metric_samples(node_id, recorded_at desc);

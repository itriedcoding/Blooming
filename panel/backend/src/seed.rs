use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result};
use chrono::Utc;
use rand::Rng;
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

use crate::auth::hash_password;
use crate::crypto::{new_node_token, sha256_hex};
use crate::eggs::{self, RenderContext};
use crate::models::{Allocation, Egg, EggCategory, Node, Server};
use crate::state::AppState;

pub async fn bootstrap_admin(state: &AppState) -> Result<()> {
    let count: i64 = sqlx::query_scalar("select count(*) from users")
        .fetch_one(&state.db)
        .await?;
    if count > 0 {
        return Ok(());
    }
    let Some(bootstrap) = state.cfg.bootstrap.clone() else {
        tracing::warn!(
            "no users exist and BOOTSTRAP_ADMIN_EMAIL/BOOTSTRAP_ADMIN_PASSWORD are not set; \
             create one with `blooming-panel create-admin <email> <username> <password>`"
        );
        return Ok(());
    };
    let hash = hash_password(&bootstrap.password).await?;
    sqlx::query(
        "insert into users (username, email, password_hash, is_admin, root_admin, server_limit)
         values ($1, $2, $3, true, true, 100)",
    )
    .bind(&bootstrap.username)
    .bind(&bootstrap.email)
    .bind(hash)
    .execute(&state.db)
    .await
    .context("unable to create the bootstrap administrator")?;
    tracing::info!(username = %bootstrap.username, "bootstrap administrator created");
    Ok(())
}

pub async fn create_admin(
    db: &PgPool,
    email: &str,
    username: &str,
    password: &str,
) -> Result<Uuid> {
    let hash = hash_password(password).await?;
    let id: Uuid = sqlx::query_scalar(
        "insert into users (username, email, password_hash, is_admin, root_admin, server_limit)
         values ($1, $2, $3, true, true, 100)
         on conflict (email) do update set password_hash = excluded.password_hash,
             is_admin = true, root_admin = true
         returning id",
    )
    .bind(username)
    .bind(email)
    .bind(hash)
    .fetch_one(db)
    .await
    .context("unable to create administrator")?;
    Ok(id)
}

async fn unique_short(db: &PgPool) -> Result<String> {
    for _ in 0..10 {
        let short = format!("{:08x}", rand::thread_rng().gen::<u32>());
        let exists: bool =
            sqlx::query_scalar("select exists(select 1 from servers where uuid_short = $1)")
                .bind(&short)
                .fetch_one(db)
                .await?;
        if !exists {
            return Ok(short);
        }
    }
    anyhow::bail!("unable to allocate a unique server identifier")
}

async fn find_category(db: &PgPool, name: &str) -> Result<Option<Uuid>> {
    Ok(sqlx::query_as::<_, EggCategory>(
        "select id, name, description, created_at from egg_categories where lower(name) = lower($1)",
    )
    .bind(name)
    .fetch_optional(db)
    .await?
    .map(|category| category.id))
}

pub async fn demo(state: &AppState, fixtures: &Path) -> Result<()> {
    let users: i64 = sqlx::query_scalar("select count(*) from users")
        .fetch_one(&state.db)
        .await?;
    let owner_id = if users == 0 {
        let password =
            std::env::var("DEMO_ADMIN_PASSWORD").unwrap_or_else(|_| "BloomingDemo123!".into());
        let hash = hash_password(&password).await?;
        let id: Uuid = sqlx::query_scalar(
            "insert into users (username, email, password_hash, name_first, name_last,
                                is_admin, root_admin, server_limit)
             values ('admin', 'admin@blooming.local', $1, 'Blooming', 'Admin', true, true, 100)
             returning id",
        )
        .bind(hash)
        .fetch_one(&state.db)
        .await?;
        println!("demo administrator: admin / {password} (admin@blooming.local)");
        id
    } else {
        sqlx::query_scalar::<_, Uuid>(
            "select id from users order by root_admin desc, created_at limit 1",
        )
        .fetch_one(&state.db)
        .await?
    };

    let node = match sqlx::query_as::<_, Node>(
        "select id, name, description, location, fqdn, scheme, port, daemon_token_enc,
                daemon_token_hash, fingerprint, verify_tls, memory_mb, disk_mb, cpu_cores,
                maintenance, daemon_version, last_seen_at, created_at, updated_at
         from nodes order by created_at limit 1",
    )
    .fetch_optional(&state.db)
    .await?
    {
        Some(node) => node,
        None => {
            let token = new_node_token();
            let encrypted = state.encryptor.encrypt(&token)?;
            let hash = sha256_hex(token.as_bytes());
            let node = sqlx::query_as::<_, Node>(
                "insert into nodes (name, description, location, fqdn, scheme, port,
                                    daemon_token_enc, daemon_token_hash, verify_tls,
                                    memory_mb, disk_mb, cpu_cores)
                 values ('Local Development', 'Demo node. Install the daemon to control servers.',
                         'Local', '127.0.0.1', 'https', 8443, $1, $2, false,
                         32768, 204800, 16)
                 returning id, name, description, location, fqdn, scheme, port, daemon_token_enc,
                           daemon_token_hash, fingerprint, verify_tls, memory_mb, disk_mb,
                           cpu_cores, maintenance, daemon_version, last_seen_at, created_at, updated_at",
            )
            .bind(encrypted)
            .bind(hash)
            .fetch_one(&state.db)
            .await?;
            for port in [25565, 25566, 25567, 25568, 8080, 8081, 8082, 8083] {
                sqlx::query(
                    "insert into allocations (node_id, ip, port) values ($1, '127.0.0.1', $2)
                     on conflict (node_id, ip, port) do nothing",
                )
                .bind(node.id)
                .bind(port)
                .execute(&state.db)
                .await?;
            }
            node
        }
    };

    let mut egg_rows = Vec::new();
    if fixtures.is_dir() {
        let mut entries: Vec<_> = std::fs::read_dir(fixtures)?
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| path.extension().map(|ext| ext == "json").unwrap_or(false))
            .collect();
        entries.sort();
        for path in entries {
            let raw = std::fs::read_to_string(&path)?;
            let document: serde_json::Value = match serde_json::from_str(&raw) {
                Ok(document) => document,
                Err(err) => {
                    eprintln!("skipping {}: {err}", path.display());
                    continue;
                }
            };
            let parsed = match eggs::parse(document) {
                Ok(parsed) => parsed,
                Err(errors) => {
                    eprintln!("skipping {}: {}", path.display(), errors.join("; "));
                    continue;
                }
            };
            let hash = eggs::content_hash(&parsed);
            let existing: Option<Uuid> =
                sqlx::query_scalar("select id from eggs where content_hash = $1 limit 1")
                    .bind(&hash)
                    .fetch_optional(&state.db)
                    .await?;
            let egg_id = match existing {
                Some(id) => id,
                None => {
                    let category_name = eggs::suggest_category(
                        &parsed.name,
                        std::slice::from_ref(&parsed.description),
                    );
                    let category_id = find_category(&state.db, category_name).await?;
                    let egg = sqlx::query_as::<_, Egg>(
                        "insert into eggs (name, description, author, category_id, features,
                                           docker_images, file_denylist, startup, config, scripts,
                                           variables, meta, raw, content_hash, source, source_url)
                         values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14,
                                 'demo', $15)
                         returning id, uuid, name, description, author, category_id, collection_id,
                                   features, docker_images, file_denylist, startup, config,
                                   scripts, variables, meta, raw, content_hash, source,
                                   source_url, created_at, updated_at",
                    )
                    .bind(&parsed.name)
                    .bind(&parsed.description)
                    .bind(&parsed.author)
                    .bind(category_id)
                    .bind(&parsed.features)
                    .bind(json!(parsed.docker_images))
                    .bind(json!(parsed.file_denylist))
                    .bind(&parsed.startup)
                    .bind(&parsed.config)
                    .bind(&parsed.scripts)
                    .bind(json!(parsed.variables))
                    .bind(&parsed.meta)
                    .bind(&parsed.raw)
                    .bind(&hash)
                    .bind(
                        fixtures
                            .join(path.file_name().unwrap_or_default())
                            .to_string_lossy(),
                    )
                    .fetch_one(&state.db)
                    .await?;
                    egg.id
                }
            };
            egg_rows.push(egg_id);
        }
    } else {
        eprintln!(
            "fixtures directory {} does not exist; no eggs imported",
            fixtures.display()
        );
    }

    if egg_rows.is_empty() {
        anyhow::bail!(
            "no eggs were available; run `git clone` with the tests/fixtures directory or pass --fixtures <dir>"
        );
    }

    let servers: i64 = sqlx::query_scalar("select count(*) from servers")
        .fetch_one(&state.db)
        .await?;
    if servers == 0 {
        let demo_specs = [
            (
                "Paper Survival",
                "Minecraft survival world",
                "Paper",
                4096,
                10240,
                200,
            ),
            (
                "FiveM Roleplay",
                "Roleplay city server",
                "FiveM",
                6144,
                20480,
                300,
            ),
            (
                "Discord Bot",
                "Node.js discord bot",
                "node.js generic",
                512,
                2048,
                100,
            ),
        ];
        for (name, description, egg_name, memory, disk, cpu) in demo_specs {
            let egg = sqlx::query_as::<_, Egg>(
                "select id, uuid, name, description, author, category_id, collection_id, features,
                        docker_images, file_denylist, startup, config, scripts, variables, meta, raw,
                        content_hash, source, source_url, created_at, updated_at
                 from eggs where name ilike $1 limit 1",
            )
            .bind(egg_name)
            .fetch_optional(&state.db)
            .await?;
            let Some(egg) = egg else { continue };

            let allocation = sqlx::query_as::<_, Allocation>(
                "select id, node_id, ip, port, alias, server_id, created_at
                 from allocations where node_id = $1 and server_id is null
                 order by port limit 1",
            )
            .bind(node.id)
            .fetch_optional(&state.db)
            .await?;
            let Some(allocation) = allocation else { break };

            let variables = eggs::variables_of(&egg);
            let mut values: BTreeMap<String, String> = variables
                .iter()
                .map(|variable| {
                    (
                        variable.env_variable.clone(),
                        variable.default_value.clone(),
                    )
                })
                .collect();
            for variable in &variables {
                if variable.rules.contains("required")
                    && values
                        .get(&variable.env_variable)
                        .map(|value| value.trim().is_empty())
                        .unwrap_or(true)
                {
                    values.insert(variable.env_variable.clone(), "demo".into());
                }
            }
            values.insert("SERVER_PORT".into(), allocation.port.to_string());
            values.insert("SERVER_IP".into(), allocation.ip.clone());
            values.insert("SERVER_MEMORY".into(), memory.to_string());
            values.insert("SERVER_DISK".into(), disk.to_string());
            let ctx = RenderContext {
                environment: &values,
                port: allocation.port,
                ip: &allocation.ip,
                memory_mb: memory,
                disk_mb: disk,
                cpu_percent: cpu,
            };
            let (startup, _) = eggs::render(&egg.startup, &ctx);
            let image = eggs::docker_images(&egg)
                .into_values()
                .next()
                .unwrap_or_else(|| "ghcr.io/parkervcp/yolks:debian".into());
            let short = unique_short(&state.db).await?;
            let mut tx = state.db.begin().await?;
            let server = sqlx::query_as::<_, Server>(
                "insert into servers (uuid_short, name, description, owner_id, node_id, egg_id,
                                      allocation_id, memory_mb, swap_mb, disk_mb, io_weight,
                                      cpu_percent, pids_limit, image, startup, environment,
                                      status, install_status, backup_limit, last_started_at)
                 values ($1, $2, $3, $4, $5, $6, $7, $8, 0, $9, 500, $10, 256, $11, $12, $13,
                         'offline', 'success', 3, $14)
                 returning id, uuid, uuid_short, name, description, owner_id, node_id, egg_id,
                           allocation_id, memory_mb, swap_mb, disk_mb, io_weight, cpu_percent,
                           cpu_pinning, pids_limit, oom_disabled, image, startup, environment,
                           status, suspended, install_status, install_log, container_id,
                           backup_limit, transfer_status, last_started_at, created_at, updated_at",
            )
            .bind(&short)
            .bind(name)
            .bind(description)
            .bind(owner_id)
            .bind(node.id)
            .bind(egg.id)
            .bind(allocation.id)
            .bind(memory)
            .bind(disk)
            .bind(cpu)
            .bind(&image)
            .bind(&startup)
            .bind(json!(values))
            .bind(Utc::now() - chrono::Duration::hours(6))
            .fetch_one(&mut *tx)
            .await?;

            for (sort, variable) in variables.iter().enumerate() {
                sqlx::query(
                    "insert into server_variables (server_id, env_variable, name, description, value,
                                                   default_value, user_viewable, user_editable, rules, sort)
                     values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
                )
                .bind(server.id)
                .bind(&variable.env_variable)
                .bind(&variable.name)
                .bind(&variable.description)
                .bind(values.get(&variable.env_variable).cloned().unwrap_or_default())
                .bind(&variable.default_value)
                .bind(variable.user_viewable)
                .bind(variable.user_editable)
                .bind(&variable.rules)
                .bind(sort as i32)
                .execute(&mut *tx)
                .await?;
            }
            sqlx::query("update allocations set server_id = $1 where id = $2")
                .bind(server.id)
                .bind(allocation.id)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            println!(
                "demo server created: {name} ({}:{})",
                allocation.ip, allocation.port
            );
        }
    }

    println!(
        "demo data ready: {} node(s), {} egg(s). Start a daemon on the node to bring servers online.",
        sqlx::query_scalar::<_, i64>("select count(*) from nodes")
            .fetch_one(&state.db)
            .await?,
        sqlx::query_scalar::<_, i64>("select count(*) from eggs")
            .fetch_one(&state.db)
            .await?
    );
    Ok(())
}

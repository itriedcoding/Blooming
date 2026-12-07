use std::collections::BTreeMap;

use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{delete, get, patch, post};
use axum::{Json, Router};
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use uuid::Uuid;

use crate::auth::AuthedUser;
use crate::eggs::{self, ParsedEgg};
use crate::error::{ApiError, ApiResult};
use crate::helpers;
use crate::models::{Egg, EggCategory, EggCollection};
use crate::state::AppState;

const MAX_URL_BYTES: usize = 8 * 1024 * 1024;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/eggs", get(list))
        .route("/admin/eggs/import", post(import))
        .route("/admin/eggs/import/url", post(import_url))
        .route("/admin/eggs/{id}", get(detail).patch(update).delete(remove))
        .route("/admin/eggs/{id}/export", get(export))
        .route(
            "/admin/egg-categories",
            get(list_categories).post(create_category),
        )
        .route(
            "/admin/egg-categories/{id}",
            patch(update_category).delete(delete_category),
        )
        .route(
            "/admin/egg-collections",
            get(list_collections).post(create_collection),
        )
        .route("/admin/egg-collections/{id}", delete(delete_collection))
}

const EGG_COLUMNS: &str =
    "id, uuid, name, description, author, category_id, collection_id, features,
    docker_images, file_denylist, startup, config, scripts, variables, meta, raw,
    content_hash, source, source_url, created_at, updated_at";

#[derive(Deserialize)]
pub struct EggQuery {
    pub page: Option<i64>,
    pub per_page: Option<i64>,
    pub search: Option<String>,
    pub category_id: Option<Uuid>,
    pub collection_id: Option<Uuid>,
}

async fn list(
    State(state): State<AppState>,
    auth: AuthedUser,
    Query(query): Query<EggQuery>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let (page, per_page, offset) = helpers::page_params(query.page, query.per_page);
    let search = format!("%{}%", query.search.unwrap_or_default().trim());

    let total: i64 = sqlx::query_scalar(
        "select count(*) from eggs
         where (name ilike $1 or author ilike $1 or description ilike $1)
           and ($2::uuid is null or category_id = $2)
           and ($3::uuid is null or collection_id = $3)",
    )
    .bind(&search)
    .bind(query.category_id)
    .bind(query.collection_id)
    .fetch_one(&state.db)
    .await?;

    let eggs = sqlx::query_as::<_, Egg>(&format!(
        "select {EGG_COLUMNS} from eggs
         where (name ilike $1 or author ilike $1 or description ilike $1)
           and ($2::uuid is null or category_id = $2)
           and ($3::uuid is null or collection_id = $3)
         order by name asc limit $4 offset $5"
    ))
    .bind(&search)
    .bind(query.category_id)
    .bind(query.collection_id)
    .bind(per_page)
    .bind(offset)
    .fetch_all(&state.db)
    .await?;

    let categories = sqlx::query_as::<_, EggCategory>(
        "select id, name, description, created_at from egg_categories order by name",
    )
    .fetch_all(&state.db)
    .await?;
    let category_names: BTreeMap<Uuid, String> = categories
        .into_iter()
        .map(|category| (category.id, category.name))
        .collect();

    let collections = sqlx::query_as::<_, EggCollection>(
        "select id, name, description, source_url, created_at from egg_collections order by name",
    )
    .fetch_all(&state.db)
    .await?;
    let collection_names: BTreeMap<Uuid, String> = collections
        .into_iter()
        .map(|collection| (collection.id, collection.name))
        .collect();

    let counts =
        sqlx::query_as::<_, (Uuid, i64)>("select egg_id, count(*) from servers group by egg_id")
            .fetch_all(&state.db)
            .await?;
    let counts: BTreeMap<Uuid, i64> = counts.into_iter().collect();

    let data: Vec<Value> = eggs
        .iter()
        .map(|egg| {
            let variables = eggs::variables_of(egg);
            json!({
                "id": egg.id,
                "uuid": egg.uuid,
                "name": egg.name,
                "description": egg.description,
                "author": egg.author,
                "category": egg.category_id.and_then(|id| category_names.get(&id).cloned()),
                "category_id": egg.category_id,
                "collection": egg.collection_id.and_then(|id| collection_names.get(&id).cloned()),
                "collection_id": egg.collection_id,
                "docker_images": eggs::docker_images(egg),
                "features": egg.features,
                "startup": egg.startup,
                "variable_count": variables.len(),
                "server_count": counts.get(&egg.id).copied().unwrap_or(0),
                "source": egg.source,
                "source_url": egg.source_url,
                "created_at": egg.created_at,
                "updated_at": egg.updated_at,
            })
        })
        .collect();

    Ok(Json(helpers::collection(data, total, page, per_page)))
}

async fn fetch_egg(state: &AppState, id: &str) -> ApiResult<Egg> {
    let id = Uuid::parse_str(id).map_err(|_| ApiError::not_found("egg not found"))?;
    sqlx::query_as::<_, Egg>(&format!("select {EGG_COLUMNS} from eggs where id = $1"))
        .bind(id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| ApiError::not_found("egg not found"))
}

async fn detail(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let egg = fetch_egg(&state, &id).await?;
    let category = match egg.category_id {
        Some(category_id) => {
            sqlx::query_as::<_, EggCategory>(
                "select id, name, description, created_at from egg_categories where id = $1",
            )
            .bind(category_id)
            .fetch_optional(&state.db)
            .await?
        }
        None => None,
    };
    let collection = match egg.collection_id {
        Some(collection_id) => sqlx::query_as::<_, EggCollection>(
            "select id, name, description, source_url, created_at from egg_collections where id = $1",
        )
        .bind(collection_id)
        .fetch_optional(&state.db)
        .await?,
        None => None,
    };
    let server_count: i64 = sqlx::query_scalar("select count(*) from servers where egg_id = $1")
        .bind(egg.id)
        .fetch_one(&state.db)
        .await?;

    Ok(Json(helpers::ok(json!({
        "id": egg.id,
        "uuid": egg.uuid,
        "name": egg.name,
        "description": egg.description,
        "author": egg.author,
        "category_id": egg.category_id,
        "category": category,
        "collection_id": egg.collection_id,
        "collection": collection,
        "features": egg.features,
        "docker_images": eggs::docker_images(&egg),
        "file_denylist": egg.file_denylist,
        "startup": egg.startup,
        "config": egg.config,
        "scripts": egg.scripts,
        "variables": eggs::variables_of(&egg),
        "meta": egg.meta,
        "raw": egg.raw,
        "source": egg.source,
        "source_url": egg.source_url,
        "server_count": server_count,
        "warnings": [],
        "created_at": egg.created_at,
        "updated_at": egg.updated_at,
    }))))
}

#[derive(Deserialize)]
pub struct ImportRequest {
    #[serde(default)]
    pub egg: Option<Value>,
    #[serde(default)]
    pub eggs: Option<Vec<Value>>,
    #[serde(default)]
    pub category_id: Option<Uuid>,
    #[serde(default)]
    pub collection_id: Option<Uuid>,
    #[serde(default)]
    pub collection_name: Option<String>,
    #[serde(default)]
    pub force: bool,
}

struct Imported {
    document: Value,
    source: String,
    source_url: Option<String>,
}

async fn import(
    State(state): State<AppState>,
    auth: AuthedUser,
    headers: HeaderMap,
    Json(request): Json<ImportRequest>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let documents = match (request.egg, request.eggs) {
        (Some(egg), None) => vec![egg],
        (None, Some(eggs)) => eggs,
        (Some(egg), Some(mut eggs)) => {
            eggs.insert(0, egg);
            eggs
        }
        (None, None) => {
            return Err(ApiError::validation(
                "provide `egg` with one document or `eggs` with an array",
            ))
        }
    };
    if documents.is_empty() {
        return Err(ApiError::validation("no egg documents were provided"));
    }
    if documents.len() > eggs::MAX_IMPORT_BATCH {
        return Err(ApiError::validation(format!(
            "bulk imports are limited to {} eggs at a time",
            eggs::MAX_IMPORT_BATCH
        )));
    }

    let collection_id = ensure_collection(
        &state,
        request.collection_id,
        request.collection_name.as_deref(),
        None,
    )
    .await?;

    let items: Vec<Imported> = documents
        .into_iter()
        .map(|document| Imported {
            document,
            source: "upload".into(),
            source_url: None,
        })
        .collect();

    let result = import_documents(
        &state,
        &auth,
        &headers,
        items,
        request.category_id,
        collection_id,
        request.force,
    )
    .await?;
    Ok(Json(json!({ "data": result })))
}

async fn ensure_collection(
    state: &AppState,
    collection_id: Option<Uuid>,
    collection_name: Option<&str>,
    source_url: Option<&str>,
) -> ApiResult<Option<Uuid>> {
    if let Some(id) = collection_id {
        return Ok(Some(id));
    }
    let Some(name) = collection_name
        .map(str::trim)
        .filter(|name| !name.is_empty())
    else {
        return Ok(None);
    };
    let name = helpers::validate_name(name, "collection name", 1, 120)?;
    let id: Uuid = sqlx::query_scalar(
        "insert into egg_collections (name, source_url) values ($1, $2)
         on conflict (name) do update set source_url = coalesce(egg_collections.source_url, excluded.source_url)
         returning id",
    )
    .bind(&name)
    .bind(source_url)
    .fetch_one(&state.db)
    .await?;
    Ok(Some(id))
}

async fn import_documents(
    state: &AppState,
    auth: &AuthedUser,
    headers: &HeaderMap,
    items: Vec<Imported>,
    category_id: Option<Uuid>,
    collection_id: Option<Uuid>,
    force: bool,
) -> ApiResult<Value> {
    let mut imported = Vec::new();
    let mut duplicates = Vec::new();
    let mut failed = Vec::new();
    let mut warnings = Vec::new();
    let categories = sqlx::query_as::<_, EggCategory>(
        "select id, name, description, created_at from egg_categories",
    )
    .fetch_all(&state.db)
    .await?;
    let categories: BTreeMap<String, Uuid> = categories
        .into_iter()
        .map(|category| (category.name.to_lowercase(), category.id))
        .collect();

    for item in items {
        let size = serde_json::to_vec(&item.document)
            .map(|bytes| bytes.len())
            .unwrap_or(0);
        if size > eggs::MAX_EGG_BYTES {
            failed.push(json!({
                "name": null,
                "errors": [format!("egg document exceeds {} bytes", eggs::MAX_EGG_BYTES)]
            }));
            continue;
        }
        let parsed = match eggs::parse(item.document) {
            Ok(parsed) => parsed,
            Err(errors) => {
                failed.push(json!({ "name": null, "errors": errors }));
                continue;
            }
        };
        if !parsed.warnings.is_empty() {
            warnings.push(json!({ "name": parsed.name, "warnings": parsed.warnings }));
        }
        let hash = eggs::content_hash(&parsed);

        if !force {
            if let Some((existing_id, existing_name)) = sqlx::query_as::<_, (Uuid, String)>(
                "select id, name from eggs where content_hash = $1 limit 1",
            )
            .bind(&hash)
            .fetch_optional(&state.db)
            .await?
            {
                duplicates.push(json!({
                    "name": parsed.name,
                    "existing_id": existing_id,
                    "existing_name": existing_name,
                }));
                continue;
            }
        }

        let category = match category_id {
            Some(id) => Some(id),
            None => {
                let suggested = eggs::suggest_category(
                    &parsed.name,
                    &[parsed.description.clone(), parsed.author.clone()],
                );
                categories.get(&suggested.to_lowercase()).copied()
            }
        };

        match insert_egg(
            state,
            &parsed,
            &hash,
            category,
            collection_id,
            &item.source,
            item.source_url.as_deref(),
        )
        .await
        {
            Ok(egg) => imported.push(json!({
                "id": egg.id,
                "name": egg.name,
                "uuid": egg.uuid,
                "author": egg.author,
                "category_id": egg.category_id,
                "variables": eggs::variables_of(&egg).len(),
                "docker_images": eggs::docker_images(&egg),
            })),
            Err(err) => failed.push(json!({
                "name": parsed.name,
                "errors": [err.detail],
            })),
        }
    }

    let ip = helpers::client_ip(headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "egg.imported",
        "egg",
        "",
        json!({
            "imported": imported.len(),
            "duplicates": duplicates.len(),
            "failed": failed.len(),
        }),
        &ip,
    )
    .await;

    Ok(json!({
        "imported": imported,
        "duplicates": duplicates,
        "failed": failed,
        "warnings": warnings,
    }))
}

async fn insert_egg(
    state: &AppState,
    parsed: &ParsedEgg,
    hash: &str,
    category_id: Option<Uuid>,
    collection_id: Option<Uuid>,
    source: &str,
    source_url: Option<&str>,
) -> ApiResult<Egg> {
    Ok(sqlx::query_as::<_, Egg>(&format!(
        "insert into eggs (name, description, author, category_id, collection_id, features,
                           docker_images, file_denylist, startup, config, scripts, variables,
                           meta, raw, content_hash, source, source_url)
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17)
         returning {EGG_COLUMNS}"
    ))
    .bind(&parsed.name)
    .bind(&parsed.description)
    .bind(&parsed.author)
    .bind(category_id)
    .bind(collection_id)
    .bind(&parsed.features)
    .bind(json!(parsed.docker_images))
    .bind(json!(parsed.file_denylist))
    .bind(&parsed.startup)
    .bind(&parsed.config)
    .bind(&parsed.scripts)
    .bind(json!(parsed.variables))
    .bind(&parsed.meta)
    .bind(&parsed.raw)
    .bind(hash)
    .bind(source)
    .bind(source_url)
    .fetch_one(&state.db)
    .await?)
}

fn is_blocked_host(host: &str) -> bool {
    let host = host.to_lowercase();
    if matches!(host.as_str(), "localhost" | "0.0.0.0" | "::1" | "[::1]")
        || host.ends_with(".local")
        || host.ends_with(".internal")
    {
        return true;
    }
    if let Ok(ip) = host.parse::<std::net::Ipv4Addr>() {
        return ip.is_private()
            || ip.is_loopback()
            || ip.is_link_local()
            || ip.is_broadcast()
            || ip.is_unspecified();
    }
    host.contains(':')
}

#[derive(Deserialize)]
pub struct UrlImport {
    pub url: String,
    #[serde(default)]
    pub category_id: Option<Uuid>,
    #[serde(default)]
    pub collection_id: Option<Uuid>,
    #[serde(default)]
    pub collection_name: Option<String>,
    #[serde(default)]
    pub force: bool,
}

async fn import_url(
    State(state): State<AppState>,
    auth: AuthedUser,
    headers: HeaderMap,
    Json(request): Json<UrlImport>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let url = reqwest::Url::parse(request.url.trim())
        .map_err(|_| ApiError::validation("a valid URL is required"))?;
    if url.scheme() != "https" {
        return Err(ApiError::validation("egg imports must use https URLs"));
    }
    let host = url
        .host_str()
        .ok_or_else(|| ApiError::validation("the URL must include a host"))?;
    if is_blocked_host(host) {
        return Err(ApiError::validation(
            "private, loopback and link-local hosts are not allowed",
        ));
    }

    let response = state
        .http
        .get(url.clone())
        .timeout(std::time::Duration::from_secs(30))
        .header(header::ACCEPT, "application/json, text/plain")
        .send()
        .await
        .map_err(|err| ApiError::unavailable(format!("unable to fetch {url}: {err}")))?;
    if !response.status().is_success() {
        return Err(ApiError::unavailable(format!(
            "the source returned HTTP {}",
            response.status().as_u16()
        )));
    }
    if response.content_length().unwrap_or(0) as usize > MAX_URL_BYTES {
        return Err(ApiError::validation("the remote document is too large"));
    }

    let mut data = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk =
            chunk.map_err(|err| ApiError::unavailable(format!("download failed: {err}")))?;
        if data.len() + chunk.len() > MAX_URL_BYTES {
            return Err(ApiError::validation("the remote document is too large"));
        }
        data.extend_from_slice(&chunk);
    }

    let document: Value = serde_json::from_slice(&data)
        .map_err(|err| ApiError::validation(format!("the URL did not return valid JSON: {err}")))?;
    let documents = eggs::split_collection(document);
    if documents.is_empty() {
        return Err(ApiError::validation(
            "the URL did not contain an egg or an egg collection",
        ));
    }
    if documents.len() > eggs::MAX_IMPORT_BATCH {
        return Err(ApiError::validation(format!(
            "collections are limited to {} eggs per import",
            eggs::MAX_IMPORT_BATCH
        )));
    }

    let collection_name = request.collection_name.clone().or_else(|| {
        url.path()
            .rsplit('/')
            .find(|segment| !segment.is_empty())
            .map(|segment| segment.trim_end_matches(".json").replace(['-', '_'], " "))
    });
    let collection_id = ensure_collection(
        &state,
        request.collection_id,
        collection_name.as_deref(),
        Some(url.as_str()),
    )
    .await?;

    let items: Vec<Imported> = documents
        .into_iter()
        .map(|document| Imported {
            document,
            source: "url".into(),
            source_url: Some(url.to_string()),
        })
        .collect();

    let result = import_documents(
        &state,
        &auth,
        &headers,
        items,
        request.category_id,
        collection_id,
        request.force,
    )
    .await?;
    Ok(Json(json!({ "data": result })))
}

#[derive(Deserialize)]
pub struct UpdateEgg {
    pub name: Option<String>,
    pub description: Option<String>,
    pub author: Option<String>,
    pub startup: Option<String>,
    pub features: Option<Value>,
    pub docker_images: Option<Value>,
    pub file_denylist: Option<Value>,
    pub config: Option<Value>,
    pub scripts: Option<Value>,
    pub variables: Option<Value>,
    pub category_id: Option<Uuid>,
    pub collection_id: Option<Uuid>,
}

async fn update(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(request): Json<UpdateEgg>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let existing = fetch_egg(&state, &id).await?;
    let mut document = eggs::export_document(&existing);
    let object = document
        .as_object_mut()
        .ok_or_else(|| ApiError::internal("stored egg is not an object"))?;

    if let Some(name) = request.name {
        object.insert(
            "name".into(),
            json!(helpers::validate_name(&name, "name", 1, 191)?),
        );
    }
    for (key, value) in [
        ("description", request.description.map(Value::String)),
        ("author", request.author.map(Value::String)),
        ("startup", request.startup.map(Value::String)),
        ("features", request.features),
        ("docker_images", request.docker_images),
        ("file_denylist", request.file_denylist),
        ("config", request.config),
        ("scripts", request.scripts),
        ("variables", request.variables),
    ] {
        if let Some(value) = value {
            object.insert(key.into(), value);
        }
    }

    let parsed = eggs::parse(document).map_err(|errors| {
        ApiError::validation(format!(
            "egg is not valid after edit: {}",
            errors.join("; ")
        ))
    })?;
    let hash = eggs::content_hash(&parsed);

    let egg = sqlx::query_as::<_, Egg>(&format!(
        "update eggs set name = $1, description = $2, author = $3, category_id = $4,
                collection_id = $5, features = $6, docker_images = $7, file_denylist = $8,
                startup = $9, config = $10, scripts = $11, variables = $12, meta = $13,
                raw = $14, content_hash = $15, updated_at = now()
         where id = $16 returning {EGG_COLUMNS}"
    ))
    .bind(&parsed.name)
    .bind(&parsed.description)
    .bind(&parsed.author)
    .bind(request.category_id.or(existing.category_id))
    .bind(request.collection_id.or(existing.collection_id))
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
    .bind(existing.id)
    .fetch_one(&state.db)
    .await?;

    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "egg.updated",
        "egg",
        egg.id,
        json!({ "name": egg.name }),
        &ip,
    )
    .await;

    Ok(Json(helpers::ok(json!({
        "id": egg.id,
        "name": egg.name,
        "warnings": parsed.warnings,
    }))))
}

async fn remove(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<StatusCode> {
    auth.require_admin()?;
    let egg = fetch_egg(&state, &id).await?;
    let servers: i64 = sqlx::query_scalar("select count(*) from servers where egg_id = $1")
        .bind(egg.id)
        .fetch_one(&state.db)
        .await?;
    if servers > 0 {
        return Err(ApiError::conflict(format!(
            "egg is used by {servers} server(s); delete or recreate them first"
        )));
    }
    sqlx::query("delete from eggs where id = $1")
        .bind(egg.id)
        .execute(&state.db)
        .await?;
    let ip = helpers::client_ip(&headers, state.cfg.trust_proxy);
    helpers::audit(
        &state.db,
        Some(&auth.user),
        "egg.deleted",
        "egg",
        egg.id,
        json!({ "name": egg.name }),
        &ip,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

async fn export(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
) -> ApiResult<impl IntoResponse> {
    auth.require_admin()?;
    let egg = fetch_egg(&state, &id).await?;
    let document = eggs::export_document(&egg);
    let slug: String = egg
        .name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let slug = slug.trim_matches('-').to_string();

    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&format!("attachment; filename=\"egg-{slug}.json\""))
            .unwrap_or_else(|_| HeaderValue::from_static("attachment")),
    );
    Ok((headers, Json(document)))
}

async fn list_categories(
    State(state): State<AppState>,
    auth: AuthedUser,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let rows = sqlx::query_as::<_, (Uuid, String, String, chrono::DateTime<chrono::Utc>, i64)>(
        "select c.id, c.name, c.description, c.created_at, count(e.id)
         from egg_categories c left join eggs e on e.category_id = c.id
         group by c.id order by c.name",
    )
    .fetch_all(&state.db)
    .await?;
    let data: Vec<Value> = rows
        .into_iter()
        .map(|(id, name, description, created_at, eggs)| {
            json!({ "id": id, "name": name, "description": description, "created_at": created_at, "eggs": eggs })
        })
        .collect();
    Ok(Json(helpers::ok(data)))
}

#[derive(Deserialize)]
pub struct CategoryInput {
    pub name: String,
    #[serde(default)]
    pub description: String,
}

async fn create_category(
    State(state): State<AppState>,
    auth: AuthedUser,
    Json(request): Json<CategoryInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    auth.require_admin()?;
    let name = helpers::validate_name(&request.name, "name", 1, 60)?;
    let category = sqlx::query_as::<_, EggCategory>(
        "insert into egg_categories (name, description) values ($1, $2)
         returning id, name, description, created_at",
    )
    .bind(&name)
    .bind(request.description.trim())
    .fetch_one(&state.db)
    .await
    .map_err(|err| match err {
        sqlx::Error::Database(db) if db.is_unique_violation() => {
            ApiError::conflict("a category with that name already exists")
        }
        other => other.into(),
    })?;
    Ok((StatusCode::CREATED, Json(helpers::ok(category))))
}

async fn update_category(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
    Json(request): Json<CategoryInput>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let id = Uuid::parse_str(&id).map_err(|_| ApiError::not_found("category not found"))?;
    let name = helpers::validate_name(&request.name, "name", 1, 60)?;
    let category = sqlx::query_as::<_, EggCategory>(
        "update egg_categories set name = $1, description = $2 where id = $3
         returning id, name, description, created_at",
    )
    .bind(&name)
    .bind(request.description.trim())
    .bind(id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::not_found("category not found"))?;
    Ok(Json(helpers::ok(category)))
}

async fn delete_category(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    auth.require_admin()?;
    let id = Uuid::parse_str(&id).map_err(|_| ApiError::not_found("category not found"))?;
    let result = sqlx::query("delete from egg_categories where id = $1")
        .bind(id)
        .execute(&state.db)
        .await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::not_found("category not found"));
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn list_collections(
    State(state): State<AppState>,
    auth: AuthedUser,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let rows = sqlx::query_as::<
        _,
        (
            Uuid,
            String,
            String,
            Option<String>,
            chrono::DateTime<chrono::Utc>,
            i64,
        ),
    >(
        "select c.id, c.name, c.description, c.source_url, c.created_at, count(e.id)
         from egg_collections c left join eggs e on e.collection_id = c.id
         group by c.id order by c.name",
    )
    .fetch_all(&state.db)
    .await?;
    let data: Vec<Value> = rows
        .into_iter()
        .map(|(id, name, description, source_url, created_at, eggs)| {
            json!({
                "id": id, "name": name, "description": description,
                "source_url": source_url, "created_at": created_at, "eggs": eggs
            })
        })
        .collect();
    Ok(Json(helpers::ok(data)))
}

#[derive(Deserialize)]
pub struct CollectionInput {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub source_url: Option<String>,
}

async fn create_collection(
    State(state): State<AppState>,
    auth: AuthedUser,
    Json(request): Json<CollectionInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    auth.require_admin()?;
    let name = helpers::validate_name(&request.name, "name", 1, 120)?;
    let collection = sqlx::query_as::<_, EggCollection>(
        "insert into egg_collections (name, description, source_url) values ($1, $2, $3)
         returning id, name, description, source_url, created_at",
    )
    .bind(&name)
    .bind(request.description.trim())
    .bind(request.source_url)
    .fetch_one(&state.db)
    .await
    .map_err(|err| match err {
        sqlx::Error::Database(db) if db.is_unique_violation() => {
            ApiError::conflict("a collection with that name already exists")
        }
        other => other.into(),
    })?;
    Ok((StatusCode::CREATED, Json(helpers::ok(collection))))
}

async fn delete_collection(
    State(state): State<AppState>,
    auth: AuthedUser,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    auth.require_admin()?;
    let id = Uuid::parse_str(&id).map_err(|_| ApiError::not_found("collection not found"))?;
    let result = sqlx::query("delete from egg_collections where id = $1")
        .bind(id)
        .execute(&state.db)
        .await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::not_found("collection not found"));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[allow(dead_code)]
fn value_object(value: Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap_or_default()
}

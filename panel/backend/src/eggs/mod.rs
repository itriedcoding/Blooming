//! Universal Pterodactyl egg compatibility.
//!
//! The parser accepts the real-world shapes produced by Pterodactyl v1
//! (`PTDL_v1`) and v2 (`PTDL_v2`) eggs, including the historically string
//! encoded `config.files`, `config.startup` and `config.logs` values. Typed
//! fields are normalised for the runtime while the complete original document
//! is kept in `raw`; export starts from `raw` and only overlays edited fields,
//! so unknown keys survive a round trip.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::crypto::sha256_hex;
use crate::models::Egg;

pub const MAX_EGG_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_IMPORT_BATCH: usize = 100;
pub const SUPPORTED_PARSERS: [&str; 5] = ["file", "properties", "yaml", "json", "xml"];

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct EggVariable {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub env_variable: String,
    #[serde(default)]
    pub default_value: String,
    #[serde(default)]
    pub user_viewable: bool,
    #[serde(default)]
    pub user_editable: bool,
    #[serde(default)]
    pub rules: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field_type: Option<String>,
    /// Unknown variable keys are preserved verbatim (`field_type`, `_comment`, …).
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone)]
pub struct ParsedEgg {
    pub name: String,
    pub author: String,
    pub description: String,
    pub features: Value,
    pub docker_images: BTreeMap<String, String>,
    pub file_denylist: Vec<String>,
    pub startup: String,
    pub config: Value,
    pub scripts: Value,
    pub variables: Vec<EggVariable>,
    pub meta: Value,
    pub raw: Value,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct InstallScript {
    pub script: String,
    pub container: Option<String>,
    pub entrypoint: Option<String>,
}

/// Context used to render Pterodactyl templates. Both syntaxes are supported:
/// `{{VAR}}` and `{{server.build.default.port}}` / `{{server.build.env.VAR}}`.
pub struct RenderContext<'a> {
    pub environment: &'a BTreeMap<String, String>,
    pub port: i32,
    pub ip: &'a str,
    pub memory_mb: i32,
    pub disk_mb: i32,
    pub cpu_percent: i32,
}

fn placeholder_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\{\{\s*([A-Za-z0-9_.]+)\s*\}\}").expect("valid regex"))
}

fn kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}

fn scalar_to_string(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// Parses any Pterodactyl egg document. Errors are collected so the importer
/// can show every problem at once instead of one per attempt.
pub fn parse(document: Value) -> Result<ParsedEgg, Vec<String>> {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();

    let Some(object) = document.as_object() else {
        return Err(vec!["egg root must be a JSON object".into()]);
    };

    let name = match object.get("name") {
        Some(Value::String(name)) if !name.trim().is_empty() => name.trim().to_string(),
        Some(Value::String(_)) => {
            errors.push("name must not be empty".into());
            String::new()
        }
        Some(other) => {
            errors.push(format!("name must be a string, found {}", kind(other)));
            String::new()
        }
        None => {
            errors.push("name is required".into());
            String::new()
        }
    };
    if name.len() > 191 {
        errors.push("name must be 191 characters or fewer".into());
    }

    let author = object
        .get("author")
        .map(scalar_to_string)
        .unwrap_or_default();
    let description = object
        .get("description")
        .map(scalar_to_string)
        .unwrap_or_default();

    let meta = object
        .get("meta")
        .cloned()
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({ "version": "PTDL_v2" }));
    if object.get("meta").is_none() {
        warnings.push("meta is missing; assuming PTDL_v2".into());
    }
    match meta.get("version").and_then(Value::as_str) {
        Some("PTDL_v1") | Some("PTDL_v2") => {}
        Some(other) => warnings.push(format!("unrecognised egg meta.version {other}")),
        None => warnings.push("meta.version is missing".into()),
    }

    let features = match object.get("features") {
        None | Some(Value::Null) => json!([]),
        Some(Value::Array(_)) => object["features"].clone(),
        Some(Value::String(list)) => {
            warnings.push("features was a string; converted to an array".into());
            Value::Array(
                list.split(',')
                    .map(|item| Value::String(item.trim().to_string()))
                    .filter(|item| !item.as_str().unwrap_or_default().is_empty())
                    .collect(),
            )
        }
        Some(other) => {
            errors.push(format!("features must be an array, found {}", kind(other)));
            json!([])
        }
    };

    let mut docker_images = BTreeMap::new();
    match object.get("docker_images") {
        Some(Value::Object(images)) => {
            for (label, image) in images {
                match image {
                    Value::String(image) if !image.trim().is_empty() => {
                        docker_images.insert(label.clone(), image.trim().to_string());
                    }
                    Value::Null => {}
                    Value::String(_) => {
                        errors.push(format!("docker_images.{label} is empty"));
                    }
                    other => errors.push(format!(
                        "docker_images.{label} must be a string, found {}",
                        kind(other)
                    )),
                }
            }
        }
        Some(Value::Array(images)) => {
            for (index, image) in images.iter().enumerate() {
                if let Value::String(image) = image {
                    docker_images.insert(image.clone(), image.clone());
                } else {
                    errors.push(format!("docker_images[{index}] must be a string"));
                }
            }
        }
        Some(Value::Null) | None => errors.push("docker_images is required".into()),
        Some(other) => errors.push(format!(
            "docker_images must be an object, found {}",
            kind(other)
        )),
    }
    if docker_images.is_empty() {
        errors.push("at least one docker image is required".into());
    }

    let file_denylist = match object.get("file_denylist") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|item| item.as_str().map(|s| s.trim_start_matches('/').to_string()))
            .filter(|item| !item.is_empty())
            .collect(),
        Some(Value::String(items)) => items
            .lines()
            .map(|line| line.trim().trim_start_matches('/').to_string())
            .filter(|line| !line.is_empty())
            .collect(),
        Some(other) => {
            errors.push(format!(
                "file_denylist must be an array, found {}",
                kind(other)
            ));
            Vec::new()
        }
    };

    let startup = match object.get("startup") {
        Some(Value::String(startup)) if !startup.trim().is_empty() => startup.clone(),
        Some(Value::String(_)) => {
            errors.push("startup must not be empty".into());
            String::new()
        }
        Some(other) => {
            errors.push(format!("startup must be a string, found {}", kind(other)));
            String::new()
        }
        None => {
            errors.push("startup is required".into());
            String::new()
        }
    };
    if startup.len() > 8192 {
        errors.push("startup must be 8192 characters or fewer".into());
    }

    let (config, config_warnings) = normalize_config(object.get("config"));
    warnings.extend(config_warnings);

    let scripts = normalize_scripts(object.get("scripts"), &mut warnings);

    let (variables, variable_errors, variable_warnings) = parse_variables(object.get("variables"));
    errors.extend(variable_errors);
    warnings.extend(variable_warnings);

    if !errors.is_empty() {
        return Err(errors);
    }

    let raw = Value::Object(object.clone());
    Ok(ParsedEgg {
        name,
        author,
        description,
        features,
        docker_images,
        file_denylist,
        startup,
        config,
        scripts,
        variables,
        meta,
        raw,
        warnings,
    })
}

/// Pterodactyl stores `config.files`, `config.startup` and `config.logs` as
/// strings containing JSON in every published egg. Accept both forms and
/// normalise to objects.
fn normalize_config(config: Option<&Value>) -> (Value, Vec<String>) {
    let mut warnings = Vec::new();
    let mut config = match config {
        None | Some(Value::Null) => json!({}),
        Some(Value::Object(map)) => Value::Object(map.clone()),
        Some(Value::String(text)) => match serde_json::from_str::<Value>(text) {
            Ok(value @ Value::Object(_)) => value,
            Ok(_) => {
                warnings.push("config was a string but did not contain an object".into());
                json!({})
            }
            Err(err) => {
                warnings.push(format!("config was a string with invalid JSON: {err}"));
                json!({})
            }
        },
        Some(other) => {
            warnings.push(format!("config must be an object, found {}", kind(other)));
            json!({})
        }
    };

    let Some(object) = config.as_object_mut() else {
        return (json!({}), warnings);
    };

    for key in ["files", "startup", "logs"] {
        if let Some(Value::String(text)) = object.get(key) {
            match serde_json::from_str::<Value>(text) {
                Ok(parsed @ Value::Object(_)) => {
                    object.insert(key.to_string(), parsed);
                }
                Ok(_) => warnings.push(format!("config.{key} did not contain an object")),
                Err(err) => warnings.push(format!("config.{key} is invalid JSON: {err}")),
            }
        }
    }

    if let Some(Value::String(text)) = object.get("stop") {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            object.remove("stop");
        } else if text != trimmed {
            object.insert("stop".into(), Value::String(trimmed.to_string()));
        }
    }

    if let Some(files) = object.get("files").and_then(Value::as_object) {
        for (path, definition) in files {
            let Some(definition) = definition.as_object() else {
                warnings.push(format!("config.files.{path} must be an object"));
                continue;
            };
            if let Some(parser) = definition.get("parser").and_then(Value::as_str) {
                if !SUPPORTED_PARSERS.contains(&parser) {
                    warnings.push(format!(
                        "config.files.{path} uses unsupported parser '{parser}' and will be skipped"
                    ));
                }
            } else {
                warnings.push(format!("config.files.{path} has no parser"));
            }
            if let Some(find) = definition.get("find") {
                if !find.is_object() {
                    warnings.push(format!("config.files.{path}.find must be an object"));
                }
            }
        }
    }

    if let Some(startup) = object.get("startup").and_then(Value::as_object) {
        let done = startup.get("done");
        match done {
            Some(Value::String(_)) => {}
            Some(Value::Array(items)) if items.iter().all(Value::is_string) => {}
            Some(Value::Null) | None => {}
            Some(_) => warnings.push("config.startup.done must be a string or array".into()),
        }
    }

    (config, warnings)
}

fn normalize_scripts(scripts: Option<&Value>, warnings: &mut Vec<String>) -> Value {
    let mut scripts = match scripts {
        None | Some(Value::Null) => json!({}),
        Some(Value::Object(map)) => Value::Object(map.clone()),
        Some(Value::String(text)) => match serde_json::from_str::<Value>(text) {
            Ok(value @ Value::Object(_)) => value,
            _ => {
                warnings.push("scripts was a string without a JSON object".into());
                json!({})
            }
        },
        Some(other) => {
            warnings.push(format!("scripts must be an object, found {}", kind(other)));
            json!({})
        }
    };

    let Some(object) = scripts.as_object_mut() else {
        return json!({});
    };

    if let Some(Value::String(text)) = object.get("installation") {
        match serde_json::from_str::<Value>(text) {
            Ok(value @ Value::Object(_)) => {
                object.insert("installation".into(), value);
            }
            _ => warnings.push("scripts.installation is a string without a JSON object".into()),
        }
    }

    if let Some(installation) = object.get("installation").and_then(Value::as_object) {
        if installation.contains_key("script") && !installation["script"].is_string() {
            warnings.push("scripts.installation.script must be a string".into());
        }
        for key in ["container", "entrypoint"] {
            if let Some(value) = installation.get(key) {
                if !value.is_string() && !value.is_null() {
                    warnings.push(format!("scripts.installation.{key} must be a string"));
                }
            }
        }
    } else if object.get("installation").is_some() {
        warnings.push("scripts.installation must be an object".into());
    }

    scripts
}

type VariableParse = (Vec<EggVariable>, Vec<String>, Vec<String>);

fn parse_variables(variables: Option<&Value>) -> VariableParse {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let mut parsed: Vec<EggVariable> = Vec::new();

    let mut items = match variables {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) => items.clone(),
        Some(other) => {
            errors.push(format!("variables must be an array, found {}", kind(other)));
            Vec::new()
        }
    };

    if items.is_empty() {
        warnings.push("egg defines no variables".into());
    }

    for (index, item) in items.drain(..).enumerate() {
        let Some(object) = item.as_object() else {
            errors.push(format!("variables[{index}] must be an object"));
            continue;
        };
        let env_variable = object
            .get("env_variable")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string();
        if env_variable.is_empty() {
            errors.push(format!("variables[{index}].env_variable is required"));
            continue;
        }
        let valid = env_variable.len() <= 64
            && env_variable
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !valid {
            errors.push(format!(
                "variables[{index}].env_variable '{env_variable}' must use letters, numbers and underscores"
            ));
            continue;
        }
        if parsed.iter().any(|v| v.env_variable == env_variable) {
            errors.push(format!("variable {env_variable} is defined more than once"));
            continue;
        }

        let name = object
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or(&env_variable)
            .to_string();
        let description = object
            .get("description")
            .map(scalar_to_string)
            .unwrap_or_default();
        let default_value = object
            .get("default_value")
            .map(scalar_to_string)
            .unwrap_or_default();
        let rules = object
            .get("rules")
            .map(scalar_to_string)
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| "required|string".into());

        if rules.contains("required") && default_value.is_empty() {
            warnings.push(format!(
                "{env_variable} is required but has no default; administrators must set it when creating a server"
            ));
        }
        if rules.contains("in:") && default_value.is_empty() {
            warnings.push(format!(
                "{env_variable} uses an in: rule with no default value"
            ));
        }

        let mut extra = BTreeMap::new();
        for (key, value) in object {
            if matches!(
                key.as_str(),
                "name"
                    | "description"
                    | "env_variable"
                    | "default_value"
                    | "user_viewable"
                    | "user_editable"
                    | "rules"
                    | "field_type"
            ) {
                continue;
            }
            extra.insert(key.clone(), value.clone());
        }

        parsed.push(EggVariable {
            name,
            description,
            env_variable,
            default_value,
            user_viewable: object
                .get("user_viewable")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            user_editable: object
                .get("user_editable")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            rules,
            field_type: object
                .get("field_type")
                .and_then(Value::as_str)
                .map(str::to_string),
            extra,
        });
    }

    (parsed, errors, warnings)
}

/// Stable content hash used for duplicate detection.
pub fn content_hash(egg: &ParsedEgg) -> String {
    let mut variables: Vec<Value> = egg
        .variables
        .iter()
        .map(|variable| {
            json!({
                "env": variable.env_variable,
                "default": variable.default_value,
                "rules": variable.rules,
                "viewable": variable.user_viewable,
                "editable": variable.user_editable,
            })
        })
        .collect();
    variables.sort_by(|a, b| {
        a.get("env")
            .and_then(Value::as_str)
            .cmp(&b.get("env").and_then(Value::as_str))
    });

    let canonical = json!({
        "name": egg.name,
        "author": egg.author,
        "startup": egg.startup,
        "docker_images": egg.docker_images,
        "config": egg.config,
        "scripts": egg.scripts,
        "variables": variables,
        "features": egg.features,
        "file_denylist": egg.file_denylist,
    });
    sha256_hex(canonical.to_string().as_bytes())
}

/// Renders a Pterodactyl template. Unresolved placeholders are returned so
/// callers can surface a precise validation error instead of shipping a
/// broken startup command.
pub fn render(template: &str, ctx: &RenderContext<'_>) -> (String, Vec<String>) {
    let mut missing = Vec::new();
    let rendered = placeholder_regex()
        .replace_all(template, |captures: &regex::Captures<'_>| {
            let key = captures.get(1).map(|m| m.as_str()).unwrap_or_default();
            match resolve(key, ctx) {
                Some(value) => value,
                None => {
                    missing.push(key.to_string());
                    captures
                        .get(0)
                        .map(|m| m.as_str())
                        .unwrap_or_default()
                        .to_string()
                }
            }
        })
        .to_string();
    (rendered, missing)
}

fn resolve(key: &str, ctx: &RenderContext<'_>) -> Option<String> {
    match key {
        "server.build.default.port" => return Some(ctx.port.to_string()),
        "server.build.default.ip" => return Some(ctx.ip.to_string()),
        "server.build.memory" => return Some(ctx.memory_mb.to_string()),
        "server.build.disk" => return Some(ctx.disk_mb.to_string()),
        "server.build.cpu" => return Some(ctx.cpu_percent.to_string()),
        "server.build.uuid" => return ctx.environment.get("SERVER_UUID").cloned(),
        _ => {}
    }
    if let Some(name) = key.strip_prefix("server.build.env.") {
        return Some(ctx.environment.get(name).cloned().unwrap_or_default());
    }
    ctx.environment.get(key).cloned()
}

pub fn variables_of(egg: &Egg) -> Vec<EggVariable> {
    serde_json::from_value(egg.variables.clone()).unwrap_or_default()
}

pub fn docker_images(egg: &Egg) -> BTreeMap<String, String> {
    let mut images = BTreeMap::new();
    if let Some(map) = egg.docker_images.as_object() {
        for (label, image) in map {
            if let Some(image) = image.as_str() {
                images.insert(label.clone(), image.to_string());
            }
        }
    }
    images
}

pub fn default_image(egg: &Egg) -> Option<String> {
    docker_images(egg).into_values().next()
}

pub fn install_script(egg: &Egg) -> Option<InstallScript> {
    let installation = egg.scripts.get("installation")?;
    let script = installation.get("script")?.as_str()?.to_string();
    if script.trim().is_empty() {
        return None;
    }
    Some(InstallScript {
        script,
        container: installation
            .get("container")
            .and_then(Value::as_str)
            .map(str::to_string),
        entrypoint: installation
            .get("entrypoint")
            .and_then(Value::as_str)
            .map(str::to_string),
    })
}

pub fn stop_command(egg: &Egg) -> String {
    egg.config
        .get("stop")
        .and_then(Value::as_str)
        .unwrap_or("stop")
        .to_string()
}

pub fn required_variables(egg: &Egg) -> Vec<String> {
    variables_of(egg)
        .into_iter()
        .filter(|variable| variable.rules.contains("required") && variable.default_value.is_empty())
        .map(|variable| variable.env_variable)
        .collect()
}

/// Builds the environment for installation and runtime. Reserved variables are
/// always derived from the build, never from user input.
pub fn build_environment(
    egg: &Egg,
    overrides: &BTreeMap<String, String>,
    port: i32,
    ip: &str,
    memory_mb: i32,
    disk_mb: i32,
    server_uuid: &str,
) -> BTreeMap<String, String> {
    let mut environment = BTreeMap::new();
    for variable in variables_of(egg) {
        environment.insert(variable.env_variable, variable.default_value);
    }
    for (key, value) in overrides {
        environment.insert(key.clone(), value.clone());
    }
    environment.insert("SERVER_PORT".into(), port.to_string());
    environment.insert("SERVER_IP".into(), ip.to_string());
    environment.insert("SERVER_MEMORY".into(), memory_mb.to_string());
    environment.insert("SERVER_DISK".into(), disk_mb.to_string());
    environment.insert("SERVER_UUID".into(), server_uuid.to_string());
    environment
}

/// Egg payload sent to the daemon. Config and scripts are already normalised
/// objects, so the node never has to guess about string encoded JSON.
pub fn runtime_payload(egg: &Egg) -> Value {
    json!({
        "name": egg.name,
        "startup": egg.startup,
        "config": egg.config,
        "scripts": egg.scripts,
        "file_denylist": egg.file_denylist,
        "features": egg.features,
    })
}

/// Builds a Pterodactyl-compatible export document from the typed row,
/// preserving every unknown field from the original import.
pub fn export_document(egg: &Egg) -> Value {
    let mut document = if egg.raw.is_object() {
        egg.raw.clone()
    } else {
        json!({})
    };
    let object = document.as_object_mut().expect("object");
    object.insert("name".into(), json!(egg.name));
    object.insert("author".into(), json!(egg.author));
    object.insert("description".into(), json!(egg.description));
    object.insert("features".into(), egg.features.clone());
    object.insert("docker_images".into(), json!(docker_images(egg)));
    object.insert("file_denylist".into(), egg.file_denylist.clone());
    object.insert("startup".into(), json!(egg.startup));
    object.insert("scripts".into(), egg.scripts.clone());
    object.insert("variables".into(), json!(variables_of(egg)));
    object.insert("meta".into(), egg.meta.clone());
    if !object.contains_key("_comment") {
        object.insert(
            "_comment".into(),
            json!("Exported from Blooming Panel. Compatible with Pterodactyl v2 eggs."),
        );
    }

    // Pterodactyl eggs encode these values as JSON strings. Always emit the
    // string form so exports from edited eggs are still accepted by the
    // existing Pterodactyl importer, which expects strings here.
    let encoded_keys = ["files", "startup", "logs"];
    let mut config = egg.config.clone();
    if let Some(config_object) = config.as_object_mut() {
        for key in encoded_keys {
            if let Some(value) = config_object.get(key) {
                if value.is_object() || value.is_array() {
                    config_object.insert(key.into(), Value::String(value.to_string()));
                }
            }
        }
    }
    object.insert("config".into(), config);
    document
}

/// Best-effort category for a freshly imported egg. Administrators can
/// override it; this only decides the default select value.
pub fn suggest_category(name: &str, tags: &[String]) -> &'static str {
    let haystack = format!("{} {}", name, tags.join(" ")).to_lowercase();
    let rules: [(&str, &[&str]); 6] = [
        (
            "Minecraft",
            &[
                "minecraft",
                "paper",
                "spigot",
                "bukkit",
                "forge",
                "fabric",
                "bedrock",
                "bungee",
                "velocity",
                "purpur",
            ],
        ),
        ("Bots", &["discord", "bot", "redbot", "jmusic", "aoede"]),
        (
            "Databases",
            &[
                "database", "mariadb", "mysql", "mongodb", "postgres", "redis", "sqlite",
            ],
        ),
        ("Voice", &["teamspeak", "mumble", "lavalink", "voice"]),
        (
            "Applications",
            &[
                "node", "python", "nodejs", "deno", "bun", "flask", "django", "generic",
            ],
        ),
        (
            "Other",
            &["fivem", "rust", "valheim", "terraria", "arma", "steamcmd"],
        ),
    ];
    for (category, keywords) in rules {
        if keywords.iter().any(|keyword| haystack.contains(keyword)) {
            return category;
        }
    }
    "Other"
}

/// Splits a collection payload (array of eggs, `{eggs: [...]}` or a Pterodactyl
/// index) into individual documents while preserving their order.
pub fn split_collection(document: Value) -> Vec<Value> {
    match document {
        Value::Array(items) => items,
        Value::Object(object) => {
            if let Some(Value::Array(items)) = object.get("eggs") {
                items.clone()
            } else if object.contains_key("name") && object.contains_key("startup") {
                vec![Value::Object(object)]
            } else {
                Vec::new()
            }
        }
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_str(raw: &str) -> ParsedEgg {
        parse(serde_json::from_str(raw).expect("json")).expect("valid egg")
    }

    #[test]
    fn decodes_string_encoded_config() {
        let egg = parse_str(
            r#"{
                "name": "Paper", "author": "a", "startup": "java -jar {{SERVER_JARFILE}}",
                "docker_images": {"Java 21": "eclipse-temurin:21"},
                "config": {"files": "{\"server.properties\":{\"parser\":\"properties\",\"find\":{\"server-port\":\"{{server.build.default.port}}\"}}}",
                           "startup": "{\"done\":\"Done\"}", "stop": "stop"},
                "scripts": {"installation": {"script": "echo hi", "container": "img", "entrypoint": "bash"}},
                "variables": [{"name":"Jar","env_variable":"SERVER_JARFILE","default_value":"server.jar","rules":"required|string","user_viewable":true,"user_editable":true}]
            }"#,
        );
        assert!(egg.config["files"].is_object());
        assert_eq!(egg.config["startup"]["done"], "Done");
        let script = install_script_row(&egg);
        assert_eq!(script.container.as_deref(), Some("img"));
    }

    #[test]
    fn rejects_broken_documents_with_all_errors() {
        let errors = parse(json!({"name": "", "docker_images": {}, "startup": 12})).unwrap_err();
        assert!(errors.len() >= 3, "{errors:?}");
    }

    #[test]
    fn renders_both_placeholder_styles() {
        let mut env = BTreeMap::new();
        env.insert("SERVER_JARFILE".into(), "paper.jar".into());
        env.insert("SERVER_PORT".into(), "25565".into());
        let ctx = RenderContext {
            environment: &env,
            port: 25565,
            ip: "0.0.0.0",
            memory_mb: 1024,
            disk_mb: 4096,
            cpu_percent: 200,
        };
        let (rendered, missing) = render(
            "java -jar {{ SERVER_JARFILE }} --port {{server.build.default.port}} {{server.build.env.SERVER_PORT}}",
            &ctx,
        );
        assert!(missing.is_empty());
        assert_eq!(rendered, "java -jar paper.jar --port 25565 25565");
    }

    fn install_script_row(egg: &ParsedEgg) -> InstallScript {
        let installation = egg.scripts.get("installation").unwrap();
        InstallScript {
            script: installation["script"].as_str().unwrap().to_string(),
            container: installation["container"].as_str().map(str::to_string),
            entrypoint: installation["entrypoint"].as_str().map(str::to_string),
        }
    }
}

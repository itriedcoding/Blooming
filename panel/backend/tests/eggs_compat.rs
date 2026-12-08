use std::collections::BTreeMap;
use std::path::PathBuf;

use blooming_panel::eggs::{self, RenderContext};
use blooming_panel::models::Egg;
use chrono::Utc;
use serde_json::{json, Value};
use uuid::Uuid;

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/eggs")
}

fn fixtures() -> Vec<(String, Value)> {
    let dir = fixtures_dir();
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap_or_else(|err| panic!("fixtures directory {}: {err}", dir.display()))
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.extension().map(|ext| ext == "json").unwrap_or(false))
        .collect();
    files.sort();
    assert!(
        files.len() >= 8,
        "expected at least 8 real eggs in {}, found {}",
        dir.display(),
        files.len()
    );

    files
        .into_iter()
        .map(|path| {
            let raw = std::fs::read_to_string(&path).expect("read fixture");
            let document: Value = serde_json::from_str(&raw)
                .unwrap_or_else(|err| panic!("{} is not valid JSON: {err}", path.display()));
            (
                path.file_name().unwrap().to_string_lossy().to_string(),
                document,
            )
        })
        .collect()
}

fn egg_model(parsed: &eggs::ParsedEgg) -> Egg {
    Egg {
        id: Uuid::new_v4(),
        uuid: Uuid::new_v4(),
        name: parsed.name.clone(),
        description: parsed.description.clone(),
        author: parsed.author.clone(),
        category_id: None,
        collection_id: None,
        features: parsed.features.clone(),
        docker_images: json!(parsed.docker_images),
        file_denylist: json!(parsed.file_denylist),
        startup: parsed.startup.clone(),
        config: parsed.config.clone(),
        scripts: parsed.scripts.clone(),
        variables: json!(parsed.variables),
        meta: parsed.meta.clone(),
        raw: parsed.raw.clone(),
        content_hash: eggs::content_hash(parsed),
        source: "fixture".into(),
        source_url: None,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    }
}

#[test]
fn parses_every_real_egg() {
    for (file, document) in fixtures() {
        let parsed = eggs::parse(document.clone())
            .unwrap_or_else(|errors| panic!("{file} failed to parse: {errors:?}"));
        assert!(!parsed.name.trim().is_empty(), "{file}: missing name");
        assert!(!parsed.startup.trim().is_empty(), "{file}: missing startup");
        assert!(!parsed.docker_images.is_empty(), "{file}: no docker images");
        let script = eggs::install_script(&egg_model(&parsed));
        assert!(script.is_some(), "{file}: no installation script");
        let script = script.unwrap();
        assert!(!script.script.trim().is_empty(), "{file}: empty script");
        assert!(
            script
                .container
                .as_deref()
                .map(|c| !c.trim().is_empty())
                .unwrap_or(true),
            "{file}: empty install container"
        );
        assert_eq!(parsed.raw["name"], document["name"]);
        println!(
            "{file}: {} ({} variables, {} images)",
            parsed.name,
            parsed.variables.len(),
            parsed.docker_images.len()
        );
    }
}

#[test]
fn normalises_string_encoded_config() {
    let (_, document) = fixtures()
        .into_iter()
        .find(|(file, _)| file.contains("paper"))
        .expect("paper fixture");
    let parsed = eggs::parse(document).expect("paper parses");

    assert!(parsed.config["files"].is_object());
    let properties = parsed.config["files"]
        .get("server.properties")
        .expect("server.properties definition");
    assert_eq!(properties["parser"], "properties");
    assert!(parsed.config["startup"].is_object());
    assert!(parsed.config["startup"]["done"].is_string());
    assert_eq!(eggs::stop_command(&egg_model(&parsed)), "stop");
}

#[test]
fn export_round_trips_without_losing_fields() {
    for (file, mut document) in fixtures() {
        if let Some(object) = document.as_object_mut() {
            object.insert("x-blooming-unknown".into(), json!({ "nested": [1, 2, 3] }));
        }
        let parsed = eggs::parse(document).expect("parse");
        let egg = egg_model(&parsed);
        let exported = eggs::export_document(&egg);

        assert_eq!(
            exported["x-blooming-unknown"],
            json!({ "nested": [1, 2, 3] }),
            "{file}: unknown top-level field was dropped"
        );
        assert!(
            exported.get("_comment").is_some(),
            "{file}: _comment dropped"
        );

        let reparsed = eggs::parse(exported.clone())
            .unwrap_or_else(|errors| panic!("{file}: exported egg does not re-parse: {errors:?}"));
        assert_eq!(
            eggs::content_hash(&reparsed),
            eggs::content_hash(&parsed),
            "{file}: export changed the egg content"
        );
        assert_eq!(reparsed.variables.len(), parsed.variables.len());
        assert_eq!(reparsed.docker_images, parsed.docker_images);

        // Pterodactyl expects config sections as JSON strings.
        assert!(
            exported["config"]["files"].is_string(),
            "{file}: config.files must be string encoded for Pterodactyl"
        );
    }
}

#[test]
fn preserves_variable_extensions() {
    let (_, document) = fixtures()
        .into_iter()
        .find(|(file, _)| file.contains("five-m"))
        .expect("fivem fixture");
    let parsed = eggs::parse(document).expect("fivem parses");
    let license = parsed
        .variables
        .iter()
        .find(|variable| variable.env_variable == "FIVEM_LICENSE")
        .expect("license variable");
    assert_eq!(license.field_type.as_deref(), Some("text"));
    assert!(license.rules.contains("max:33"));

    let egg = egg_model(&parsed);
    let exported = eggs::export_document(&egg);
    let variables = exported["variables"].as_array().expect("variables");
    let license = variables
        .iter()
        .find(|variable| variable["env_variable"] == "FIVEM_LICENSE")
        .expect("exported license");
    assert_eq!(license["field_type"], "text");
}

#[test]
fn startup_placeholders_are_resolvable() {
    for (file, document) in fixtures() {
        let parsed = eggs::parse(document).expect("parse");
        let mut environment: BTreeMap<String, String> = parsed
            .variables
            .iter()
            .map(|variable| {
                (
                    variable.env_variable.clone(),
                    variable.default_value.clone(),
                )
            })
            .collect();

        let mut rendered = String::new();
        for _ in 0..4 {
            let context = RenderContext {
                environment: &environment,
                port: 25565,
                ip: "0.0.0.0",
                memory_mb: 2048,
                disk_mb: 8192,
                cpu_percent: 200,
            };
            let (output, missing) = eggs::render(&parsed.startup, &context);
            rendered = output;
            if missing.is_empty() {
                break;
            }
            for name in missing {
                environment.insert(name, "value".into());
            }
        }
        assert!(
            !rendered.contains("{{"),
            "{file}: unresolved startup placeholders remain: {rendered}"
        );
        assert!(!rendered.trim().is_empty(), "{file}: empty startup");
    }
}

#[test]
fn reports_required_variables_without_defaults() {
    let (_, document) = fixtures()
        .into_iter()
        .find(|(file, _)| file.contains("five-m"))
        .expect("fivem fixture");
    let parsed = eggs::parse(document).expect("parse");
    let egg = egg_model(&parsed);
    let required = eggs::required_variables(&egg);
    assert!(
        required.contains(&"FIVEM_LICENSE".to_string()),
        "expected FIVEM_LICENSE to be required, got {required:?}"
    );
}

#[test]
fn rejects_malformed_documents_with_all_errors() {
    let errors = eggs::parse(json!({
        "name": "",
        "docker_images": [],
        "startup": 42,
        "variables": [ { "env_variable": "BAD-NAME" }, { "env_variable": "BAD-NAME" } ]
    }))
    .unwrap_err();
    assert!(errors.len() >= 4, "expected several errors, got {errors:?}");
    assert!(errors.iter().any(|error| error.contains("name")));
    assert!(errors.iter().any(|error| error.contains("startup")));
}

#[test]
fn accepts_array_docker_images_and_scalar_defaults() {
    let parsed = eggs::parse(json!({
        "name": "Custom",
        "author": "tester",
        "startup": "run {{PORT}}",
        "docker_images": ["alpine:3.20"],
        "variables": [
            { "env_variable": "PORT", "default_value": 8080, "rules": "required|integer", "user_viewable": true, "user_editable": true }
        ],
        "scripts": { "installation": { "script": "echo install", "container": "alpine:3.20", "entrypoint": "sh" } }
    }))
    .expect("array images parse");
    assert_eq!(parsed.docker_images["alpine:3.20"], "alpine:3.20");
    assert_eq!(parsed.variables[0].default_value, "8080");
    assert_eq!(parsed.variables[0].env_variable, "PORT");
}

#[test]
fn splits_collections() {
    let single = json!({ "name": "A", "startup": "run" });
    assert_eq!(eggs::split_collection(single).len(), 1);

    let collection = json!({ "eggs": [ { "name": "A" }, { "name": "B" } ] });
    assert_eq!(eggs::split_collection(collection).len(), 2);

    assert!(eggs::split_collection(json!({ "something": true })).is_empty());
}

#[test]
fn content_hash_is_stable() {
    let (_, document) = fixtures().remove(0);
    let first = eggs::parse(document.clone()).expect("parse");
    let second = eggs::parse(document).expect("parse");
    assert_eq!(eggs::content_hash(&first), eggs::content_hash(&second));

    let mut different = first.clone();
    different.startup.push_str(" --changed");
    assert_ne!(eggs::content_hash(&first), eggs::content_hash(&different));
}

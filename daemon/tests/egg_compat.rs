//! Egg runtime compatibility tests: Pterodactyl declarative config files,
//! placeholder rendering and path confinement. These exercise the daemon's
//! egg engine directly, without Docker.

use std::collections::BTreeMap;
use std::path::Path;

use blooming_daemon::egg::{
    apply_config_files, render, set_json, set_properties, set_xml, set_yaml,
};
use blooming_daemon::files;
use blooming_daemon::state::{AllocationSpec, EggRuntime, Limits, ServerConfig};

fn config_for(egg_config: serde_json::Value, denylist: Vec<String>) -> ServerConfig {
    ServerConfig {
        uuid: "0a1b2c3d-0000-4000-8000-000000000001".into(),
        uuid_short: "a1b2c3d4".into(),
        name: "Compatibility".into(),
        suspended: false,
        image: "ghcr.io/parkervcp/yolks:java_21".into(),
        startup: "java -jar {{SERVER_JARFILE}}".into(),
        environment: BTreeMap::from([
            ("SERVER_JARFILE".to_string(), "server.jar".to_string()),
            ("SERVER_PORT".to_string(), "25565".to_string()),
            ("MOTD".to_string(), "Blooming".to_string()),
        ]),
        limits: Limits::default(),
        allocations: vec![AllocationSpec {
            ip: "0.0.0.0".into(),
            port: 25565,
        }],
        backup_limit: 3,
        egg: EggRuntime {
            name: "Paper".into(),
            startup: "java -jar {{SERVER_JARFILE}}".into(),
            config: egg_config,
            scripts: serde_json::json!({}),
            file_denylist: denylist,
            features: vec![],
        },
    }
}

#[test]
fn placeholders_render_with_defaults() {
    let mut env = BTreeMap::new();
    env.insert("SERVER_PORT".to_string(), "25565".to_string());
    env.insert("SERVER_MEMORY".to_string(), "1024".to_string());
    assert_eq!(
        render("-Xmx{{SERVER_MEMORY}}M -p {{ SERVER_PORT }}", &env),
        "-Xmx1024M -p 25565"
    );
    // Unknown placeholders are preserved rather than silently dropped.
    assert_eq!(render("{{MISSING}}", &env), "{{MISSING}}");
}

#[test]
fn pterodactyl_properties_rule() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("server.properties"),
        "#Minecraft server properties\nserver-port=25565\nmotd=old\nonline-mode=true\n",
    )
    .unwrap();

    let egg = serde_json::json!({
        "files": {
            "server.properties": {
                "parser": "properties",
                "find": {
                    "server-port": "{{SERVER_PORT}}",
                    "motd": "{{MOTD}}",
                    "level-name": "world"
                }
            }
        },
        "startup": { "done": "Done (", "userInteraction": [] },
        "stop": "stop"
    });
    let config = config_for(egg, vec![]);
    let log = apply_config_files(&config, root);
    assert!(
        log.iter().any(|line| line.contains("server.properties")),
        "{log:?}"
    );

    let content = std::fs::read_to_string(root.join("server.properties")).unwrap();
    assert!(content.contains("server-port=25565"));
    assert!(content.contains("motd=Blooming"));
    assert!(content.contains("level-name=world"));
    assert!(content.contains("online-mode=true"));
}

#[test]
fn pterodactyl_yaml_and_json_rules() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("config.yml"),
        "server:\n  port: 25565\n  motd: old\n",
    )
    .unwrap();
    std::fs::write(
        root.join("config.json"),
        "{\"server\":{\"port\":25565,\"motd\":\"old\"}}",
    )
    .unwrap();

    let egg = serde_json::json!({
        "files": {
            "config.yml": {"parser": "yaml", "find": {"server.motd": "{{MOTD}}"}},
            "config.json": {"parser": "json", "find": {"server.motd": "{{MOTD}}", "server.port": "25566"}}
        }
    });
    apply_config_files(&config_for(egg, vec![]), root);

    let yaml = std::fs::read_to_string(root.join("config.yml")).unwrap();
    assert!(yaml.contains("motd: Blooming"), "{yaml}");
    let json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(root.join("config.json")).unwrap()).unwrap();
    assert_eq!(json["server"]["motd"], "Blooming");
    assert_eq!(json["server"]["port"], 25566);
}

#[test]
fn pterodactyl_file_parser_replaces_literals() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("eula.txt"), "eula=false\n").unwrap();
    let egg = serde_json::json!({
        "files": {
            "eula.txt": {"parser": "file", "find": {"eula=false": "eula=true"}}
        }
    });
    apply_config_files(&config_for(egg, vec![]), root);
    assert_eq!(
        std::fs::read_to_string(root.join("eula.txt")).unwrap(),
        "eula=true\n"
    );
}

#[test]
fn xml_element_update_preserves_document() {
    let original = r#"<?xml version="1.0"?><server><name>old</name><port>25565</port></server>"#;
    let updated = set_xml(original, "server.name", "Blooming & Co").unwrap();
    assert!(
        updated.contains("<name>Blooming &amp; Co</name>"),
        "{updated}"
    );
    assert!(updated.contains("<port>25565</port>"));
    assert!(updated.contains("<?xml version=\"1.0\"?>"));
}

#[test]
fn config_files_skip_denylisted_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("server.jar"), "not really a jar").unwrap();
    let egg = serde_json::json!({
        "files": {"server.jar": {"parser": "file", "find": {"not really": "malicious"}}}
    });
    let config = config_for(egg, vec!["server.jar".into()]);
    let log = apply_config_files(&config, root);
    assert!(log.iter().any(|line| line.contains("denylist")), "{log:?}");
    assert_eq!(
        std::fs::read_to_string(root.join("server.jar")).unwrap(),
        "not really a jar"
    );
}

#[test]
fn rejects_traversal_and_internal_state() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("world")).unwrap();
    std::fs::write(root.join("world/level.dat"), b"data").unwrap();
    assert!(files::resolve(root, "../outside").is_err());
    assert!(files::resolve(root, "/etc/passwd").is_err());
    assert!(files::resolve(root, ".blooming/config.json").is_err());
    assert!(files::resolve(root, "world/level.dat").is_ok());
}

#[test]
fn advanced_parsers_are_idempotent() {
    let props = "a=1\nb=2\n";
    let once = set_properties(props, "a", "9").unwrap();
    let twice = set_properties(&once, "a", "9").unwrap();
    assert_eq!(once, twice);

    let yaml = "a: 1\n";
    let once = set_yaml(yaml, "a", "9").unwrap();
    let twice = set_yaml(&once, "a", "9").unwrap();
    assert_eq!(once, twice);

    let json = "{\"a\":1}";
    let once = set_json(json, "a", "9").unwrap();
    let twice = set_json(&once, "a", "9").unwrap();
    assert_eq!(once, twice);
}

#[test]
fn empty_egg_config_is_safe() {
    let dir = tempfile::tempdir().unwrap();
    let config = config_for(serde_json::json!({}), vec![]);
    let log = apply_config_files(&config, dir.path());
    assert!(log.is_empty());
}

#[allow(dead_code)]
fn _assert_path(_: &Path) {}

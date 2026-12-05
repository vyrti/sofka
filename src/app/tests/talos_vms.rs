use super::*;
use crate::app::talos_vms::{BLOCKED, Snapshot, TalosNode, row};

fn detected(app: &mut App, result: Result<bool, String>) {
    app.handle_msg(Msg::TalosProbe {
        epoch: app.context_epoch,
        result,
    });
}

fn talos_app() -> (App, Receiver<Msg>) {
    let (mut app, rx) = resource_cycle_app();
    detected(&mut app, Ok(true));
    (app, rx)
}

fn vm(name: &str, stage: &str, power: &str) -> DynamicObject {
    let node = TalosNode {
        name: "talos-1".into(),
        address: "10.0.0.1".parse().unwrap(),
    };
    let status = json!({
        "node": "10.0.0.1",
        "metadata": {"id": name, "created": "2026-12-05T15:33:02Z"},
        "spec": {"stage": stage, "powerState": power, "addresses": ["10.77.0.10/24"]},
    });
    let spec = json!({
        "node": "10.0.0.1",
        "metadata": {"id": name, "created": "2026-12-05T15:33:02Z"},
        "spec": {"cpu": {"count": 2}, "memory": {"size": 2_147_483_648u64},
                 "cloudInit": {"pool": "vms", "userData": "#cloud-config\npassword: hunter2"}},
    });
    row(&node, name, Some(&status), Some(&spec))
}

/// Feed one read through the path the read task takes.
fn read(app: &mut App, rows: Vec<DynamicObject>, warnings: &[&str]) {
    let claim = current_claim(app);
    app.handle_msg(Msg::TalosVms {
        generation: app.generation,
        claim,
        snapshot: Box::new(Snapshot {
            rows,
            nodes: 1,
            warnings: warnings.iter().map(|w| w.to_string()).collect(),
        }),
    });
}

fn names(app: &App) -> Vec<String> {
    app.rows()
        .iter()
        .map(|o| o.metadata.name.clone().unwrap_or_default())
        .collect()
}

fn suggests_vm(app: &mut App) -> bool {
    app.handle_key(press(KeyCode::Char(':'))).unwrap();
    for c in "vm".chars() {
        app.handle_key(press(KeyCode::Char(c))).unwrap();
    }
    let offered = app.cmd_suggestions.iter().any(|s| s.label == "vm");
    app.handle_key(press(KeyCode::Esc)).unwrap();
    offered
}

#[tokio::test]
async fn vm_lists_talos_virtual_machines_and_shows_one_as_yaml() {
    let (mut app, _rx) = talos_app();
    type_resource_query(&mut app, "vm");
    assert!(app.talos_vms_active());
    assert_eq!(app.list_title(), "vm");
    assert_eq!(
        app.display_headers()[..],
        [
            "NAME",
            "NODE",
            "STATUS",
            "CPU",
            "MEMORY",
            "ADDRESSES",
            "ERROR",
            "AGE"
        ]
    );
    assert_eq!(app.flash, "reading Talos VMs…");
    assert!(!app.store.synced);

    read(
        &mut app,
        vec![vm("web", "ready", "running"), vm("db", "error", "stopped")],
        &[],
    );
    assert!(app.store.synced);
    assert_eq!(names(&app), ["db", "web"]);
    assert_eq!(app.flash, "2 VMs on 1 Talos node");
    assert!(!app.flash_err);
    let screen = screen_text(&mut app, 140, 20);
    assert!(screen.contains("○ snapshot"), "{screen}");
    assert!(screen.contains("talos-1"), "{screen}");
    assert!(
        screen.contains("Running") && screen.contains("Error"),
        "{screen}"
    );
    assert!(screen.contains("2.0Gi"), "{screen}");

    app.handle_key(press(KeyCode::Char('j'))).unwrap();
    app.handle_key(press(KeyCode::Enter)).unwrap();
    assert_eq!(app.mode, Mode::Detail);
    assert_eq!(app.detail.title, "web — Talos VM");
    let yaml = app
        .detail
        .lines
        .iter()
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");
    assert!(yaml.contains("node: talos-1"), "{yaml}");
    assert!(yaml.contains("powerState: running"), "{yaml}");
    assert!(yaml.contains("userData: <redacted>"), "{yaml}");
    assert!(!yaml.contains("hunter2"), "{yaml}");
    app.handle_key(press(KeyCode::Esc)).unwrap();
    assert_eq!(app.mode, Mode::Table);

    app.handle_key(press(KeyCode::Char('y'))).unwrap();
    assert_eq!(app.mode, Mode::Detail);
    assert_eq!(app.detail.title, "web — Talos VM");
}

#[tokio::test]
async fn vm_rows_refuse_kubernetes_object_keys_and_read_again_on_r() {
    let (mut app, _rx) = talos_app();
    type_resource_query(&mut app, "vm");
    read(&mut app, vec![vm("web", "ready", "running")], &[]);

    for key in ['d', 'e', 's', 'l'] {
        app.handle_key(press(KeyCode::Char(key))).unwrap();
        assert_eq!(app.mode, Mode::Table);
        assert_eq!(app.flash, BLOCKED);
        assert!(app.flash_err);
    }
    app.handle_key(ctrl(KeyCode::Char('d'))).unwrap();
    assert_eq!(app.flash, BLOCKED);
    assert!(app.pending.is_none());

    let generation = app.generation;
    app.handle_key(press(KeyCode::Char('r'))).unwrap();
    assert!(app.generation > generation);
    assert_eq!(app.flash, "reading Talos VMs…");
    assert_eq!(names(&app), ["web"], "rows stay until the new read is in");
    read(
        &mut app,
        vec![vm("api", "pending", "running")],
        &["10.0.0.9: connection refused"],
    );
    assert_eq!(names(&app), ["api"]);
    assert_eq!(
        app.flash,
        "1 VM on 1 Talos node · 10.0.0.9: connection refused"
    );
    assert!(app.flash_err);
    assert!(screen_text(&mut app, 140, 20).contains("Pending"));
}

#[tokio::test]
async fn vm_is_only_offered_on_a_talos_cluster() {
    for (result, message) in [
        (None, "still checking whether this cluster runs Talos"),
        (
            Some(Ok(false)),
            "vm lists Talos VMs; no node here runs Talos",
        ),
        (
            Some(Err("nodes is forbidden".to_string())),
            "could not check for Talos nodes: nodes is forbidden",
        ),
    ] {
        let (mut app, _rx) = resource_cycle_app();
        app.switch_kind_ns("pods", Some("checkout"));
        if let Some(result) = result {
            detected(&mut app, result);
        }
        assert!(!suggests_vm(&mut app));
        type_resource_query(&mut app, "vm");
        assert!(!app.talos_vms_active());
        assert_eq!(app.kind_plural, "pods");
        assert_eq!(app.flash, message);
        assert!(app.flash_err);
    }

    let (mut app, _rx) = talos_app();
    assert!(suggests_vm(&mut app));
}

#[tokio::test]
async fn a_probe_from_an_earlier_connection_is_ignored() {
    let (mut app, _rx) = resource_cycle_app();
    app.handle_msg(Msg::TalosProbe {
        epoch: app.context_epoch.wrapping_add(1),
        result: Ok(true),
    });
    type_resource_query(&mut app, "vm");
    assert!(!app.talos_vms_active());
    assert_eq!(app.flash, "still checking whether this cluster runs Talos");
}

#[tokio::test]
async fn vm_asked_for_before_the_probe_answers_opens_when_it_does() {
    let (mut app, _rx) = resource_cycle_app();
    app.switch_kind_ns("pods", Some("checkout"));
    app.start_talos_probe();
    type_resource_query(&mut app, "vm");
    assert!(!app.talos_vms_active());
    assert_eq!(app.flash, "checking whether this cluster runs Talos…");
    assert!(!app.flash_err);
    detected(&mut app, Ok(true));
    assert!(app.talos_vms_active());
    assert_eq!(app.flash, "reading Talos VMs…");

    // Another view opened meanwhile: the answer no longer moves the user.
    let (mut app, _rx) = resource_cycle_app();
    app.switch_kind_ns("pods", Some("checkout"));
    app.start_talos_probe();
    type_resource_query(&mut app, "vm");
    app.handle_key(press(KeyCode::Tab)).unwrap();
    assert_eq!(app.kind_plural, "services");
    detected(&mut app, Ok(true));
    assert_eq!(app.kind_plural, "services");

    // Launched straight into `vm` on a cluster without Talos: pods, and why.
    let (mut app, _rx) = resource_cycle_app();
    app.start_talos_probe();
    app.switch_kind("vm");
    assert!(app.kind.is_none());
    detected(&mut app, Ok(false));
    assert_eq!(app.kind_plural, "pods");
    assert_eq!(app.flash, "vm lists Talos VMs; no node here runs Talos");
}

#[tokio::test]
async fn tab_cycle_ends_with_vms_on_a_talos_cluster() {
    let (mut app, _rx) = talos_app();
    app.switch_kind_ns("persistentvolumeclaims", Some("checkout"));
    app.handle_key(press(KeyCode::Tab)).unwrap();
    assert!(app.talos_vms_active());
    assert_eq!(app.namespace, "checkout");
    app.handle_key(press(KeyCode::Tab)).unwrap();
    assert_eq!(app.kind_plural, "pods");
    assert_eq!(app.namespace, "checkout");
    app.handle_key(KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT))
        .unwrap();
    assert!(app.talos_vms_active());
    app.handle_key(KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT))
        .unwrap();
    assert_eq!(app.kind_plural, "persistentvolumeclaims");

    let (mut app, _rx) = resource_cycle_app();
    detected(&mut app, Ok(false));
    app.switch_kind_ns("persistentvolumeclaims", Some("checkout"));
    app.handle_key(press(KeyCode::Tab)).unwrap();
    assert_eq!(app.kind_plural, "pods");
}

#[tokio::test]
async fn view_history_returns_to_the_vm_view() {
    let (mut app, _rx) = talos_app();
    type_resource_query(&mut app, "vm");
    type_resource_query(&mut app, "pods");
    assert_eq!(app.kind_plural, "pods");
    app.handle_key(press(KeyCode::Char('['))).unwrap();
    assert!(app.talos_vms_active());
    assert!(app.flash.contains("Talos VMs"), "{}", app.flash);
}

#[tokio::test]
async fn a_custom_resource_named_vm_keeps_its_name() {
    let (mut app, _rx) = talos_app();
    app.cluster
        .register_kind("kubevirt.io", "VirtualMachine", "virtualmachines", true);
    app.cluster.add_aliases(&HashMap::from([(
        "vm".to_string(),
        "virtualmachines".to_string(),
    )]));
    type_resource_query(&mut app, "vm");
    assert_eq!(app.kind_plural, "virtualmachines");
    assert!(!app.talos_vms_active());
}

#[tokio::test]
async fn talos_config_follows_the_resolved_config() {
    let (mut app, _rx) = test_app();
    let resolved = crate::config::Resolved {
        config: toml::from_str("[talos]\ntalosconfig = \"~/tc\"\ncontext = \"prod\"\n").unwrap(),
        skin_override: None,
        warnings: Vec::new(),
    };
    app.apply_config(resolved, ConfigApplyMode::Reload);
    assert_eq!(
        app.talos.config,
        crate::config::TalosConfig {
            talosconfig: Some("~/tc".into()),
            context: Some("prod".into()),
        }
    );
}

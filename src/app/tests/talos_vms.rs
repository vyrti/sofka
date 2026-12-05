use super::*;
use crate::app::talos_vms::{BLOCKED, Machine, Snapshot, TalosNode, row};
use std::sync::{Arc, Mutex};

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
    let disk = json!({
        "node": "10.0.0.1",
        "metadata": {"id": format!("{name}/system@1")},
        "spec": {"virtualMachine": name, "name": "system", "phase": "ready"},
    });
    let mut spec = spec;
    spec["spec"]["disks"] = json!([{"name": "system", "size": 1_073_741_824u64,
                                    "format": "qcow2", "pool": "vms"}]);
    row(
        &node,
        name,
        &Machine {
            status: Some(&status),
            spec: Some(&spec),
            disks: vec![&disk],
            ..Machine::default()
        },
    )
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
            target: crate::app::talos_vms::Target {
                command: "talosctl".into(),
                talosconfig: Some("/home/me/talosconfig".into()),
                context: Some("prod".into()),
            },
            client: None,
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

    for key in ['a', 'u', 'T', 'E'] {
        app.handle_key(press(KeyCode::Char(key))).unwrap();
        assert_eq!(app.mode, Mode::Table, "{key}");
        assert_eq!(app.flash, BLOCKED, "{key}");
        assert!(app.flash_err);
    }
    let declared = "Talos VMs are declared in the machine config: change or remove their VirtualMachineConfig with talosctl";
    app.handle_key(press(KeyCode::Char('e'))).unwrap();
    assert_eq!(app.flash, declared);
    app.handle_key(ctrl(KeyCode::Char('d'))).unwrap();
    assert_eq!(app.flash, declared);
    assert_eq!(app.mode, Mode::Table);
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
            command: None,
            talosconfig: Some("~/tc".into()),
            context: Some("prod".into()),
        }
    );
}

/// Every `talosctl` power request the app made, recorded instead of run.
type Ran = Arc<Mutex<Vec<Vec<String>>>>;

/// The `:vm` view with one VM read.
fn vm_view() -> (App, Receiver<Msg>, Ran) {
    let (mut app, rx) = talos_app();
    let ran = Arc::new(Mutex::new(Vec::new()));
    let seen = ran.clone();
    app.talos_runner = Arc::new(move |argv| {
        seen.lock().unwrap().push(argv);
        Box::pin(async { Ok(()) })
    });
    type_resource_query(&mut app, "vm");
    read(&mut app, vec![vm("web", "ready", "running")], &[]);
    (app, rx, ran)
}

const BASE: [&str; 4] = [
    "talosctl",
    "--talosconfig=/home/me/talosconfig",
    "--context=prod",
    "--nodes=10.0.0.1",
];

fn command(rest: &[&str]) -> Vec<String> {
    BASE.iter().chain(rest).map(|s| s.to_string()).collect()
}

#[tokio::test]
async fn s_attaches_to_the_serial_console_with_a_hint() {
    let (mut app, _rx, _) = vm_view();
    app.handle_key(press(KeyCode::Char('s'))).unwrap();
    match app.pending.take() {
        Some(Suspend::Console { argv, banner }) => {
            assert_eq!(argv, command(&["hypervisor", "console", "--", "web"]));
            assert_eq!(
                banner,
                "Serial console of web on talos-1: press Enter for a prompt, Ctrl-] to detach."
            );
        }
        _ => panic!("expected the serial console"),
    }
    let journal = app.journal.lines().join("\n");
    assert!(
        journal.contains("vm console") && journal.contains("web on talos-1"),
        "{journal}"
    );
}

#[tokio::test]
async fn the_console_obeys_read_only_mode_and_shell_guardrails() {
    let (mut app, _rx, _) = vm_view();
    app.readonly = true;
    app.handle_key(press(KeyCode::Char('s'))).unwrap();
    assert!(app.pending.is_none());
    assert!(app.flash_err);

    let (mut app, _rx, _) = vm_view();
    app.guardrails = vec![crate::config::Guardrail {
        actions: vec!["shell".into()],
        deny: true,
        reason: Some("no consoles here".into()),
        ..Default::default()
    }];
    app.handle_key(press(KeyCode::Char('s'))).unwrap();
    assert!(app.pending.is_none());
    assert!(app.flash.contains("no consoles here"), "{}", app.flash);
}

#[tokio::test]
async fn l_follows_the_serial_log() {
    let (mut app, _rx, _) = vm_view();
    app.handle_key(press(KeyCode::Char('l'))).unwrap();
    assert_eq!(app.mode, Mode::Logs);
    assert_eq!(app.logs.view.title, "web — serial log");
    match &app.logs.source {
        Some(LogSource::TalosVm { vm, target }) => {
            assert_eq!(vm.name, "web");
            assert_eq!(vm.node, "talos-1");
            assert_eq!(target.context.as_deref(), Some("prod"));
        }
        other => panic!("expected the serial log, got {other:?}"),
    }
    app.handle_msg(Msg::LogLines {
        generation: app.log_gen,
        lines: vec!["debian-nginx login: ".into()],
    });
    assert!(
        app.logs
            .view
            .lines
            .iter()
            .any(|l| l.contains("debian-nginx login:"))
    );
}

#[tokio::test]
async fn t_offers_power_and_runs_the_choice_after_confirming() {
    let (mut app, _rx, ran) = vm_view();
    app.handle_key(press(KeyCode::Char('t'))).unwrap();
    assert_eq!(app.mode, Mode::FluxMenu);
    assert_eq!(app.action_menu_subject(), "VM power");
    assert_eq!(
        app.action_menu_items(),
        [
            "Start",
            "Stop",
            "Force stop",
            "Reboot",
            "Force reboot",
            "Cancel"
        ]
    );
    app.handle_key(press(KeyCode::Down)).unwrap();
    app.handle_key(press(KeyCode::Enter)).unwrap();
    assert_eq!(app.mode, Mode::Confirm);
    assert_eq!(
        app.confirm_label,
        "Stop web on talos-1? The guest is asked to power off."
    );
    assert!(
        ran.lock().unwrap().is_empty(),
        "nothing runs before the answer"
    );
    app.handle_key(press(KeyCode::Char('y'))).unwrap();
    assert_eq!(app.mode, Mode::Table);
    assert_eq!(app.flash, "stopping web…");
    let claim = current_claim(&app);
    for _ in 0..50 {
        if !ran.lock().unwrap().is_empty() {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert_eq!(
        *ran.lock().unwrap(),
        [command(&[
            "hypervisor",
            "stop",
            "--graceful=true",
            "--",
            "web"
        ])]
    );
    assert!(app.journal.lines().iter().any(|l| l.contains("vm stop")));

    let generation = app.generation;
    app.handle_msg(Msg::TalosPower {
        epoch: app.context_epoch,
        claim,
        result: Ok("stop requested for web".into()),
    });
    assert!(app.generation > generation, "the VMs are read again");
    read(&mut app, vec![vm("web", "ready", "stopped")], &[]);
    assert_eq!(app.flash, "stop requested for web · 1 VM on 1 Talos node");
}

#[tokio::test]
async fn starting_needs_no_confirmation_and_failures_are_reported() {
    let (mut app, _rx, ran) = vm_view();
    app.handle_key(press(KeyCode::Char('t'))).unwrap();
    app.handle_key(press(KeyCode::Enter)).unwrap();
    assert_eq!(app.mode, Mode::Table);
    assert_eq!(app.flash, "starting web…");
    let claim = current_claim(&app);
    for _ in 0..50 {
        if !ran.lock().unwrap().is_empty() {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert_eq!(
        *ran.lock().unwrap(),
        [command(&["hypervisor", "start", "--", "web"])]
    );
    app.handle_msg(Msg::TalosPower {
        epoch: app.context_epoch,
        claim,
        result: Err("start failed for web: PermissionDenied".into()),
    });
    assert_eq!(app.flash, "start failed for web: PermissionDenied");
    assert!(app.flash_err);
}

#[tokio::test]
async fn power_obeys_read_only_mode_and_its_guardrail() {
    let (mut app, _rx, _) = vm_view();
    app.readonly = true;
    app.handle_key(press(KeyCode::Char('t'))).unwrap();
    assert_eq!(app.mode, Mode::Table);
    assert!(app.flash_err);

    let (mut app, _rx, ran) = vm_view();
    app.guardrails = vec![crate::config::Guardrail {
        actions: vec!["vm-power".into()],
        resources: vec!["vm".into()],
        deny: true,
        ..Default::default()
    }];
    app.handle_key(press(KeyCode::Char('t'))).unwrap();
    app.handle_key(press(KeyCode::Enter)).unwrap();
    assert_eq!(app.mode, Mode::Table);
    assert!(app.flash_err, "{}", app.flash);
    tokio::task::yield_now().await;
    assert!(ran.lock().unwrap().is_empty());
}

#[tokio::test]
async fn x_and_d_explain_and_describe_the_vm() {
    let (mut app, _rx, _) = vm_view();
    app.handle_key(press(KeyCode::Char('X'))).unwrap();
    assert_eq!(app.mode, Mode::Explain);
    assert_eq!(app.explain_title, "web — explain");
    let findings: Vec<&str> = app.explain_items.iter().map(|f| f.text.as_str()).collect();
    assert!(findings.contains(&"running, as wanted"), "{findings:?}");
    assert!(
        findings.contains(&"system: ready (1.0Gi qcow2)"),
        "{findings:?}"
    );
    app.handle_key(press(KeyCode::Esc)).unwrap();
    assert_eq!(app.mode, Mode::Table);

    type_resource_query(&mut app, "explain");
    assert_eq!(app.mode, Mode::Explain);
    app.handle_key(press(KeyCode::Esc)).unwrap();

    app.handle_key(press(KeyCode::Char('d'))).unwrap();
    assert_eq!(app.mode, Mode::Detail);
    assert_eq!(app.detail.title, "web — describe");
    let text = app
        .detail
        .lines
        .iter()
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        text.contains("Node:             talos-1 (10.0.0.1)"),
        "{text}"
    );
    assert!(text.contains("Status:           Running"), "{text}");
}

#[tokio::test]
async fn o_opens_the_vms_node() {
    let (mut app, _rx, _) = vm_view();
    app.cluster.register_kind("", "Node", "nodes", false);
    app.handle_key(press(KeyCode::Char('o'))).unwrap();
    assert_eq!(app.kind_plural, "nodes");
    assert_eq!(app.fields.as_deref(), Some("metadata.name=talos-1"));
}

/// Feed a read whose `talosctl` reported `version`.
fn read_with_client(app: &mut App, version: &str) {
    let claim = current_claim(app);
    let client = crate::app::talos_vms::Talosctl {
        path: "/opt/homebrew/bin/talosctl".into(),
        version: version.into(),
    };
    let mut warnings = Vec::new();
    if !client.has_vm_commands() {
        warnings.push(client.too_old());
    }
    app.handle_msg(Msg::TalosVms {
        generation: app.generation,
        claim,
        snapshot: Box::new(Snapshot {
            rows: vec![vnc_vm("web")],
            nodes: 1,
            warnings,
            target: crate::app::talos_vms::Target::default(),
            client: Some(client),
        }),
    });
}

fn vnc_vm(name: &str) -> DynamicObject {
    let mut row = vm(name, "ready", "running");
    row.data["talos"]["spec"]["console"] = json!({"serial": true, "vnc": true});
    row
}

#[tokio::test]
async fn an_old_talosctl_is_named_instead_of_failing_obscurely() {
    let too_old = "talosctl v1.14.7 at /opt/homebrew/bin/talosctl has no VM console, log, power, or VNC: install v1.15 or newer, or set [talos] command";
    let (mut app, _rx) = talos_app();
    type_resource_query(&mut app, "vm");
    read_with_client(&mut app, "v1.14.7");
    assert_eq!(app.flash, format!("1 VM on 1 Talos node · {too_old}"));
    assert!(app.flash_err);
    for key in ['s', 'l', 't', 'f'] {
        app.handle_key(press(KeyCode::Char(key))).unwrap();
        assert_eq!(app.mode, Mode::Table, "{key}");
        assert_eq!(app.flash, too_old, "{key}");
        assert!(app.pending.is_none());
    }
    assert!(app.port_forwards.is_empty());

    let (mut app, _rx) = talos_app();
    type_resource_query(&mut app, "vm");
    read_with_client(&mut app, "v1.15.0-beta.1");
    assert_eq!(app.flash, "1 VM on 1 Talos node");
    app.handle_key(press(KeyCode::Char('s'))).unwrap();
    assert!(matches!(app.pending, Some(Suspend::Console { .. })));
}

/// The VNC relays the app starts, recorded instead of run.
type Started = Arc<Mutex<Vec<Vec<String>>>>;

fn vnc_view(rows: Vec<DynamicObject>) -> (App, Receiver<Msg>, Started) {
    let (mut app, rx) = talos_app();
    let started = Arc::new(Mutex::new(Vec::new()));
    let seen = started.clone();
    app.talos_vnc_spawner = Arc::new(move |argv, state, vm, _tx| {
        seen.lock().unwrap().push(argv);
        let _ = state.send(crate::k8s::portforward::ForwardState::Active {
            pod: vm,
            remote_port: 5900,
        });
        tokio::spawn(std::future::pending())
    });
    // 5900 is taken, as by another viewer's relay.
    app.pf_port_binder = Arc::new(|_, port| {
        if port == 5900 {
            Err(std::io::ErrorKind::AddrInUse.into())
        } else {
            Ok(())
        }
    });
    type_resource_query(&mut app, "vm");
    read(&mut app, rows, &[]);
    (app, rx, started)
}

#[tokio::test]
async fn f_serves_the_vnc_console_as_a_port_forward() {
    let (mut app, _rx, started) = vnc_view(vec![vnc_vm("web")]);
    app.handle_key(press(KeyCode::Char('f'))).unwrap();
    assert_eq!(
        *started.lock().unwrap(),
        [command(&["hypervisor", "vnc", "--port=5901", "--", "web"])]
    );
    assert_eq!(
        app.flash,
        "VNC for web on talos-1 at 127.0.0.1:5901: point a VNC viewer there (vnc://127.0.0.1:5901); :pf stops it"
    );
    assert_eq!(app.port_forwards.len(), 1);
    assert_eq!(app.port_forwards[0].label(), "vm/web 5901:vnc");
    assert_eq!(app.port_forwards[0].local_port(), 5901);
    assert!(app.port_forwards[0].state().is_active());
    assert!(app.journal.lines().iter().any(|l| l.contains("vm vnc")));

    app.handle_key(press(KeyCode::Char('f'))).unwrap();
    assert_eq!(app.flash, "VNC for web is already at 127.0.0.1:5901 (:pf)");
    assert_eq!(started.lock().unwrap().len(), 1);

    type_resource_query(&mut app, "pf");
    let screen = screen_text(&mut app, 140, 20);
    assert!(screen.contains("vm/web 5901:vnc"), "{screen}");
}

#[tokio::test]
async fn f_says_when_a_vm_has_no_vnc_console_and_obeys_read_only() {
    let (mut app, _rx, started) = vnc_view(vec![vm("web", "ready", "running")]);
    app.handle_key(press(KeyCode::Char('f'))).unwrap();
    assert_eq!(
        app.flash,
        "VNC is off for web: set console.vnc in its VirtualMachineConfig"
    );
    assert!(app.port_forwards.is_empty());

    let (mut app, _rx, _) = vnc_view(vec![vnc_vm("web")]);
    app.readonly = true;
    app.handle_key(press(KeyCode::Char('f'))).unwrap();
    assert!(app.port_forwards.is_empty());
    assert!(app.flash_err);
    assert!(started.lock().unwrap().is_empty());
}

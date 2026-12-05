//! What `d` and `X` say about a VM row, from the Talos resources the read
//! stored on it. Pure: no I/O, so every line is tested here.

use crate::explain::{Finding, Level};
use kube::core::DynamicObject;
use serde_json::Value;

use super::enum_name;

const POWER: &[&str] = &["unknown", "running", "stopped"];
const STAGE: &[&str] = &["unknown", "pending", "ready", "error"];
const DISK_PHASE: &[&str] = &["unknown", "notReady", "ready", "observationUnavailable"];
const SEED_PHASE: &[&str] = &["unknown", "notReady", "ready"];

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or("")
}

fn bytes(value: &Value) -> String {
    value
        .as_i64()
        .map_or_else(|| "-".into(), crate::columns::fmt_mem)
}

fn on_off(value: &Value) -> &'static str {
    if value.as_bool().unwrap_or(false) {
        "on"
    } else {
        "off"
    }
}

fn list(value: &Value) -> String {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default()
}

fn or_none(s: &str) -> &str {
    if s.is_empty() { "<none>" } else { s }
}

/// A `Label:` line with its value lined up.
fn field(label: &str, value: impl AsRef<str>) -> String {
    format!("{:<18}{}", format!("{label}:"), value.as_ref())
}

/// The power the VM should have now: a `talosctl hypervisor start/stop`
/// override wins over the machine config until the node reboots.
fn wanted(talos: &Value) -> (&str, &str) {
    let configured = text(&talos["spec"]["powerState"]);
    let overridden = text(&talos["powerOverride"]["powerState"]);
    if overridden.is_empty() {
        (configured, configured)
    } else {
        (overridden, configured)
    }
}

/// The disk status Talos keeps for the spec disk `name`.
fn disk_status<'a>(talos: &'a Value, name: &str) -> Option<&'a Value> {
    talos["disks"]
        .as_array()?
        .iter()
        .find(|d| d["name"].as_str() == Some(name))
}

/// `d`: a kubectl-describe-like summary.
pub(crate) fn describe(obj: &DynamicObject) -> Vec<String> {
    let talos = &obj.data["talos"];
    let spec = &talos["spec"];
    let status = &talos["status"];
    let (want, configured) = wanted(talos);
    let mut lines = vec![
        field("Name", obj.metadata.name.as_deref().unwrap_or("")),
        field(
            "Node",
            format!(
                "{} ({})",
                text(&obj.data["node"]),
                text(&obj.data["nodeAddress"])
            ),
        ),
        field("Status", text(&obj.data["status"])),
    ];
    let observed = enum_name(&status["powerState"], POWER);
    let mut power = format!("{observed} (configured: {})", or_none(configured));
    if want != configured {
        power.push_str(&format!(", overridden to {want} until the node reboots"));
    }
    lines.push(field("Power", power));
    lines.push(field("Stage", enum_name(&status["stage"], STAGE)));
    lines.push(field("Error", or_none(text(&status["error"]))));
    if let Some(created) = &obj.metadata.creation_timestamp {
        lines.push(field("Created", created.0.to_string()));
    }
    let profile = text(&spec["profile"]);
    lines.push(field(
        "Profile",
        if profile.is_empty() {
            "host (default)"
        } else {
            profile
        },
    ));
    let mut cpu = format!("{} vCPU", spec["cpu"]["count"].as_u64().unwrap_or(0));
    if let Some(limit) = spec["cpu"]["limit"].as_u64().filter(|l| *l > 0) {
        cpu.push_str(&format!(" · limit {limit}m"));
    }
    lines.push(field("CPU", cpu));
    lines.push(field(
        "Memory",
        format!(
            "{} · ballooning {}",
            bytes(&spec["memory"]["size"]),
            on_off(&spec["memory"]["ballooning"]["enabled"])
        ),
    ));
    lines.push(field(
        "Firmware",
        format!(
            "{} · secure boot {}",
            or_none(text(&spec["firmware"]["type"])),
            on_off(&spec["firmware"]["secureBoot"])
        ),
    ));
    let consoles: Vec<&str> = [("serial", "serial"), ("vnc", "VNC")]
        .into_iter()
        .filter(|(key, _)| spec["console"][key].as_bool().unwrap_or(false))
        .map(|(_, name)| name)
        .collect();
    lines.push(field("Consoles", or_none(&consoles.join(", "))));
    lines.push(field(
        "Guest agent",
        if spec["guest"]["agent"]["enabled"].as_bool().unwrap_or(false) {
            "enabled"
        } else {
            "disabled"
        },
    ));
    lines.push(field("Addresses", or_none(&list(&status["addresses"]))));

    if let Some(interfaces) = spec["interfaces"].as_array().filter(|i| !i.is_empty()) {
        lines.push("Interfaces:".into());
        for interface in interfaces {
            let mut line = format!(
                "  {:<16}{} ({})",
                text(&interface["name"]),
                text(&interface["link"]),
                text(&interface["attachment"])
            );
            let mac = text(&interface["hardwareAddr"]);
            if !mac.is_empty() {
                line.push_str(&format!(" · {mac}"));
            }
            lines.push(line);
        }
    }
    if let Some(interfaces) = talos["domain"]["interfaces"]
        .as_array()
        .filter(|i| !i.is_empty())
    {
        lines.push("Guest interfaces:".into());
        for interface in interfaces {
            let ips = list(&interface["ips"]);
            let mut line = format!(
                "  {:<16}{}",
                text(&interface["name"]),
                or_none(text(&interface["hardwareAddr"]))
            );
            if !ips.is_empty() {
                line.push_str(&format!(" · {ips}"));
            }
            lines.push(line);
        }
    }
    if let Some(disks) = spec["disks"].as_array().filter(|d| !d.is_empty()) {
        lines.push("Disks:".into());
        for disk in disks {
            let name = text(&disk["name"]);
            let mut line = format!(
                "  {name:<16}{} {} {}",
                bytes(&disk["size"]),
                text(&disk["format"]),
                text(&disk["bus"])
            );
            if let Some(order) = disk["bootOrder"].as_u64().filter(|o| *o > 0) {
                line.push_str(&format!(" · boot {order}"));
            }
            line.push_str(&format!(" · pool {}", text(&disk["pool"])));
            let image = &disk["provision"]["fromImage"];
            if !image.is_null() {
                line.push_str(&format!(
                    " · from {}/{}",
                    text(&image["library"]),
                    text(&image["file"])
                ));
            }
            if let Some(status) = disk_status(talos, name) {
                line.push_str(&format!(" · {}", enum_name(&status["phase"], DISK_PHASE)));
                let error = text(&status["error"]);
                if !error.is_empty() {
                    line.push_str(&format!(" ({error})"));
                }
            }
            lines.push(line);
        }
    }
    if !spec["cloudInit"].is_null() {
        let seed = &talos["cloudInit"];
        let phase = if seed.is_null() {
            "no status yet"
        } else {
            enum_name(&seed["phase"], SEED_PHASE)
        };
        lines.push(field(
            "Cloud-init",
            format!("{phase} · pool {}", text(&spec["cloudInit"]["pool"])),
        ));
    }
    let domain = &talos["domain"];
    if domain.is_null() {
        lines.push(field("Domain", "<none>"));
    } else {
        let memory = domain["memoryKiB"]
            .as_i64()
            .map_or_else(|| "-".into(), |kib| crate::columns::fmt_mem(kib * 1024));
        let mut line = format!(
            "{} · {} vCPU · {memory}",
            enum_name(&domain["powerState"], POWER),
            domain["vCPUs"].as_u64().unwrap_or(0)
        );
        let uuid = text(&domain["uuid"]);
        if !uuid.is_empty() {
            line.push_str(&format!(" · uuid {uuid}"));
        }
        lines.push(field("Domain", line));
    }
    lines
}

fn finding(indent: u8, level: Level, text: impl Into<String>) -> Finding {
    Finding {
        indent,
        level,
        text: text.into(),
        target: None,
    }
}

/// `X`: why the VM is not running as wanted, most important first.
pub(crate) fn explain(obj: &DynamicObject) -> Vec<Finding> {
    let talos = &obj.data["talos"];
    let spec = &talos["spec"];
    let status = &talos["status"];
    let (want, configured) = wanted(talos);
    let observed = enum_name(&status["powerState"], POWER);
    let stage = enum_name(&status["stage"], STAGE);
    let error = text(&status["error"]);
    let mut out = vec![finding(0, Level::Heading, "Virtual machine")];

    match stage {
        _ if status.is_null() => out.push(finding(
            1,
            Level::Warn,
            "no status yet: Talos has not observed this VM",
        )),
        "error" => out.push(finding(
            1,
            Level::Critical,
            if error.is_empty() {
                "Talos reports an error".to_string()
            } else {
                format!("Talos reports an error: {error}")
            },
        )),
        "pending" => out.push(finding(
            1,
            Level::Warn,
            if error.is_empty() {
                "Talos is still bringing the VM to its wanted state".to_string()
            } else {
                format!("Talos is still bringing the VM to its wanted state: {error}")
            },
        )),
        "ready" if !want.is_empty() && observed != want => out.push(finding(
            1,
            Level::Warn,
            format!("{observed}, but wanted {want}"),
        )),
        "ready" => out.push(finding(1, Level::Good, format!("{observed}, as wanted"))),
        _ => out.push(finding(
            1,
            Level::Warn,
            "Talos does not know the VM's state",
        )),
    }
    if want != configured {
        out.push(finding(
            1,
            Level::Info,
            format!(
                "power override: {want} until the node reboots (the machine config says {})",
                or_none(configured)
            ),
        ));
    }
    let stop = text(&talos["powerOverride"]["stopRequest"]);
    if let Some((mode, _)) = stop.split_once('/') {
        out.push(finding(
            1,
            Level::Info,
            format!("a {mode} stop was requested"),
        ));
    }

    out.push(finding(0, Level::Heading, "Guest"));
    let addresses = list(&status["addresses"]);
    let agent = spec["guest"]["agent"]["enabled"].as_bool().unwrap_or(false);
    if !addresses.is_empty() {
        out.push(finding(1, Level::Good, format!("addresses: {addresses}")));
    } else if !agent {
        out.push(finding(
            1,
            Level::Info,
            "guest agent disabled: Talos cannot see the guest's addresses",
        ));
    } else if observed == "running" {
        out.push(finding(
            1,
            Level::Warn,
            "the guest agent reports no addresses: is qemu-guest-agent installed and running in the guest?",
        ));
    } else {
        out.push(finding(
            1,
            Level::Info,
            "no addresses while the VM is not running",
        ));
    }

    out.push(finding(0, Level::Heading, "Disks"));
    match spec["disks"].as_array().filter(|d| !d.is_empty()) {
        None => out.push(finding(1, Level::Info, "no disks")),
        Some(disks) => {
            for disk in disks {
                let name = text(&disk["name"]);
                let line = match disk_status(talos, name) {
                    None => finding(1, Level::Warn, format!("{name}: no status yet")),
                    Some(status) => {
                        let error = text(&status["error"]);
                        match enum_name(&status["phase"], DISK_PHASE) {
                            _ if !error.is_empty() => {
                                finding(1, Level::Critical, format!("{name}: {error}"))
                            }
                            "ready" => finding(
                                1,
                                Level::Good,
                                format!(
                                    "{name}: ready ({} {})",
                                    bytes(&disk["size"]),
                                    text(&disk["format"])
                                ),
                            ),
                            "observationUnavailable" => finding(
                                1,
                                Level::Warn,
                                format!("{name}: its storage cannot be observed right now"),
                            ),
                            phase => finding(1, Level::Warn, format!("{name}: {phase}")),
                        }
                    }
                };
                out.push(line);
            }
        }
    }

    if !spec["cloudInit"].is_null() {
        out.push(finding(0, Level::Heading, "Cloud-init"));
        let seed = &talos["cloudInit"];
        out.push(if seed.is_null() {
            finding(1, Level::Warn, "no seed status yet")
        } else {
            match enum_name(&seed["phase"], SEED_PHASE) {
                "ready" => finding(
                    1,
                    Level::Good,
                    format!("seed ready in pool {}", text(&spec["cloudInit"]["pool"])),
                ),
                phase => finding(1, Level::Warn, format!("seed {phase}")),
            }
        });
    }

    out.push(finding(0, Level::Heading, "Domain"));
    let domain = &talos["domain"];
    if domain.is_null() {
        out.push(finding(
            1,
            if want == "running" {
                Level::Warn
            } else {
                Level::Info
            },
            "no libvirt domain: Talos has not defined the VM on the host",
        ));
    } else {
        let error = text(&domain["error"]);
        if !error.is_empty() {
            out.push(finding(1, Level::Critical, format!("libvirt: {error}")));
        }
        out.push(finding(
            1,
            Level::Info,
            format!(
                "libvirt domain {}, {} vCPU",
                enum_name(&domain["powerState"], POWER),
                domain["vCPUs"].as_u64().unwrap_or(0)
            ),
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
    use serde_json::json;

    fn vm(talos: Value) -> DynamicObject {
        DynamicObject {
            types: None,
            metadata: ObjectMeta {
                name: Some("web".into()),
                ..Default::default()
            },
            data: json!({
                "node": "talos-1",
                "nodeAddress": "10.0.0.1",
                "status": "Running",
                "talos": talos,
            }),
        }
    }

    fn healthy() -> Value {
        json!({
            "spec": {
                "powerState": "running",
                "cpu": {"count": 2, "limit": 1500},
                "memory": {"size": 2_147_483_648u64, "ballooning": {"enabled": false}},
                "firmware": {"type": "uefi", "secureBoot": false},
                "console": {"serial": true, "vnc": false},
                "guest": {"agent": {"enabled": true}},
                "interfaces": [{"name": "net0", "link": "br-vm", "attachment": "bridge",
                                "hardwareAddr": "52:54:00:00:00:01"}],
                "disks": [{"name": "system", "pool": "vms", "size": 10_737_418_240u64,
                           "format": "qcow2", "bus": "virtio", "bootOrder": 1,
                           "provision": {"fromImage": {"library": "images", "file": "debian.qcow2"}}}],
                "cloudInit": {"pool": "vms", "userData": "<redacted>"},
            },
            "status": {"powerState": "running", "stage": "ready",
                       "addresses": ["10.77.0.10/24"]},
            "disks": [{"name": "system", "phase": "ready"}],
            "domain": {"powerState": "running", "vCPUs": 2, "memoryKiB": 2_097_152,
                       "uuid": "b381",
                       "interfaces": [{"name": "enp1s0", "hardwareAddr": "52:54:00:00:00:01",
                                       "ips": ["10.77.0.10/24"]}]},
            "powerOverride": null,
            "cloudInit": {"phase": "ready"},
        })
    }

    fn levels(findings: &[Finding]) -> Vec<(Level, &str)> {
        findings
            .iter()
            .filter(|f| f.level != Level::Heading)
            .map(|f| (f.level, f.text.as_str()))
            .collect()
    }

    #[test]
    fn describe_summarizes_spec_status_and_evidence() {
        let lines = describe(&vm(healthy()));
        let text = lines.join("\n");
        for expected in [
            "Name:             web",
            "Node:             talos-1 (10.0.0.1)",
            "Power:            running (configured: running)",
            "Stage:            ready",
            "Error:            <none>",
            "Profile:          host (default)",
            "CPU:              2 vCPU · limit 1500m",
            "Memory:           2.0Gi · ballooning off",
            "Firmware:         uefi · secure boot off",
            "Consoles:         serial",
            "Guest agent:      enabled",
            "Addresses:        10.77.0.10/24",
            "  net0            br-vm (bridge) · 52:54:00:00:00:01",
            "  enp1s0          52:54:00:00:00:01 · 10.77.0.10/24",
            "  system          10.0Gi qcow2 virtio · boot 1 · pool vms · from images/debian.qcow2 · ready",
            "Cloud-init:       ready · pool vms",
            "Domain:           running · 2 vCPU · 2.0Gi · uuid b381",
        ] {
            assert!(
                lines.iter().any(|l| l == expected),
                "missing {expected:?} in\n{text}"
            );
        }
    }

    #[test]
    fn describe_names_an_override_and_a_missing_domain() {
        let mut talos = healthy();
        talos["powerOverride"] = json!({"powerState": "stopped"});
        talos["domain"] = Value::Null;
        let lines = describe(&vm(talos));
        assert!(lines.contains(&
            "Power:            running (configured: running), overridden to stopped until the node reboots"
                .to_string()));
        assert!(lines.contains(&"Domain:           <none>".to_string()));
    }

    #[test]
    fn explain_a_healthy_vm_is_all_good() {
        let findings = explain(&vm(healthy()));
        assert_eq!(
            levels(&findings),
            [
                (Level::Good, "running, as wanted"),
                (Level::Good, "addresses: 10.77.0.10/24"),
                (Level::Good, "system: ready (10.0Gi qcow2)"),
                (Level::Good, "seed ready in pool vms"),
                (Level::Info, "libvirt domain running, 2 vCPU"),
            ]
        );
    }

    #[test]
    fn explain_puts_talos_errors_and_broken_disks_first() {
        let mut talos = healthy();
        talos["status"] = json!({"powerState": "stopped", "stage": "error",
                                 "error": "image digest mismatch"});
        talos["disks"] = json!([{"name": "system", "phase": "notReady",
                                 "error": "copy failed"}]);
        talos["domain"] = Value::Null;
        talos["cloudInit"] = json!({"phase": "notReady"});
        let findings = explain(&vm(talos));
        assert_eq!(
            levels(&findings),
            [
                (
                    Level::Critical,
                    "Talos reports an error: image digest mismatch"
                ),
                (Level::Info, "no addresses while the VM is not running"),
                (Level::Critical, "system: copy failed"),
                (Level::Warn, "seed notReady"),
                (
                    Level::Warn,
                    "no libvirt domain: Talos has not defined the VM on the host"
                ),
            ]
        );
    }

    #[test]
    fn explain_tells_an_override_from_a_mismatch() {
        let mut talos = healthy();
        talos["powerOverride"] = json!({"powerState": "stopped", "stopRequest": "graceful/abc"});
        let findings = explain(&vm(talos.clone()));
        let found = levels(&findings);
        assert_eq!(found[0], (Level::Warn, "running, but wanted stopped"));
        assert_eq!(
            found[1],
            (
                Level::Info,
                "power override: stopped until the node reboots (the machine config says running)"
            )
        );
        assert_eq!(found[2], (Level::Info, "a graceful stop was requested"));

        talos["powerOverride"] = Value::Null;
        talos["status"]["addresses"] = json!([]);
        let found = explain(&vm(talos));
        assert!(levels(&found).contains(&(
            Level::Warn,
            "the guest agent reports no addresses: is qemu-guest-agent installed and running in the guest?"
        )));
    }

    #[test]
    fn explain_without_a_status_says_so() {
        let mut talos = healthy();
        talos["status"] = Value::Null;
        let found = explain(&vm(talos));
        assert_eq!(
            levels(&found)[0],
            (Level::Warn, "no status yet: Talos has not observed this VM")
        );
    }
}

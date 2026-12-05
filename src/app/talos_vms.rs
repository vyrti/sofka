//! The `:vm` view: Talos Hypervisor virtual machines on the cluster's Talos
//! nodes.
//!
//! Talos keeps virtual machines in its own API, not in Kubernetes, so the
//! view is a snapshot read with `talosctl` rather than a watch. The Node list
//! names the Talos nodes and their addresses; one `talosctl get` per resource
//! type then asks all of them at once. Each node must report the name
//! Kubernetes knows it by, so a talosconfig that points at another cluster
//! shows a warning instead of that cluster's machines. `r` reads again.
//!
//! The view, its palette entry, and its `Tab` slot exist only on a cluster
//! whose nodes run Talos, which [`probe`] checks once per connection.
//!
//! Row keys work like they do on pods where Talos has an equivalent: `s`
//! attaches to the serial console, `l` streams the serial log, `t` starts,
//! stops, or reboots, `X` explains, `d` describes, and `o` opens the node.
//! Those live in [`actions`]; the describe and explain text in [`report`].

mod actions;
mod report;

pub use actions::{MENU_ITEMS, PowerOp, Vm, VncSpawner};
pub(crate) use actions::{run_talosctl, spawn_vnc};

use super::*;
use k8s_openapi::api::core::v1::Node;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{ObjectMeta, Time};
use std::ffi::OsString;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::time::timeout;

/// The synthetic plural the view is known by.
pub(crate) const VIEW: &str = "vm";

/// Palette names that open the view.
pub(super) const NAMES: &[&str] = &[VIEW, "vms"];

/// Nodes the connection probe reads. One Talos node is enough to tell.
const PROBE_NODES: u32 = 50;
/// Page size and upper bound of the node list the view reads.
const NODE_PAGE: u32 = 500;
const MAX_NODES: usize = 2000;
const LIST_TIME: Duration = Duration::from_secs(15);
const TALOSCTL_TIME: Duration = Duration::from_secs(30);
const MAX_STDOUT: usize = 16 << 20;
const MAX_STDERR: usize = 64 << 10;
const MAX_TALOSCONFIG: u64 = 4 << 20;
/// Resources read from one `talosctl get`.
const MAX_RECORDS: usize = 10_000;
/// Problems listed on the status bar before the rest are counted.
const SHOWN_WARNINGS: usize = 2;

/// Talos resource types the view reads.
const STATUSES: &str = "virtualmachinestatuses";
const SPECS: &str = "virtualmachinespecs";
const NODENAMES: &str = "nodenames";
const DISKS: &str = "virtualmachinediskstatuses";
const DOMAINS: &str = "virtualmachinedomainstatuses";
const OVERRIDES: &str = "virtualmachinepoweroverrides";
const CLOUD_INITS: &str = "cloudinitstatuses";

/// Keys that keep working on the view's rows. Everything else would act on
/// a virtual machine as if it were a Kubernetes object.
const ALLOWED: &[Action] = &[
    Action::Up,
    Action::Down,
    Action::First,
    Action::Last,
    Action::PageUp,
    Action::PageDown,
    Action::HalfPageUp,
    Action::HalfPageDown,
    Action::Left,
    Action::Right,
    Action::Filter,
    Action::Back,
    Action::Exit,
    Action::Open,
    Action::Yaml,
    Action::Describe,
    Action::Explain,
    Action::Logs,
    Action::ShellOrScale,
    Action::ActionMenu,
    Action::PortForward,
    Action::Node,
    Action::Mark,
    Action::MarkRange,
    Action::RangeUp,
    Action::RangeDown,
    Action::Sort,
    Action::SortAge,
    Action::InvertSort,
    Action::Wide,
    Action::Contexts,
    Action::ApiResources,
    Action::HistoryBack,
    Action::HistoryForward,
    Action::NextView,
    Action::PreviousView,
    Action::Refresh,
    Action::RestartOrRefresh,
    Action::CopyName,
    Action::CopyCell,
    Action::Command,
    Action::Help,
];

pub(super) const BLOCKED: &str =
    "on a Talos VM: s console · l serial log · t power · f VNC · X explain · d describe · o node";

/// Why delete and edit are refused: the machine config owns every VM.
const DECLARED: &str = "Talos VMs are declared in the machine config: change or remove their VirtualMachineConfig with talosctl";

/// Whether the connected cluster runs Talos.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Detection {
    /// The probe for this connection has not answered.
    #[default]
    Unknown,
    Talos,
    NotTalos,
    /// The node list could not be read.
    Failed(String),
}

#[derive(Default)]
pub(super) struct State {
    /// `[talos]` from the resolved config.
    pub(super) config: crate::config::TalosConfig,
    pub(super) detection: Detection,
    probe: Option<JoinHandle<()>>,
    /// `:vm` asked for while the probe was out, at this generation. It opens
    /// when the probe answers, unless another view opened first.
    pending_open: Option<u64>,
    /// Where the last read pointed `talosctl`; row actions reuse it.
    pub(super) target: Option<Target>,
    /// The `talosctl` the last read found, to refuse what it cannot do.
    pub(super) client: Option<Talosctl>,
    /// A power action's result, shown ahead of the next read's summary.
    pub(super) note: Option<String>,
}

/// One read of the view: its rows, how many Talos nodes it asked, and what
/// went wrong on the way.
#[derive(Debug, Default)]
pub struct Snapshot {
    pub rows: Vec<DynamicObject>,
    pub nodes: usize,
    pub warnings: Vec<String>,
    /// Where `talosctl` was pointed, for the row actions that follow.
    pub(crate) target: Target,
    /// The `talosctl` that answered, when it reported a version.
    pub(crate) client: Option<Talosctl>,
}

/// A Kubernetes node that runs Talos, and the address its API answers on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TalosNode {
    pub name: String,
    pub address: IpAddr,
}

/// The `talosctl` binary and the talosconfig and context it is pointed at.
/// `None` leaves the choice to `talosctl` itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Target {
    pub command: String,
    pub talosconfig: Option<PathBuf>,
    pub context: Option<String>,
}

impl Default for Target {
    fn default() -> Self {
        Target {
            command: "talosctl".into(),
            talosconfig: None,
            context: None,
        }
    }
}

/// The oldest `talosctl` with the hypervisor console, VM logs, power, and VNC.
const VM_CLIENT: (u64, u64) = (1, 15);

/// The `talosctl` a read found: where it is and which version it reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Talosctl {
    pub path: String,
    pub version: String,
}

impl Talosctl {
    /// Whether this client has the VM commands, judged by `vMAJOR.MINOR`.
    pub fn has_vm_commands(&self) -> bool {
        version_number(&self.version).is_none_or(|v| v >= VM_CLIENT)
    }

    /// Why the VM commands are unavailable, naming the binary to replace.
    pub fn too_old(&self) -> String {
        format!(
            "talosctl {} at {} has no VM console, log, power, or VNC: install v1.15 or newer, or set [talos] command",
            self.version, self.path
        )
    }
}

/// `(major, minor)` of a `v1.15.0-beta.1` style version.
pub(crate) fn version_number(version: &str) -> Option<(u64, u64)> {
    let mut parts = version.trim().strip_prefix('v')?.split(['.', '-']);
    Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
}

/// The version `talosctl version --client --short` prints.
pub(crate) fn parse_client_version(stdout: &str) -> Option<String> {
    stdout
        .split_whitespace()
        .find(|word| version_number(word).is_some())
        .map(str::to_string)
}

/// Where `command` resolves: itself when it names a path, else the first
/// match on `PATH`.
fn locate(command: &str, path: Option<OsString>) -> String {
    if command.contains(std::path::MAIN_SEPARATOR) || command.contains('/') {
        return command.to_string();
    }
    path.iter()
        .flat_map(std::env::split_paths)
        .map(|dir| dir.join(command))
        .find(|candidate| candidate.is_file())
        .map_or_else(
            || command.to_string(),
            |found| found.to_string_lossy().into_owned(),
        )
}

/// Ask the `talosctl` in `target` for its version. `None` when it does not
/// answer; the reads report that on their own.
async fn talosctl_version(target: &Target) -> Option<Talosctl> {
    let output = timeout(
        Duration::from_secs(10),
        tokio::process::Command::new(&target.command)
            .args(["version", "--client", "--short"])
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .ok()?
    .ok()?;
    let version = parse_client_version(&String::from_utf8_lossy(&output.stdout))?;
    Some(Talosctl {
        path: locate(&target.command, std::env::var_os("PATH")),
        version,
    })
}

/// What one `talosctl get` returned.
#[derive(Debug, Default)]
struct Output {
    records: Vec<Value>,
    /// Lines `talosctl` wrote to stderr, usually one per unreachable node.
    errors: Vec<String>,
    /// Why nothing could be read at all.
    failure: Option<String>,
}

/// The kind name the view's rows carry.
const KIND: &str = "TalosVirtualMachine";

/// The kind the view itself is known by. Nothing is ever requested from it.
fn identity() -> Kind {
    Kind {
        ar: ApiResource {
            group: String::new(),
            version: "v1".into(),
            api_version: "v1".into(),
            kind: KIND.into(),
            plural: VIEW.into(),
        },
        namespaced: false,
        scalable: false,
    }
}

/// Whether a kind is this view, not a custom resource sharing its plural.
pub(super) fn is_view(group: &str, plural: &str, kind: &str) -> bool {
    group.is_empty() && plural == VIEW && kind == KIND
}

/// The store key of a row: two nodes may each run a machine of one name.
pub(crate) fn key(obj: &DynamicObject) -> String {
    format!(
        "{}/{}",
        obj.data["node"].as_str().unwrap_or(""),
        obj.metadata.name.as_deref().unwrap_or("")
    )
}

pub(crate) fn is_talos(node: &Node) -> bool {
    node.status
        .as_ref()
        .and_then(|status| status.node_info.as_ref())
        .is_some_and(|info| info.os_image.starts_with("Talos"))
}

/// The node's InternalIP, else its ExternalIP. Only a parsed address is
/// passed to `talosctl`, so a node object can never inject a flag.
pub(crate) fn node_address(node: &Node) -> Option<IpAddr> {
    let addresses = node.status.as_ref()?.addresses.as_ref()?;
    ["InternalIP", "ExternalIP"].into_iter().find_map(|kind| {
        addresses
            .iter()
            .filter(|a| a.type_ == kind)
            .find_map(|a| a.address.trim().parse().ok())
    })
}

/// Whether any of the first nodes runs Talos.
async fn probe(client: Client) -> Result<bool, String> {
    let api: Api<Node> = Api::all(client);
    let params = ListParams::default().limit(PROBE_NODES);
    match timeout(LIST_TIME, api.list(&params)).await {
        Ok(Ok(list)) => Ok(list.items.iter().any(is_talos)),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("listing nodes timed out".into()),
    }
}

/// Every Talos node with a usable address, and whether the list stopped at
/// [`MAX_NODES`].
async fn talos_nodes(client: Client) -> Result<(Vec<TalosNode>, bool), String> {
    let api: Api<Node> = Api::all(client);
    let mut nodes = Vec::new();
    let mut seen = 0usize;
    let mut token: Option<String> = None;
    loop {
        let mut params = ListParams::default().limit(NODE_PAGE);
        if let Some(token) = &token {
            params = params.continue_token(token);
        }
        let page = match timeout(LIST_TIME, api.list(&params)).await {
            Ok(Ok(page)) => page,
            Ok(Err(e)) => return Err(e.to_string()),
            Err(_) => return Err("listing nodes timed out".into()),
        };
        for node in &page.items {
            if is_talos(node)
                && let (Some(name), Some(address)) =
                    (node.metadata.name.clone(), node_address(node))
            {
                nodes.push(TalosNode { name, address });
            }
        }
        seen += page.items.len();
        match page.metadata.continue_.filter(|t| !t.is_empty()) {
            Some(next) if seen < MAX_NODES => token = Some(next),
            Some(_) => return Ok((nodes, true)),
            None => return Ok((nodes, false)),
        }
    }
}

/// `~` and `~/…` start at the home directory.
fn expand_home(path: &str, home: Option<&std::ffi::OsStr>) -> PathBuf {
    let rest = match path.strip_prefix('~') {
        Some("") => "",
        Some(rest) if rest.starts_with('/') || rest.starts_with('\\') => {
            rest.trim_start_matches(['/', '\\'])
        }
        _ => return PathBuf::from(path),
    };
    match home.filter(|h| !h.is_empty()) {
        Some(home) => {
            let mut expanded = PathBuf::from(home);
            if !rest.is_empty() {
                expanded.push(rest);
            }
            expanded
        }
        None => PathBuf::from(path),
    }
}

/// The context names a talosconfig defines.
pub(crate) fn talosconfig_contexts(text: &str) -> Vec<String> {
    let Ok(doc) = serde_yaml::from_str::<serde_yaml::Value>(text) else {
        return Vec::new();
    };
    doc.get("contexts")
        .and_then(serde_yaml::Value::as_mapping)
        .map(|contexts| {
            contexts
                .keys()
                .filter_map(|k| k.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Where `talosctl` reads its config from when no `--talosconfig` is given.
fn default_talosconfig(env: Option<OsString>, home: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    if let Some(path) = env.filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(path));
    }
    home.filter(|h| !h.is_empty())
        .map(|home| Path::new(home).join(".talos").join("config"))
}

/// The talosconfig contents, read with a size bound. `None` when it can't be
/// read; `talosctl` reports that itself.
async fn read_talosconfig(path: &Path) -> Option<String> {
    let file = tokio::fs::File::open(path).await.ok()?;
    let mut text = String::new();
    file.take(MAX_TALOSCONFIG)
        .read_to_string(&mut text)
        .await
        .ok()?;
    Some(text)
}

/// Point `talosctl` at the configured talosconfig and context. Without a
/// configured context, the talosconfig context named after the kubeconfig
/// cluster wins over the talosconfig's current one: `talosctl gen config`
/// names both after the cluster, while the current context may belong to
/// another cluster entirely.
async fn resolve_target(config: crate::config::TalosConfig, cluster: String) -> Target {
    let home = crate::config::home_dir();
    let command = config
        .command
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .map_or_else(
            || "talosctl".to_string(),
            |c| {
                expand_home(c, home.as_deref())
                    .to_string_lossy()
                    .into_owned()
            },
        );
    let talosconfig = config
        .talosconfig
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| expand_home(p, home.as_deref()));
    if let Some(context) = config.context.filter(|c| !c.trim().is_empty()) {
        return Target {
            command,
            talosconfig,
            context: Some(context.trim().to_string()),
        };
    }
    let read_from = talosconfig
        .clone()
        .or_else(|| default_talosconfig(std::env::var_os("TALOSCONFIG"), home.as_deref()));
    let mut context = None;
    if !cluster.is_empty()
        && let Some(path) = read_from
        && let Some(text) = read_talosconfig(&path).await
        && talosconfig_contexts(&text).contains(&cluster)
    {
        context = Some(cluster);
    }
    Target {
        command,
        talosconfig,
        context,
    }
}

/// `talosctl` pointed at `target` and `addresses`. Values go after `=` so
/// none can be read as a flag of its own.
pub(crate) fn base_argv(target: &Target, addresses: &[IpAddr]) -> Vec<String> {
    let mut argv = vec![target.command.clone()];
    if let Some(path) = &target.talosconfig {
        argv.push(format!("--talosconfig={}", path.to_string_lossy()));
    }
    if let Some(context) = &target.context {
        argv.push(format!("--context={context}"));
    }
    let addresses: Vec<String> = addresses.iter().map(IpAddr::to_string).collect();
    argv.push(format!("--nodes={}", addresses.join(",")));
    argv
}

/// The `talosctl get` command line for one resource type on every node.
pub(crate) fn argv(target: &Target, nodes: &[TalosNode], resource: &str) -> Vec<String> {
    let addresses: Vec<IpAddr> = nodes.iter().map(|n| n.address).collect();
    let mut argv = base_argv(target, &addresses);
    argv.extend(["get".into(), resource.into(), "--output=json".into()]);
    argv
}

/// Up to `max` bytes, then the rest is drained so the child can exit.
async fn read_bounded<R: AsyncRead + Unpin>(reader: Option<R>, max: usize) -> (Vec<u8>, bool) {
    let Some(mut reader) = reader else {
        return (Vec::new(), false);
    };
    let mut buf = Vec::new();
    let _ = (&mut reader)
        .take(max as u64 + 1)
        .read_to_end(&mut buf)
        .await;
    if buf.len() <= max {
        return (buf, false);
    }
    buf.truncate(max);
    let _ = tokio::io::copy(&mut reader, &mut tokio::io::sink()).await;
    (buf, true)
}

/// Stderr text fit for the status bar.
fn printable(line: &str) -> String {
    line.chars().filter(|c| !c.is_control()).collect::<String>()
}

/// The resources in `talosctl --output=json` output: a stream of objects,
/// not an array.
fn parse_records(stdout: &[u8]) -> (Vec<Value>, Option<String>) {
    let mut records = Vec::new();
    for item in serde_json::Deserializer::from_slice(stdout).into_iter::<Value>() {
        match item {
            Ok(record) if records.len() < MAX_RECORDS => records.push(record),
            Ok(_) => return (records, Some(format!("over {MAX_RECORDS} resources"))),
            Err(e) => return (records, Some(format!("unreadable talosctl output: {e}"))),
        }
    }
    (records, None)
}

async fn talosctl(argv: Vec<String>) -> Output {
    let failure = |message: String| Output {
        failure: Some(message),
        ..Output::default()
    };
    let mut child = match tokio::process::Command::new(&argv[0])
        .args(&argv[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
    {
        Ok(child) => child,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return failure("talosctl not found: install it to list Talos VMs".into());
        }
        Err(e) => return failure(format!("talosctl could not start: {e}")),
    };
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    let run = async move {
        let ((out, out_over), (err, _)) = tokio::join!(
            read_bounded(stdout, MAX_STDOUT),
            read_bounded(stderr, MAX_STDERR)
        );
        let status = child.wait().await;
        (out, out_over, err, status)
    };
    let (out, out_over, err, status) = match timeout(TALOSCTL_TIME, run).await {
        Ok(done) => done,
        Err(_) => {
            return failure(format!(
                "talosctl timed out after {}s",
                TALOSCTL_TIME.as_secs()
            ));
        }
    };
    if out_over {
        return failure(format!("talosctl wrote over {} MiB", MAX_STDOUT >> 20));
    }
    let errors: Vec<String> = String::from_utf8_lossy(&err)
        .lines()
        .map(printable)
        .map(|line| line.trim().to_string())
        .filter(|line| !line.is_empty())
        .collect();
    let (records, unreadable) = parse_records(&out);
    let failed = status.map_or(true, |s| !s.success());
    let failure = if failed && records.is_empty() {
        Some(
            errors
                .first()
                .cloned()
                .unwrap_or_else(|| "talosctl failed".into()),
        )
    } else {
        unreadable
    };
    Output {
        records,
        errors,
        failure,
    }
}

/// A Talos enum as its name. `talosctl` prints names; the numbers are the
/// same enums' wire values.
fn enum_name<'a>(value: &'a Value, names: &[&'a str]) -> &'a str {
    match value {
        Value::String(s) => s,
        Value::Number(n) => n
            .as_u64()
            .and_then(|i| names.get(usize::try_from(i).ok()?))
            .copied()
            .unwrap_or("unknown"),
        _ => "unknown",
    }
}

/// One word for a machine: what is wrong with it, or else its power.
pub(crate) fn status_label(status: Option<&Value>) -> &'static str {
    let Some(status) = status else {
        return "Unknown";
    };
    let stage = enum_name(&status["stage"], &["unknown", "pending", "ready", "error"]);
    let power = enum_name(&status["powerState"], &["unknown", "running", "stopped"]);
    match stage {
        "error" => "Error",
        "pending" => "Pending",
        "ready" => match power {
            "running" => "Running",
            "stopped" => "Stopped",
            _ => "Unknown",
        },
        _ => "Unknown",
    }
}

/// The spec without the cloud-init documents Talos itself treats as secret.
fn redacted_spec(spec: &Value) -> Value {
    let mut spec = spec.clone();
    if let Some(cloud_init) = spec.get_mut("cloudInit").and_then(Value::as_object_mut) {
        for field in ["metaData", "userData", "networkConfig"] {
            if let Some(value) = cloud_init.get_mut(field)
                && value.as_str().is_some_and(|s| !s.is_empty())
            {
                *value = Value::String("<redacted>".into());
            }
        }
    }
    spec
}

fn created(record: Option<&Value>) -> Option<Time> {
    record?["metadata"]["created"]
        .as_str()?
        .parse::<k8s_openapi::jiff::Timestamp>()
        .ok()
        .map(Time)
}

/// One machine's resources, as far as they have been read. Status and spec
/// may each be missing while Talos converges; the rest are evidence.
#[derive(Default)]
pub(crate) struct Machine<'a> {
    pub status: Option<&'a Value>,
    pub spec: Option<&'a Value>,
    pub disks: Vec<&'a Value>,
    pub domain: Option<&'a Value>,
    pub power_override: Option<&'a Value>,
    pub cloud_init: Option<&'a Value>,
}

/// The table row for one machine on `node`.
pub(crate) fn row(node: &TalosNode, id: &str, machine: &Machine) -> DynamicObject {
    let spec_of = |record: Option<&Value>| record.map(|r| r["spec"].clone()).unwrap_or(Value::Null);
    let status_spec = machine.status.map(|s| &s["spec"]);
    let spec_spec = machine.spec.map(|s| redacted_spec(&s["spec"]));
    let cpu = spec_spec
        .as_ref()
        .and_then(|s| s["cpu"]["count"].as_u64())
        .map_or_else(String::new, |n| n.to_string());
    let memory = spec_spec
        .as_ref()
        .and_then(|s| s["memory"]["size"].as_i64())
        .map_or_else(String::new, crate::columns::fmt_mem);
    let addresses = status_spec
        .and_then(|s| s["addresses"].as_array())
        .map(|list| {
            list.iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(",")
        })
        .unwrap_or_default();
    let error = status_spec
        .and_then(|s| s["error"].as_str())
        .unwrap_or("")
        .to_string();
    let disks: Vec<Value> = machine.disks.iter().map(|d| d["spec"].clone()).collect();
    DynamicObject {
        types: None,
        metadata: ObjectMeta {
            name: Some(id.to_string()),
            creation_timestamp: created(machine.spec).or_else(|| created(machine.status)),
            ..Default::default()
        },
        data: json!({
            "node": node.name,
            "nodeAddress": node.address.to_string(),
            "status": status_label(status_spec),
            "cpu": cpu,
            "memory": memory,
            "addresses": addresses,
            "error": error,
            "talos": {
                "spec": spec_spec,
                "status": status_spec,
                "disks": disks,
                "domain": spec_of(machine.domain),
                "powerOverride": spec_of(machine.power_override),
                "cloudInit": spec_of(machine.cloud_init),
            },
        }),
    }
}

/// Everything one read returned, by resource type.
#[derive(Default)]
pub(crate) struct Reads<'a> {
    pub statuses: &'a [Value],
    pub specs: &'a [Value],
    pub names: &'a [Value],
    pub disks: &'a [Value],
    pub domains: &'a [Value],
    pub overrides: &'a [Value],
    pub cloud_inits: &'a [Value],
}

/// The node and machine a record belongs to: its ID, or for per-disk and
/// per-seed records the machine they name.
fn owner(record: &Value, by_spec: bool) -> Option<(&str, &str)> {
    let node = record["node"].as_str()?;
    let id = if by_spec {
        record["spec"]["virtualMachine"].as_str()?
    } else {
        record["metadata"]["id"].as_str()?
    };
    Some((node, id))
}

/// Join the reads into rows. A node whose `nodename` is not the Kubernetes
/// node it was asked as belongs to another cluster (or answered for nobody),
/// so its machines are left out.
pub(crate) fn assemble(nodes: &[TalosNode], reads: &Reads) -> (Vec<DynamicObject>, Vec<String>) {
    let mut warnings = Vec::new();
    let reported: HashMap<&str, &str> = reads
        .names
        .iter()
        .filter_map(|r| Some((r["node"].as_str()?, r["spec"]["nodename"].as_str()?)))
        .collect();
    let mut verified: HashMap<String, &TalosNode> = HashMap::new();
    for node in nodes {
        let address = node.address.to_string();
        match reported.get(address.as_str()) {
            Some(name) if *name == node.name => {
                verified.insert(address, node);
            }
            Some(name) => warnings.push(format!(
                "{address} answered as node {name}, not {}; check [talos] talosconfig and context",
                node.name
            )),
            None => {}
        }
    }
    let mut machines: std::collections::BTreeMap<(String, String), Machine> =
        std::collections::BTreeMap::new();
    let mut unverified = 0usize;
    for (record, is_status) in reads
        .statuses
        .iter()
        .map(|r| (r, true))
        .chain(reads.specs.iter().map(|r| (r, false)))
    {
        let Some((address, id)) = owner(record, false) else {
            continue;
        };
        if !verified.contains_key(address) {
            unverified += 1;
            continue;
        }
        let entry = machines
            .entry((address.to_string(), id.to_string()))
            .or_default();
        if is_status {
            entry.status = Some(record);
        } else {
            entry.spec = Some(record);
        }
    }
    // Evidence attaches only to machines a status or spec already named.
    for record in reads.disks {
        if let Some((address, id)) = owner(record, true)
            && let Some(machine) = machines.get_mut(&(address.to_string(), id.to_string()))
        {
            machine.disks.push(record);
        }
    }
    for (records, by_spec, slot) in [
        (reads.domains, false, 0),
        (reads.overrides, false, 1),
        (reads.cloud_inits, true, 2),
    ] {
        for record in records {
            if let Some((address, id)) = owner(record, by_spec)
                && let Some(machine) = machines.get_mut(&(address.to_string(), id.to_string()))
            {
                match slot {
                    0 => machine.domain = Some(record),
                    1 => machine.power_override = Some(record),
                    _ => machine.cloud_init = Some(record),
                }
            }
        }
    }
    if unverified > 0 && warnings.is_empty() {
        warnings.push(format!(
            "{unverified} resource{} from nodes that did not confirm their name",
            if unverified == 1 { "" } else { "s" }
        ));
    }
    let rows = machines
        .iter()
        .map(|((address, id), machine)| row(verified[address], id, machine))
        .collect();
    (rows, warnings)
}

/// List the Talos nodes, then read every machine on them.
async fn read(client: Client, config: crate::config::TalosConfig, cluster: String) -> Snapshot {
    let (nodes, truncated) = match talos_nodes(client).await {
        Ok(found) => found,
        Err(e) => {
            return Snapshot {
                warnings: vec![format!("could not list nodes: {e}")],
                ..Snapshot::default()
            };
        }
    };
    let mut snapshot = Snapshot {
        nodes: nodes.len(),
        ..Snapshot::default()
    };
    if truncated {
        snapshot
            .warnings
            .push(format!("only the first {MAX_NODES} nodes were read"));
    }
    if nodes.is_empty() {
        snapshot
            .warnings
            .push("no Talos node has an address to ask".into());
        return snapshot;
    }
    let target = resolve_target(config, cluster).await;
    snapshot.client = talosctl_version(&target).await;
    if let Some(client) = snapshot.client.as_ref().filter(|c| !c.has_vm_commands()) {
        snapshot.warnings.push(client.too_old());
    }
    let get = |resource| talosctl(argv(&target, &nodes, resource));
    let (statuses, specs, names, disks, domains, overrides, cloud_inits) = tokio::join!(
        get(STATUSES),
        get(SPECS),
        get(NODENAMES),
        get(DISKS),
        get(DOMAINS),
        get(OVERRIDES),
        get(CLOUD_INITS),
    );
    let outputs = [
        &statuses,
        &specs,
        &names,
        &disks,
        &domains,
        &overrides,
        &cloud_inits,
    ];
    for output in outputs {
        if let Some(failure) = &output.failure
            && !snapshot.warnings.contains(failure)
        {
            snapshot.warnings.push(failure.clone());
        }
    }
    for line in statuses.errors.iter().chain(&specs.errors) {
        if !snapshot.warnings.contains(line) {
            snapshot.warnings.push(line.clone());
        }
    }
    let (rows, warnings) = assemble(
        &nodes,
        &Reads {
            statuses: &statuses.records,
            specs: &specs.records,
            names: &names.records,
            disks: &disks.records,
            domains: &domains.records,
            overrides: &overrides.records,
            cloud_inits: &cloud_inits.records,
        },
    );
    snapshot.rows = rows;
    snapshot.warnings.extend(warnings);
    snapshot.target = target;
    snapshot
}

/// The status-bar summary of a read.
pub(crate) fn summary(snapshot: &Snapshot) -> (String, bool) {
    let vms = snapshot.rows.len();
    let nodes = snapshot.nodes;
    let mut message = format!(
        "{vms} VM{} on {nodes} Talos node{}",
        if vms == 1 { "" } else { "s" },
        if nodes == 1 { "" } else { "s" }
    );
    for warning in snapshot.warnings.iter().take(SHOWN_WARNINGS) {
        message.push_str(&format!(" · {warning}"));
    }
    if snapshot.warnings.len() > SHOWN_WARNINGS {
        message.push_str(&format!(
            " · {} more",
            snapshot.warnings.len() - SHOWN_WARNINGS
        ));
    }
    (message, !snapshot.warnings.is_empty())
}

impl App {
    /// Whether the synthetic view is open, not a custom resource that
    /// happens to share its plural.
    pub fn talos_vms_active(&self) -> bool {
        self.kind
            .as_ref()
            .is_some_and(|k| is_view(&k.ar.group, &self.kind_plural, &k.ar.kind))
    }

    /// Whether the connected cluster is known to run Talos.
    pub fn talos_cluster(&self) -> bool {
        self.talos.detection == Detection::Talos
    }

    /// Check, off the UI thread, whether the newly connected cluster runs
    /// Talos. Called once per connection.
    pub fn start_talos_probe(&mut self) {
        if let Some(task) = self.talos.probe.take() {
            task.abort();
        }
        self.talos.detection = Detection::Unknown;
        self.talos.pending_open = None;
        self.talos.target = None;
        self.talos.client = None;
        self.talos.note = None;
        if !self.cluster.connected {
            return;
        }
        let client = self.cluster.client.clone();
        let tx = self.tx.clone();
        let epoch = self.context_epoch;
        self.talos.probe = Some(tokio::spawn(async move {
            let result = probe(client).await;
            let _ = tx.send(Msg::TalosProbe { epoch, result }).await;
        }));
    }

    pub(super) fn receive_talos_probe(&mut self, result: Result<bool, String>) {
        self.talos.probe = None;
        self.talos.detection = match result {
            Ok(true) => Detection::Talos,
            Ok(false) => Detection::NotTalos,
            Err(e) => Detection::Failed(e),
        };
        if let Some(generation) = self.talos.pending_open.take()
            && generation == self.generation
        {
            // Nothing on screen to stay on: land where a launch would.
            if self.kind.is_none()
                && self.talos.detection != Detection::Talos
                && self.cluster.resolve("pods").is_some()
            {
                self.switch_kind("pods");
            }
            self.open_talos_vms();
        }
    }

    /// Say why the view can't open here, or `false` when it can.
    fn talos_vms_unavailable(&mut self) -> bool {
        let message = match &self.talos.detection {
            Detection::Talos => return false,
            Detection::Unknown if !self.cluster.connected => {
                "not connected to a cluster".to_string()
            }
            Detection::Unknown => "still checking whether this cluster runs Talos".to_string(),
            Detection::NotTalos => "vm lists Talos VMs; no node here runs Talos".to_string(),
            Detection::Failed(e) => format!("could not check for Talos nodes: {e}"),
        };
        self.flash_warn(&message);
        true
    }

    /// Open the view as a fresh root. Asked for before the connection's
    /// probe has answered (a launch resource, `:vm @context`), it opens when
    /// the probe does.
    pub(super) fn open_talos_vms(&mut self) {
        if self.talos.detection == Detection::Unknown && self.talos.probe.is_some() {
            self.talos.pending_open = Some(self.generation);
            self.set_flash("checking whether this cluster runs Talos…");
            return;
        }
        self.talos.pending_open = None;
        if self.talos_vms_unavailable() {
            return;
        }
        self.save_history_filter();
        self.set_root_view(identity());
        self.record_history();
        self.start_watch();
    }

    /// Replay the view from history.
    pub(super) fn set_talos_vms_root(&mut self) {
        self.set_root_view(identity());
    }

    /// Read again, keeping the rows on screen until the new read is in.
    pub(super) fn start_talos_vms(&mut self) {
        if self.store.begin_reset() {
            self.clear_rows_cache();
        }
        let claim = self.claim_status("reading Talos VMs…");
        let client = self.cluster.client.clone();
        let config = self.talos.config.clone();
        let cluster = self.cluster.cluster_name.clone();
        let tx = self.tx.clone();
        let generation = self.generation;
        self.tasks.push(tokio::spawn(async move {
            let snapshot = read(client, config, cluster).await;
            let _ = tx
                .send(Msg::TalosVms {
                    generation,
                    claim,
                    snapshot: Box::new(snapshot),
                })
                .await;
        }));
    }

    pub(super) fn receive_talos_vms(&mut self, claim: StatusClaim, snapshot: Snapshot) {
        let (mut message, warn) = summary(&snapshot);
        if let Some(note) = self.talos.note.take() {
            message = format!("{note} · {message}");
        }
        self.talos.target = Some(snapshot.target);
        self.talos.client = snapshot.client;
        if self.store.begin_reset() {
            self.clear_rows_cache();
        }
        for row in snapshot.rows {
            let key = key(&row);
            self.apply_watched(None, key, row);
        }
        if self.store.finish_sync() {
            self.clear_rows_cache();
        }
        self.set_claimed_status(claim, message, warn);
    }

    /// Keys that would treat a row as a Kubernetes object say what the view
    /// does instead. Bookmarks and workspaces still get theirs.
    pub(super) fn talos_vms_blocks(&mut self, key: &KeyInput) -> bool {
        if !self.talos_vms_active() || key.action.is_none_or(|a| ALLOWED.contains(&a)) {
            return false;
        }
        if !self.try_bookmark_key(key.event()) && !self.try_workspace_key(key.event()) {
            match key.action {
                Some(Action::Delete | Action::ForceDelete | Action::Edit) => {
                    self.flash_warn(DECLARED);
                }
                _ => self.flash_warn(BLOCKED),
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use k8s_openapi::api::core::v1::{NodeAddress, NodeStatus, NodeSystemInfo};

    fn node(name: &str, address: &str) -> TalosNode {
        TalosNode {
            name: name.into(),
            address: address.parse().unwrap(),
        }
    }

    fn k8s_node(os_image: &str, addresses: &[(&str, &str)]) -> Node {
        Node {
            status: Some(NodeStatus {
                node_info: Some(NodeSystemInfo {
                    os_image: os_image.into(),
                    ..Default::default()
                }),
                addresses: Some(
                    addresses
                        .iter()
                        .map(|(kind, address)| NodeAddress {
                            type_: (*kind).into(),
                            address: (*address).into(),
                        })
                        .collect(),
                ),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    fn record(node: &str, id: &str, spec: Value) -> Value {
        json!({
            "node": node,
            "metadata": {"id": id, "created": "2026-12-05T15:33:02Z"},
            "spec": spec,
        })
    }

    fn nodename(node: &str, name: &str) -> Value {
        record(node, "nodename", json!({"nodename": name}))
    }

    #[test]
    fn talos_nodes_are_told_by_their_os_image() {
        assert!(is_talos(&k8s_node("Talos (v1.15.0-beta.1)", &[])));
        assert!(!is_talos(&k8s_node("Ubuntu 24.04.1 LTS", &[])));
        assert!(!is_talos(&Node::default()));
    }

    #[test]
    fn node_address_prefers_internal_and_rejects_non_addresses() {
        let both = k8s_node(
            "Talos",
            &[("ExternalIP", "203.0.113.9"), ("InternalIP", "10.0.0.4")],
        );
        assert_eq!(node_address(&both), Some("10.0.0.4".parse().unwrap()));
        let external = k8s_node("Talos", &[("Hostname", "n1"), ("ExternalIP", "fd00::5")]);
        assert_eq!(node_address(&external), Some("fd00::5".parse().unwrap()));
        let flag = k8s_node("Talos", &[("InternalIP", "--talosconfig=/tmp/x")]);
        assert_eq!(node_address(&flag), None);
    }

    #[test]
    fn argv_keeps_every_value_inside_its_flag() {
        let target = Target {
            talosconfig: Some(PathBuf::from("/home/me/-tc")),
            context: Some("prod".into()),
            ..Target::default()
        };
        let nodes = [node("a", "10.0.0.1"), node("b", "fd00::2")];
        let full = argv(&target, &nodes, STATUSES);
        assert_eq!(
            full,
            [
                "talosctl",
                "--talosconfig=/home/me/-tc",
                "--context=prod",
                "--nodes=10.0.0.1,fd00::2",
                "get",
                "virtualmachinestatuses",
                "--output=json",
            ]
        );
        let bare = argv(&Target::default(), &nodes[..1], NODENAMES);
        assert_eq!(bare.len(), 5);
        assert!(!bare.iter().any(|a| a.starts_with("--context")));
    }

    #[test]
    fn talosctl_versions_tell_which_client_has_the_vm_commands() {
        assert_eq!(
            parse_client_version("Client:\nTalos v1.15.0-beta.1\n").as_deref(),
            Some("v1.15.0-beta.1")
        );
        assert_eq!(parse_client_version("nothing here"), None);
        assert_eq!(version_number("v1.14.7"), Some((1, 14)));
        assert_eq!(version_number("v2.0.0"), Some((2, 0)));
        assert_eq!(version_number("1.15"), None);
        let client = |version: &str| Talosctl {
            path: "/opt/homebrew/bin/talosctl".into(),
            version: version.into(),
        };
        assert!(!client("v1.14.7").has_vm_commands());
        assert!(client("v1.15.0-beta.1").has_vm_commands());
        assert!(client("v2.1.0").has_vm_commands());
        assert_eq!(
            client("v1.14.7").too_old(),
            "talosctl v1.14.7 at /opt/homebrew/bin/talosctl has no VM console, log, power, or VNC: install v1.15 or newer, or set [talos] command"
        );
    }

    #[test]
    fn locate_names_the_binary_path_would_run() {
        let dir = std::env::temp_dir().join(format!("sofka-talos-locate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (first, second) = (dir.join("a"), dir.join("b"));
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        std::fs::write(second.join("talosctl"), "").unwrap();
        let path = std::env::join_paths([&first, &second]).unwrap();
        assert_eq!(
            locate("talosctl", Some(path.clone())),
            second.join("talosctl").to_string_lossy()
        );
        assert_eq!(locate("/opt/x/talosctl", Some(path)), "/opt/x/talosctl");
        assert_eq!(locate("talosctl", None), "talosctl");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn argv_starts_with_the_configured_command() {
        let target = Target {
            command: "/home/me/bin/talosctl".into(),
            ..Target::default()
        };
        assert_eq!(
            argv(&target, &[node("a", "10.0.0.1")], SPECS)[0],
            "/home/me/bin/talosctl"
        );
    }

    #[test]
    fn talosconfig_contexts_reads_only_the_names() {
        let text = "context: other\ncontexts:\n  ovh-kube:\n    endpoints: [1.2.3.4]\n    ca: AAAA\n  other:\n    endpoints: []\n";
        assert_eq!(talosconfig_contexts(text), ["ovh-kube", "other"]);
        assert!(talosconfig_contexts("context: \"\"\n").is_empty());
        assert!(talosconfig_contexts("not: [valid").is_empty());
    }

    #[test]
    fn home_is_expanded_only_at_the_start() {
        let home = Some(std::ffi::OsStr::new("/home/me"));
        assert_eq!(
            expand_home("~/c/talosconfig", home),
            PathBuf::from("/home/me").join("c/talosconfig")
        );
        assert_eq!(expand_home("~", home), PathBuf::from("/home/me"));
        assert_eq!(expand_home("/etc/~x", home), PathBuf::from("/etc/~x"));
        assert_eq!(expand_home("~other/x", home), PathBuf::from("~other/x"));
        assert_eq!(expand_home("~/x", None), PathBuf::from("~/x"));
    }

    #[test]
    fn default_talosconfig_follows_talosctl() {
        let home = Some(std::ffi::OsStr::new("/home/me"));
        assert_eq!(
            default_talosconfig(Some("/etc/tc".into()), home),
            Some(PathBuf::from("/etc/tc"))
        );
        assert_eq!(
            default_talosconfig(Some("".into()), home),
            Some(Path::new("/home/me").join(".talos").join("config"))
        );
        assert_eq!(default_talosconfig(None, None), None);
    }

    #[tokio::test]
    async fn explicit_context_skips_reading_the_talosconfig() {
        let target = resolve_target(
            crate::config::TalosConfig {
                command: Some("~/bin/talosctl".into()),
                talosconfig: Some("/nonexistent/talosconfig".into()),
                context: Some(" prod ".into()),
            },
            "ovh-kube".into(),
        )
        .await;
        assert_eq!(
            target,
            Target {
                command: expand_home("~/bin/talosctl", crate::config::home_dir().as_deref())
                    .to_string_lossy()
                    .into_owned(),
                talosconfig: Some(PathBuf::from("/nonexistent/talosconfig")),
                context: Some("prod".into()),
            }
        );
    }

    #[tokio::test]
    async fn context_named_after_the_cluster_is_chosen() {
        let dir = std::env::temp_dir().join(format!("sofka-talos-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("talosconfig");
        std::fs::write(
            &path,
            "context: other\ncontexts:\n  ovh-kube: {}\n  other: {}\n",
        )
        .unwrap();
        let config = crate::config::TalosConfig {
            talosconfig: Some(path.to_string_lossy().into_owned()),
            ..Default::default()
        };
        let matched = resolve_target(config.clone(), "ovh-kube".into()).await;
        assert_eq!(matched.context.as_deref(), Some("ovh-kube"));
        assert_eq!(matched.talosconfig.as_deref(), Some(path.as_path()));
        let unmatched = resolve_target(config, "elsewhere".into()).await;
        assert_eq!(unmatched.context, None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn records_are_a_stream_of_objects() {
        let out = b"{\"a\": 1}\n{\n  \"b\": 2\n}\n";
        let (records, problem) = parse_records(out);
        assert_eq!(records, [json!({"a": 1}), json!({"b": 2})]);
        assert_eq!(problem, None);
        let (records, problem) = parse_records(b"{\"a\": 1}\n{oops");
        assert_eq!(records.len(), 1);
        assert!(problem.unwrap().starts_with("unreadable talosctl output"));
        assert_eq!(parse_records(b"").0.len(), 0);
    }

    #[test]
    fn status_label_reads_names_and_wire_numbers() {
        let label = |stage: Value, power: Value| {
            status_label(Some(&json!({"stage": stage, "powerState": power})))
        };
        assert_eq!(label(json!("ready"), json!("running")), "Running");
        assert_eq!(label(json!("ready"), json!("stopped")), "Stopped");
        assert_eq!(label(json!("pending"), json!("running")), "Pending");
        assert_eq!(label(json!("error"), json!("stopped")), "Error");
        assert_eq!(label(json!("unknown"), json!("unknown")), "Unknown");
        assert_eq!(label(json!(2), json!(1)), "Running");
        assert_eq!(label(json!(3), json!(1)), "Error");
        assert_eq!(label(json!(9), json!(1)), "Unknown");
        assert_eq!(status_label(None), "Unknown");
    }

    #[test]
    fn rows_join_status_and_spec_and_hide_cloud_init() {
        let n = node("talos-dq8-bue", "51.254.219.68");
        let status = record(
            "51.254.219.68",
            "debian-nginx",
            json!({"powerState": "running", "stage": "ready",
                   "addresses": ["10.77.0.10/24", "fe80::1/64"]}),
        );
        let spec = record(
            "51.254.219.68",
            "debian-nginx",
            json!({"cpu": {"count": 2}, "memory": {"size": 1_073_741_824u64},
                   "cloudInit": {"pool": "vms", "userData": "#cloud-config\npassword: x",
                                 "metaData": ""}}),
        );
        let row = row(
            &n,
            "debian-nginx",
            &Machine {
                status: Some(&status),
                spec: Some(&spec),
                ..Machine::default()
            },
        );
        assert_eq!(row.metadata.name.as_deref(), Some("debian-nginx"));
        assert_eq!(row.data["node"], "talos-dq8-bue");
        assert_eq!(row.data["status"], "Running");
        assert_eq!(row.data["cpu"], "2");
        assert_eq!(row.data["memory"], "1.0Gi");
        assert_eq!(row.data["addresses"], "10.77.0.10/24,fe80::1/64");
        assert_eq!(
            row.data["talos"]["spec"]["cloudInit"]["userData"],
            "<redacted>"
        );
        assert_eq!(row.data["talos"]["spec"]["cloudInit"]["metaData"], "");
        assert_eq!(row.data["talos"]["spec"]["cloudInit"]["pool"], "vms");
        assert!(row.metadata.creation_timestamp.is_some());
        assert_eq!(key(&row), "talos-dq8-bue/debian-nginx");

        let pending = row_for_spec_only(&n, &spec);
        assert_eq!(pending.data["status"], "Unknown");
        assert_eq!(pending.data["addresses"], "");
    }

    fn row_for_spec_only(n: &TalosNode, spec: &Value) -> DynamicObject {
        row(
            n,
            "debian-nginx",
            &Machine {
                spec: Some(spec),
                ..Machine::default()
            },
        )
    }

    #[test]
    fn assemble_keeps_only_nodes_that_confirm_their_name() {
        let nodes = [
            node("a", "10.0.0.1"),
            node("b", "10.0.0.2"),
            node("c", "10.0.0.3"),
        ];
        let statuses = [
            record(
                "10.0.0.1",
                "web",
                json!({"stage": "ready", "powerState": "running"}),
            ),
            record(
                "10.0.0.2",
                "db",
                json!({"stage": "ready", "powerState": "running"}),
            ),
            record("10.0.0.3", "x", json!({"stage": "error", "error": "boom"})),
        ];
        let specs = [
            record("10.0.0.1", "web", json!({"cpu": {"count": 1}})),
            record("10.0.0.1", "batch", json!({"cpu": {"count": 4}})),
        ];
        let names = [nodename("10.0.0.1", "a"), nodename("10.0.0.2", "other")];
        let disks = [
            record(
                "10.0.0.1",
                "web/system@1",
                json!({"virtualMachine": "web", "name": "system", "phase": "ready"}),
            ),
            record(
                "10.0.0.2",
                "db/system@1",
                json!({"virtualMachine": "db", "name": "system"}),
            ),
            record(
                "10.0.0.1",
                "gone/system@1",
                json!({"virtualMachine": "gone", "name": "system"}),
            ),
        ];
        let domains = [record(
            "10.0.0.1",
            "web",
            json!({"powerState": "running", "vCPUs": 1}),
        )];
        let overrides = [record(
            "10.0.0.1",
            "batch",
            json!({"powerState": "stopped"}),
        )];
        let seeds = [record(
            "10.0.0.1",
            "web@abc",
            json!({"virtualMachine": "web", "phase": "ready"}),
        )];
        let (rows, warnings) = assemble(
            &nodes,
            &Reads {
                statuses: &statuses,
                specs: &specs,
                names: &names,
                disks: &disks,
                domains: &domains,
                overrides: &overrides,
                cloud_inits: &seeds,
            },
        );
        let keys: Vec<String> = rows.iter().map(key).collect();
        assert_eq!(keys, ["a/batch", "a/web"]);
        assert_eq!(rows[1].data["status"], "Running");
        assert_eq!(rows[1].data["cpu"], "1");
        assert_eq!(rows[0].data["status"], "Unknown");
        let web = &rows[1].data["talos"];
        assert_eq!(web["disks"][0]["phase"], "ready");
        assert_eq!(web["domain"]["powerState"], "running");
        assert_eq!(web["cloudInit"]["phase"], "ready");
        assert!(web["powerOverride"].is_null());
        assert_eq!(
            rows[0].data["talos"]["powerOverride"]["powerState"],
            "stopped"
        );
        assert_eq!(rows[0].data["talos"]["disks"], json!([]));
        assert_eq!(
            warnings,
            ["10.0.0.2 answered as node other, not b; check [talos] talosconfig and context"]
        );

        let (_, warnings) = assemble(
            &nodes[2..],
            &Reads {
                statuses: &statuses[2..],
                ..Reads::default()
            },
        );
        assert_eq!(
            warnings,
            ["1 resource from nodes that did not confirm their name"]
        );
    }

    #[test]
    fn summary_counts_and_lists_a_few_warnings() {
        let mut snapshot = Snapshot {
            rows: vec![DynamicObject {
                types: None,
                metadata: ObjectMeta::default(),
                data: json!({}),
            }],
            nodes: 1,
            warnings: Vec::new(),
            target: Target::default(),
            client: None,
        };
        assert_eq!(summary(&snapshot), ("1 VM on 1 Talos node".into(), false));
        snapshot.rows.clear();
        snapshot.nodes = 3;
        snapshot.warnings = vec!["w1".into(), "w2".into(), "w3".into(), "w4".into()];
        assert_eq!(
            summary(&snapshot),
            ("0 VMs on 3 Talos nodes · w1 · w2 · 2 more".into(), true)
        );
    }

    #[tokio::test]
    async fn read_bounded_drains_past_the_limit() {
        let data: &[u8] = b"0123456789";
        assert_eq!(read_bounded(Some(data), 4).await, (b"0123".to_vec(), true));
        assert_eq!(read_bounded(Some(data), 10).await, (data.to_vec(), false));
        assert_eq!(read_bounded(None::<&[u8]>, 4).await, (Vec::new(), false));
    }

    #[tokio::test]
    async fn a_missing_talosctl_says_so() {
        let output = talosctl(vec!["sofka-no-such-talosctl".into(), "get".into()]).await;
        assert!(output.records.is_empty());
        assert_eq!(
            output.failure.as_deref(),
            Some("talosctl not found: install it to list Talos VMs")
        );
    }
}

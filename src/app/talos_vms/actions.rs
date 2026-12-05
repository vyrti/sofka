//! Row actions on a Talos VM: serial console (`s`), serial log (`l`), power
//! (`t`), describe (`d`), and explain (`X`). Each names a single node, as
//! `talosctl` requires, and the VM name always follows `--`.

use super::*;
use std::sync::atomic::AtomicU64;

/// Menu entries for `t` on VM rows.
pub const MENU_ITEMS: &[&str] = &[
    "Start",
    "Stop",
    "Force stop",
    "Reboot",
    "Force reboot",
    "Cancel",
];

/// Lines of serial output kept before one is sent on without a newline.
const MAX_LINE: usize = 16 << 10;
/// How often a streaming serial log hands its lines to the view.
const BATCH_EVERY: Duration = Duration::from_millis(100);
const BATCH_LINES: usize = 500;
/// A power request answers once Talos has the override; it does not wait
/// for the guest.
const POWER_TIME: Duration = Duration::from_secs(60);

/// A VM row as an action target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vm {
    pub name: String,
    pub node: String,
    pub address: IpAddr,
}

impl Vm {
    /// The VM a row describes. The node address is parsed again, so a row
    /// can never hand `talosctl` a flag.
    pub(crate) fn from_row(obj: &DynamicObject) -> Option<Self> {
        Some(Vm {
            name: obj.metadata.name.clone().filter(|n| !n.is_empty())?,
            node: obj.data["node"].as_str()?.to_string(),
            address: obj.data["nodeAddress"].as_str()?.parse().ok()?,
        })
    }

    fn label(&self) -> String {
        format!("{} on {}", self.name, self.node)
    }
}

/// What `t` can do to a VM. Talos keeps the change until the node reboots;
/// the machine config is not touched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerOp {
    Start,
    Stop,
    ForceStop,
    Reboot,
    ForceReboot,
}

impl PowerOp {
    pub fn from_label(label: &str) -> Option<Self> {
        Some(match label {
            "Start" => PowerOp::Start,
            "Stop" => PowerOp::Stop,
            "Force stop" => PowerOp::ForceStop,
            "Reboot" => PowerOp::Reboot,
            "Force reboot" => PowerOp::ForceReboot,
            _ => return None,
        })
    }

    fn args(self) -> &'static [&'static str] {
        match self {
            PowerOp::Start => &["hypervisor", "start"],
            PowerOp::Stop => &["hypervisor", "stop", "--graceful=true"],
            PowerOp::ForceStop => &["hypervisor", "stop", "--graceful=false"],
            PowerOp::Reboot => &["hypervisor", "reboot", "--graceful=true"],
            PowerOp::ForceReboot => &["hypervisor", "reboot", "--graceful=false"],
        }
    }

    fn verb(self) -> &'static str {
        match self {
            PowerOp::Start => "start",
            PowerOp::Stop => "stop",
            PowerOp::ForceStop => "force stop",
            PowerOp::Reboot => "reboot",
            PowerOp::ForceReboot => "force reboot",
        }
    }

    fn progress(self) -> &'static str {
        match self {
            PowerOp::Start => "starting",
            PowerOp::Stop => "stopping",
            PowerOp::ForceStop => "force-stopping",
            PowerOp::Reboot => "rebooting",
            PowerOp::ForceReboot => "force-rebooting",
        }
    }

    /// Starting is harmless; everything else interrupts the guest.
    fn level(self) -> ConfirmLevel {
        match self {
            PowerOp::Start => ConfirmLevel::None,
            _ => ConfirmLevel::Plain,
        }
    }

    fn question(self, subject: &str) -> String {
        match self {
            PowerOp::Start => format!("Start {subject}?"),
            PowerOp::Stop => format!("Stop {subject}? The guest is asked to power off."),
            PowerOp::ForceStop => {
                format!("Force stop {subject}? It is powered off without asking the guest.")
            }
            PowerOp::Reboot => format!("Reboot {subject}? The guest is asked to restart."),
            PowerOp::ForceReboot => {
                format!("Force reboot {subject}? It is reset without asking the guest.")
            }
        }
    }
}

fn single(target: &Target, vm: &Vm, args: &[&str]) -> Vec<String> {
    let mut argv = base_argv(target, &[vm.address]);
    argv.extend(args.iter().map(|a| a.to_string()));
    argv.push("--".into());
    argv.push(vm.name.clone());
    argv
}

pub(crate) fn power_argv(target: &Target, vm: &Vm, op: PowerOp) -> Vec<String> {
    single(target, vm, op.args())
}

pub(crate) fn console_argv(target: &Target, vm: &Vm) -> Vec<String> {
    single(target, vm, &["hypervisor", "console"])
}

/// The VNC console relay on loopback `port`, until it is stopped.
pub(crate) fn vnc_argv(target: &Target, vm: &Vm, port: u16) -> Vec<String> {
    let port = format!("--port={port}");
    single(target, vm, &["hypervisor", "vnc", &port])
}

/// Local ports tried for VNC, the protocol's own first.
const VNC_PORTS: std::ops::RangeInclusive<u16> = 5900..=5999;

/// Whether a VM's spec asks for a VNC console. Talos refuses a viewer
/// otherwise, but only once one connects.
pub(crate) fn vnc_enabled(obj: &DynamicObject) -> bool {
    obj.data["talos"]["spec"]["console"]["vnc"]
        .as_bool()
        .unwrap_or(false)
}

/// Starts the task behind a VNC forward from its command line, the state to
/// report on, the VM name, and the app's message channel.
pub type VncSpawner = Arc<
    dyn Fn(
            Vec<String>,
            tokio::sync::watch::Sender<crate::k8s::portforward::ForwardState>,
            String,
            Sender<Msg>,
        ) -> JoinHandle<()>
        + Send
        + Sync,
>;

pub(crate) fn spawn_vnc(
    argv: Vec<String>,
    state: tokio::sync::watch::Sender<crate::k8s::portforward::ForwardState>,
    vm: String,
    tx: Sender<Msg>,
) -> JoinHandle<()> {
    tokio::spawn(serve_vnc(argv, state, vm, tx))
}

/// Serve `talosctl hypervisor vnc` as an external port-forward: ready once
/// it reports its listener, an error when a viewer session fails or it exits.
async fn serve_vnc(
    argv: Vec<String>,
    state: tokio::sync::watch::Sender<crate::k8s::portforward::ForwardState>,
    vm: String,
    tx: Sender<Msg>,
) {
    use crate::k8s::portforward::ForwardState;
    let notify = |state: &tokio::sync::watch::Sender<ForwardState>, next: ForwardState| {
        let _ = state.send(next);
        let _ = tx.try_send(Msg::PortForwardUpdate);
    };
    let mut child = match tokio::process::Command::new(&argv[0])
        .args(&argv[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
    {
        Ok(child) => child,
        Err(e) => {
            notify(&state, ForwardState::Error(spawn_error(&e)));
            return;
        }
    };
    let Some(mut stderr) = child.stderr.take() else {
        return;
    };
    let mut buf = vec![0u8; 4096];
    let mut pending = Vec::new();
    let mut last = String::new();
    loop {
        let n = match stderr.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        pending.extend_from_slice(&buf[..n]);
        let mut lines = Vec::new();
        split_lines(&mut pending, &mut lines);
        for line in lines {
            let line = printable(&line).trim().to_string();
            if line.is_empty() {
                continue;
            }
            if line.starts_with("VNC listener ready") {
                notify(
                    &state,
                    ForwardState::Active {
                        pod: vm.clone(),
                        remote_port: 5900,
                    },
                );
            } else {
                notify(&state, ForwardState::Error(line.clone()));
            }
            last = line;
        }
    }
    let status = child.wait().await;
    let reason = if last.is_empty() || last.starts_with("VNC listener ready") {
        match status {
            Ok(status) => format!("talosctl exited ({status})"),
            Err(e) => format!("talosctl: {e}"),
        }
    } else {
        last
    };
    notify(&state, ForwardState::Error(reason));
}

pub(crate) fn logs_argv(target: &Target, vm: &Vm, tail: i64) -> Vec<String> {
    let tail = format!("--tail={}", tail.max(1));
    single(target, vm, &["logs", "--kind=vm", &tail, "--follow"])
}

fn spawn_error(e: &std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::NotFound {
        "talosctl not found: install talosctl v1.15 or newer".into()
    } else {
        format!("talosctl could not start: {e}")
    }
}

/// The first stderr line worth showing.
fn first_error(stderr: &[u8]) -> Option<String> {
    String::from_utf8_lossy(stderr)
        .lines()
        .map(|line| printable(line).trim().to_string())
        .find(|line| !line.is_empty())
}

/// Run a non-interactive `talosctl` command: `Ok` on success, else its first
/// stderr line.
pub(crate) async fn run_talosctl(argv: Vec<String>) -> Result<(), String> {
    let mut child = tokio::process::Command::new(&argv[0])
        .args(&argv[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| spawn_error(&e))?;
    let stderr = child.stderr.take();
    let run = async move {
        let (err, _) = read_bounded(stderr, MAX_STDERR).await;
        (child.wait().await, err)
    };
    match timeout(POWER_TIME, run).await {
        Err(_) => Err(format!("timed out after {}s", POWER_TIME.as_secs())),
        Ok((Ok(status), _)) if status.success() => Ok(()),
        Ok((_, err)) => Err(first_error(&err).unwrap_or_else(|| "talosctl failed".into())),
    }
}

/// One line of serial output, as raw as a pod's log line: the log view's
/// ANSI parser renders and sanitizes what the guest wrote.
pub(crate) fn serial_line(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .trim_end_matches(['\r', '\n'])
        .to_string()
}

/// Move every complete line of `pending` into `out`, and a line that grew
/// past [`MAX_LINE`] without a newline as well.
pub(crate) fn split_lines(pending: &mut Vec<u8>, out: &mut Vec<String>) {
    while let Some(end) = pending.iter().position(|b| *b == b'\n') {
        let line: Vec<u8> = pending.drain(..=end).collect();
        out.push(serial_line(&line));
    }
    while pending.len() > MAX_LINE {
        let line: Vec<u8> = pending.drain(..MAX_LINE).collect();
        out.push(serial_line(&line));
    }
}

/// Stream `talosctl logs --kind=vm --follow` into the log view until the
/// view moves on (`flag` no longer names `generation`) or the stream ends.
/// `TALOSCTL_RAW_OUTPUT` keeps `talosctl` from escaping control bytes as
/// `\xNN` text, which could not be told from a guest printing the same.
async fn stream_serial_log(
    argv: Vec<String>,
    tx: Sender<Msg>,
    generation: u64,
    flag: Arc<AtomicU64>,
) {
    let mut child = match tokio::process::Command::new(&argv[0])
        .args(&argv[1..])
        .env("TALOSCTL_RAW_OUTPUT", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
    {
        Ok(child) => child,
        Err(e) => {
            let mut lines = vec![format!("[error] {}", spawn_error(&e))];
            let _ = send_log_batch(&tx, generation, &mut lines).await;
            return;
        }
    };
    let stderr = tokio::spawn(read_bounded(child.stderr.take(), MAX_STDERR));
    let Some(mut stdout) = child.stdout.take() else {
        return;
    };
    let mut buf = vec![0u8; 8192];
    let mut pending = Vec::new();
    let mut batch = Vec::new();
    let mut tick = tokio::time::interval(BATCH_EVERY);
    loop {
        tokio::select! {
            read = stdout.read(&mut buf) => match read {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    pending.extend_from_slice(&buf[..n]);
                    split_lines(&mut pending, &mut batch);
                    if batch.len() >= BATCH_LINES
                        && !send_log_batch(&tx, generation, &mut batch).await
                    {
                        return;
                    }
                }
            },
            _ = tick.tick() => {
                if flag.load(Ordering::SeqCst) != generation
                    || !send_log_batch(&tx, generation, &mut batch).await
                {
                    return;
                }
            }
        }
    }
    if !pending.is_empty() {
        batch.push(serial_line(&pending));
    }
    let status = child.wait().await;
    let (err, _) = stderr.await.unwrap_or_default();
    if status.is_ok_and(|s| !s.success()) {
        let message = first_error(&err).unwrap_or_else(|| "talosctl failed".into());
        batch.push(format!("[error] {message}"));
    }
    let _ = send_log_batch(&tx, generation, &mut batch).await;
}

impl App {
    fn selected_vm(&mut self) -> Option<Vm> {
        let vm = self.selected_ref().and_then(Vm::from_row);
        if vm.is_none() {
            self.flash_warn("no VM selected");
        }
        vm
    }

    fn talos_target(&self) -> Target {
        self.talos.target.clone().unwrap_or_default()
    }

    /// Refuse an action the found `talosctl` is too old for, saying which
    /// binary it was. Unknown versions are let through: `talosctl` reports.
    fn talos_client_refuses(&mut self) -> bool {
        let Some(message) = self
            .talos
            .client
            .as_ref()
            .filter(|c| !c.has_vm_commands())
            .map(Talosctl::too_old)
        else {
            return false;
        };
        self.flash_warn(&message);
        true
    }

    /// Show `lines` as a document, the way `y` and `d` do on objects.
    fn open_talos_document(&mut self, title: String, lines: Vec<String>, yaml: bool) {
        self.set_return_mode();
        self.stop_resource_refresh();
        self.clear_document_source();
        self.detail = Scrollable {
            wrap: self.detail.wrap,
            title,
            yaml,
            lines: lines.into(),
            ..Default::default()
        };
        self.mode = Mode::Detail;
    }

    /// `⏎` or `y`: everything Talos reported for the VM, as YAML.
    pub(in crate::app) fn show_talos_vm(&mut self) {
        let Some(obj) = self.selected_ref() else {
            return;
        };
        let name = obj.metadata.name.clone().unwrap_or_default();
        let mut document = json!({
            "name": name,
            "node": obj.data["node"],
            "nodeAddress": obj.data["nodeAddress"],
        });
        if let (Some(doc), Some(talos)) = (document.as_object_mut(), obj.data["talos"].as_object())
        {
            for (key, value) in talos {
                doc.insert(key.clone(), value.clone());
            }
        }
        let lines = serde_yaml::to_string(&document)
            .unwrap_or_else(|e| format!("# error: {e}"))
            .lines()
            .map(String::from)
            .collect();
        self.open_talos_document(format!("{name} — Talos VM"), lines, true);
    }

    /// `d`: a summary of the VM, like `kubectl describe`.
    pub(in crate::app) fn describe_talos_vm(&mut self) {
        let Some(obj) = self.selected_ref() else {
            return;
        };
        let title = format!(
            "{} — describe",
            obj.metadata.name.as_deref().unwrap_or_default()
        );
        let lines = report::describe(obj);
        self.open_talos_document(title, lines, false);
    }

    /// `X`: why the VM is not running as wanted, in the explain view.
    pub(in crate::app) fn open_talos_vm_explain(&mut self) {
        let Some(obj) = self.selected_ref() else {
            self.flash_warn("no selection to explain");
            return;
        };
        let title = format!(
            "{} — explain",
            obj.metadata.name.as_deref().unwrap_or_default()
        );
        let findings = report::explain(obj);
        self.cancel_explain_request();
        self.cancel_gitops_request();
        self.cancel_argocd_request();
        self.set_return_mode();
        self.explain_return = self.return_mode;
        self.explain_title = title;
        self.explain_items = findings;
        self.explain_pods.clear();
        self.explain_source = None;
        self.explain_refresh_source = None;
        self.explain_selection_lost = false;
        self.explain_state.select(None);
        self.mode = Mode::Explain;
    }

    /// `s`: attach to the VM's serial console, guarded like a pod shell.
    pub(in crate::app) fn request_talos_console(&mut self) {
        if self.deny_readonly() || self.talos_client_refuses() {
            return;
        }
        let Some(vm) = self.selected_vm() else {
            return;
        };
        let targets = [(vm.name.clone(), String::new())];
        let Some(level) = self.guard("shell", VIEW, &targets, ConfirmLevel::None) else {
            return;
        };
        let label = format!("Attach to the serial console of {}?", vm.label());
        let name = vm.name.clone();
        self.begin_guarded(ConfirmAction::TalosConsole { vm }, label, level, name);
    }

    pub(in crate::app) fn talos_console(&mut self, vm: Vm) {
        if self.deny_readonly() {
            return;
        }
        self.note_action("vm console", vm.label());
        let argv = console_argv(&self.talos_target(), &vm);
        let banner = format!(
            "Serial console of {}: press Enter for a prompt, Ctrl-] to detach.",
            vm.label()
        );
        self.pending = Some(Suspend::Console { argv, banner });
    }

    /// `l`: the VM's serial log, followed, in the log view.
    pub(in crate::app) fn open_talos_vm_logs(&mut self) {
        if self.talos_client_refuses() {
            return;
        }
        let Some(vm) = self.selected_vm() else {
            return;
        };
        let title = format!("{} — serial log", vm.name);
        let target = self.talos_target();
        self.launch_logs(LogSource::TalosVm { vm, target }, title);
    }

    pub(in crate::app) fn spawn_talos_vm_logs(&mut self, vm: Vm, target: Target) {
        let (tail, _) = self.log_tail_and_since();
        let argv = logs_argv(&target, &vm, tail);
        let task = stream_serial_log(argv, self.tx.clone(), self.log_gen, self.log_flag.clone());
        self.log_tasks.push(tokio::spawn(task));
    }

    /// `t`: the power menu for the marked VMs, or the selected one.
    pub(in crate::app) fn request_talos_power_menu(&mut self) {
        if self.deny_readonly() || self.talos_client_refuses() {
            return;
        }
        let objects = self.action_target_objects();
        if objects.is_empty() {
            return;
        }
        self.action_menu_targets = objects
            .iter()
            .map(|o| (o.metadata.name.clone().unwrap_or_default(), String::new()))
            .collect();
        self.action_menu_objects = objects;
        self.action_menu_kind = self.kind.clone();
        self.action_menu_return = Mode::Table;
        self.action_menu_selective.clear();
        self.flux_menu_state.select(Some(0));
        self.mode = Mode::FluxMenu;
    }

    /// A choice from the power menu, guarded and confirmed before it runs.
    pub(in crate::app) fn request_talos_power(&mut self, op: PowerOp, objects: Vec<DynamicObject>) {
        if self.deny_readonly() {
            return;
        }
        let vms: Vec<Vm> = objects.iter().filter_map(Vm::from_row).collect();
        let Some(first) = vms.first() else {
            self.flash_warn(&format!("no VM to {}", op.verb()));
            return;
        };
        let name = first.name.clone();
        let subject = match vms.as_slice() {
            [vm] => vm.label(),
            many => format!("{} VMs", many.len()),
        };
        let targets: Vec<(String, String)> = vms
            .iter()
            .map(|vm| (vm.name.clone(), String::new()))
            .collect();
        let Some(level) = self.guard("vm-power", VIEW, &targets, op.level()) else {
            return;
        };
        let label = op.question(&subject);
        self.begin_guarded(ConfirmAction::TalosPower { op, vms }, label, level, name);
    }

    pub(in crate::app) fn do_talos_power(&mut self, op: PowerOp, vms: Vec<Vm>) {
        let names = vms
            .iter()
            .map(|vm| vm.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        self.note_action(format!("vm {}", op.verb()), names.clone());
        let claim = self.claim_status(format!("{} {names}…", op.progress()));
        let target = self.talos_target();
        let runner = self.talos_runner.clone();
        let tx = self.tx.clone();
        let epoch = self.context_epoch;
        tokio::spawn(async move {
            let mut failed = Vec::new();
            for vm in &vms {
                if let Err(e) = runner(power_argv(&target, vm, op)).await {
                    failed.push(format!("{}: {e}", vm.name));
                }
            }
            let result = if failed.is_empty() {
                Ok(format!("{} requested for {names}", op.verb()))
            } else {
                Err(format!("{} failed for {}", op.verb(), failed.join("; ")))
            };
            let _ = tx
                .send(Msg::TalosPower {
                    epoch,
                    claim,
                    result,
                })
                .await;
        });
    }

    /// `f`: serve the VM's VNC console on a loopback port, listed in `:pf`.
    /// It gives the guest's screen and keyboard, so it is guarded like `s`.
    pub(in crate::app) fn request_talos_vnc(&mut self) {
        if self.deny_readonly() || self.talos_client_refuses() {
            return;
        }
        let Some(obj) = self.selected_ref() else {
            return;
        };
        if !vnc_enabled(obj) {
            let name = obj.metadata.name.clone().unwrap_or_default();
            self.flash_warn(&format!(
                "VNC is off for {name}: set console.vnc in its VirtualMachineConfig"
            ));
            return;
        }
        let Some(vm) = self.selected_vm() else {
            return;
        };
        let targets = [(vm.name.clone(), String::new())];
        let Some(level) = self.guard("shell", VIEW, &targets, ConfirmLevel::None) else {
            return;
        };
        let label = format!("Serve the VNC console of {} on localhost?", vm.label());
        let name = vm.name.clone();
        self.begin_guarded(ConfirmAction::TalosVnc { vm }, label, level, name);
    }

    pub(in crate::app) fn start_talos_vnc(&mut self, vm: Vm) {
        if self.deny_readonly() {
            return;
        }
        let target = format!("vm/{}", vm.name);
        if let Some(running) = self.port_forwards.iter().find(|pf| pf.target == target) {
            let port = running.local_port();
            self.flash_warn(&format!(
                "VNC for {} is already at 127.0.0.1:{port} (:pf)",
                vm.name
            ));
            return;
        }
        let loopback = std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);
        let Some(port) = VNC_PORTS
            .clone()
            .find(|port| (self.pf_port_binder)(loopback, *port).is_ok())
        else {
            self.flash_warn("no free local port for VNC in 5900-5999");
            return;
        };
        self.note_action("vm vnc", format!("{} on 127.0.0.1:{port}", vm.label()));
        let argv = vnc_argv(&self.talos_target(), &vm, port);
        let (state, watch) =
            tokio::sync::watch::channel(crate::k8s::portforward::ForwardState::Connecting);
        let task = (self.talos_vnc_spawner)(argv, state, vm.name.clone(), self.tx.clone());
        let handle = crate::k8s::portforward::PortForwardHandle::external(port, watch, task);
        let last_state = handle.state();
        self.port_forwards.push(PortForward {
            context: self.cluster.context.clone(),
            cluster_url: self.cluster.cluster_url.clone(),
            ns: String::new(),
            target,
            ports: format!("{port}:vnc"),
            config_name: None,
            handle,
            last_state,
        });
        self.set_flash(format!(
            "VNC for {} at 127.0.0.1:{port}: point a VNC viewer there (vnc://127.0.0.1:{port}); :pf stops it",
            vm.label()
        ));
    }

    /// A power request answered: say so, and read the VMs again to show it.
    pub(in crate::app) fn receive_talos_power(
        &mut self,
        claim: StatusClaim,
        result: Result<String, String>,
    ) {
        match result {
            Ok(message) => {
                self.set_claimed_status(claim, message.clone(), false);
                if self.talos_vms_active() && self.mode == Mode::Table {
                    self.talos.note = Some(message);
                    self.start_watch();
                }
            }
            Err(message) => self.set_claimed_status(claim, message, true),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vm() -> Vm {
        Vm {
            name: "web".into(),
            node: "talos-1".into(),
            address: "10.0.0.1".parse().unwrap(),
        }
    }

    fn target() -> Target {
        Target {
            command: "talosctl".into(),
            talosconfig: Some(PathBuf::from("/home/me/tc")),
            context: Some("prod".into()),
        }
    }

    #[test]
    fn every_command_names_one_node_and_ends_options_before_the_vm() {
        let base = [
            "talosctl",
            "--talosconfig=/home/me/tc",
            "--context=prod",
            "--nodes=10.0.0.1",
        ];
        let with = |rest: &[&str]| {
            base.iter()
                .chain(rest)
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            console_argv(&target(), &vm()),
            with(&["hypervisor", "console", "--", "web"])
        );
        assert_eq!(
            vnc_argv(&target(), &vm(), 5901),
            with(&["hypervisor", "vnc", "--port=5901", "--", "web"])
        );
        assert_eq!(
            logs_argv(&target(), &vm(), 300),
            with(&["logs", "--kind=vm", "--tail=300", "--follow", "--", "web"])
        );
        assert_eq!(
            logs_argv(&target(), &vm(), 0)[6],
            "--tail=1",
            "talosctl rejects a zero tail"
        );
        for (op, args) in [
            (PowerOp::Start, &["hypervisor", "start"][..]),
            (PowerOp::Stop, &["hypervisor", "stop", "--graceful=true"]),
            (
                PowerOp::ForceStop,
                &["hypervisor", "stop", "--graceful=false"],
            ),
            (
                PowerOp::Reboot,
                &["hypervisor", "reboot", "--graceful=true"],
            ),
            (
                PowerOp::ForceReboot,
                &["hypervisor", "reboot", "--graceful=false"],
            ),
        ] {
            let mut expected = args.to_vec();
            expected.extend(["--", "web"]);
            assert_eq!(power_argv(&target(), &vm(), op), with(&expected));
        }
    }

    #[test]
    fn every_menu_item_but_cancel_is_a_power_op() {
        for label in MENU_ITEMS {
            assert_eq!(PowerOp::from_label(label).is_none(), *label == "Cancel");
        }
    }

    #[test]
    fn rows_without_a_parsable_node_address_are_not_targets() {
        let row = |address: &str| DynamicObject {
            types: None,
            metadata: k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta {
                name: Some("web".into()),
                ..Default::default()
            },
            data: json!({"node": "talos-1", "nodeAddress": address}),
        };
        assert_eq!(Vm::from_row(&row("10.0.0.1")), Some(vm()));
        assert_eq!(Vm::from_row(&row("--nodes=x")), None);
        assert_eq!(Vm::from_row(&row("")), None);
    }

    #[test]
    fn serial_lines_lose_their_line_ends_and_long_lines_are_cut() {
        assert_eq!(serial_line(b"login: \r\n"), "login: ");
        assert_eq!(serial_line(b"\x1b[0mBooting\r\n"), "\x1b[0mBooting");
        assert_eq!(serial_line(b"\xffbad"), "\u{fffd}bad");
        let mut pending = b"one\r\ntwo\nthr".to_vec();
        let mut out = Vec::new();
        split_lines(&mut pending, &mut out);
        assert_eq!(out, ["one", "two"]);
        assert_eq!(pending, b"thr");
        let mut pending = vec![b'x'; MAX_LINE + 3];
        let mut out = Vec::new();
        split_lines(&mut pending, &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].len(), MAX_LINE);
        assert_eq!(pending.len(), 3);
    }

    #[tokio::test]
    async fn a_missing_talosctl_names_the_version_it_needs() {
        assert_eq!(
            run_talosctl(vec!["sofka-no-such-talosctl".into()]).await,
            Err("talosctl not found: install talosctl v1.15 or newer".into())
        );
    }
}

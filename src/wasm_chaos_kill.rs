//! Host operations for the chaos-kill guest.
//!
//! The guest chooses which pods to kill, but it cannot reach a cluster. It asks
//! here, and this decides what is allowed: the context, the namespace, the
//! workload identity and the label selector all come from the sofka request and
//! never from the guest, a delete is refused unless the request itself turned
//! off `dry_run`, and a delete may name only pods this host listed a moment
//! earlier under the workload's own selector.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::Value;

use crate::wasm_plugin::{HostOps, SOURCE_MAX_BYTES, read_bounded_file};

const SLEEP_MAX: Duration = Duration::from_secs(60);
/// The manifest caps `count` at 10. A delete never names more pods than that,
/// whatever the guest asks for.
const KILL_MAX: usize = 10;

const PODS_JSONPATH: &str = r#"jsonpath={range .items[*]}{.metadata.name}{"\t"}{.metadata.uid}{"\t"}{.metadata.creationTimestamp}{"\t"}{.metadata.deletionTimestamp}{"\t"}{.status.phase}{"\t"}{range .metadata.ownerReferences[?(@.controller==true)]}{.kind}{":"}{.uid}{end}{"\t"}{range .status.conditions[?(@.type=="Ready")]}{.status}{end}{"\n"}{end}"#;
const WORKLOAD_JSONPATH: &str = r#"jsonpath={.metadata.uid}{"\t"}{.spec.replicas}{"\t"}{.status.replicas}{"\t"}{.status.readyReplicas}{"\t"}{.status.desiredNumberScheduled}{"\t"}{.status.numberReady}"#;
const REPLICA_SETS_JSONPATH: &str = r#"jsonpath={range .items[*]}{.metadata.uid}{"\t"}{range .metadata.ownerReferences[?(@.controller==true)]}{.kind}{":"}{.uid}{end}{"\n"}{end}"#;

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", tag = "operation")]
enum HostRequest {
    Pods { selector: String },
    ReplicaSets { selector: String },
    Workload,
    Delete { pods: Vec<String> },
    ReadFile { path: String },
    Sleep { millis: u64 },
    Now,
}

/// What the host decided before the guest started, read from the sofka request.
struct Scope {
    context: String,
    namespace: String,
    resource: String,
    name: String,
    selector: String,
    dry_run: bool,
    count: usize,
}

pub struct ChaosKill {
    scope: Scope,
    started: Instant,
    /// Pod names from the most recent listing. A delete may name only these.
    listed: BTreeSet<String>,
    deleted: bool,
}

impl ChaosKill {
    pub fn new(request: &[u8]) -> Result<Self, String> {
        Ok(Self {
            scope: scope(request)?,
            started: Instant::now(),
            listed: BTreeSet::new(),
            deleted: false,
        })
    }
}

impl HostOps for ChaosKill {
    fn dispatch(&mut self, request: &[u8]) -> Result<Vec<u8>, String> {
        let request: HostRequest = serde_json::from_slice(request)
            .map_err(|error| format!("invalid host request: {error}"))?;
        match request {
            HostRequest::Now => Ok(self.started.elapsed().as_millis().to_string().into_bytes()),
            HostRequest::Sleep { millis } => {
                std::thread::sleep(Duration::from_millis(millis).min(SLEEP_MAX));
                Ok(Vec::new())
            }
            HostRequest::ReadFile { path } => read_bounded_file(Path::new(&path), SOURCE_MAX_BYTES)
                .map_err(|error| format!("cannot read saved pod list {path}: {error}")),
            HostRequest::Workload => kubectl(
                &self.scope,
                &[
                    "get",
                    &self.scope.resource,
                    &self.scope.name,
                    "-o",
                    WORKLOAD_JSONPATH,
                ],
            )
            .map(String::into_bytes),
            HostRequest::ReplicaSets { selector } => {
                check_selector(&self.scope, &selector)?;
                kubectl(
                    &self.scope,
                    &[
                        "get",
                        "replicasets",
                        "-l",
                        &selector,
                        "-o",
                        REPLICA_SETS_JSONPATH,
                    ],
                )
                .map(String::into_bytes)
            }
            HostRequest::Pods { selector } => {
                check_selector(&self.scope, &selector)?;
                let output = kubectl(
                    &self.scope,
                    &["get", "pods", "-l", &selector, "-o", PODS_JSONPATH],
                )?;
                // Remember what this listing contained. A delete may name only
                // pods the host itself has just seen under the workload's own
                // selector.
                self.listed = output
                    .lines()
                    .filter_map(|line| line.split('\t').next())
                    .filter(|name| !name.is_empty())
                    .map(str::to_string)
                    .collect();
                Ok(output.into_bytes())
            }
            HostRequest::Delete { pods } => self.delete(&pods).map(|()| Vec::new()),
        }
    }

    fn committed(&self) -> Option<&str> {
        self.deleted.then_some("deleting pods")
    }
}

impl ChaosKill {
    /// Every reason a delete can be refused, checked here rather than in the
    /// guest.
    fn delete(&mut self, pods: &[String]) -> Result<(), String> {
        if self.scope.dry_run {
            return Err("refusing to delete: this run is a dry run".into());
        }
        if self.deleted {
            return Err("refusing a second delete in one run".into());
        }
        if pods.is_empty() {
            return Err("refusing an empty delete".into());
        }
        if pods.len() > self.scope.count {
            return Err(format!(
                "refusing to delete {} pods; the request asked for {}",
                pods.len(),
                self.scope.count
            ));
        }
        if let Some(pod) = pods.iter().find(|pod| !self.listed.contains(*pod)) {
            return Err(format!(
                "refusing to delete {pod}: it is not a pod this host listed for the selected workload"
            ));
        }
        let mut args = vec!["delete", "pod", "--wait=false"];
        args.extend(pods.iter().map(String::as_str));
        self.deleted = true;
        kubectl(&self.scope, &args).map(|_| ())
    }
}

/// Reads the request the same way the guest does, so the host never has to
/// trust the guest for anything that decides which cluster object is touched.
fn scope(request: &[u8]) -> Result<Scope, String> {
    let request: Value =
        serde_json::from_slice(request).map_err(|error| format!("invalid request: {error}"))?;
    let text = |pointer: &str| {
        request
            .pointer(pointer)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let object = request
        .get("object")
        .ok_or_else(|| "select a workload to test".to_string())?;
    let name = object
        .pointer("/metadata/name")
        .and_then(Value::as_str)
        .ok_or_else(|| "selected object has no name".to_string())?
        .to_string();
    let namespace = match object.pointer("/metadata/namespace").and_then(Value::as_str) {
        Some(namespace) => namespace.to_string(),
        None => text("/namespace"),
    };
    if namespace.is_empty() {
        return Err("a namespace is required; this never runs cluster-wide".into());
    }
    let kind = object
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !matches!(kind, "Deployment" | "StatefulSet" | "DaemonSet") {
        return Err(format!(
            "{kind} is not supported; select a Deployment, StatefulSet, or DaemonSet"
        ));
    }
    let input = |key: &str| {
        request
            .pointer(&format!("/inputs/{key}"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    // A saved pod list replays a capture. It can never delete, whatever the
    // inputs say, so it is a dry run here too.
    let dry_run = input("dry_run") != "false" || !input("pods").is_empty();
    let count = input("count")
        .parse::<usize>()
        .unwrap_or(1)
        .clamp(1, KILL_MAX);
    Ok(Scope {
        context: text("/context"),
        namespace,
        resource: kind.to_ascii_lowercase(),
        name,
        selector: selector(object)?,
        dry_run,
        count,
    })
}

/// The workload's own selector, as `k=v,k=v`. This repeats the guest's rule on
/// purpose: the host compares its answer with the guest's and refuses a
/// mismatch, so a widened selector cannot reach kubectl.
fn selector(object: &Value) -> Result<String, String> {
    let selector = object
        .pointer("/spec/selector")
        .ok_or_else(|| "workload has no spec.selector".to_string())?;
    if selector
        .get("matchExpressions")
        .and_then(Value::as_array)
        .is_some_and(|expressions| !expressions.is_empty())
    {
        return Err(
            "workload selector uses matchExpressions, which cannot be narrowed here; \
             refusing rather than deleting a wider set of pods"
                .into(),
        );
    }
    let labels = selector
        .get("matchLabels")
        .and_then(Value::as_object)
        .ok_or_else(|| "workload has no spec.selector.matchLabels".to_string())?;
    if labels.is_empty() {
        return Err("workload selector is empty; refusing to match every pod".into());
    }
    Ok(labels
        .iter()
        .map(|(key, value)| format!("{key}={}", value.as_str().unwrap_or_default()))
        .collect::<Vec<_>>()
        .join(","))
}

fn check_selector(scope: &Scope, selector: &str) -> Result<(), String> {
    if selector == scope.selector {
        return Ok(());
    }
    Err(format!(
        "refusing a selector the workload does not have: {selector:?}"
    ))
}

fn kubectl(scope: &Scope, args: &[&str]) -> Result<String, String> {
    let mut command = Command::new("kubectl");
    if !scope.context.is_empty() {
        command.arg("--context").arg(&scope.context);
    }
    if !scope.namespace.is_empty() {
        command.arg("--namespace").arg(&scope.namespace);
    }
    let output = command
        .args(args)
        .output()
        .map_err(|error| format!("failed to run kubectl: {error}"))?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr);
        let detail = detail
            .lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("");
        return Err(format!("kubectl {}: {detail}", args.join(" ")));
    }
    String::from_utf8(output.stdout)
        .map_err(|error| format!("kubectl returned non-UTF-8 output: {error}"))
}

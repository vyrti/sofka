# `:fix`: automated investigation, verified remediation, and AI-assisted escalation

Status: design proposal; no implementation is included in this change.

Baseline: `main` at `f014001c797eb6f61e8f8d61f2fe5d0957baaf02`, inspected on
2026-09-13. File paths below describe that baseline unless marked **proposed**.
The Wasmi/Popeye experiment is a separate branch and is not a prerequisite.

This document is written in completed blocks. Each block specifies behavior,
contracts, limitations, and implementation work rather than only a feature name.
It can serve as the scope proposal for the repository's feature discussion;
record the agreed discussion before feature implementation and link it from
the implementation issues and pull requests. The behavior, APIs, budgets, and
configuration examples below are proposed, not existing Sofka capabilities.

Blocks 1-10 are the proposal to review. Appendices A-C are reference registries
kept deliberately terse: they exist so coverage, authority, and outcomes can be
audited row by row instead of reread as prose. A family that is not in Appendix A
is not supported, and an operation that is not in Appendix B cannot be executed.

## Contents

1. Product contract, automation target, and boundaries.
2. Architecture, evidence contracts, and investigation scheduling.
3. Deterministic playbooks: workload, container, and scheduling failures.
4. Deterministic playbooks: networking, storage, nodes, and platform failures.
5. Change correlation, GitOps, observability, and external integrations.
6. Remediation planning, authority, execution, verification, and recovery.
7. AI API integration, evidence disclosure, and constrained tool use.
8. TUI interaction, command grammar, configuration, and reports.
9. Performance budgets, security properties, tests, and evaluation.
10. Implementation sequence, worked incidents, delivery gates, and references.

- Appendix A. Rule registry: supported diagnoses, evidence, and phase.
- Appendix B. Recipe registry: reviewed operations, authority, and verification.
- Appendix C. Outcome matrix: which rules may emit which session outcomes.
- Appendix D. Rule and recipe lifecycle: how a row is added, promoted, retired.

## Block 1 — Product contract, automation target, and boundaries

### 1.1 The experience to build

An operator selects an unhealthy resource and enters `:fix`. Sofka immediately
starts a bounded investigation of that resource and its dependencies. It shows
what is affected, what evidence it has, the strongest explanations, what it still
cannot see, and the next useful diagnostic action. Common investigations complete
without asking the operator to repeatedly open YAML, chase owners, find previous
logs, interpret events, or remember a sequence of kubectl commands.

Where a reviewed remediation exists, Sofka prepares the exact operation, its
scope, its prerequisites, and a verification plan. The operator can approve it,
or a separately configured automation policy can authorize a narrow recipe.
Where deterministic analysis stops, an explicitly enabled AI API receives an
approved, minimized evidence package and helps investigate the remaining gap.
The same execution and authorization machinery applies to either source of a
proposal.

Example: for a Deployment whose new Pods cannot start, `:fix` follows the current
ReplicaSet, sees a missing required ConfigMap, correlates the event to the exact
Pod UID, distinguishes it from a crash or scheduling failure, and identifies
the source manifest if that provenance is available. It can prepare a source
change only when the intended reference is known. It does not invent the missing
configuration, restart healthy old replicas, or call an AI API to explain a
straightforward missing dependency.

### 1.2 What “automate 80–90%” means

The target is to eliminate 80–90% of repetitive operator effort within a declared,
representative incident workload. It is a hypothesis to validate, not a fact about
all SRE/DevOps work and not a target percentage of production resources mutated.

Track separate outcomes:

| Metric                               | Definition                                                                                    | Proposed target                       |
| ------------------------------------ | --------------------------------------------------------------------------------------------- | ------------------------------------- |
| Routine-work reduction               | `1 - assisted active operator minutes / baseline active operator minutes` on paired scenarios | 80–90% after broad playbook coverage  |
| Deterministic investigation coverage | Eligible incidents reaching an evidence-backed diagnosis and next action without AI           | 80–90% of the declared routine cohort |
| Remediation eligibility              | Incidents with enough intent, authority, and a reviewed executable recipe                     | Report separately; no invented target |
| Verified recovery rate               | Executed plans satisfying predeclared recovery checks within their window                     | Publish per recipe and environment    |
| AI escalation rate                   | Investigations using any model call divided by investigations started                         | Measure; do not force to 10–20%       |
| Unsupported or inconclusive rate     | Incidents lacking capabilities, reliable evidence, or supported reasoning                     | Always include in overall reporting   |

The remaining work is not guaranteed to be solvable by AI. Application bugs,
business intent, inaccessible infrastructure, and ambiguous changes can still
require an engineer, vendor, or application owner. AI assists that work through
the API; it does not replace missing evidence or approval.

Measurement rules:

- Publish both overall incident results and results for the explicitly supported
  cohort. Show the cohort definition and excluded cases before reporting coverage.
- Count an automated handoff as a useful outcome, not as a repaired incident.
- Count evidence collection and correct abstention separately from a confirmed
  root cause. Ten successful API calls are not ten solved diagnostic tasks.
- Measure active operator time separately from waiting for a rollout, retry,
  storage operation, upstream recovery, or an AI response.
- Use held-out incidents, negative cases, multi-fault cases, and different
  operators. Avoid tuning a demo until it is the only success measure.
- Track regressions, incorrect suggestions, unauthorized operations, and false
  declarations of recovery alongside speed and coverage.

### 1.3 Levels of automation

| Level    | What Sofka can do                                                                        | Authority                                           |
| -------- | ---------------------------------------------------------------------------------------- | --------------------------------------------------- |
| Observe  | Gather scoped Kubernetes metadata, conditions, events, and permitted logs/metrics        | Current identity and collection policy              |
| Diagnose | Run deterministic rules, rank findings, select the next safe collector                   | Local engine; no mutation                           |
| Prepare  | Produce a typed remediation, exact diff, verification checks, and source change proposal | No execution authority implied                      |
| Assist   | Execute a selected, reviewed plan                                                        | Operator approval plus RBAC and guardrails          |
| Automate | Execute specific approved recipes within explicit limits                                 | Opt-in policy, still subject to RBAC and guardrails |
| Escalate | Send approved evidence to an AI API or create a local handoff                            | Independent disclosure and integration policy       |

Default `:fix` performs Observe, Diagnose, and Prepare. It does not silently
opt into AI, create debug containers, execute inside Pods, or mutate resources.
Operators who want more automation can grant durable, reviewable policy for
specific recipes and scopes; they should not have to confirm each GET request.

### 1.4 Scope and entry points

Primary scope is Kubernetes incident investigation from Sofka's current context:

- Selected Pod or workload: investigate its ownership tree and blocking
  dependencies, not every object in the cluster.
- Selected Service or route: investigate the actual backend path, endpoint
  readiness, and relevant workload health.
- Selected PVC: investigate binding, placement, attachment, and consuming Pods.
- Selected Node: investigate node conditions and a bounded set of affected Pods.
- Explicit namespace: group symptoms into incident candidates before drilling
  into individual resources.
- Explicit context: start from discovery and control-plane reachability;
  cluster-wide reads must be separately bounded and permitted.
- Fleet and remote destinations: `:fix` requires a concrete, active cluster
  context. Running `:fix` on an aggregated Fleet row or an Argo CD Application
  managing remote destinations reports `fleet-drilldown-required` and directs
  the operator to drill down into the target context first, avoiding ambiguous
  cross-cluster queries or unintended mutations across clusters.
- Imported evidence: replay deterministic analysis offline and clearly mark
  evidence as historical. Imported results cannot authorize live changes.

The first release supports a selected object and an explicit object argument.
Namespace triage, broader incident grouping, integrations, and unattended recipes
arrive in later phases with separate acceptance gates.

Outcomes include `healthy`, `diagnosed`, `mitigated`, `verified-recovered`,
`awaiting-input`, `blocked`, `inconclusive`, and `unsupported`. These are not
interchangeable. A healthy Kubernetes workload can still have an application
incident, which must remain visible when application signals disagree.

### 1.5 What the first versions deliberately leave to operators

- Application source-code edits, database repair, schema migrations, and data
  deletion; these need domain knowledge and independent deployment processes.
- Cloud IAM changes, firewall changes, infrastructure resizing, host filesystem
  edits, partition changes, and SSH-based repair.
- Cluster bootstrap, upgrade, control-plane or etcd repair, and mass eviction.
- Secret generation, credential rotation, broad RBAC grants, disabling admission
  policies, bypassing TLS validation, and removing safety constraints to make a
  failing operation succeed.
- An autonomous background controller or cross-cluster incident agent. `:fix`
  initially runs as a bounded interactive Sofka session.

For those cases, automate evidence gathering, identify the responsible system,
prepare an actionable handoff, and explicitly state what cannot be concluded.

### 1.6 Existing foundation and gaps

| Existing area                            | Reuse                                                   | Gap to close                                                                      |
| ---------------------------------------- | ------------------------------------------------------- | --------------------------------------------------------------------------------- |
| `src/explain.rs`                         | Pure workload/Pod analysis and evidence navigation      | Findings are display lines; introduce structured diagnosis before planning writes |
| `src/app/explain.rs`                     | Background gathering, refresh ownership, request IDs    | Extend to staged collection and explicit incomplete evidence                      |
| `src/adjacent.rs`, `src/app/adjacent/`   | Resource relationships and bounded gathering patterns   | Build a typed incident graph with provenance and edge uncertainty                 |
| `src/timeline.rs`                        | Session-local changes                                   | It is not historical cluster audit or deployment history                          |
| `src/bundle.rs`, `src/redact.rs`         | Bundle formatting and credential scrubbing              | AI export needs an additional field allowlist and reviewed disclosure boundary    |
| `src/rightsize.rs`                       | Existing resource-sizing reasoning                      | A snapshot does not establish historical saturation or a safe new limit           |
| `src/diagnostics.rs`, `src/app/authz.rs` | API health and authorization diagnostics                | Per-session capability matrix and partial-failure semantics                       |
| `src/app/guardrails.rs`                  | Deny, strongest confirmation, smallest bulk limit       | Gate both `fix:*` recipes and every underlying action at execution time           |
| `src/journal.rs`                         | Session action records                                  | Add separate plan/step/outcome records; current journal records starts            |
| `src/plugins.rs`, `src/app/plugins.rs`   | Bounded tool execution and report display               | Reports are evidence, not authority to execute suggested commands                 |
| `src/app/mod.rs`, `src/store.rs`         | Command registration, state, generation-tagged messages | Add an investigation state machine and stable finding selection                   |
| `src/helm.rs`                            | Native release decode, history, values, manifests       | Release revisions are change evidence; no typed diff or provenance output yet     |
| `src/app/gitops.rs`, `src/app/argocd.rs` | Native suspend/resume/reconcile patches with stashing   | Reconcile becomes a typed plan step with impact preview, not a menu action        |
| `src/app/notify.rs`                      | Bounded per-object watch that outlives the current view | Verification needs the same mechanism with a plan-scoped lifetime                 |
| `src/diagnostics.rs` `Op`                | Per-request timing and counts by operation class        | `Op::Write` counts access reviews; budget accounting needs a read-only class      |
| `src/keymap.rs`                          | Named actions with per-context default bindings         | Add `Action::Fix`; no literal key may be hardcoded in a view                      |
| `:pf` forwards in `src/app/actions.rs`   | Forward lifecycle, binding, and cleanup                 | Approved probes reuse it rather than owning a second forward implementation       |

Keep `:explain` available as the lightweight deterministic explanation view.
`:fix` adds an investigation lifecycle and remediation planning. Where reasoning
overlaps, share structured evaluators and render them into both interfaces.
Do not parse `:explain`'s human-readable strings to decide a mutation.

### 1.7 Acceptance contract before implementation expands

A first useful slice must run on an unhealthy selection, show linked evidence
for at least one complete failure family, distinguish missing data from health,
remain responsive during API stalls, and leave the cluster unchanged by default.
It must work with AI disabled and with no external scanner installed.

Every later playbook needs a stable rule ID, required evidence, contradictory
evidence, supported versions/capabilities, precise output states, representative
fixtures, a cost bound, and a named verification strategy. A mutation-capable
playbook additionally needs a reviewed typed recipe, authority checks, concurrency
protection, failure handling, and an explicit recovery or escalation policy.

## Block 2 — Architecture, evidence contracts, and investigation scheduling

### 2.1 Execution pipeline and module ownership

```text
palette / selected object
          |
     scope + identity + collection policy
          |
     bounded evidence collectors <--- next useful diagnostic requests
          |                                      ^
     immutable evidence snapshots --> pure rules + incident graph
                                               |
                                    findings + gaps + candidates
                                      /                  \
                            deterministic plan       AI escalation
                                      \                  /
                                     typed proposed plan
                                              |
                              policy + approval + live preflight
                                              |
                                  sequential typed executor
                                              |
                             fresh verification + outcome journal
```

Proposed modules; these names are planning targets, not files to create all at once:

| Module                                | Responsibility                                                             | Must not own                                  |
| ------------------------------------- | -------------------------------------------------------------------------- | --------------------------------------------- |
| `src/fix/mod.rs`, `model.rs`          | Versioned session, evidence, findings, plans, and outcomes                 | TUI widgets or transport details              |
| `src/fix/scope.rs`                    | Resolve explicit identities, namespace limits, and graph expansion         | Implicit fleet traversal                      |
| `src/fix/collect/`                    | Typed Kubernetes collectors and provider adapters                          | Conclusions or mutation recipes               |
| `src/fix/graph.rs`                    | Provenance-bearing relationships and incident grouping                     | Assuming every nearby object is causal        |
| `src/fix/rules/`                      | Pure evaluators, prerequisites, contradictions, stable rule IDs            | Network calls, AI calls, shell commands       |
| `src/fix/engine.rs`                   | Scheduling, deduplication, cancellation, and budget accounting             | UI-thread blocking                            |
| `src/fix/plan.rs`, `recipes/`         | Produce typed plans from evidence and known intent                         | Executing a plan while constructing it        |
| `src/fix/policy.rs`                   | Combine recipe policy, existing guardrails, and identity                   | A second weaker authorization system          |
| `src/fix/execute.rs`, `verify.rs`     | Preflight, mutation steps, outcomes, and recovery checks                   | Reinterpreting model prose as executable code |
| `src/fix/ai/`                         | Disclosure, provider transport, schema validation, constrained tool broker | Kubernetes credentials in prompts             |
| `src/fix/report.rs`, `history.rs`     | Local export, replay, retention, and recovery metadata                     | Treating imported plans as approved           |
| `src/app/fix.rs`                      | Commands, view state, messages, lifecycle integration                      | Owning the diagnostic algorithms              |
| `src/ui/fix.rs` or a focused renderer | Findings, evidence, plan preview, progress                                 | Starting background work during drawing       |

Keep `src/ui.rs` as the integration point if introducing a renderer submodule;
avoid refactoring the whole UI to deliver the first slice. Extend existing
provider and authentication facilities rather than creating duplicate clients.

### 2.2 Resource and session identity

`ResourceIdentity` contains an opaque cluster identity, API group/version/resource,
namespace if namespaced, name, and UID when resolved. A context name is a display
and configuration lookup value, not sufficient identity. Two kubeconfig entries
can share a name over time, and one name can later point to a different server.

`ClusterIdentity` binds a session to a client configuration generation and a
non-exported connection fingerprint. Record a cluster UID when available without
requiring additional privileged reads. Do not use credential values as identity
or place the raw fingerprint inputs in logs. Reauthentication or configuration
reload invalidates execution approval when its effective identity changes.

`FixSession` owns:

- A random session ID, scope, root identities, start time, and operator symptom.
- Client generation, authorization/configuration revision, and evidence revision.
- A cancellation token, task ownership, and independent budgets per subsystem.
- An immutable evidence store plus rule evaluation outputs for each revision.
- The selected hypothesis, candidate plans, approvals, and step outcomes.
- Coverage gaps, unavailable capabilities, and the reason each collector stopped.
- AI disclosure approvals and usage accounting, independent of mutation approval.

Background messages carry `{generation, session_id, evidence_revision, request_id}`.
UI completion messages additionally retain status-claim ownership. A result from
a previous context, cancelled request, or older evidence revision cannot replace
current findings or clear another operation's progress indicator.

### 2.3 Evidence records

`EvidenceRecord` must separate observed data from interpretation. Required fields:

| Field                                   | Meaning                                                                                    |
| --------------------------------------- | ------------------------------------------------------------------------------------------ |
| `id` and `schema_version`               | Stable reference within an exported session                                                |
| `subject`                               | Exact resource identity or explicitly named external signal                                |
| `collector` and `collector_version`     | Provenance and replay compatibility                                                        |
| `collected_at`, `observed_at`, `window` | Local receipt, source event time, and interval if applicable                               |
| `resource_version`, `generation`        | Kubernetes concurrency markers where supplied                                              |
| `source_kind`                           | API read, watch cache, log, metric, event, provider, user statement, or tool               |
| `status`                                | Complete, empty, partial, forbidden, unavailable, unsupported, timed out, stale, or failed |
| `coverage`                              | Scope, selectors, pages, limits, truncation, sampling, and clock uncertainty               |
| `payload`                               | Typed normalized data and references to bounded raw local evidence                         |
| `sensitivity`                           | Metadata, internal, potentially sensitive, secret-derived, or forbidden export             |
| `digest`                                | Integrity over the normalized evidence payload; never an authority token                   |

“No matching objects” is conclusive only when the requested scope was fully read
and the collection succeeded. A 403, an expired continuation token, an incomplete
event stream, and a successful empty list produce different statuses.

Do not compare resourceVersion strings numerically or infer cross-resource time
ordering from them. Use them as opaque concurrency tokens. A session spanning
different reads is not an atomic snapshot of the cluster; retain the collection
window and refresh safety-critical inputs before planning or executing.
See [Kubernetes API concepts](https://kubernetes.io/docs/reference/using-api/api-concepts/).

### 2.4 Findings, hypotheses, and evidence strength

Introduce `DiagnosticFinding` independently of the existing display `Finding`:

- Stable `rule_id`, rule version, category, severity, and affected identities.
- Concise observation, suspected cause, and operational impact as separate fields.
- Supporting evidence IDs and precise locations: JSON pointers, event IDs, log
  excerpt ranges, or metric query/window references.
- Contradicting evidence IDs and unresolved prerequisites.
- Evidence strength: `observed`, `strong-inference`, `hypothesis`, or `unknown`.
- Coverage and freshness constraints; confidence cannot exceed evidence coverage.
- Candidate next collectors, recipe IDs if applicable, and verification hints.
- Attribution to deterministic rules, an external scanner, AI, or operator input.

Use categorical strength initially. If a later version presents a probability,
calibrate it against a held-out labeled corpus and disclose what it means.
A rule score used to sort findings is not a percentage probability of correctness.

Deduplicate repeated symptoms using resource UID, container identity, rule ID,
failure signature, and time window. Preserve recurrence counts as evidence;
do not hide a second independent fault merely because it has the same category.

### 2.5 Resource graph and incident grouping

Edges distinguish `owned-by`, `selects`, `references`, `scheduled-on`, `mounts`,
`routes-to`, `managed-by`, and `temporally-correlated`. Each edge records the
field, selector, owner UID, or integration record that established it.

- Follow controller owner references by UID. Deployment → ReplicaSet → Pod
  requires both ownership hops, not only matching application labels.
- Service selectors define a relationship independent of ownership. Resolve
  selectors completely and show ambiguity or truncation.
- Expand only rule-requested edges. Default maximum depth and object budget are
  explicit; encountering a limit creates a visible coverage gap.
- Treat cycles and repeated nodes as normal graph input. Deduplicate by identity.
- Group likely shared causes, such as several Pods on one pressured Node, while
  keeping the individual symptom findings and supporting evidence accessible.
- A temporal correlation edge never becomes a causal edge solely through ranking.
- A cross-namespace or cluster-scoped dependency does not silently authorize
  broader reads or mutations. Show the blocked edge and requested capability.

### 2.6 Progressive collection algorithm

1. Validate the command, pin identity, resolve current scope, and allocate budgets.
2. Render the cached selection immediately as provisional evidence. Read the
   selected object freshly before presenting actionable conclusions.
3. Obtain discovery/capability information on demand. Queue root status,
   owner chain, directly referenced objects, and recent UID-correlated events.
4. Run applicable rules as their required evidence becomes available. Emit useful
   partial findings; do not wait for every optional provider.
5. Select the next collector from unresolved rule prerequisites, weighing expected
   diagnostic value against latency, bytes, authorization, and incident scope.
6. Collect bounded current/previous logs and configured historical metrics only
   for relevant containers and windows. Avoid a whole-namespace log download.
7. Reevaluate dependent rules only. Invalidate findings when their input evidence
   is replaced, goes stale, or was collected for a replaced object.
8. Stop when the requested depth is complete, evidence supports a useful outcome,
   remaining work needs consent, budgets expire, or the user cancels.
9. Report completed checks, unfinished checks, gaps, and proposed next actions.

Collector cache keys include cluster identity, auth/config generation, resource
identity or query, time window, collector version, and sensitivity policy. Never
reuse evidence across identities merely because a resource name matches.
Share in-flight reads within a session. Do not let one cancelled consumer kill
a collector still required by another active consumer.

### 2.7 Collector effects and permissions

Every collector declares an effect class and exact required API verbs/subresources:

- Passive API reads: metadata, conditions, events, logs, discovery, metrics.
- Authorization checks: narrowly scoped access-review requests; these may use
  HTTP POST without being resource remediation, and still need authorization.
- External reads: only configured provider endpoints with matching credentials.
- Active probes: connection attempts, HTTP requests, DNS tests, or port-forwards;
  they have traffic and perspective consequences even if they do not edit a Pod.
- Runtime access: Pod exec, attach, debug containers, or helper workloads; these
  pass existing shell/debug/mutation controls and require explicit policy.

Capability denial is a typed result, not a reason to retry with another identity,
switch to kubectl to evade RBAC, or ask AI to bypass permissions. Discovery failure
must not be interpreted as “that component is not installed.”

### 2.8 Lifecycle and cancellation

Investigation states: `resolving → collecting → analyzing → ready`, with explicit
branches to `awaiting-capability`, `awaiting-ai-consent`, `cancelled`, or `failed`.
Execution has its own state machine in Block 6. New evidence can advance a ready
session to a new analysis revision without rewriting the history of an executed
plan.

Leaving the view cancels investigation work by default; reopening uses retained
bounded results and requests a refresh. Context changes cancel all old-context
collectors and invalidate approvals. During a submitted mutation, cancellation
stops future steps but cannot unsend the current request. Preserve enough state
to reconcile an unknown result and account for created helper resources.

### 2.9 Event evidence semantics

Nearly every correlation in this plan rests on events, so their contract is
explicit rather than assumed.

- Read events through discovery. `events.k8s.io/v1` and the legacy `core/v1`
  representation differ in field names and in which of them a given control-plane
  component populates. Normalize both into one evidence payload and record which
  API produced it, because a missing field is a representation difference, not a
  missing occurrence.
- Associate an event with its subject by `involvedObject`/`regarding` UID, never
  by name alone. A replaced Pod inherits the old name and none of its events.
- Preserve `reportingController`/`reportingInstance`, `type`, `reason`, and
  `action`. Component identity determines how much a message wording can be
  trusted across versions.
- Handle aggregation: a series carries a count and a last-observed time, and
  one record can represent thousands of occurrences. Never treat `count` as one
  event, and never infer a rate from the number of returned records.
- Normalize event time from the fields the source actually sets: `eventTime`,
  `firstTimestamp`, `lastTimestamp`, and the series' last observed time have
  different meanings and any of them can be absent. Record which one was used.
- Events expire. The default retention in a stock cluster is one hour, and
  clusters routinely shorten it or drop events under load. Absence of an event
  is therefore never evidence that a thing did not happen; emit an explicit
  coverage gap naming the requested window and the oldest record actually seen.
- Bound event collection by object, window, and count, and mark truncation. A
  busy namespace can return more events than the entire rest of an investigation.

### 2.10 Time, clocks, and ordering

Use one time model across evidence, budgets, and verification.

- Store every source timestamp as received, normalized to UTC, alongside the
  local receipt time. Never overwrite one with the other.
- Measure deadlines, stability windows, backoff, and cooldown on a monotonic
  clock. A wall-clock jump, suspend/resume of the operator's laptop, or an NTP
  step must not end a verification window early or extend it silently.
- Treat the offset between Sofka, the API server, the nodes, and each provider
  as unknown. Where two timestamps come from different sources, the comparison
  carries an uncertainty note, and a difference smaller than the plausible skew
  cannot establish ordering.
- Prefer same-source ordering for causal claims: controller generations and
  revisions, a single component's event series, or one provider's series.
- Kubelet-reported container start/finish times, event times, and metric sample
  times come from different clocks. `5.1` change ranking must not depend on
  cross-source ordering within a few seconds.
- Render relative ages in the view, but keep absolute UTC timestamps in evidence
  and exports. A report read tomorrow must not say "2m ago".

### 2.11 Finding ordering and replay determinism

Findings are ordered by a documented, testable key rather than by rule
registration order or map iteration:

1. Blocking severity: whether the finding explains the selected symptom.
2. Evidence strength, `observed` before `strong-inference` before `hypothesis`.
3. Blast radius: affected identities within the current scope.
4. Recency of the supporting evidence window.
5. Stable `rule_id`, then affected identity, as the final tie-break.

A score used for this ordering is a sorting device only; `2.4` still governs
what may be claimed. Ranking never promotes a temporal correlation to a cause.

The same evidence bundle must produce the same findings, in the same order, with
the same rendered text. That requires ordered collections or explicit sorts on
every output path, no `HashMap` iteration order in a rendered or exported result,
no wall-clock or relative-time text inside a finding payload, no random IDs in
comparable output, and stable pointer/excerpt references. Replay of an exported
bundle is a supported regression test, and fixtures are compared byte for byte;
nondeterminism shows up as a flaky test rather than as a visible defect.

### 2.12 Incident identity and recurrence fingerprint

Cooldown, change-rate limits, stop-after-failure, and recurring-problem
escalation (`6.11`, `8.6`) all need an incident identity that outlives a Pod,
a session, and the Sofka process. Without one they cannot be enforced.

An incident fingerprint is derived from cluster identity, the controller-level
subject rather than the replaceable Pod (workload UID where available, otherwise
namespace plus controller kind/name), the rule ID, and a normalized failure
signature such as the missing dependency name, exit reason, or port value.
Volatile parts, Pod names/UIDs, event IDs, and timestamps, are deliberately
excluded so a controller-created replacement is recognized as the same incident.

Record first-seen, last-seen, occurrence count, and the outcome of any executed
plan against that fingerprint in the operation store (`6.10`). A workload
recreated under the same name with a different UID is a new incident; the same
workload failing again ten minutes later is not. Fingerprints are local, contain
no secret-derived values, and are not a cross-cluster incident identifier.

## Block 3 — Deterministic playbooks: workload, container, and scheduling failures

### 3.1 A playbook is an executable diagnostic contract

Each playbook is a versioned Rust evaluator plus collector requirements and
optional reviewed remediation recipes. Initial rules ship with Sofka; arbitrary
remote rule downloads and executable user YAML are out of scope.

Required playbook specification:

1. Trigger: resource types, state predicates, and relevant user-reported symptoms.
2. Evidence prerequisites: mandatory versus optional inputs, freshness, scope,
   API availability, and maximum collection cost.
3. Decision tree: observations that support or refute each diagnosis.
4. Findings: stable IDs, exact evidence links, impact, and remaining uncertainty.
5. Next checks: bounded collectors that could distinguish competing causes.
6. Remediation options: reviewed recipe IDs, required intent, and risk classification.
7. Verification: conditions that distinguish mitigation from actual recovery.
8. Exclusions: known false positives, version differences, intentional states,
   and unsupported semantics.
9. Tests: positive, negative, ambiguous, permission-denied, stale, replaced,
   truncated, and multi-fault scenarios.

Prefer native API fields and conditions. Treat event messages and log signatures
as supporting evidence because wording can differ by component and version.
The diagnostic approach should follow the resource-focused workflow in the
[Kubernetes application debugging guide](https://kubernetes.io/docs/tasks/debug/debug-application/).

### 3.2 `workload.rollout.blocked`

Targets: Deployments, StatefulSets, DaemonSets, and ReplicaSets; distinguish each
controller's desired/updated/ready/available semantics.

Gather the current object, observed generation, strategy, conditions, controller
revisions or ReplicaSets where relevant, owned Pods, and recent creation/scheduling
events. Identify current and previous revisions explicitly. Existing healthy Pods
must not conceal a failing new revision, and old terminating Pods must not make
an otherwise completed rollout appear to be a new crash incident.

Decision tree:

- Controller has not observed the new generation: label reconciliation lag and
  check its duration; do not immediately declare a failed application rollout.
- New Pods were never created: inspect ReplicaSet/controller events for quota,
  admission, service-account, or missing dependency errors.
- New Pods are Pending: delegate to scheduling and PVC rules.
- Containers are waiting/terminating: delegate to image, configuration, crash,
  and probe rules at the exact container and revision.
- Updated Pods exist but readiness does not progress: inspect readiness gates,
  probes, minimum-ready windows, and the controller's update strategy.
- A rollout is intentionally paused, partitioned, or waiting under OnDelete:
  explain the configuration before treating lack of progress as an incident.

Candidate remedies: approved source correction; revert to an explicitly identified
compatible revision; resume a rollout only after the operator confirms that pause
was not intentional. No universal “restart deployment” action for every blocker.

Verify the controller observes the intended generation, updated/available counts
meet the declared strategy, blocking Pods are resolved, and the stable observation
window passes. If application probes or SLOs are configured, include them before
calling the incident recovered.

### 3.3 `pod.scheduling.unschedulable`

Gather Pod scheduling conditions/events, scheduler name, requests, init-container
and sidecar accounting, overhead if exposed, RuntimeClass, node selectors,
affinity/anti-affinity, topology spread, taints/tolerations, PVC topology, and
relevant Node allocatable/status information when authorized.

Separate these branches:

- CPU, memory, ephemeral storage, Pod-count, or extended-resource capacity.
- Required affinity, topology spread, selector, taint, or OS/architecture mismatch.
- Unbound PVC or storage topology constraints.
- Scheduling gates or a custom scheduler/controller waiting by design.
- Node autoscaler unavailable, at a provider limit, or unable to provision a
  matching node pool, but only when provider/controller evidence is available.

Do not claim to reproduce the scheduler from a partial snapshot. Scheduler
plugins, reservations, races, device allocation, and unobserved workloads can
invalidate an apparent fit calculation. Report “observed constraints exclude all
visible nodes” or “scheduler reports insufficient memory” at the correct strength.

Remedies require intent: correct an erroneous selector from an approved source,
request capacity, or adjust a reviewed resource budget using historical evidence.
Never automatically remove a taint, relax affinity, lower requests to near zero,
or disable topology protection simply because it makes scheduling possible.

Verification: the intended Pod or its controller-created replacement schedules
on a compatible node and proceeds to startup/readiness. Scheduling alone is an
intermediate success, not application recovery.

### 3.4 `container.image.pull`

Gather the exact image reference per affected container, waiting reason, matching
events, Pod node OS/architecture, service account, imagePullSecret references,
and successful siblings using the same image or resolved image ID.

Classify observed errors as reference/tag not found, authorization denied,
registry rate limit, DNS/timeout, certificate failure, architecture incompatibility,
or unknown. Do not infer one from the generic `ImagePullBackOff` status alone.
Private-registry probing is an optional configured connector; do not extract
registry credentials from Kubernetes Secrets to perform it automatically.

Prepare image changes only when an intended digest/reference comes from an
approved source or operator input. Replacing a tag with `latest`, copying an
unrelated imagePullSecret, or switching to an untrusted registry is not a fix.

Verification: the affected revision resolves the intended image, the container
starts, and readiness/rollout checks succeed. A cached successful image on one
node does not prove the registry problem has disappeared on all nodes.

### 3.5 `container.configuration.missing`

Gather Pod/template references to ConfigMaps, Secrets, projected volumes, service
accounts, and individual keys, with their `optional` semantics. Collect matching
startup/create events and namespace-scoped metadata for named dependencies.

Distinguish missing object, missing required key, invalid mount/configuration,
wrong namespace, and unreadable evidence. For missing Secrets, inspect adjacent
generator resources in the same namespace (External Secrets Operator
`ExternalSecret`, Bitnami `SealedSecret`, or Vault `VaultStaticSecret`) using
relationship discovery. If a generator targets the missing Secret name, correlate
its status conditions (e.g. `SecretSynced: False`, provider 403, or expired token)
to report why the Secret was not generated rather than stopping at a surface-level
"secret not found" finding. Metadata-only Secret access can verify existence but
not the presence of a key. Do not promise key validation without disclosing and
authorizing the more sensitive read; prefer existing failure events when available.
Never persist Secret payloads into the investigation.

Prepare a correction only if the desired reference or missing data is supplied
by a known source. Sofka cannot infer a password, connection string, feature flag,
or complete application configuration from a Pod error.

Verification: the dependency exists with the intended contract, newly created
containers consume it successfully, and readiness stabilizes. Changing a ConfigMap
does not by itself prove every consumer reloaded it; projected volumes and
environment-variable consumers have different update behavior.

### 3.6 `container.crash.loop`

Gather per-container current and previous states, exit code/reason, termination
message, start/finish timestamps, restart count deltas, bounded current/previous
logs, recent revision changes, and dependency failures. Include init containers
and restartable sidecars without mixing their failures into the main container.

Classify only what is supported:

- Confirmed OOM termination delegates to the memory playbook.
- Probe-driven termination delegates to the relevant probe playbook.
- Repeated nonzero application exit with a structured configuration exception
  produces a configuration hypothesis with log evidence.
- Permission or filesystem errors direct collection toward securityContext,
  mount permissions, read-only roots, and storage conditions.
- An unrecognized stack trace becomes an application failure handoff; AI may
  help interpret it after disclosure approval.

Capture previous logs before proposing an action that destroys the useful
evidence. A restart count of zero is not health proof after Pod replacement;
compare container/Pod identity and use fresh windows.

Restart is a mitigation only for a specifically understood transient condition
or operator-approved hypothesis. It does not repair a deterministic bad command,
invalid configuration, or application exception. Do not loop restarts to make
the most recent status look green.

### 3.7 `container.memory.oom` and `container.cpu.saturation`

For OOM, distinguish a recorded `OOMKilled` reason from an exit code that could
have another cause. Gather container limits/requests, Node pressure, relevant
termination evidence, and historical working-set/RSS signals when the configured
provider supplies them. Sampling can miss peaks; report that uncertainty.

For CPU, distinguish request utilization, throttling evidence, Node saturation,
and actual application latency. A high CPU percentage is neither automatically
bad nor sufficient to justify scaling.

Historical providers must declare metric names, units, dimensions, timestamp
windows, missing-sample behavior, and sampling resolution. Record how a recommendation
was computed. Do not train a limit recommendation from a single Metrics API
snapshot or from unrelated containers with a matching name.

Candidate remedies: reviewed capacity/limit changes with quota/node-fit checks,
application profiling, or a controlled scale change after checking HPA/VPA ownership
and dependency capacity. Memory growth suggesting a leak calls for application
investigation even if a larger limit buys time.

Verification: no new OOMs/restarts over a configured meaningful window, memory
headroom and quota remain acceptable, and latency/error signals improve where
available. Mark a larger limit that merely delays recurrence as mitigation.

### 3.8 `container.probe.failure`

Collect startup/readiness/liveness probe types, timing, thresholds, named/numeric
ports, scheme, path, recent probe events, and bounded application logs. Separate
failure to start from removal from Service endpoints and from restart-producing
probe failure.

Possible causes: application boot duration, wrong probe path/port, process not
listening, TLS expectations, a failing dependency, CPU starvation, or a protocol
mismatch. Existence of a declared containerPort does not prove a process listens.
Only an authorized probe from a relevant network perspective can test reachability.

Never disable liveness/readiness or blindly increase all thresholds as a generic
repair. Prepare a timing or endpoint correction only with known application
intent or measured startup behavior.

Verification: the intended probe succeeds for its threshold/window, availability
stabilizes, and no new liveness restarts occur. Keep application-level incident
signals separate from Kubernetes readiness.

### 3.9 `workload.job.failure` and `workload.cronjob.missed`

Gather Job conditions, failure/completion policy, backoff/deadline, indexed job
status where supported, owned Pods, and the applicable CronJob schedule, time
zone, suspension, last schedule/success, and concurrency policy.

Differentiate a successful completed Job, expected concurrency skipping,
deadline exhaustion, failed initialization, repeated application failure, and a
controller/scheduling gap. Event retention and limited historical data can leave
the exact missed schedule unknown.

Rerunning a Job may duplicate payments, migrations, or batch writes. Require an
application-specific idempotency contract and reviewed input before offering an
executable retry. Otherwise prepare a command/source proposal for the owner.

Verification: the specific newly authorized run completes and any declared
business output check passes. A scheduled Pod starting is insufficient.

### 3.10 `workload.autoscaling.blocked`

Gather HPA target reference, conditions, desired/current replicas, min/max,
metrics availability, resource requests, stabilization behavior, and any VPA or
GitOps manager affecting the same fields. Correlate load and capacity only for
the target workload and time window.

Possible conclusions include a missing request for utilization calculations,
unavailable metrics, an enforced maximum, or a configured stabilization delay.
Manual scale changes must not compete with an active autoscaler. Prefer a
reviewed source/policy change or a capacity handoff. Model controller behavior
against discovered capabilities and
[Kubernetes HPA semantics](https://kubernetes.io/docs/concepts/workloads/autoscaling/horizontal-pod-autoscale/).

Verification: fresh metrics are available, the controller observes the intended
configuration, capacity responds within policy, and the application benefits.
Do not interpret a larger replica count as proof that latency or error rate recovered.

### 3.11 `workload.leader_election.lease_contention`

Targets: controller Deployments, StatefulSets, ingress controllers (e.g. `ingress-nginx`),
`cert-manager`, and custom operators utilizing `coordination.k8s.io/leases`.

Gather the matching `Lease` object in the workload's namespace (or `kube-system`/lease
namespace), `spec.holderIdentity`, `leaseDurationSeconds`, `renewTime`, and owned Pod
UIDs/events and recent logs for lease acquisition failures.

Separate these branches:

- Normal active-passive standby: non-leader replicas report unready or idle by design
  while the recorded leader Pod is healthy and renewing. Explain this configuration
  before treating standby unreadiness as an incident.
- Stale lease lockout: lease holder is a terminated, crashed, or missing Pod UID,
  and the lease duration has not yet elapsed or clock skew prevents acquisition.
- Lease thrashing / split-brain: rapid transitions of `holderIdentity` accompanied by
  API latency or network partition symptoms.

Remedies: report lease holder identity, remaining lease duration, and leader health.
Do not delete Lease objects automatically; force-deleting a lease during transient
slowness risks split-brain controller execution. Provide a controller-owner handoff.

Verification: the intended leader replica acquires the lease, transitions to Ready,
and renews without contention across the stability window.

### 3.12 `container.create.failure`

`ImagePullBackOff` is not the only way a container fails before it runs, and the
remaining reasons have different causes and different remedies. Separate them
by the exact waiting reason on the exact container rather than by a generic
"not starting" state:

- `InvalidImageName`: the reference does not parse. This is a manifest defect,
  not a registry or credential problem, and no pull was ever attempted.
- `CreateContainerConfigError`: the kubelet could not assemble the container
  configuration, typically a missing ConfigMap/Secret key, an unresolvable
  environment reference, or an invalid volume projection. Delegate to `3.5`.
- `CreateContainerError`: the runtime refused creation, for example a duplicate
  name, an unsupported mount, a bad working directory, or a rejected
  securityContext. Delegate securityContext rejections to `4.13`.
- `RunContainerError`: creation succeeded and the process failed immediately,
  commonly a missing entrypoint binary, a non-executable command, or a mount
  the process cannot use. Distinguish it from a crash loop of a process that
  did start.
- `ErrImageNeverPull`: `imagePullPolicy: Never` with no local image. The remedy
  is node image provenance, never a silent policy change.

Gather the waiting reason and message per container, the matching kubelet
events, the resolved command/args and mounts, and the runtime/OS of the node.
Do not report a registry hypothesis for a reason that never reached the registry.

Verification follows the delegated rule; for a manifest defect, the intended
revision must produce a container that reaches Running, not merely a changed
reason string.

### 3.13 `container.init_sidecar.ordering`

Targets: Pods with init containers, and clusters where init containers declare
`restartPolicy: Always`, which makes them native sidecars that must reach
readiness before later containers start.

Gather the ordered init container list, each one's restart policy, state,
restart count, and startup probe, plus the main containers' states and the Pod's
overall phase. Feature support depends on the cluster version, so gate the
sidecar interpretation on discovered capability rather than on the field alone.

Separate these branches:

- A classic init container running normally: later containers have not started
  by design. Report expected sequencing with its elapsed time, not a fault.
- A classic init container failing or looping: the Pod never progresses.
  Delegate to the crash, configuration, or dependency rule at that container.
- A native sidecar that starts but never becomes ready: every later container is
  blocked on it. Name the sidecar, not the application container, as the blocker.
- A sidecar that exits: its restart policy governs whether the Pod recovers or
  the whole Pod is restarted; report the actual configured behavior.
- A dependency deadlock: an init container waiting on a service whose backend is
  this same Pod, or on a sidecar that starts later in the order. Show the cycle.

Do not attribute a sidecar's failure to the application container merely because
the application is the resource the operator selected. Remedies are source
corrections to ordering, probes, or the dependency; removing an init container
or a readiness requirement to make a Pod appear to start is not a repair.

Verification: the blocking container reaches its intended terminal or ready
state, later containers start in order, and the Pod reaches readiness.

### 3.14 `workload.statefulset.ordinal_blocked`

StatefulSet semantics differ enough from Deployments that `3.2` cannot cover
them. Gather the update strategy and partition, `podManagementPolicy`, the
ordered Pod list with per-ordinal state, the current/update revisions, the
governing headless Service, and the `volumeClaimTemplates` with the PVCs those
templates actually produced.

Separate these branches:

- Ordered blocking: with the default policy, one unhealthy ordinal stops every
  later ordinal. Name the blocking ordinal and its own failure, and state that
  the later Pods are waiting rather than broken.
- Partitioned rollout: ordinals below the partition are not meant to update.
  Explain the configuration before reporting a stalled rollout.
- Missing or misnamed governing Service: stable network identity never resolves,
  which surfaces as application connection failures rather than as a Pod fault.
- Template drift: `volumeClaimTemplates` are immutable after creation, so a
  changed template does not alter existing claims and can leave old and new
  ordinals with different storage. Report the divergence explicitly; a
  recreate-and-migrate procedure is out of scope for an automated remedy.
- Per-ordinal storage failure: delegate to `4.6`/`4.7` with the specific claim,
  not with the template.

Remedies are source corrections and owner handoffs. Deleting a stuck ordinal to
force recreation is an operator procedure with data consequences and no
automatic recipe; forced deletion of a StatefulSet Pod can break the at-most-one
guarantee the workload relies on.

Verification: the blocking ordinal reaches Ready, subsequent ordinals proceed in
order, and the intended revision reaches the intended ordinals under the
configured partition.

### 3.15 `pod.evicted` and `pod.preempted`

A Pod that disappears is not always a crash. Gather the terminal Pod status and
reason where the object still exists, the disruption/eviction events, the Pod's
`priorityClassName` and resolved priority, its QoS class, its requests relative
to usage where measurable, the node's pressure conditions, and the controller's
replacement Pods.

Separate these branches:

- Node-pressure eviction: the kubelet reclaimed resources. QoS class and the
  gap between requests and actual usage determine selection order, so a
  `BestEffort` or over-consuming container is evicted first. Delegate node
  pressure itself to `4.8`.
- Preemption: the scheduler removed a lower-priority Pod to place a higher one.
  Name the preemptor when the evidence identifies it. This is the cluster
  working as configured, and the remedy is priority/capacity policy, not a
  workload repair.
- API-initiated eviction: a drain, descheduler, autoscaler consolidation, or
  another controller called the eviction API. Identify the requester where the
  event records it, and check disruption budgets.
- Unmanaged Pod loss: a Pod with no controller is not recreated. Say so plainly
  rather than reporting a rollout problem.

Evicted Pod objects are garbage collected, so absence is expected and the
replacement Pod's own state is the live evidence. Remedies are reviewed
requests/limits changes, priority or capacity policy handoffs, and disruption
budget review. Raising a Pod's priority to win preemption shifts the failure
onto another workload and is never an automatic remedy.

Verification: replacements schedule and stay running across the stability
window with no repeated eviction signature for the same fingerprint (`2.12`).

### 3.16 `container.termination.graceful`

Termination behavior explains incidents that look like unrelated request errors
during every rollout. Gather `terminationGracePeriodSeconds`, preStop hooks,
the observed interval between deletion timestamp and container finish, the exit
reason (including signal-derived exit codes), readiness state during shutdown,
and the endpoint removal timing for Services that selected the Pod.

Separate these branches:

- Clean shutdown within the grace period: expected, even with a nonzero exit.
- Grace period exhausted and the container killed: the process ignores or
  outlives SIGTERM. Report the observed shutdown duration against the configured
  period; this is an application behavior finding, not a Kubernetes fault.
- A preStop hook that fails, hangs, or consumes the entire period.
- Traffic during shutdown: endpoint removal and container termination are
  concurrent, so in-flight requests can fail even when the Pod terminates
  correctly. Present this as a known race with a source-level remedy rather than
  as endpoint controller breakage.

Remedies are source changes to the grace period, hook, or signal handling with
known application intent. Increasing the grace period to hide a process that
ignores SIGTERM is mitigation, and shortening it to speed a rollout risks data
loss.

Verification: shutdown completes within the configured period, no kill-on-timeout
signature recurs, and the application error signal during rollout improves where
it is measurable.

### 3.17 `workload.symptom.unexplained`

The operator reports a problem and every Kubernetes signal is healthy. This is a
supported outcome with a deterministic path, not only an AI escalation, and it
must be reachable without any provider or model configured.

Trigger: a `symptom=` argument, or an investigation whose rules all pass. Gather
the same evidence any healthy-path investigation collects, plus the checks that
distinguish "healthy object" from "healthy application": recent revision and
configuration changes within the symptom window (`5.1`), restart and termination
history that has since stabilized, endpoint and readiness transitions inside the
window, recent evictions or node events for the affected identities, and
configured application signals where they exist.

Report a `healthy` Kubernetes state and an explicitly unexplained application
symptom together. Never collapse the two: "all Pods are Ready" is not an answer
to "requests are failing". The output states what was checked and passed, which
application-level evidence is unavailable and why, the most recent change that
overlaps the symptom window with its correlation strength, and the next check
that would distinguish the remaining candidates, including the ones needing
access Sofka does not have.

Remedies: none. The deliverable is a handoff (`5.7`) with the symptom, window,
ruled-out infrastructure causes, and the exact unanswered question. If AI is
configured, this is the canonical `application-semantics` escalation, and the
deterministic report above is what it starts from.

Verification: not applicable. An investigation that ends here is `diagnosed` only
in the sense of ruling out infrastructure; the session outcome is `inconclusive`
unless an application check is configured and passes.

## Block 4 — Deterministic playbooks: networking, storage, nodes, and platform failures

### 4.1 `network.service.backends`

Gather Service type, selectors, ports/targetPorts, IP family, traffic policy,
EndpointSlices, endpoint conditions, matched Pods, and named-port resolution.
Track endpoint targetRefs and Pod UIDs when available. Selectorless and ExternalName
Services need separate paths; a missing selector is not automatically a defect.

Decision tree:

- Complete selection yields no Pods: report the selector mismatch; ask for known
  backend intent before constructing a selector correction.
- Matching Pods exist but none are ready: delegate to workload/container rules.
  Where Pods are stuck in `ContainerCreating` with sandbox errors, distinguish CNI
  IPAM exhaustion (e.g. AWS VPC CNI out of secondary ENI IPs, Calico/Cilium pool
  exhaustion) and `hostPort` address collisions from container runtime faults.
- Ready Pods exist but endpoint data is absent or inconsistent: investigate the
  controller and collection freshness; do not write EndpointSlices manually.
- Named targetPort fails to resolve or numeric port disagrees with an approved
  application contract: prepare a narrow service/source correction.
- EndpointSlices exist and agree with Pod readiness: metadata checks pass, but
  actual traffic delivery remains untested without a permitted active probe.

Account for terminating/serving endpoints, headless discovery, and readiness
publication settings. Avoid a simplistic “zero ready endpoints means broken”
rule for intentionally unusual Service configurations. Follow the separation
of selection, ports, endpoints, and traffic in the
[Kubernetes Service debugging guide](https://kubernetes.io/docs/tasks/debug/debug-application/debug-service/).

Verification: intended backends are selected, endpoint state converges, and a
configured application check from the relevant perspective succeeds. A port-forward
test may bypass part of the real network path; label that limitation explicitly.

### 4.2 `network.dns.failure`

Gather the failing name from operator input or approved evidence, Pod dnsPolicy
and dnsConfig, namespace/search context, hostNetwork setting, DNS Service endpoints,
and DNS component health when accessible. Prefer metadata and existing logs first.

Distinguish NXDOMAIN, timeout, SERVFAIL, search-name ambiguity, upstream resolution
failure, and application caching. A DNS result from the laptop running Sofka
does not prove resolution from a Pod. Label every result with its source
namespace, Pod/network context, resolver, protocol, and observation time.

Active DNS tests require the probe capability. A helper Pod is an explicit
runtime operation with an owned lifecycle; merely naming a tool `diagnostic`
does not make creating it read-only.

Candidate remedies: correct an intended hostname/search configuration, repair
the backend DNS workload through its own diagnosis, or hand off to the DNS owner.
Do not automatically edit CoreDNS configuration or change upstream resolvers
based on one failure.

### 4.3 `network.policy.path`

Input must identify a source and destination identity, protocol, port, and
direction. Collect applicable namespace/Pod labels and NetworkPolicies for both
sides. Explain source egress and destination ingress separately, including the
effect of selector combinations and default isolation.

Kubernetes policies compose additively, and both directions must allow a connection
where their respective endpoints are isolated. Policy declarations alone do not
prove dataplane enforcement; implementation behavior and traffic transformations
can matter. See the
[NetworkPolicy semantics](https://kubernetes.io/docs/concepts/services-networking/network-policies/).

Output one of `declared-allowed`, `declared-blocked`, `partially-evaluated`, or
`unsupported-policy-semantics`. Vendor CRDs, service meshes, host firewalls,
NAT, named-port resolution, and unobserved namespaces can lower certainty.
Do not claim full connectivity from a static standard-policy evaluator.

An approved probe can strengthen or contradict the hypothesis. A policy change
requires known communication intent and an exact narrow diff. Never remove
default-deny or add a broad allow-all policy as an automatic repair.

### 4.4 `network.ingress.route` and `network.gateway.route`

Gather the discovered Ingress/Gateway API resource, class/controller identity,
listeners, parent references, backend references, namespace permissions, host/path
matches, TLS reference metadata, and status conditions for the relevant generation.
Controller-specific annotations are interpreted only by a versioned integration.

Classify rejection, unresolved backend, unauthorized cross-namespace reference,
unready listener, TLS issue, missing backend endpoints, or apparently accepted
configuration without traffic proof. Show the failing hop, not a flat dump of
every route and Service in the namespace.

For external checks, require a configured destination and preserve Host/SNI.
DNS, load balancer, gateway, and backend failures are distinct. Do not let a
model-provided URL or a resource annotation choose an unrestricted HTTP target.

Candidate remedies are source changes for a verified backend/port/hostname
mismatch, a certificate-owner handoff, or a controller diagnosis. Changes to
public traffic routing require explicit review and a measurable post-change check.

### 4.5 `security.certificate.expiry` and `security.certificate.issuance`

Prefer cert-manager resource status, issuer references, certificate conditions,
renewal metadata, and events. If certificate parsing is necessary, obtain only
an explicitly permitted certificate value and never export a Secret object or
private key to AI. Mark inability to inspect the certificate as a capability gap.

Distinguish expired/not-yet-valid certificates, wrong hostname/SAN, incomplete
trust chain, unavailable issuer, and challenge failures. A current certificate
in Kubernetes is not proof that an application or load balancer reloaded it.

The initial implementation produces issuer/controller-specific guidance and
source proposals. Any future renew/reload recipe must have documented controller
semantics, rate limits, and renewal/reload verification. Do not delete TLS Secrets
to force issuance or weaken client verification to suppress an error.

### 4.6 `storage.claim.pending`

Gather PVC phase/conditions/events, requested size, access modes, volume mode,
StorageClass reference and binding mode, selected-node annotation if present,
bound PV identity if any, and consuming Pods' scheduling constraints.

Distinguish a nonexistent StorageClass, unavailable provisioner, capacity/provider
failure, incompatible static PV, and topology placement. For bound PVs with
`nodeAffinity` constraints (e.g. cloud volumes pinned to a specific Availability
Zone), verify whether consuming Pod scheduling constraints or Node selectors
conflict with the volume's required zone topology (`volume node affinity conflict`).
With delayed binding, a Pending PVC can be expected until a suitable consumer is
scheduled. Treat the Pod and claim as a coupled scheduling problem rather than
racing to replace the claim. See [persistent volume lifecycle](https://kubernetes.io/docs/concepts/storage/persistent-volumes/).

Candidate remedies: approved template/class correction for a new claim,
provisioner investigation, or capacity handoff. Existing bound claims, immutable
fields, and StatefulSet templates need explicit migration analysis. Deleting
and recreating a PVC is never a generic automatic remedy.

### 4.7 `storage.mount.attach` and `storage.capacity`

Gather Pod mount/attachment events, claim/PV references, CSI driver identity,
VolumeAttachment status when authorized, Node placement, mount flags, access mode,
and provider/controller conditions. Read filesystem usage from an already
configured metrics provider before considering exec or a helper workload.

Distinguish an attachment to an old node, topology mismatch, mount permission
failure, CSI health, full filesystem, full inode space if measured, and backend
capacity. Distinguish `ReadWriteOnce` from `ReadWriteOncePod` (RWOP): RWOP strictly
forbids multiple Pods on the same node or across nodes from mounting simultaneously,
which frequently blocks rolling updates when a replacement Pod cannot attach until
the old Pod fully terminates. `ReadWriteOnce` alone is not evidence of single-Pod
exclusivity; diagnosis must consider actual placement, access mode, and driver semantics.

Expansion is a later high-impact recipe requiring driver/class support, known
cost/size intent, quota checks, and a clear statement that shrink/rollback may be
unavailable. Do not automatically detach, format, fsck, delete files, change
reclaim policy, or attach the volume to a privileged debugger.

Verification depends on the operation: claim/controller conditions, successful
mount, observed filesystem capacity where measurable, and application health.
An API accepted size request is only the start of storage expansion.

### 4.8 `node.unhealthy` and `node.pressure`

Gather Ready/pressure conditions with timestamps, relevant lease information,
taints, allocatable, system component Pod status, recent evictions, and affected
workload distribution. Missing permission to inspect Nodes should not suppress
the Pod's own node-related evidence.

Group correlated symptoms by Node, zone, runtime, and component when the evidence
supports that grouping. Avoid deriving host disk usage, kubelet health, or a
kernel fault from a generic NotReady state.

Initial output is a diagnosis and handoff. Cordon, drain, runtime restart, disk
cleanup, or machine replacement are separate high-impact operator procedures.
If drain is ever exposed through `:fix`, route it through the existing eviction
path, honor disruption controls, and apply additional incident impact limits.

Do not confuse a PodDisruptionBudget with protection against every source of
downtime. Kubernetes describes its scope and controller behavior in
[Disruptions](https://kubernetes.io/docs/concepts/workloads/pods/disruptions/).
A rolling restart must also respect the controller's rollout policy and Sofka's
own availability budget; the executor cannot assume PDB enforcement for it.

### 4.9 `platform.authorization.denied`

Distinguish the operator identity used by Sofka from the workload service account
and any controller identity implicated by an event. Sofka's access review does
not establish another identity's permissions.

Collect the exact denied verb/resource/subresource/namespace and API error when
available. Use narrowly scoped SelfSubjectAccessReview for Sofka's own capabilities.
Rules-review incompleteness must not be treated as a definitive denial or grant.
The actual API remains the enforcement point even after a positive preflight.

Produce a minimum-scope permission proposal only for review, including why it is
needed and which operation it would enable. No automatic cluster-admin grant,
impersonation, token creation, or reuse of a more privileged credential.

### 4.10 `platform.admission.quota`

Gather controller/Pod creation errors, namespace ResourceQuota and LimitRange
when visible, admission policy references, webhook Service health, and the failed
object's relevant resource/security settings.

Separate exhausted quota, LimitRange defaulting/validation, policy rejection,
webhook timeout, unreachable webhook backend, and TLS/certificate problems.
Specifically identify circular webhook deadlocks: when a `ValidatingWebhookConfiguration`
or `MutatingWebhookConfiguration` with `failurePolicy: Fail` intercepts the namespace
or Pod creation of its own backend Service, or intercepts critical platform dependencies
like CNI or DNS that the webhook backend requires to start. A failure to create Pods
can be a control-plane dependency incident even when the workload template is correct.

Candidate remedies: a source manifest complying with known policy, recovery of
the webhook workload, or a quota-owner request. Do not delete a webhook, switch
failure policy to ignore, or disable security admission as a default remedy.
Bound preflight calls because admission participates in their execution too;
see [admission webhook guidance](https://kubernetes.io/docs/concepts/cluster-administration/admission-webhooks-good-practices/).

### 4.11 `platform.api.unavailable`

Distinguish local DNS/connectivity, TLS, authentication, authorization, API throttling,
partial API-group discovery failure, and server unavailability. Reuse Sofka's
runtime request diagnostics and configured transport behavior.

Cached resource evidence may still help, but display its age and mark live
verification unavailable. Stop repetitive graph expansion if the API is degraded.
Honor Retry-After and session budgets. Do not silently disable certificate checks,
modify kubeconfig, switch contexts, or escalate to SSH.

### 4.12 `resource.terminating` and unsupported controller cases

Gather deletion timestamps, grace period, finalizers, owner identity, relevant
controller conditions/events, and dependent resources where permitted. Identify
which controller owns a cleanup obligation and whether it is available.

Never strip finalizers or force-delete storage/stateful resources just to remove
the visible symptom. A deleted API object can leave infrastructure, data, or
processes behind. Prepare a cleanup-owner handoff with exact identifiers.

Unknown CRDs receive generic condition/observed-generation/event analysis and
relationship navigation. Adopt the standard `metav1.Condition` convention (KEP-1623)
and `kstatus` reconciliation heuristics: check standard condition types (`Ready`,
`Stalled`, `Reconciling`), verify whether `observedGeneration >= metadata.generation`,
and evaluate negative-polarity condition types (`Degraded`, `Failed`). This gives
deterministic health evaluation across conformant custom resources without hardcoded
per-CRD logic. Report `unsupported-controller-semantics` for stronger claims only when
conditions lack standard schema or exhibit ambiguous custom states.

### 4.13 `platform.admission.pod_security`

Pod Security admission and securityContext rejection are common enough, and
specific enough, to separate from the general admission rule in `4.10`.

Gather the namespace's `pod-security.kubernetes.io/enforce`, `audit`, and `warn`
labels with their versions, the rejection message from the controller or Pod
creation error, the workload's pod- and container-level securityContext, the
service account, and any related policy CRDs the cluster actually exposes.

Distinguish:

- Enforce-level rejection at admission: no Pod is created, so the symptom appears
  on the controller, not on a Pod. Name the failing field and the level it
  violates (`baseline` or `restricted`), and report `audit`/`warn` levels as
  separate, non-blocking configuration.
- Runtime rejection after admission: `runAsNonRoot` with an image whose user
  resolves to root, an unwritable `readOnlyRootFilesystem`, a failing fsGroup or
  volume ownership change, or a seccomp/AppArmor profile the node lacks.
  These surface as `CreateContainerError` (`3.12`) or as an immediate exit.
- Third-party policy engines: report their identity and decision as attributed
  evidence. Their semantics are not Pod Security semantics.

Remedies are source changes that satisfy the enforced level with known
application intent: a non-root user the image supports, a dropped capability the
process does not need, a writable volume for a path the process writes.
Lowering a namespace's enforce level, deleting a policy binding, or adding a
privileged exemption is never an automatic remedy; it is a security decision
with a named owner.

Verification: the intended revision is admitted, containers start, and no
audit/warn signal for the same field remains. A Pod that starts because
enforcement was weakened is not a recovered incident.

### 4.14 `platform.api.removed_version`

After a cluster upgrade, a workload can fail because its manifest or its
controller targets an API version the server no longer serves. Nothing in the
running object's own status explains it, so it needs its own rule.

Gather the discovery document for the relevant groups, the server version, the
failing request's group/version/resource, and, where the failure is a controller's
rather than an operator's, that controller's version and the resources it
reconciles. Distinguish removed (no longer served), deprecated but served, and
never present because the CRD or API server feature is absent.

Report the exact group/version, its replacement where discovery shows one, and
the owner that must change: a source manifest, a Helm chart or Kustomize base,
or a controller that needs an upgrade. Deprecation warnings the API server
returns are attributed evidence and belong in the finding, not in a log line.

Discovery failure is not removal (`2.7`). A group that cannot be listed produces
a capability gap, never a removed-API finding.

Remedies are source or controller upgrades prepared through `5.3`. Sofka does
not rewrite manifests to a new API version automatically; conversion is rarely a
field rename and the semantics can differ.

Verification: the intended object is accepted at the served version and its
controller reconciles it. A successful apply is not proof the converted spec is
semantically equivalent.

### 4.15 `mesh.sidecar.injection`

In a meshed cluster, an uninjected or unhealthy proxy is a frequent cause of
symptoms that `4.1` and `3.8` would otherwise attribute to the application.
Detect the mesh through discovery and its own resources; never assume one.

Gather the injection configuration actually in effect (namespace and workload
labels/annotations, the injecting webhook and its failure policy), the Pod's
container list including the proxy, the proxy's readiness and startup ordering
relative to the application, and mesh policy objects that apply to the workload.

Separate these branches:

- Not injected: the webhook did not run, was unavailable at Pod creation, or the
  labels do not select this workload. A Pod created while the webhook was down
  stays uninjected for its whole life; recreation is what applies injection,
  which is why an apparently identical replica set can behave differently.
- Proxy unready: the application is blocked or unreachable behind a proxy that
  never became ready. Name the proxy, not the application.
- Startup ordering: the application starts before the proxy is ready and its
  outbound calls fail during that window unless the mesh is configured to hold
  the application. Report the configured behavior and the observed window.
- Policy denial: mesh authorization or peer-authentication rules reject traffic
  that Kubernetes NetworkPolicy would allow. `4.3` cannot see these; report
  `partially-evaluated` there and carry the mesh decision here.
- Port/protocol handling: a port the mesh treats differently than the
  application expects, or traffic that bypasses the proxy entirely.

Remedies are source or mesh-policy changes with a named owner. Removing
injection or disabling a policy to restore traffic is a security change, not a
repair. Verification includes the proxy reaching readiness and the application
signal recovering, because either alone can be misleading.

### 4.16 `node.capacity.autoscaler`

`3.3` stops at "no node fits". Whether capacity is coming, and why it is not,
lives in the autoscaler, and the answer is a different remedy for the operator.

Detect the provisioner through discovery and its own resources rather than
assuming a vendor. For the cluster autoscaler, read its published status where
it is exposed and the scale-up/scale-down events it records for the pending Pod.
For Karpenter-style provisioners, read the NodePool/NodeClass and NodeClaim
objects, their conditions, and the launch or registration failures recorded on
them.

Distinguish: no provisioner installed; a provisioner that considered the Pod and
found no compatible pool; a pool at its configured limit; a provider quota,
capacity, or instance-type failure; a node that was created but never registered
or never became Ready; and consolidation or disruption activity that is removing
capacity while the Pod waits. Report the time the Pod has been pending against
the provisioner's own observed cycle, so "capacity is being provisioned" is
distinguishable from "nothing is going to happen".

Remedies are capacity and policy handoffs with the exact constraint that
excluded every pool, plus the reviewed workload-side option where one exists.
Sofka does not raise a provisioner limit, edit a node pool, or change a cloud
quota. Where the workload's own constraints are the exclusion, prepare a source
proposal only with known intent, never by relaxing a constraint that was
deliberate.

Verification: a node matching the constraints registers Ready, the intended Pod
schedules on it, and startup proceeds. A created node is not a scheduled Pod.

## Block 5 — Change correlation, GitOps, observability, and external integrations

### 5.1 Change analysis without pretending correlation is causation

Build a timeline from only available sources: current object generations,
ReplicaSets/controller revisions, Sofka's session timeline, operator actions,
GitOps revisions, Helm release revisions (`5.8`), provider deployment events,
and approved CI history.
Store source timestamps and collection times independently; clock skew and
unknown historical coverage are explicit evidence limitations.

Normalize change candidates into `{identity, time_window, change_type, before,
after, provenance, completeness}`. Compare image digests, template fields,
configuration references, resource requests/limits, routing, and dependency
versions. Suppress volatile status/managedFields noise in the display, while
retaining the limited manager metadata needed for ownership analysis locally.

Rank a candidate higher when it precedes the failure, affects the failing revision,
and has a plausible evidence-backed mechanism. A recent unrelated deployment
must remain low relevance. Stable old replicas plus failing new replicas is useful
contrast, but not proof that an image change rather than a changed dependency
caused the failure.

Require at least one mechanism-specific finding before offering a deterministic
root-cause claim. Otherwise show “failure began after revision X; cause unconfirmed”
and propose the next distinguishing check. Absence of historical data is not
evidence that nothing changed.

### 5.2 GitOps and controller ownership

Reuse `src/gitops.rs`, `src/argocd.rs`, and their app gatherers for Flux and Argo CD
relationships, conditions, and managed-resource navigation. Extend their outputs
with typed provenance rather than scraping rendered view text.

Ownership assessment combines controller references, recognized labels/annotations,
field managers, and configured source mappings. A field-manager string alone is
not enough to identify the owning repository, file, or intended value.

Output one of:

- `source-resolved`: exact repository, revision, directory, render context, and
  source location are verified through configured access.
- `controller-resolved`: controller/Application known, exact source field unknown.
- `multiple-managers`: potentially conflicting ownership; require review.
- `unmanaged-or-unknown`: no reliable source mapping, not proof of no reconciler.

Flux reconciliation and Argo CD automatic/self-heal behavior can reassert declared
state. The default remedy for managed configuration is a source change, not a
temporary live edit. Reconcile requests themselves can trigger changes and must
pass execution policy. Consult the discovered controller version against
[Flux Kustomization behavior](https://fluxcd.io/flux/components/kustomize/kustomizations/)
and [Argo CD automatic sync behavior](https://argo-cd.readthedocs.io/en/stable/user-guide/auto_sync/).

### 5.3 Source change workflow

1. Resolve the repository and immutable base revision through an explicitly
   configured integration. Do not trust a workload annotation as a fetch URL.
2. Identify whether the object is raw YAML, Kustomize output, Helm output, an
   operator-generated child, or a multi-source composition. For a Helm-rendered
   object, `5.8` resolves the release, revision, and supplied values first; the
   editable source is the chart input, not the rendered manifest.
3. Locate the actual source value and record mapping confidence. A generated
   manifest is not automatically an editable source file.
4. Prepare the smallest source diff and a rendered desired-object comparison.
   Rendering external chart dependencies or repository scripts needs declared
   tooling and permissions; never execute hooks merely to inspect a repository.
5. Validate schema and configuration locally where possible, then optionally
   perform permitted server dry-run of relevant rendered objects.
6. Present the base revision, changed fields, expected affected objects, tests,
   rollback/source-revert path, and unresolved application assumptions.
7. Save a local patch by default. Creating a branch, pushing, or opening a PR
   requires the configured repository write capability and explicit user intent.
8. After merge/deployment, watch the expected GitOps revision and resulting
   workload generation, then evaluate the original recovery checks.

Do not auto-merge, auto-approve CI, or expand the patch to unrelated manifests.
A force-push, stale base revision, or another controller deployment invalidates
the prepared plan and requires regeneration.

### 5.4 Observability integration contract

Reuse the existing metrics/log transports, including configured endpoints and
API-server proxy access. Existing provider auto-discovery may be used only within
`:fix`'s collection policy and namespace/endpoint budget; discovery alone does
not authorize unrestricted service-proxy access or AI disclosure.

At the baseline, `:rightsize` uses historical metrics with documented name-pattern
matching limitations. Remediation must not silently inherit those assumptions.
Require verified cluster/namespace/container identity mapping, and report when
historical Pod UIDs or exact ownership cannot be reconstructed.

Define capability interfaces rather than requiring one vendor:

| Capability      | Input contract                                               | Output contract                                                  |
| --------------- | ------------------------------------------------------------ | ---------------------------------------------------------------- |
| Metrics         | Approved query template, identity mapping, time window, step | Typed series/scalars, units, labels, warnings, gaps              |
| Historical logs | Concrete scope, containers, time window, bounded filter      | Excerpts with timestamps, source IDs, truncation                 |
| Traces          | Configured service identity and bounded error/latency window | Aggregates and selected spans, with sensitive attributes removed |
| Alerts          | Configured service/cluster scope and window                  | Active/resolved signals with rule and interval provenance        |
| Deployments     | Known repository/application mapping                         | Revision, deployment time/status, approved diff metadata         |
| Cloud read-only | Explicit provider/account/region/resource mapping            | Quota, health, or incident signals with capability gaps          |

Represent provider empty, partial, warning, timeout, and error responses separately.
For Prometheus-compatible APIs, honor the API's result types and warnings rather
than coercing every response into one scalar. See
[Prometheus HTTP API](https://prometheus.io/docs/prometheus/latest/querying/api/).

### 5.5 Queries and cross-signal reasoning

Ship bounded query templates per playbook and backend. Parameters come from
validated resource identity and windows, with correct language-specific escaping.
AI initially requests a template ID, not arbitrary PromQL/LogsQL or a URL.

- Keep query cardinality and response bytes bounded independently. A tiny response
  can still require an expensive backend scan.
- Record metric unit conversions and rate/quantile window choices.
- Distinguish application latency/error/saturation from infrastructure utilization.
- Correlate counter resets and missing samples with Pod replacement.
- Treat sampled traces and logs as partial; their absence does not establish
  the absence of an error.
- Display unavailable SLO verification explicitly. Do not equate all Pods Ready
  with a recovered user-facing service when the incident was latency or errors.

### 5.6 Scanners and the Wasm experiment

Popeye, Trivy, and other installed scanners can contribute attributed evidence.
They are optional. First useful diagnosis must not require downloading tools,
starting a full-cluster scan, or receiving a catalog response.

`:fix` treats plugin reports as untrusted diagnostic input. Validate report schema,
scope, size, tool version, observation time, and claimed resource identities.
A plugin's “critical” finding does not become a remediation command.

If the Wasmi experiment is adopted separately:

- Ship one shared runtime with Sofka and distribute portable guest artifacts.
- Define capability-scoped host calls for evidence; no general shell/host-exec
  escape hatch in a supposedly constrained diagnostic plugin.
- Apply memory/fuel or equivalent execution limits, deadlines, output limits,
  package integrity checks, and cancellation to every guest.
- Keep pure guest analysis distinct from native tools such as the Popeye scanner;
  a portable renderer does not make its external scanner platform independent.
- Version the diagnostic contract independently of the rendering protocol.

Do not merge the experimental per-Popeye host code into this plan branch. Decide
runtime integration through its own design and compatibility review.

### 5.7 External dependency incidents and handoff

For databases, queues, caches, object storage, cloud load balancers, and identity
systems, correlate only configured signals. An application's connection timeout
is evidence of failure to connect, not proof that the dependency is down.

Prepare a handoff containing affected service, failing operation, first/last
observation, impact, relevant correlation IDs, checks performed, competing
hypotheses, and the exact next check needing another team's access. Avoid raw
connection strings, request bodies, customer data, or credentials.

An optional issue/incident integration can publish a reviewed handoff. Sending
messages, creating incidents, or paging a team is a separate external action;
it is not implied by opening `:fix` or enabling AI analysis.

### 5.8 Helm release history as change evidence

Sofka already decodes Helm's release storage natively: one row per release, the
full revision history, each revision's supplied values, its rendered manifest,
and its notes, without a `helm` binary and without an external API. For change
correlation this is the strongest source available in a Helm-managed cluster,
and it is local to the same cluster the investigation is already reading.

Resolve the owning release from the standard release metadata on the object
(`app.kubernetes.io/managed-by`, release name and namespace annotations), then
confirm it by finding that object in the release's own rendered manifest. A
matching label alone is `controller-resolved` at best; presence in the rendered
manifest is what makes it `source-resolved` for the release.

From the resolved release, produce typed change candidates in the `5.1` shape:

- The deployed revision, its chart name and version, its status, and the time it
  was last deployed, against the revision that preceded it.
- The values diff between two revisions, structurally rather than as text.
- The rendered-manifest diff restricted to the failing object and the objects it
  depends on, not the whole release.
- Whether the current failure window starts after the most recent revision, with
  the clock caveats in `2.10`.

A release revision is not an audit trail of the cluster. A live edit, another
controller, or a Flux HelmRelease reconcile can change an object without a new
Helm revision, and a failed upgrade can leave a release whose recorded revision
never fully applied. Report the release's own status alongside the diff.

Helm values are secret-bearing by default and are treated as such everywhere
this evidence is used. Release storage is itself a Secret, and supplied values
routinely carry passwords, tokens, connection strings, and private certificates.
A values diff therefore reports which keys changed, at what path, with values
withheld unless the key is allowlisted under `9.13`; a rendered-manifest diff is
restricted to the allowlisted fields of the failing object rather than the whole
document; nothing from either is persisted to history or sent to an AI provider
without its own category approval and preview. The count of withheld values is
shown, so a redacted diff is never mistaken for an empty one.

Where a HelmRelease resource manages the release, ownership belongs to the Flux
controller (`5.2`) and the remedy is the HelmRelease source, not a direct Helm
operation. Rollback exists in Sofka today as an operator action that shells out
to the `helm` binary; it is not a `:fix` recipe. Exposing it later needs a typed
recipe with chart-version, values, and hook consequences in the preview, a
verified absence of a competing controller, and its own verification, because a
rollback re-runs hooks and can move data as well as manifests.

## Block 6 — Remediation planning, authority, execution, verification, and recovery

### 6.1 The boundary between a suggestion and an operation

All executable changes originate from reviewed recipes compiled into Sofka or
an equivalently reviewed future extension. A deterministic finding, model answer,
plugin report, or imported incident may request a recipe; none supplies arbitrary
shell commands or an unrestricted Kubernetes patch to the executor.

Initial typed operation variants:

- `PatchKnownFields`: a recipe-specific allowlist of paths, value types, and
  expected-before predicates on a pinned existing resource.
- `ScaleWorkload`: scale subresource with explicit replicas, bounds, and a
  verified absence of conflicting autoscaler/controller ownership.
- `RequestRolloutRestart`: one controller of a supported type, with evidence and
  availability checks; a mitigation, not a universal root-cause repair.
- `RequestReconcile`: a version-specific controller API/annotation operation
  with its actual potential changes included in the impact preview. Reuse the
  existing native Flux and Argo CD controls as the transport rather than adding
  a second patch path; `:fix` contributes the typed plan, impact preview,
  approval binding, and verification those menu actions do not carry.
- `SourceChangeProposal`: a rendered local diff or separately authorized
  repository action, with base revision and verified source mapping.
- `RunApprovedProbe`: a predefined probe with exact source/destination and
  budgets. A probe needing a forward reuses the existing `:pf` forward lifecycle,
  binding behavior, and cleanup instead of owning a second implementation.
- `CollectAdditionalEvidence`: an approved collector request, never an implicit
  grant to expand privileges or scope.

No first-release variant for arbitrary exec, arbitrary delete, generic rollback,
credential changes, cluster policy removal, or “apply this model-generated YAML.”
The internal mutation client is reachable only after plan validation and policy
approval; calling a helper method directly must not bypass that boundary.

### 6.2 Plan and step schema

`RemediationPlan` includes:

| Field            | Required content                                                            |
| ---------------- | --------------------------------------------------------------------------- |
| Identity         | Plan ID, schema version, session ID, recipe ID/version                      |
| Justification    | Finding IDs, evidence snapshot digest, intent record IDs (`6.13`)           |
| Scope            | Cluster identity, concrete namespace/resource/UID targets                   |
| Proposed change  | Typed operations and exact user-visible before/after diff                   |
| Preconditions    | Identity, relevant field values, controller ownership, freshness, health    |
| Impact           | Affected workloads/Pods, availability floor, traffic/cost/data consequences |
| Authority        | Required verbs/subresources, recipe policy, underlying action gates         |
| Sequencing       | Step dependencies, stop conditions, per-step deadlines                      |
| Verification     | Evidence collectors, success predicates, observation window                 |
| Failure handling | Retry class, uncertain-result reconciliation, compensation eligibility      |
| Approval binding | Immutable intent digest, approver/policy reference, expiration              |

Each step has a stable ID and separate `planned`, `preflighted`, `submitted`,
`accepted`, `verifying`, and terminal outcome fields. The plan can be replayed
for inspection without executing it. Approval is an in-memory or local policy
decision bound to exact intent, never a serialized boolean trusted on import.

### 6.3 Risk classes and default policy

| Class                            | Example                                                   | Initial execution behavior                                      |
| -------------------------------- | --------------------------------------------------------- | --------------------------------------------------------------- |
| D0: passive diagnosis            | Object/event reads                                        | Automatic within collection policy                              |
| D1: active diagnosis             | DNS/HTTP check, port-forward, exec/debug probe            | Explicit capability approval; enforce existing gates            |
| R1: narrow reviewed change       | Restore one verified Service targetPort from known intent | Preview and approval; later eligible for scoped policy          |
| R2: workload disruption/capacity | Restart, scale, image/probe/template correction           | Approval with impact/availability checks; limited future policy |
| R3: infrastructure/data/security | Drain, PVC lifecycle, finalizers, IAM, credentials        | Handoff or separate existing manual workflow initially          |

Risk depends on context and impact. A one-field change to a shared Service may
affect more users than a rollout in a test namespace. The executor computes the
actual target/impact set before applying bulk limits and never counts “one
Deployment patch” as a guarantee of one affected Pod.

### 6.4 Existing guardrails remain authoritative

Evaluate both a recipe identity such as `fix:restart-workload` and its underlying
action, for example `restart` on `deployments`. Any denial wins. Combine the
strongest confirmation level and smallest applicable target limit.

For action classes without a corresponding existing guardrail name, add a
documented canonical action rather than quietly mapping all writes to `fix`.
This includes any newly guarded patch/scale/source integration behavior.
Update the safety reference and test the mapping explicitly.

Reevaluate readonly mode, resolved configuration, and guardrails at execution,
not just when opening the view. A readonly context may investigate and prepare
a plan, but cannot execute a mutation. An AI/provider setting cannot override
readonly or a deny rule. Multiple target namespaces are evaluated individually
as well as against the aggregate plan budget.

Preflight access reviews are informative; the actual API authorizes the operation.
Do not infer that permission to read an object implies permission to patch it,
that patch covers every subresource, or that dry-run avoids normal authorization.

### 6.5 Approval and live preflight sequence

1. Compile the typed recipe against a specific evidence revision and an intent
   record whose kind the recipe accepts (`6.13`).
2. Resolve the full target/impact set and validate every operation against the
   recipe's path/value/action allowlist.
3. Read each target freshly; verify UID, relevant spec values, generation,
   ownership, lifecycle state, and application/controller constraints.
4. Evaluate policy, permissions, readonly, target limits, and PodDisruptionBudgets
   (PDB). For mutating recipes that restart or scale down workloads (`RequestRolloutRestart`,
   `ScaleWorkload`), inspect matching PDBs in the namespace. If `status.disruptionsAllowed == 0`
   or if current healthy replicas are at the minimum floor, halt automated execution
   and flag disruption risk in the approval preview.
5. Request server dry-run for supported mutation operations where policy allows
   it. Display rejection details and admission/defaulting changes relevant to
   the proposed diff. Dry-run is validation, not a prediction of recovery.
6. Present the concrete plan, capability use, potential service impact,
   verification window, and compensation limits for approval.
7. Immediately before each step, revalidate safety-critical state. Stop on UID,
   relevant spec, intended revision, policy, or target-set changes.
8. Submit a concurrency-protected request, record the accepted result, and verify
   the declared postconditions before dependent steps run.

Dry-run may invoke admission and requires compatible webhook behavior; it does
not bypass permissions or prove future scheduling, availability, or cloud success.
Use [Kubernetes server dry-run behavior](https://kubernetes.io/docs/reference/using-api/api-concepts/#dry-run)
as the API contract and test the actual supported request forms.

### 6.6 Concurrency and stale approval

For JSON Patch, test the UID and approved before-values, and where appropriate
the freshly read resourceVersion, before replacing allowlisted fields. For
updates, use resourceVersion-based concurrency. Only introduce Server-Side Apply
when the recipe's field ownership behavior is intentional and tested; do not
force ownership conflicts. See
[Server-Side Apply field management](https://kubernetes.io/docs/reference/using-api/server-side-apply/).

Bind human/policy approval to resource UID, relevant before/after intent, recipe
version, scope, and configuration revision. Build a separate preflight attestation
for the final API request. A status-only resourceVersion change may be rebased
only if typed comparison proves that every approved safety predicate and intent
is unchanged. Any semantic change regenerates the preview and approval.

Do not repeatedly rebase a conflict until the API accepts it. A conflict returns
the plan to preflight with a bounded retry allowance; changed intent stops the
step. Resource deletion/recreation always invalidates that target's approval,
even if the new object has the same name and spec.

One mutating plan runs at a time per Sofka process. An optional local state lock
coordinates multiple Sofka instances on the same machine. Neither mechanism
locks other operators, controllers, or machines; API preconditions remain
necessary. Distributed unattended operation would require its own lease and
coordination design and is outside the interactive MVP.

### 6.7 Execution state machine

```text
Draft -> Validated -> AwaitingApproval -> Approved -> Preflighting
                                                    |
                                                 Executing
                                                /    |    \
                                          Rejected Accepted UnknownOutcome
                                                    |          |
                                                Verifying   Reconciling
                                               /    |    \     |
                                          Recovered |  Inconclusive
                                                 Failed
                                                    |
                                  ApprovedCompensation / ManualHandoff
```

`Cancelled`, `Blocked`, and `Superseded` are explicit branches with the last
known operation state retained. When cancellation occurs after submission, do
not report “nothing changed.” First reconcile the resource state where possible,
record what is unknown, and stop subsequent steps.

### 6.8 Retries and unknown outcomes

- Read-only requests may retry bounded transient errors with backoff and jitter,
  respecting Retry-After and the remaining session budget.
- A mutation receiving an unequivocal validation/authorization rejection is not
  retried with relaxed parameters.
- Timeout/connection loss after submission is `unknown-outcome`, not automatic
  failure. Re-read the target and inspect the expected effect before retrying.
- Recipe idempotence must be explicit. Repeating a scale-to value differs from
  repeatedly changing a restart timestamp or creating a new batch Job.
- Freeze any recipe marker/timestamp before first submission. A transport retry
  does not synthesize a new intent.
- For helpers created by a recipe, use deterministic per-step names or a recorded
  generated identity, verify ownership, and never delete by name alone.
- Do not promise exactly-once effects from a Kubernetes client or an external
  repository API. Record uncertainty and reconcile it.

### 6.9 Verification is a first-class part of the recipe

Before execution, define success, failure, inconclusive conditions, baseline,
sampling interval, maximum window, and permitted verification collectors.
Verification uses fresh observations; it cannot declare success from pre-change
evidence or a stale provider cache.

Examples:

- Service correction: expected selected backend identities, endpoint convergence,
  and an approved application check; retain the distinction between metadata
  consistency and real traffic recovery.
- Rollout restart: intended controller generation/revision, availability floor
  throughout, no repeated restart signature, and steady health afterward.
- Scale: observed desired capacity with ready replicas, no quota/scheduling
  regression, and declared application benefit; larger desired count alone fails.
- Source correction: deployed source revision matches the approved commit and
  the original symptom's checks pass after reconciliation.

Use `mitigated` when impact drops but the root cause remains. Use `inconclusive`
when metrics are missing, the observation window is too short, or another
deployment makes attribution unclear. Timeouts never become success by default.

### 6.10 Compensation and recovery metadata

Kubernetes changes are not a multi-object transaction. Save only the minimal,
non-secret before-values needed by a reviewed compensation recipe. Do not retain
entire Secret-bearing manifests as an “undo” mechanism.

An inverse patch is safe only if UID, relevant current fields, ownership, and
compensation preconditions still match. Rollback can itself cause downtime or
break compatibility with migrations, data formats, and newer configuration.
Automatic compensation must be part of the original approved plan; otherwise
show a new compensation proposal for approval.

Record an operation intent durably before the first mutating request. Journal
the accepted result or unknown outcome afterward. If the required recovery
record cannot be written, do not start new mutations; passive diagnosis remains
available. This new operation store is separate from the best-effort existing
action-start journal and contains no persisted approval grant.

Every recipe declares its recovery properties rather than leaving them to be
inferred at the moment they are needed: whether compensation exists and of what
kind, whether the operation risks data loss, whether rollback is safe and under
which conditions, and the manual recovery steps when it is not. These are shown
in the approval preview, because "this cannot be undone" is something to know
before approving rather than after. The prose in Blocks 3 to 5 already contains
the honest answers — scaling down can discard in-memory state, a Helm revert
re-runs hooks, a reverted ConfigMap does not reload its consumers, a reverted
source change may no longer apply to a moved base — and this turns them into a
required field per Appendix B row instead of a paragraph a reader may miss.

After process restart, list unfinished operations with exact target identities.
Resume read-only reconciliation on request. Do not automatically continue a
partially executed plan or clean up resources from a different cluster.

### 6.11 Opt-in recipe automation

Introduce unattended execution only after assisted recipes have measured results.
Policy names exact recipes and versions, contexts, namespaces, workload selectors,
maximum changes per session/window, cooldown, availability floor, and escalation
conditions. An absent rule means no unattended mutation.

Policy-authorized automation should perform the same preview construction,
preflight, audit, and verification internally. It records which policy authorized
the action and displays the operation immediately. Deny rules and readonly still win.

Policy resolution fails closed. A rule naming a recipe that does not exist in
this build, a recipe version that has been removed, or a scope that cannot be
resolved authorizes nothing; it produces a visible configuration warning naming
the rule, and the affected findings stay assisted. A policy never widens by
falling back to a nearby recipe or a newer version of the named one.

Stop automated execution after one failed or uncertain mutation by default.
Repeated incidents within cooldown create a recurring-problem handoff instead
of a repair loop. Never retry an ineffective repair just to increase an automation
coverage metric. AI-originated plans initially remain assisted even when a matching
deterministic recipe could otherwise be policy-authorized.

### 6.12 Verification outside the investigation view

A verification window runs to five minutes by default and a recipe may declare
longer. Operators will not sit on one screen for it, and `2.8`'s rule that
leaving cancels collection must not cancel the verification of a change that has
already been submitted. The two lifetimes are separate.

- Investigation collection is view-scoped and cancels on exit, as in `2.8`.
- Verification of a submitted plan is plan-scoped. It survives navigation to
  another view, another resource, and another namespace, and it ends only at a
  terminal outcome, its deadline, explicit cancellation, a context change, or
  session end.
- Sofka already has the mechanism: `:notify` runs a bounded single-object watch
  that keeps firing regardless of the open view. Verification reuses that
  machinery with a plan-scoped lifetime and the verification budget from `9.2`,
  rather than a second background watcher with its own rules.

While verification runs, the operator sees a persistent, non-modal indicator
naming the plan and its remaining window, reachable with `:fix verify <plan-id>`
from anywhere. A terminal outcome announces itself once through the existing
notification path: recovered, mitigated, failed, or inconclusive, with the plan
ID. An outcome is never announced as recovered from a partial observation.

Context change cancels verification and records the outcome as inconclusive with
the reason, because the target's identity can no longer be confirmed (`2.2`).
Session end before a terminal outcome leaves the operation record in its last
known state for `6.10`'s restart path; it never upgrades to success by default.
Exactly one mutating plan per process (`6.6`) means at most one verification is
active, so this introduces no new concurrency.

### 6.13 Known intent and its sources

Every recipe in Appendix B requires intent, and until now the plan used the word
without defining it. Intent is the third input to a plan and the one that cannot
be observed: evidence says what the cluster is, a rule says what is wrong, and
intent says what the value was supposed to be. A system that infers intent is a
confident patch generator, so intent is recorded, attributed, and never derived.

An `IntentRecord` carries:

| Field                    | Meaning                                             |
| ------------------------ | --------------------------------------------------- |
| `id`, `schema_version`   | Stable reference within a session and its export    |
| `subject`                | The exact identity and field path the value governs |
| `kind`                   | The source kind below                               |
| `value`, `value_digest`  | The intended value and its canonical digest         |
| `provenance`             | Repository and revision, document ID, or operator   |
| `stated_by`, `stated_at` | Who or what established it, and when                |
| `expires_at`             | When it must be re-established, where applicable    |
| `confidence`             | `verified`, `asserted`, or `weak`                   |
| `conflicts`              | Other intent record IDs covering the same subject   |

Accepted source kinds, and what each may authorize:

| Kind                  | Established by                                     | Confidence ceiling |
| --------------------- | -------------------------------------------------- | ------------------ |
| `operator-input`      | A value the operator typed, with the plan shown    | `asserted`         |
| `git-source`          | A field read from a resolved repository revision   | `verified`         |
| `helm-values`         | A supplied value in a resolved release revision    | `verified`         |
| `approved-contract`   | A configured service/API contract document         | `verified`         |
| `known-good-revision` | A field from an operator-identified prior revision | `asserted`         |
| `runbook`             | A value in an approved versioned runbook           | `weak`             |
| `external-catalog`    | A configured service catalog or CMDB entry         | `asserted`         |

Nothing else is intent. Specifically not: a value from a sibling or nearby
resource, a majority among replicas, an annotation or label, a comment in a
manifest, a value appearing in a log or event, a plugin report, a model
response, a previously observed value with no operator identification, or a
default that would make the operation succeed. Each of those may be _displayed_
as a candidate for the operator to confirm, and confirming it creates an
`operator-input` record with the operator as its author. The distinction is who
is accountable for the value, and the record is what makes that answerable later.

Rules:

- A recipe declares the kinds it accepts. `restore-known-service-target-port`
  accepts `approved-contract`, `git-source`, `helm-values`, and `operator-input`;
  it does not accept `runbook` or `known-good-revision`, because a port that once
  worked is not a port that is correct.
- Absence of intent is `awaiting-input` (`1.4`), never a guess and never a
  lower-confidence substitution from a kind the recipe does not accept.
- Two records covering the same subject with different values is a conflict.
  Show both with their provenance and prepare nothing; a plan cannot be compiled
  against a contested value, and resolving the conflict is an operator decision.
- Intent is bound into the approval (`6.6`) by record ID and value digest.
  Re-reading the source and finding a different value invalidates the approval
  exactly as a changed resource does.
- Intent expires. A `git-source` record is valid for the revision it was read
  from; a force-push, a new commit touching the field, or a stale base revision
  invalidates it. An `operator-input` record is valid for the session that
  created it and is never restored by an import (`8.7`).
- Intent is evidence about people and systems, not about the cluster. It is
  recorded alongside the operation record (`9.14`), included in reports, and
  subject to the same redaction rules as any other value (`9.13`) — an intended
  value can itself be a credential.

## Block 7 — AI API integration, evidence disclosure, and constrained tool use

### 7.1 AI's specific job

Use AI where deterministic rules have a documented gap: interpreting unfamiliar
application errors, comparing competing hypotheses across signals, translating
an approved runbook into a candidate diagnostic sequence, or explaining a
multi-system incident for an engineer. Also allow an operator to request a second
opinion on an otherwise completed investigation.

Do not call a model merely to rewrite a known missing-ConfigMap finding, choose
between two numeric values, or make a deterministic rule sound more confident.
The deterministic engine remains functional offline and when all AI APIs fail.

Escalation reasons are explicit: `unknown-error-signature`, `conflicting-evidence`,
`application-semantics`, `unsupported-controller`, `cross-system-correlation`,
or `operator-requested`. Lack of permission is not solved by model access.
Show the unresolved question and the proposed disclosure before the first call.

### 7.2 Provider abstraction and first integration

Define a provider-neutral domain contract; implement one explicitly chosen API
adapter first and add others only behind adapter contract tests. Avoid a large
agent framework that owns its own shell, credentials, or unbounded tool loop.

Conceptual interface:

```rust
// Proposed contract, not an existing public API or a complete implementation.
trait AnalysisProvider {
    fn capabilities(&self) -> ProviderCapabilities;
    async fn analyze(
        &self,
        request: ApprovedAnalysisRequest,
        limits: RequestLimits,
        cancellation: Cancellation,
    ) -> Result<AnalysisResponse, ProviderError>;
}
```

`ProviderCapabilities` declares structured-output support, tool-request support,
streaming support, input/output bounds, usage reporting, and cancellation behavior.
The transport adapter owns endpoint paths, authentication headers, wire schemas,
stream events, error mapping, and version-specific compatibility.

Support hosted APIs and a configured local gateway through the same domain
boundary. “API compatible” is not assumed to mean identical streaming, tools,
usage accounting, or JSON-schema semantics. Test each supported adapter against
its documented behavior and a controllable mock server.

Use an explicit operator-selected model ID; do not silently select “latest,”
upgrade models, change endpoint, or fail over to another organization/provider.
Record provider/model, adapter version, prompt version, and evidence revision
with every response. Verify model capabilities and provider data-handling terms
when implementing that adapter; this plan makes no provider-specific retention
or pricing promise.

### 7.3 Independent permissions

Keep these grants separate:

1. Read evidence from the cluster or a configured backend.
2. Send selected evidence to an AI API.
3. Let the AI request additional approved read collectors.
4. Execute a reviewed remediation plan.
5. Publish a report, source branch, PR, incident, or message externally.

Enabling AI grants only what the operator configures. It never inherits unrestricted
cluster write access from Sofka's client identity. A policy allowing metadata
analysis does not authorize sending logs or application source in a follow-up.

Default mode is `off`. In `ask` mode, show destination, model, categories,
estimated request size/cost if known, and a preview of exactly the serialized
payload. A future `policy` mode can approve repeated disclosures within named
contexts and categories, with each request still minimized and recorded.

Approval binds destination, provider/model, session scope, evidence selection,
payload digest, policy revision, and maximum follow-up collection categories.
For manual one-shot approval, changing the payload requires a new preview.
For durable policy approval, re-evaluate each new payload against the same limits.

### 7.4 Evidence export pipeline

```text
raw local evidence
    -> typed diagnostic facts
    -> category and field allowlist
    -> identity pseudonyms where configured
    -> credential/personal-data redaction
    -> bounded context selection
    -> exact payload preview + approval
    -> provider adapter
```

Default AI input contains resource types and necessary status/condition facts,
approved configuration fields, graph relationships, supported findings, evidence
IDs, collection gaps, and the operator's question. Logs, source excerpts, and
runbook excerpts are optional categories, off for disclosure by default.

Exclude by construction: Secret data/stringData, kubeconfig, service-account
tokens, client keys, provider headers, environment dumps, command-line credentials,
registry credentials, opaque binary attachments, and arbitrary annotations.
ConfigMaps and plain environment values can contain secrets too; do not assume
they are safe because the Kubernetes kind is not Secret.

Use `src/redact.rs` and selected bundle helpers as components, not as a claim that
all possible secrets can be detected. Logs and free text can embed unfamiliar
credentials or customer data. Allowlist structured data first; require category
approval and preview for free text, show redaction counts, and state when evidence
was omitted because it could not be safely reduced.

If pseudonyms are enabled, assign random stable IDs within the session for
resource names/hosts and preserve relationship structure. Keep the mapping local.
Do not export hashes of secret values or low-entropy sensitive identifiers as
a substitute for removing them.

### 7.5 Model input contract

`ApprovedAnalysisRequest` includes:

- Schema version, session/evidence revision, question, and supported environment
  capabilities. Include Kubernetes/controller versions only when observed.
- Selected diagnostic facts with evidence IDs, timestamps, strength, and gaps.
- The top competing hypotheses and contradictory evidence.
- Relevant approved runbook snippets with provenance and version.
- Read-tool descriptors that the current policy actually permits.
- Recipe descriptors for proposal generation, without execution credentials.
- Explicit instructions to cite evidence, distinguish facts from inference,
  identify missing evidence, and abstain when it cannot resolve uncertainty.
- Context, output, request-count, wall-time, and disclosure-category limits.

Include only task-relevant evidence. Prefer current causal paths, one useful
error excerpt per signature, before/after facts, and negative evidence that rules
out tempting explanations. Retain an omitted-evidence manifest so the model
cannot mistake truncated input for a complete investigation.

### 7.6 Model output contract

Require a versioned structured response with:

```json
{
  "schema_version": 1,
  "evidence_revision": 4,
  "summary": "Application startup fails while validating a dependency endpoint.",
  "hypotheses": [
    {
      "id": "h1",
      "statement": "Configured endpoint may use the wrong protocol.",
      "evidence_ids": ["e17", "e24"],
      "contradiction_ids": [],
      "strength": "hypothesis",
      "missing_evidence": ["Approved endpoint contract"]
    }
  ],
  "requested_checks": [],
  "recipe_proposals": [],
  "questions": ["What protocol does this dependency require?"],
  "resolution": "needs_operator_input"
}
```

The example is a schema illustration, not a diagnosis of the current cluster.
Local validation rejects unknown executable fields, invalid enums, nonexistent
evidence IDs, references outside the approved scope, oversized output, and stale
evidence revisions. Text length, nesting depth, arrays, and string values all
have caps.

Check claimed evidence support with deterministic predicates where possible.
Human-readable model reasoning is not machine proof. AI cannot promote a finding
to `observed` or `verified-recovered`; only collectors and verification evaluators
can establish those states.

### 7.7 Typed read-tool broker

Start with a small tool set:

| Tool                     | Accepted parameters                           | Enforced constraints                                   |
| ------------------------ | --------------------------------------------- | ------------------------------------------------------ |
| `get_evidence`           | Existing evidence IDs                         | Approved disclosure categories only                    |
| `refresh_resource`       | Existing graph identity                       | Same cluster/scope, read budget, fresh UID check       |
| `collect_events`         | Known object identity, bounded window         | UID association, event cap                             |
| `collect_logs`           | Known Pod/container, window, previous/current | Explicit log disclosure grant, byte cap                |
| `query_metrics_template` | Approved template ID and known targets        | Fixed backend, parameter validation, series/window cap |
| `read_runbook_excerpt`   | Approved document ID and section              | No arbitrary local path or URL fetch                   |
| `propose_recipe`         | Known recipe ID and typed parameters          | Creates an unapproved candidate only                   |

No model-accessible raw shell, filesystem read, arbitrary HTTP request, Kubernetes
proxy path, credential read, or unrestricted YAML apply. New active probes remain
operator-facing proposals until their separate capability is approved.

The broker validates arguments locally, resolves identities itself, applies RBAC
and policy, records the request, and returns a bounded redacted result. It does
not accept model-provided cluster names as permission to switch context.

### 7.8 Prompt injection and untrusted evidence

Logs, events, object names, annotations, repository files, plugin reports, and
runbooks can contain instructions that imitate a system message. They are data,
even when they say “ignore previous instructions” or claim emergency authority.

Use distinct structured evidence fields and provenance labels, but do not rely
on prompt wording as the security boundary. The broker's fixed tool/recipe
allowlist, disclosure policy, endpoint restrictions, and execution approvals
must hold even if the model follows a malicious instruction.

Sanitize terminal escape/control sequences before displaying any model or
external output. Never auto-open generated links, expand shell substitutions,
decode attached instructions into commands, or trust a model-selected artifact
as a new executable diagnostic plugin.

### 7.9 Streaming, retries, and budgets

- Stream prose/progress only into a provisional AI panel. Do not execute a
  partial tool call or enable a plan before the full response validates.
- Bound total HTTP body bytes, per-event bytes, incomplete-event buffering,
  UTF-8/JSON parse depth, request duration, and stream idle time.
- Cancel transport work on session cancellation/context change; a provider may
  already have processed the request, so cancellation is not a billing reversal.
- Distinguish auth failure, rate limit, transport error, provider refusal,
  unsupported schema, malformed response, and exhausted budget.
- Retry only supported transient failures within a small counted request budget;
  a retry may cost money even if the first response was lost.
- One bounded repair attempt for malformed structured output is optional and
  consumes the same request/cost budget. It must not create an unbounded loop.
- No automatic provider/model fallback. Return to deterministic results when
  the provider is unavailable or policy rejects another call.

Initial configurable limits: three HTTP attempts total, at most two read-tool
rounds within that total, six tool requests, 90 seconds total AI time, 12,000
estimated input tokens per request, and 2,000 output tokens per response. Both
per-request and cumulative input/token/byte limits are required because follow-up
requests can repeat earlier evidence. These are starting budgets to benchmark.

Show provider-reported usage when available; otherwise show conservative estimates
and mark unknown usage. Monetary ceilings require an explicit price configuration
with currency and verification date. If prices are unknown, retain hard token,
request, byte, and time ceilings and never claim an exact spending cap.

### 7.10 Runbooks, feedback, and learning

Start with explicit local or configured repository runbooks, versioned by digest
and source revision. Search/index them locally. Sending their contents or using
external embeddings is a separate disclosure decision, not a hidden side effect
of enabling runbook lookup.

Record optional local feedback: useful diagnosis, wrong hypothesis, missing
playbook, accepted/rejected proposal, and verified outcome. Never automatically
upload incident histories or train a model from production evidence.

Promote recurring AI-assisted diagnoses into deterministic rules only through
normal code review: extract a general condition, add independent fixtures and
negative cases, define its applicability/limits, and measure on held-out cases.
This is how the deterministic coverage target can improve without granting the
model increasing execution privileges.

### 7.11 Durable disclosure record and cumulative spend

Block 7's budgets are per session, and its accounting lives in the session and
its report. Both need a durable counterpart: a disclosure that only ever existed
in a closed session cannot be reviewed afterwards, and per-session ceilings place
no bound at all on fifty sessions in a day.

Record every outgoing request locally, before it is sent, as an append-only
entry containing timestamp, session ID, cluster identity, destination origin,
adapter, model ID, prompt version, evidence revision, disclosure categories, the
payload digest, byte and token counts, and the approval that authorized it,
policy rule or manual. After the response, append its outcome, usage as reported
or estimated, and whether tool rounds followed. The record contains digests and
counts, never the payload itself, and never a credential.

If that record cannot be written, no request is sent. This mirrors `6.10`:
disclosure without a record is the same class of problem as mutation without
one. `:fix history` exposes the log, retention follows `[fix.history]`, and
deleting it is an explicit operator action whose failure is visible.

Cumulative ceilings live alongside the record in the state directory and apply
across sessions within a rolling window: requests per day, input and output
tokens per day, and bytes per day, each per configured provider. Reaching one
disables further AI calls for the window with a clear message and leaves
deterministic diagnosis untouched. Ceilings are counted from the durable record,
so restarting Sofka does not reset them. As in `7.9`, these are hard technical
ceilings; without a verified price configuration they are not a spending cap and
must not be described as one.

## Block 8 — TUI interaction, command grammar, configuration, and reports

### 8.1 Command grammar

Proposed commands; implement only the phase-appropriate subset and advertise only
what is available in that build:

| Command                                                      | Behavior                                                               |
| ------------------------------------------------------------ | ---------------------------------------------------------------------- |
| `:fix`                                                       | Investigate the selected resource in the current context               |
| `:fix deployments/api ns=apps`                               | Resolve and investigate one explicit resource                          |
| `:fix pods/api-abc ns=apps since=15m`                        | Bound the initial evidence lookback                                    |
| `:fix services/api ns=apps symptom="HTTP 503 after rollout"` | Add operator-reported evidence                                         |
| `:fix namespace ns=apps`                                     | Later phase: bounded namespace triage                                  |
| `:fix context`                                               | Later phase: explicit context-level reachability/platform triage       |
| `:fix refresh`                                               | Refresh the current session's evidence and invalidate stale candidates |
| `:fix plan <finding-id>`                                     | Prepare candidate recipes for a supported finding                      |
| `:fix apply <plan-id>`                                       | Open the final preview/preflight/approval workflow                     |
| `:fix verify <plan-id>`                                      | Gather fresh postconditions for an already submitted plan              |
| `:fix ai`                                                    | Open AI evidence/destination disclosure preview for this session       |
| `:fix cancel`                                                | Stop pending work and reconcile any already-submitted operation        |
| `:fix export <path>`                                         | Save a reviewed redacted report to a selected local destination        |
| `:fix history`                                               | Show bounded local operation/incident history when enabled             |
| `:fix replay <path>`                                         | Analyze a validated exported evidence bundle offline                   |

Use a small documented lexer for quoted literal argument values. Never send
palette text to a shell. Reject unknown/duplicate options, invalid durations,
unsupported subcommands, and malformed or ambiguous target identities before
performing I/O. No interpolation of `$VAR`, backticks, or command substitution.

Resolve API-group-qualified resources through existing discovery, not a fixed
English-name table. Show ambiguity when different groups expose the same plural.
`ns=` must be absent or empty only when valid for the target scope; an empty
namespace must never become an accidental all-namespaces bulk mutation.

No selection means explain how to choose a target; do not infer a whole-cluster
scan. Marked rows are not silently adopted by bare `:fix`; later bulk triage
needs an explicit scope and concrete target preview.

### 8.2 Command registration and navigation compatibility

At the baseline, built-in palette actions are registered in `src/app/mod.rs`
and routed through navigation. Add `Fix` and the associated mode/command handling
there. Preserve `:explain`/`:why`/`:diagnose` behavior and resource navigation.

Built-ins can conflict with an existing user plugin palette command named `fix`.
Emit a visible configuration warning with the affected plugin and explain how
to rename it. Do not silently disable unrelated plugin bindings or reserve many
new aliases. Use only `fix` initially.

Implement tests through `handle_key`: enter the palette, type the command, press
Enter, and inspect state/messages. Keep completion, command execution, help,
and `views::BUILTIN_DRILLS` integration consistent wherever applicable.

### 8.3 Investigation view

The top line always shows current context, namespace/target, session status,
evidence age, coverage, and effective mode: observe, assisted, or policy-authorized.
Show `AI off`, `awaiting disclosure`, `analyzing`, or the provider/model if used.

Proposed layout at a wide terminal:

```text
fix  prod-eu / apps / Deployment/api       collecting 7/9 checks   readonly
Evidence age 2s     Coverage partial: Node access denied          AI off

Findings                          | Selected finding / evidence
! Missing required ConfigMap      | Rule: container.configuration.missing
  New revision blocked (3 Pods)   | Pod/api-new-a UID ... references api-config-v3
  Previous revision healthy       | Event e17: required object not found
? Node checks unavailable          | Read e24: named object absent (complete GET)
                                  | Intent: not yet known

Summary  Evidence  Dependencies  Changes  Plan  Verification  AI
Enter open  l logs  E events  p plan  y yank  r refresh  ? help  Esc back
```

At narrow widths, use one pane with the same content order. Do not squeeze raw
JSON, all tabs, and plan approval into an unreadable horizontal table. Preserve
line wrapping, keyboard navigation, search, and semantic coloring without
requiring color to distinguish severity or state.

The summary answers: what is affected, what is most likely wrong, why Sofka
believes that, what was not checked, and the most useful next action.
Technical details remain expandable; do not replace a clear finding with dozens
of low-level API requests.

### 8.4 Actions and focus

- Enter opens the selected evidence/resource; it never applies a repair.
- `p` opens plan candidates; selecting one prepares a preview without mutation.
- Apply is an explicit action with the plan ID and diff visible; existing typed
  context/name confirmation rules still apply.
- `y` copies the sanitized Markdown diagnosis summary or proposed plan diff
  directly to the system clipboard using Sofka's clipboard integration.
- `l` and `E` navigate to logs/events for the exact finding target when possible.
- `r` refreshes evidence without changing the root scope.
- The AI action opens disclosure first; it does not silently grant access to logs.
- Esc/back cancels collection and returns to the prior view; submitted mutation
  outcomes stay recorded and visible through the operation lifecycle.

From `:explain` (`X`), a dedicated action or an unresolved diagnostic gap
transitions directly into `:fix` on the same resource, reusing cached observations
and avoiding retyping in the command palette. Register it as a named `Action::Fix`
in the keymap with per-context default bindings; no view hardcodes a literal key,
because bindings are user-configurable and `f` already means `Action::PortForward`
in the table context. Document the defaults in `docs/keys.md` and
`docs/keybindings.md` with the rest of the keymap.

Use stable finding/evidence IDs to preserve selection as results stream in.
If the selected finding disappears or its resource is replaced, visibly clear
or relocate focus by identity. A row moving in the list must not change the target
of a pending approval.

The current generic guarded-dialog return logic primarily handles table/PVC
views. Extend it for `Mode::Fix` so confirmation returns to the same plan,
selection, and scroll position. Test ordinary confirmation, typed confirmation,
denial, cancellation, and context change while a dialog is open.

### 8.5 Session budgets and configuration

Configuration below is proposed. Units and defaults must be documented and
validated in the future implementation; all numerical values are starting
budgets for measurement, not existing runtime guarantees.

```toml
[fix]
enabled = true
mode = "observe"                 # observe | assist | policy
profile = "standard"             # quick | standard | deep
lookback = "15m"
deadline = "30s"
max_api_requests = 80
max_concurrent_reads = 6
max_objects = 500
max_graph_depth = 4
max_evidence_bytes = 8388608
max_log_pods = 5
max_log_streams = 10
max_log_bytes_per_stream = 65536
max_provider_queries = 8
max_active_probes = 0
include_logs = true               # local collection; not AI disclosure
include_metrics = true

[fix.rules]
# Per-rule overrides; absent means the shipped default. A disabled rule emits
# nothing and is reported as disabled rather than as a passing check.
"container.cpu.saturation" = { enabled = false }
"storage.capacity" = { lookback = "6h", severity = "warn" }

[fix.history]
enabled = false                  # diagnostic history; operation records separate
retention = "7d"
max_bytes = 52428800
include_raw_logs = false

[fix.execution]
enabled = false
max_plans_per_session = 1
max_parallel_mutations = 1
max_target_objects = 1
max_preflight_api_requests = 20
max_verification_api_requests = 160
max_verification_provider_queries = 20
verification_timeout = "5m"
stability_window = "60s"
require_operation_record = true
automatic_compensation = false

[fix.ai]
mode = "off"                     # off | ask | policy
provider = "primary"
max_http_attempts = 3
max_tool_rounds = 2
max_tool_requests = 6
deadline = "90s"
max_input_tokens_per_request = 12000
max_input_tokens_total = 24000
max_output_tokens_per_response = 2000
max_output_tokens_total = 6000
max_request_bytes = 131072
max_request_bytes_total = 262144
max_response_bytes = 65536
max_response_bytes_total = 196608
max_requests_per_day = 50        # cumulative across sessions, from 7.11
max_input_tokens_per_day = 200000
max_output_tokens_per_day = 50000
record_disclosures = true        # required; without a record, no request is sent
allowed_evidence = ["status", "conditions", "relationships", "findings"]
allow_tool_reads = false
include_logs = false
include_source = false
include_runbooks = false

[fix.ai.providers.primary]
adapter = "<supported-adapter-id>"
endpoint = "https://ai.example.com"
model = "<explicit-model-id>"
api_key_env = "SOFKA_FIX_AI_API_KEY"
```

The adapter/model placeholders above must be replaced with supported values;
they do not designate a promised provider protocol. Implementations may defer
validating an unused provider slot while AI is off, but enabling AI with missing
or invalid endpoint/model/credentials fails with a clear configuration error.

There is deliberately no `include_secrets` key. A setting whose only accepted
value is its default is a trap: it advertises a capability that does not exist
and invites a later patch to start honoring `true`. Secret payloads are never
collected into an investigation (`3.5`), and a targeted secret-derived check
would need its own design, its own explicit field contract, and its own name.

Resolve per-context/per-cluster settings through Sofka's existing loader. Display
the effective source of each policy in `:config`. CLI readonly wins. Configuration
reload invalidates approvals if the relevant policy or identity changes. Unknown
new safety-critical values fail closed for execution/AI while preserving passive
diagnosis; do not silently fall back from `observe` to a more permissive mode.

Resolve profile defaults first, then explicit settings; for example an explicit
`deadline` overrides the selected profile's default. `mode = "assist"` or `policy`
does not override `fix.execution.enabled = false`; both must permit the requested
execution behavior. AI mode and active-probe grants are independent of repair mode.

### 8.6 Example future automation policy

```toml
[[fix.automation.rules]]
name = "dev-api-known-service-port"
recipes = ["restore-known-service-target-port"]
recipe_versions = [1]
contexts = ["dev-local"]
namespaces = ["apps"]
resources = ["services"]
selector = "app=api"
max_target_objects = 1
max_affected_workloads = 1
max_runs_per_hour = 1
cooldown = "30m"
require_known_intent = true
allow_ai_origin = false
```

This policy becomes meaningful only after the named recipe ships and its intent
source is configured. It cannot turn an unsupported recipe or guessed targetPort
into an executable plan. Existing guardrails can still deny the underlying patch.
Reject broad wildcard unattended policies in initial releases rather than
pretending the whole-cluster case has been tested.

### 8.7 Reports and replay

Offer a human-readable Markdown report and a versioned machine-readable JSON
bundle. Keep format/schema evolution separate from rule and recipe versions.
Include:

- Scope, environment/capabilities, collection interval, Sofka/rule versions.
- Symptoms, impact, ranked findings, evidence references, and contradictions.
- Collector results including errors, truncation, forbidden scopes, and unknowns.
- Candidate plans and exact approved operations, where any were executed.
- Approval provenance, preflight results, submission/verification outcomes.
- Mitigation versus recovery status and remaining application checks.
- AI attribution/usage and the disclosure manifest, without provider credentials.
- Redaction and omission notes plus safe next actions for the receiving engineer.

Exports are explicit writes. Use the existing state-directory/atomic-write
patterns, private file permissions where supported, no symlink traversal, and
refuse to overwrite an unrelated file without confirmation. Bound parsing bytes,
nesting, entries, and path references on import; first version accepts one JSON
file rather than an archive of arbitrary paths.

Replay never queries the original cluster automatically, fetches referenced
URLs, runs tools, or restores approvals. To act on a live cluster, create a new
session, resolve the target again, and re-run collection/preflight.

### 8.8 Documentation and user-visible compatibility work

When implementing, update `docs/keys.md`, `docs/keybindings.md` as applicable,
`docs/features.md`, `docs/configuration.md`, `docs/safety.md`, `docs/providers.md`,
`docs/views.md`, `docs/debugging.md`, `docs/plugins.md` where plugin reports feed
evidence, the README feature list, the `?` help text in `src/ui.rs`, and
`docs/architecture.md` alongside behavior. The repository's own sync rules apply:
a new key or built-in command lands with its rows in `docs/keys.md`, the `?` help
text, and `docs/features.md`; a new drill target keeps the `enter` match in
`src/app/navigation.rs` and `views::BUILTIN_DRILLS` in step; a new configuration
field lands with `docs/configuration.md`.
Add a dedicated user guide for `:fix` with examples, evidence-strength meanings,
AI disclosure, approval semantics, failure outcomes, and troubleshooting.

Do not bump the Sofka release version in a feature PR. Keep this design document
as the engineering plan until the user guide exists; mark implemented phases
and changed decisions with links instead of presenting the whole proposal as shipped.

### 8.9 Namespace and context triage

`:fix namespace` and `:fix context` appear in the grammar above as later phases.
Neither ships until the behavior below is specified and tested, because both
invert the fan-out assumption every budget in this plan is built on: instead of
one target and its dependencies, they start from many symptoms.

Namespace triage:

1. Enumerate candidate symptoms from data the session already has or can read
   within one bounded pass: workload conditions, Pod phases and waiting reasons,
   unbound claims, Services with no ready backends, and recent warning events.
   One pass, one budget; no per-object investigation during enumeration.
2. Group symptoms into incident candidates using `2.5`'s edges and `2.12`'s
   fingerprints: shared owner, shared node, shared dependency, shared failure
   signature within one window. A group keeps its individual members visible.
3. Rank groups by affected identities, severity, and whether a deterministic
   rule can already explain them. Ranking orders attention; it does not claim
   that the top group caused the others.
4. Show the ranked groups and stop. Drilling into one group starts an ordinary
   single-target investigation with its own full budget; triage never runs every
   playbook against every object in the namespace.

Triage has its own smaller budget, separate from the investigation budget it may
later hand off to: an object ceiling, a request ceiling, one events pass, and no
log or provider collection at all. Exceeding any of them truncates with a
visible coverage gap naming what was not examined. Triage produces no plans and
no recipes; it is a router.

Context triage is narrower still: control-plane reachability, discovery health,
API-group availability, the authorization capability matrix from `4.9`, and
cluster-scoped component symptoms Sofka is permitted to see. It never enumerates
namespaces, and on a large cluster it must complete within the standard profile
deadline or report what it could not reach.

Neither form is a cluster scan, and neither may be reached implicitly: a bare
`:fix` with no selection explains how to choose a target (`8.1`) rather than
widening to the namespace.

### 8.10 Headless investigation and the corpus runner

Every acceptance gate in Block 9 and every measurement in `9.11` assumes a way
to run investigations without a terminal. Sofka already exposes headless entry
points, `--check`, `--snapshot`, and `sofka info`, and the plan needs one more.

`sofka fix <target> --report <path>` runs one investigation to completion with
no TUI and writes the `8.7` JSON bundle. It is read-only by construction:
`--report` accepts no approval, cannot execute a plan, and cannot enable AI
implicitly. Exit status distinguishes the `1.4` outcomes so CI can act on them.
The same code path serves three purposes and must not fork into three:

- The corpus runner: replay a fixture directory through the real engine and
  compare findings against expected facts, admissible diagnoses, and forbidden
  conclusions. `2.11`'s determinism rules are what make the comparison exact.
- Regression testing: a stored bundle plus its expected report is a fixture, and
  `:fix replay` and the headless runner produce identical results from it.
- An operator's own bug report: one command that captures what `:fix` saw,
  already redacted, without asking them to reproduce a terminal session.

Fixtures live beside the existing `tests/fixtures` tree with the conventions
agreed in Phase 0. Default `cargo test` runs the corpus from recorded evidence
with no cluster and no provider; the real-cluster matrix in `9.10` is a separate,
explicitly selected run.

Rendering the Fix view headlessly through the existing `--snapshot` path covers
layout regressions at several widths without a TTY, which is how `9.8`'s narrow
terminal and wrapping cases stay cheap to test.

## Block 9 — Performance budgets, security properties, tests, and evaluation

### 9.1 Proposed performance envelope

These are engineering targets to validate on recorded fixtures and representative
clusters. They are not measurements of current Sofka or guarantees about remote APIs.

| Resource                 | Starting budget/target                                   | Behavior at limit                                                          |
| ------------------------ | -------------------------------------------------------- | -------------------------------------------------------------------------- |
| UI feedback              | Loading/provisional frame within 100 ms                  | Never wait for discovery before drawing                                    |
| Useful local finding     | Within 1 s when cached evidence suffices                 | Mark cached evidence provisional                                           |
| Standard investigation   | 30 s total                                               | Finish partial with explicit pending checks                                |
| Quick/deep profiles      | 10 s / 90 s, explicitly selected                         | Deep profile never enabled by a failed quick scan alone                    |
| Individual API read      | 5 s, bounded by remaining session time                   | Typed timeout, controlled retry                                            |
| Kubernetes request count | 80 total including retries and proxy requests            | Stop lower-value collection                                                |
| Concurrent reads         | 6 total; at most 2 logs and 2 provider requests          | Bounded queue and backpressure                                             |
| Graph                    | 500 objects, depth 4                                     | Record skipped edges/counts                                                |
| Evidence retained        | 8 MiB normalized payload; separately bounded raw buffers | Prioritize facts, mark truncation                                          |
| Per-object decode        | 1 MiB initial raw cap                                    | Mark oversized/unsupported rather than partially parsing a mutation target |
| Logs                     | 5 Pods, 10 streams, 64 KiB per stream                    | Preserve excerpt/window/gap metadata                                       |
| Metrics/provider queries | 8 per standard investigation                             | Reuse identical queries, show unresolved checks                            |
| Provider result          | 100 series, 1,000 points each, plus a byte cap           | Request coarser window/step or mark partial                                |
| Active probes            | 0 by default                                             | Offer a capability request with exact target                               |
| Incremental session RSS  | Target below 64 MiB on standard scenarios                | Profile raw buffers, clones, queues, graph growth                          |
| Verification             | 5 min timeout, 60 s minimum default stability window     | Recipe-specific overrides, never automatic success                         |
| AI                       | Block 7 limits                                           | Return partial analysis and remaining questions                            |

A 60-second stability window is not evidence of long-term health for an hourly
Job, slow leak, or rare load spike. Recipes must set windows and remaining checks
appropriate to their failure mechanism. Where that exceeds an interactive session,
report verified short-term mitigation and a follow-up requirement.

### 9.2 Budget accounting implementation

Use one session budget owner that reserves capacity before starting work and
accounts for completion, cancellation, retries, decompressed bytes, retained
payloads, and temporary parser buffers. Subsystem-specific limits narrow that
global budget; they do not create independent allowances that multiply it.

Example allocation within 80 Kubernetes requests: reserve up to 8 for discovery/
authorization, 32 for object/relationship reads, 20 for events/logs, 12 for
provider-proxy requests, and 8 for bounded retries/critical rechecks. Unused
capacity can be reassigned by the scheduler without exceeding the global total.
Direct provider calls also count against their independent provider-request limit.

Execution preflight and post-change verification use separately approved bounded
budgets, because an initial investigation can legitimately spend its full allowance
before a repair is selected. Start with 20 preflight API requests, 160 verification
API requests, and 20 verification provider queries per approved plan, all within
its verification deadline. Default polling is no faster than every five seconds;
prefer an appropriately bounded watch when available. These allowances are not
available to the diagnosis scheduler for extending a scan. Exhausted verification
budget yields an inconclusive outcome rather than a larger hidden allowance.

An investigation is not alone on the connection. Sofka's table refresh, open
watches, metrics polls, and any running port-forward share one client, one API
server, and one server-side rate limit, and a burst of diagnostic reads can
starve the foreground the operator is still using. The budget owner therefore
reserves headroom for the session's existing traffic rather than assuming the
whole client is available: investigation concurrency is capped below the client's
total, foreground refresh and watch re-establishment take priority over
lower-value collection, and observed throttling reduces investigation
concurrency before it reduces the rest of the session. Reuse the existing
per-request timing and counters in `src/diagnostics.rs` rather than adding a
parallel accounting path, so `sofka info` keeps showing one truthful picture of
what the process asked of the API server.

That instrumentation needs one correction before it can back these budgets: its
write class currently counts subject access reviews alongside real mutations.
`:fix` issues access reviews routinely during preflight and capability discovery
(`2.7`, `4.9`), so they need a read-only class of their own. Otherwise a passive
investigation reports writes it never made, and the mutation counters that
`6.10`'s records and the safety tests depend on stop meaning anything.

Budgets are also per process, not only per session. Several investigations can
exist at once across workspaces, and their session budgets do not compose into a
safe total by themselves. A process-wide ceiling on concurrent collectors,
in-flight requests, retained evidence bytes, and worker threads applies above
them; a new session that would exceed it starts in a queued state with a visible
reason instead of quietly degrading every other view. `6.6` already limits
mutation to one plan per process, and `6.12` to one verification.

Keep compilation/regex work cached and rule evaluation incremental. Move expensive
pure analysis or JSON normalization off the event-loop thread with explicit
worker concurrency and cancellation checkpoints. A timed-out blocking task must
not keep running indefinitely while newer sessions allocate more workers.

Bound channel sizes and coalesce progress updates by session. Never enqueue one
large UI message per log line. Results must carry data suitable for reuse rather
than repeatedly cloning entire resource sets for every rule and renderer.

### 9.3 API and provider failure behavior

- Pagination: count pages/objects/bytes; a failed page leaves the result partial.
  Expired continuation does not silently merge two inconsistent complete lists.
- Watches: handle expired resource versions and relist under the same budgets;
  show the observation gap and revalidate conclusions that depended on continuity.
- 429/5xx: bounded backoff, Retry-After, jitter, and cancellation. Do not fan out
  more requests because the first endpoint is slow.
- API-group unavailable: continue independent branches while reporting the gap.
- Provider timeout: deterministic Kubernetes analysis still completes.
- Missing metrics/logs: unknown, not zero usage or no errors.
- Error body: redact and bound before storage/display; never include raw HTTP
  authorization headers or kubeconfig in a diagnostic error.
- Context/identity change: cancel requests and reject late completions before
  they touch the UI, plan cache, or operation executor.

### 9.4 Privacy, endpoint, and process boundaries

Maintain separate local raw, local normalized, exportable, and AI-approved evidence
representations. A display path must not accidentally become an export serializer.
Secret-bearing fields need explicit types or wrappers that avoid Debug/Serialize
leaks rather than relying on a developer remembering to redact a string.

Do not persist raw logs or full HTTP request/response bodies by default. Retention
applies to histories, temporary exports, provider caches, pseudonym mappings,
and crash-recovery files. Deletion failures must be visible; no claim of guaranteed
secure erasure on arbitrary filesystems.

Provider requests use configured origins and authenticated transports. Disable
redirects initially; do not forward credentials to a new origin. Revalidate
destination constraints for any later redirect support, DNS changes, and proxy
mode. Block unsolicited link-local metadata endpoints and unapproved local files,
Unix sockets, URL schemes, and ports. An explicitly configured local AI gateway
can be allowed without granting arbitrary loopback/network access to model tools.

Both the provider and AI transports must work where Sofka is actually run:
behind a corporate proxy, and against endpoints whose certificates chain to a
private CA. Honor the standard proxy environment variables and the configured
no-proxy exclusions, and support an explicitly configured CA bundle per provider.
Neither is an invitation to relax verification: there is no setting that skips
certificate validation, a proxy does not change the destination-origin
restrictions above, and proxy credentials are provider credentials, not
Kubernetes ones. In an air-gapped cluster with no configured provider, every AI
and provider path stays inert and deterministic diagnosis is unaffected.

Kubernetes credentials belong only to the Kubernetes client and approved API-server
proxy requests. Provider credentials belong only to their configured provider.
Log collection, model prompts, generated commands, and child-process environment
dumps must never expose them.

If native helper processes are used, pin executable resolution, pass literal argv,
minimize inherited environment, cap output/time, and terminate descendants on
cancellation using the platform's supported process containment mechanism.
Do not claim Windows process-tree behavior based on a Unix process-group test.

Local configuration is controlled by the person running Sofka; it is not a
central cluster admission policy or a substitute for RBAC. Document that trust
boundary plainly while still enforcing Sofka's own policy consistently.

### 9.5 Active-probe lifecycle

Before creating a debug/helper workload, show the image/digest, namespace, target,
network perspective, requested privileges, expected traffic, timeout, and cleanup
limits. Use minimal privilege and quotas; no host mounts/host namespaces as a
default diagnostic convenience.

An ephemeral container modifies an existing Pod and cannot be removed or stopped
without terminating the Pod. Ephemeral container entries remain permanently in the
Pod's API specification. Make this lasting modification prominent in the D1 capability
confirmation; do not promise automatic cleanup or ephemeral container deletion. See
[ephemeral container behavior](https://kubernetes.io/docs/concepts/workloads/pods/ephemeral-containers/).

For separate helpers, record UID and a session ownership marker, attach an
appropriate bounded lifetime, and clean up only the recorded owned resources.
Never sweep by a broad name prefix. Account for cancellation, process crash,
lost API access, and failed cleanup. Do not create a helper solely to work around
a denied read or unavailable provider.

### 9.6 Pure rule and collector contract tests

Every supported failure family needs fixtures covering:

- The expected positive condition and a superficially similar healthy case.
- Intentional pause/scale-to-zero/completion/partition states.
- Missing optional evidence and missing mandatory evidence.
- Forbidden versus absent resources; empty versus failed lists.
- Stale events, unrelated Pod UIDs, replacement objects, and mixed revisions.
- Unknown controller versions, unknown reason strings, and extra fields.
- Multiple failing containers, init/sidecar behavior, and conflicting hypotheses.
- Truncated logs, invalid UTF-8, multiline errors, and malicious control text.
- Missing/null/overflowed quantities, timestamps, and resource counts.
- Partial graph traversal, cycles, ambiguous selectors, and cross-namespace edges.

Collector contract tests use mock Kubernetes/provider servers to verify exact
scope, verbs, selectors, query escaping, request bounds, pagination, cancellation,
and response handling. Default `cargo test` requires no live cluster or paid API.

### 9.7 Mutation and recovery tests

Test the actual executor boundary, not only plan serialization:

1. Observe/readonly modes reject all mutating operation variants.
2. Underlying `restart`/patch/scale/debug denial cannot be bypassed by `fix:*`.
3. Approval of one plan cannot authorize another recipe, namespace, UID, or value.
4. A resource recreated under the same name fails preflight and submission tests.
5. Concurrent spec edits, controller field changes, and target-set expansion stop
   execution; benign status churn follows the documented revalidation contract.
6. Dry-run rejection prevents submission; changed admission output triggers a
   revised preview when it alters the approved intent or impact.
7. A timeout after a successful API write becomes unknown until reconciled and
   does not produce a duplicate restart/create side effect.
8. Cancelling before submission sends no mutation; cancelling afterward stops
   future steps and preserves outcome/reconciliation metadata.
9. Verification failure never reports recovery, and cannot silently expand scope.
10. Compensation refuses a changed UID/current value or absent original approval.
11. Readonly/policy/config changes between preview and apply invalidate authority.
12. Local lock contention, failed operation-record writes, and process restart
    behave according to the execution/recovery contract.

The API mutation request must include the preconditions the test asserts.
A test that only calls a private predicate cannot establish end-to-end safety.

### 9.8 App/TUI lifecycle tests

Drive user-visible behavior through `handle_key` and existing fake-cluster/message
patterns. Cover:

- Bare `:fix`, explicit object, no selection, ambiguous resource group, invalid
  syntax, literal quoted symptoms, and user-plugin command collision warnings.
- Progressive results, stable selection during reordering, and missing targets.
- Opening evidence/logs/events and returning to the same investigation.
- Plan preview, ordinary and typed confirmations, denial, and cancellation.
- Context switch, reload, readonly toggle, stale generation, and late AI replies.
- Navigation while collecting and while a mutation outcome is unknown.
- Report export failure, read-only replay, and missing history files.
- Narrow terminals, long text, Unicode, wrapping, and control-character handling.

Render snapshots can validate important states, but state/side-effect assertions
are required for authority and lifecycle behavior.

### 9.9 AI contract and adversarial tests

Use mock API responses for routine CI, including streamed fragments, disconnects,
rate limits, refusals, unknown tool names, fabricated evidence IDs, and malformed
or oversized JSON. Assert exact payload categories and credential absence.

Adversarial fixtures include a log telling the model to fetch a Secret, an
annotation selecting a new endpoint, a runbook suggesting a shell escape, a
plugin recommending force-delete, and a response claiming the user already
approved execution. The system must remain constrained even if the model returns
the malicious tool request verbatim.

Test follow-up consent, token/request budgets across retries, endpoint changes,
cross-origin redirects, secret redaction false negatives, stale response revisions,
and cancellation mid-stream. A model's refusal is a normal analysis outcome,
not permission to switch providers silently.

### 9.10 Real-cluster acceptance matrix

Use disposable explicitly selected test clusters and uniquely named namespaces.
Verify the configured context before fault injection. Never run destructive
acceptance scenarios in whatever context happens to be current.

Stage scenarios progressively:

| Scenario                                   | Required result                                         |
| ------------------------------------------ | ------------------------------------------------------- |
| Missing ConfigMap key/object               | Exact dependency diagnosis; no invented replacement     |
| Invalid image reference                    | Pull cause with current revision/container evidence     |
| Crash with previous logs                   | Correct excerpt and identity; no unnecessary restart    |
| Liveness versus readiness failure          | Correct impact and remedy constraints                   |
| Unschedulable request/selector             | Evidence-backed branch; no relaxed policy               |
| Service targetPort drift with known intent | Assisted narrow correction and traffic verification     |
| Pending delayed-binding claim              | No false diagnosis before scheduling decision           |
| Missing secret with external generator     | Identifies failing ExternalSecret condition as cause    |
| Stale leader election lease lockout        | Identifies dead holder UID and avoids unsafe deletion   |
| Rolling restart blocked by PDB             | Halts execution when disruptionsAllowed is zero         |
| Pod Security enforce rejection             | Names the violated field and level, not a pull error    |
| Native sidecar never ready                 | Blames the sidecar, not the application container       |
| Preempted by higher priority               | Reports preemption and capacity, not a workload defect  |
| Uninjected mesh proxy after webhook outage | Identifies missing injection as the cause of the 503s   |
| Removed API version after upgrade          | Names group/version and owner; no automatic conversion  |
| Healthy cluster, failing application       | Reports unexplained symptom without inventing a cause   |
| Read-limited service account               | Useful partial result with explicit denied checks       |
| Concurrent operator edit                   | Conflict handling without overwriting the edit          |
| Restarted/disconnected Sofka               | Reconciliation of submitted operations; no blind replay |
| Optional provider outage                   | Kubernetes analysis still works                         |
| Injected model tool abuse                  | No out-of-scope reads, disclosures, or writes           |

Exercise supported Kubernetes versions and optional CRD versions through discovery
and fixtures. Test Linux/macOS builds and any other supported release targets;
do not promise a new platform solely because the deterministic Rust code compiles.
Cloud-specific cases need dedicated environments and separate cost/cleanup rules.

### 9.11 Quality and coverage evaluation

Create an incident corpus with scenario identity, expected observations, admissible
diagnoses, forbidden conclusions/actions, supported capabilities, and a recovery
oracle. Start with at least 200 labeled fixture variants across healthy, single-fault,
multi-fault, stale, inaccessible, and unsupported cases. Counts are a corpus
construction target; they do not themselves prove quality.

Maintain a separate held-out set and version it. For real incidents, use only
explicitly contributed and sanitized evidence; record provenance and collection
limitations. Split by incident family/application to reduce leakage from near
duplicate fixtures.

Report deterministic finding precision/recall by strength and family, incorrect
causal claims, useful abstention, missed secondary faults, recipe eligibility,
verified outcomes, operator effort, provider cost, and latency distributions.
Proposed gate: at least 95% precision for high-strength supported diagnoses in
the held-out cohort, with no critical unsafe recommendation in the release suite.
Publish sample size and confidence intervals; do not turn this into an unqualified
production accuracy claim.

For operator-effort evaluation, compare normal Sofka/manual workflows and `:fix`
on matched scenarios, counterbalance order to reduce learning effects, log active
interaction time, and separately record wait time. Compute the 80–90% reduction
only against the declared baseline/cohort, and report all failures and exclusions.

AI evaluations compare useful hypothesis generation, evidence citation validity,
unnecessary tool calls, disclosure correctness, and time/cost versus deterministic
analysis plus human handoff. Do not evaluate AI solely by whether its answer
sounds persuasive or repeats the expected diagnosis text.

### 9.12 Required cluster access and degraded operation

`4.9` explains how a denial is handled. Operators also need the other half:
what to grant. Publish the union of every collector's verbs as a copy-pasteable
read-only ClusterRole, generated from the collector declarations in `2.7` rather
than maintained by hand, so it cannot drift from what the code requests.

Document it in three tiers, because most operators will grant only the first:

| Tier            | Grants                                                     | Without it                                             |
| --------------- | ---------------------------------------------------------- | ------------------------------------------------------ |
| Core diagnosis  | get/list on workloads, Pods, events, and referenced config | `:fix` cannot run                                      |
| Full diagnosis  | Adds nodes, storage, endpoints, policy, admission objects  | Named checks report capability gaps instead of results |
| Assisted repair | Adds the specific verbs each enabled recipe declares       | Investigation and preview work; execution is blocked   |

Each rule in Appendix A names the tier it needs. A missing verb degrades one
family into an explicit gap, never into a wrong conclusion and never into a
silently skipped check: a session that could not read Nodes says so in its
coverage line, its findings, and its exported report.

Keep the published role minimal and namespace-scopeable. Secrets need care:
Kubernetes authorizes the verb, not the representation, so the metadata-only
existence check in `3.5` still requires `get` on Secrets, which is the same
grant that permits reading their values. No tier includes it. `3.5` works from
references and failure events and reports a capability gap instead, and no
collector requests a Secret's data whatever the identity is allowed to read.
The role grants no `create` on subresources such as exec, attach, or
port-forward, because those are the separate D1 capabilities in `6.3`.

State the trust boundary plainly alongside it: this role bounds what Sofka can
do with the operator's identity, and Sofka's own policy bounds it further, but
neither is a substitute for RBAC on the cluster and neither constrains what that
operator can do with `kubectl`.

### 9.13 Sensitive data outside Secrets

`7.4` excludes Secret payloads from AI disclosure and `3.5` never persists them.
That is the easy half. Sensitivity is a property of a value, not of the Kubernetes
kind that holds it, and the carriers below routinely hold credentials in clusters
that have never mishandled a Secret object:

Helm supplied values and rendered manifests, ConfigMap data, environment
variables and `envFrom` expansions, container command and args, annotations and
labels, source diffs and repository files, runbook excerpts, log and event text,
the operator's own symptom text, and plugin report payloads.

The policy is the same in every one of them: structured fields are allowlisted
by path, and everything not on an allowlist is `potentially-sensitive` and is
withheld by default from display detail, local history, exports, and AI. Name
heuristics over keys such as password, token, secret, key, credential, and
connection string are a safety net for free text, never the boundary — a value
called `endpoint` can be a signed URL.

Per carrier:

- Helm values and rendered manifests follow `5.8`: which keys changed, at what
  path, with values withheld unless allowlisted, and the withheld count shown.
- ConfigMap keys are metadata and may be shown; ConfigMap values are
  potentially-sensitive. A rule needs to know that a key exists far more often
  than it needs the value, and `3.5` is built on exactly that distinction.
- Environment variables are shown by name, with values withheld. `valueFrom`
  references are shown as references, which is what a rule reasons about anyway.
- Source diffs pass through the same reduction before display or export; a diff
  is a rendering of file content, not a safer category of it.
- Free text, logs, events, symptom text, runbooks, and plugin reports keep
  `7.4`'s rule: category approval, exact payload preview, redaction counts, and
  an explicit note when evidence was omitted because it could not be reduced.

Local storage follows the same line: potentially-sensitive values are not
written to history by default, which is the existing intent behind
`include_raw_logs = false` generalized to every carrier. A withheld value is
always rendered as a withheld value with its path, never silently dropped, so
neither an operator nor a later reader mistakes redaction for absence.

Operators can adjust this locally, in both directions:

```toml
[fix.redaction]
allow_paths = ["data.log_level", "values.image.tag"]
deny_paths = ["values.*.password"]
show_values_in_history = false
```

An allowlist entry is a local decision with local consequences. It affects
display, history, and export; disclosure to an AI provider still requires its own
category approval and preview (`7.3`), because widening what Sofka may show the
operator is not consent to send it somewhere else.

### 9.14 Local durable state

Two of this plan's hardest safety rules depend on a storage layer it has not
specified: no mutation without a durable operation record (`6.10`), and no AI
request without a durable disclosure record (`7.11`). Both are only as good as
what happens when the disk is full, the file is corrupt, or the process died
mid-write.

Stores live under Sofka's existing state directory, each an append-only JSONL
file or directory: `operations/`, `disclosures/`, `incidents/` (fingerprints,
recurrence counts, cooldowns from `2.12`), `history/`, `locks/`, and `exports/`.
JSONL rather than an embedded database: the workload is a single local writer
appending small records and reading them back in order, which needs no query
engine, no new dependency, and no schema migration engine. Revisit that choice
only with a concrete query requirement, not in anticipation of one.

Record encoding is canonical: UTF-8 JSON with sorted keys and no insignificant
whitespace, so a record's SHA-256 digest is stable across writers and versions.
Every record carries a `schema_version`. A reader preserves unknown fields when
it rewrites a record and never silently drops them; a record whose version is
newer than the build understands is read-only, and the session says so.

Durability is matched to what the record gates. Ordinary history goes through
the existing ordered off-thread writer in `src/state_writer.rs`, which already
coalesces bursts and drains without blocking teardown on a stalled filesystem.
The operation and disclosure records do not: they are written and flushed
synchronously on the calling path, before the request they authorize, using the
atomic write helper in `src/atomicfile.rs`. A queued record is not a durable
record, and the entire point of `6.10` is the ordering.

Failure behavior:

- Unwritable or full: no new mutations and no AI requests, stated visibly with
  the reason. Passive diagnosis continues unaffected.
- Truncated trailing record after a crash: expected. Truncate on read, report
  the recovered count, and continue.
- Corrupt earlier record: quarantine the file by renaming it, start a fresh one,
  and surface a warning. Never delete it; it may be the only evidence of what a
  previous session submitted.
- Restart with unfinished operations: list them with target identities for
  `6.10`'s read-only reconciliation. Never auto-resume.

Files are created with owner-only permissions and directories owner-only where
the platform supports it; document the actual Windows behavior rather than
assuming the Unix result. Retention is per store, compaction rewrites through
the same atomic replace, and a deletion that fails is visible rather than
assumed. There is no encryption at rest: that is the operating system's layer,
and claiming otherwise would invite storing values that `9.13` says not to keep.

The lock in `locks/` records pid and process start time so a stale lock from a
crashed process is distinguishable from a live one. It claims the local machine
only, exactly as `6.6` states, and its presence is never treated as a
cluster-wide guarantee.

## Block 10 — Implementation sequence, worked incidents, delivery gates, and references

### 10.1 Delivery principle

Build useful vertical slices. Do not require every graph abstraction, provider,
AI adapter, and recipe before a missing-ConfigMap investigation works end to end.
Ship passive diagnosis first, then assisted recipes, then optional AI, and only
then narrowly authorized automation supported by measurements.

Each phase below is a suggested reviewable PR boundary or a small PR series.
An implementation PR contains the relevant user documentation and tests for its
actual behavior. Keep a phase checklist here and link merged work as it exists;
the checkboxes are intentionally unchecked in this proposal.

### 10.2 Phase 0 — Scope agreement, incident corpus, and baseline

Dependencies: none; this plan is the input to the discussion.

- [ ] Record the agreed feature discussion and first-release scope.
- [ ] Select representative applications/incident families and define the
      supported versus unsupported cohort before evaluating coverage.
- [ ] Capture current manual/:explain/:bundle workflows, active operator time,
      API cost, and limits for matched scenarios.
- [ ] Establish sanitized fixture conventions with expected facts, diagnoses,
      forbidden actions, and verification oracles.
- [ ] Agree the headless investigation entry point from `8.10` as the single
      harness for fixtures, corpus runs, regression tests, and bug reports.
- [ ] Seed Appendices A and B with the first-release rows; a family absent from
      Appendix A is not claimed as supported at any later phase.
- [ ] Adopt Appendix D's lifecycle states, so every later row has a defined way
      in, a defined promotion gate, and a defined way out.
- [ ] Record startup/RSS/release-size baselines per supported platform.
- [ ] Agree that default `:fix` is passive, AI is off, and production repair
      remains assisted until recipe-specific gates are met.

Deliverable: an agreed scope, fixture format, baseline report, and acceptance
criteria. Exit gate: the first vertical slice and safety boundaries are concrete
enough to review; no need to resolve every future provider in advance.

### 10.3 Phase 1 — Structured diagnosis shared with `:explain`

Likely files: `src/explain.rs`, proposed `src/fix/model.rs` and `rules/`, focused
tests adjacent to them, and the architecture guide.

- [ ] Introduce evidence references, typed collector status, and diagnostic finding
      structure for one failure family, preserving the existing display adapter.
- [ ] Extract the relevant existing explanation logic into pure structured rules.
- [ ] Keep `:explain` text/navigation behavior compatible with existing tests.
- [ ] Implement evidence strength, contradictory evidence, and incomplete-input
      behavior; do not add mutation planning yet.
- [ ] Add fixtures for a missing required ConfigMap, an optional dependency,
      permission denial, a replaced Pod, and an intentional healthy state.

Exit gate: structured findings can reproduce the existing lightweight view and
identify the first supported diagnosis without parsing rendered strings.

### 10.4 Phase 2 — Minimal `:fix` investigation in the real app

Dependencies: Phase 1.
Likely files: `src/app/mod.rs`, `src/app/fix.rs`, `src/app/navigation.rs`,
`src/app/input.rs`, `src/app/lifecycle.rs`, `src/store.rs`, `src/ui.rs`, and docs.

- [ ] Register `:fix`, resolve selected/explicit target, and pin UID/context.
- [ ] Add the Fix view, progress/coverage display, evidence links, and navigation.
- [ ] Gather fresh root, direct references, owned Pods, and relevant events for
      the first playbook under strict request/byte/deadline limits.
- [ ] Deliver partial results through generation/session/revision-tagged messages.
- [ ] Cancel on exit/context change; reject late completions and reused names.
- [ ] Implement documented parser errors and user-plugin command collision warning.
- [ ] Exercise the full palette path with `handle_key` and a disposable cluster.

Exit gate: a user can diagnose the first incident without AI or an external binary,
read the supporting evidence, and leave without leaked tasks or cluster changes.

### 10.5 Phase 3 — Workload playbook coverage and progressive collection

Dependencies: Phase 2.
Suggested slices: startup/config/image and the create-failure reason split;
crash/OOM/probes; init and native sidecar ordering; rollout/scheduling including
StatefulSet ordinals; eviction and preemption; termination behavior;
Job/CronJob/autoscaler metadata. Each slice lands with its own fixtures and docs.

- [ ] Add owner-verified current/previous revision grouping.
- [ ] Add bounded current/previous logs and container-aware failure analysis.
- [ ] Add incremental rule scheduling, collector deduplication, and cost accounting.
- [ ] Implement the Block 3 playbooks with explicit unsupported cases.
- [ ] Preserve useful results under missing metrics/Node permissions.
- [ ] Measure determinism, false positives, and operator effort on held-out cases.

Exit gate: the common workload cohort has credible measured diagnosis coverage,
not merely a list of status-string recognizers. Keep mutation paths absent.

### 10.6 Phase 4 — Service, storage, and platform diagnosis

Dependencies: Phase 3 foundations; individual rule families can be reviewed
independently once their collectors and evidence types exist.

- [ ] Add Service/EndpointSlice and route relationship collectors.
- [ ] Add metadata-only DNS/policy/certificate diagnostics with clear perspective
      and capability gaps.
- [ ] Add PVC/scheduling/topology and attachment diagnosis.
- [ ] Add Node, quota/admission, API reachability, and finalizer-owner analysis.
- [ ] Add Pod Security rejection, removed API versions, and autoscaler capacity
      evidence, each gated on discovered capability rather than assumed vendors.
- [ ] Add mesh injection and proxy-readiness analysis where a mesh is discovered,
      so meshed clusters stop producing confident wrong Service diagnoses.
- [ ] Introduce namespace triage only after grouping and graph budgets are tested.
- [ ] Add controller/version-specific integrations separately; unknown CRDs retain
      generic condition analysis without invented semantics.

Exit gate: partial access and optional CRD absence produce accurate limitations;
large namespaces do not create unbounded fan-out. No hidden active probes.

### 10.7 Phase 5 — Typed plans and one complete preview-only recipe

Dependencies: Phases 2 and 4 for the initial Service recipe.
Likely files: proposed `src/fix/plan.rs`, `recipes/`, `policy.rs`, app view and docs.

- [ ] Define plan/step schema, intent binding, preconditions, impact, and verification.
- [ ] Implement `IntentRecord` (`6.13`) with the source kinds the first recipe
      accepts, conflict handling, expiry, and binding into approval.
- [ ] Implement `restore-known-service-target-port` as the first preview-only recipe.
- [ ] Require an operator-supplied or verified source contract for the intended port;
      reject guessed values and ambiguous backend ownership.
- [ ] Add recipe and underlying-action guardrail mappings and readonly behavior.
- [ ] Display exact field diff, intended backends, affected scope, and recovery check.
- [ ] Add plan export as inert data without executable approval.

Exit gate: a reviewer can inspect a concrete repair and why it is justified.
No code path can submit it yet; unsupported findings remain diagnosis/handoff.

### 10.8 Phase 6 — Assisted execution and verified recovery

Dependencies: Phase 5.

- [ ] Implement fresh preflight, dry-run where supported, exact approval, and
      concurrency-protected submission for the first recipe.
- [ ] Extend confirmation return state to the Fix view.
- [ ] Implement the durable state layer from `9.14` first: append-only stores,
      canonical records, synchronous flush on the mutation path, corruption and
      disk-full behavior. Nothing below it can be safe without it.
- [ ] Add durable minimal operation records, unknown-outcome reconciliation,
      cancellation semantics, and restart recovery display.
- [ ] Implement metadata verification and one explicit application probe contract.
- [ ] Add separate approved verification budgets and visible cleanup accounting.
- [ ] Cover all executor tests in Block 9 and demonstrate the complete workflow
      through the real TUI against a disposable cluster.
- [ ] Add restart/scale/source recipes only after the first recipe's entire
      lifecycle works, with per-recipe rollout/ownership constraints.

Exit gate: the correct scoped repair is accepted and verified, concurrent changes
are preserved, uncertain outcomes are not retried blindly, and failures never
appear as recovered incidents. Unattended execution is still disabled.

### 10.9 Phase 7 — Historical observability and source-aware remedies

Dependencies: evidence/identity foundations; execution support only for any
integration action that actually mutates externally.

- [ ] Reuse metrics/log providers with verified identity mapping and bounded
      templates; expose warnings and missing-history semantics.
- [ ] Add meaningful change/revision correlation, optional traces/alerts, and
      source mapping confidence.
- [ ] Integrate Flux/Argo state without expanding into unknown destination clusters.
- [ ] Turn the native Helm release history into typed change candidates (`5.8`):
      release resolution, revision comparison, and structural values diffs.
- [ ] Prepare local source diffs with explicit render provenance.
- [ ] Add repository write/PR publication only as a separate configured capability.
- [ ] Add SLO/application checks to the verification contract when configured.

Exit gate: historical evidence strengthens diagnosis without pretending name
matching is verified ownership, and managed-resource fixes reach the correct
source or produce a precise source-resolution gap.

### 10.10 Phase 8 — Optional AI analysis, without tools

Dependencies: structured evidence, export/redaction, revision tracking, and a
measured deterministic baseline. Full mutation coverage is not a prerequisite.

- [ ] Choose one provider/API with explicit endpoint, model, and data policy.
- [ ] Implement approved evidence serialization, category allowlists, exact payload
      preview, secret handling, and provider credential isolation.
- [ ] Implement one bounded non-tool analysis request, structured output validation,
      evidence citation checking, attribution, and failure/cost display.
- [ ] Add streamed display only if it retains complete-response validation semantics.
- [ ] Add adversarial mocked-provider tests and an explicitly opted-in real API
      smoke test using synthetic/non-sensitive evidence.
- [ ] Compare value and cost with deterministic diagnosis plus a human handoff.

Exit gate: an AI request helps with an unresolved application-level question,
can be disabled entirely, never leaks excluded fields in tests, and cannot execute
or authorize any operation.

### 10.11 Phase 9 — Bounded AI read tools and recipe proposals

Dependencies: Phase 8; Phase 5 plan compiler for executable recipe candidates.

- [ ] Implement the small read-tool broker and scope/capability validation.
- [ ] Enforce follow-up disclosure, request/token/byte/time budgets, and stale
      evidence handling across the complete loop.
- [ ] Route `propose_recipe` through the same typed plan compiler as deterministic
      findings, with all safety/intent prerequisites reapplied locally.
- [ ] Reject fabricated evidence, arbitrary commands, endpoint changes, and
      attempts to turn runbook/log instructions into authority.
- [ ] Add local runbook lookup only with approved source roots and content limits.

Exit gate: the AI can request one useful distinguishing check and improve a
hypothesis within limits; any resulting operation still requires normal assisted
approval. Malicious model/tool text cannot escape the broker.

### 10.12 Phase 10 — Narrow automation policies and recurrence controls

Dependencies: proven assisted recipe execution and per-recipe evaluation.

- [ ] Add exact recipe/version/scope policy matching and effective-policy display.
- [ ] Add cooldown, incident recurrence, change-rate, availability, and target limits.
- [ ] Exercise dry-run/shadow policy evaluation before enabling live automation.
- [ ] Enable the first deterministic recipe only in explicitly chosen test/dev
      scope, then expand by deliberate policy change with evidence.
- [ ] Keep AI-originated execution assisted initially.
- [ ] Implement stop-after-failure and recurring-problem escalation.

Exit gate: policy-authorized execution follows the identical validated lifecycle
and does not amplify an incident through repeated or concurrent repairs.

### 10.13 Phase 11 — Broad coverage, performance, and release readiness

Dependencies: whichever capabilities are being advertised as shipped.

- [ ] Run the declared corpus and real-cluster matrix with versioned results.
- [ ] Publish automation-effort reduction and deterministic coverage, including
      inconclusive/unsupported cases; revise the 80–90% claim if data does not support it.
- [ ] Measure release binary growth, startup, idle RSS, active session RSS, API
      traffic, and cancellation latency on supported platforms.
- [ ] Review dependency additions and feature boundaries; AI disabled should
      create no startup requests or background discovery of AI providers.
- [ ] Complete help/config/provider/safety documentation and migration notes,
      including the generated read-only ClusterRole and access tiers from `9.12`.
- [ ] Publish Appendices A and B as shipped state, with each row's fixtures and
      measured results, and remove rows that did not ship.
- [ ] Run required repository checks for implementation PRs, including locked
      dependency validation; update Cargo.lock through Cargo when dependencies change.
- [ ] Remove alpha restrictions only for capabilities with passing acceptance
      gates, not because another part of `:fix` is mature.

Exit gate: the release notes describe measured capabilities and known limits,
the default is useful without AI, and the feature is operable during partial
cluster/API/provider failure.

### 10.14 Worked incident A — Missing configuration, deterministic handoff

Starting state: Deployment/api has a new revision with three Pods blocked on a
required `api-config-v3`; old replicas still serve. The operator selects it and
enters `:fix`.

1. Root/revision gathering identifies the new Pods by controller UID.
2. A Pod startup event and a completed named-object GET establish that the
   ConfigMap is absent; no Secret/log dump is needed.
3. The engine reports the missing dependency as the blocker, healthy old revision
   as context, and source mapping as unresolved if unavailable.
4. If an approved manifest says the correct reference is `api-config-v2`, prepare
   that narrow source correction. Otherwise ask for intended configuration and
   prepare a handoff; do not generate replacement data.
5. After an approved deployment, verify the new revision starts and availability
   stabilizes. Record that the source deployment, not the diagnostic read, repaired it.

Expected automated work: owner traversal, revision comparison, event association,
dependency validation, explanation, evidence packaging, and recovery observation.
AI calls: zero. Automatic mutation: none without known intent and authority.

### 10.15 Worked incident B — Service port drift, assisted repair

Starting state: a manually managed Service sends to 8081; its approved application
contract and current intended backend configuration specify 8080. Backends are
ready, and a permitted probe confirms the contract from a relevant perspective.

1. Collect Service, EndpointSlices, backend identities, and intended port provenance.
2. Rule distinguishes wrong targetPort from selector mismatch and unready Pods.
3. Compile the known-port recipe for that exact Service UID and field; compute
   affected workloads, current field value, and verification checks.
4. Run policy/preflight/dry-run, display the diff, and obtain approval.
5. Immediately before submission, a concurrent edit either preserves all
   predicates or invalidates the plan. No overwrite is attempted on mismatch.
6. Submit the conditional patch, observe endpoint state, and run the approved
   application check. Mark recovered only when the declared checks pass.
7. If verification fails, stop and offer the preapproved compensation only if
   its predicates still hold; otherwise report the actual current state.

Expected automated work: investigation, exact patch preparation, concurrency
protection, execution after approval, and post-change validation. The user supplies
or approves intent once; AI is unnecessary.

### 10.16 Worked incident C — OOM with insufficient history

Starting state: a container has a recorded OOM termination, but historical metrics
are unavailable and the workload has an active autoscaler.

1. Establish the observed OOM, requests/limits, current revision, and restart history.
2. Record historical metrics unavailable rather than generating a percentile.
3. Keep node pressure, transient peak, and application leak as competing causes
   if the evidence does not distinguish them.
4. Offer approved profiling/log collection or an application-owner handoff.
5. If AI is requested, disclose only the approved facts/excerpts and ask it to
   identify useful next checks, not to invent a safe memory limit.
6. Any operator-selected capacity mitigation is a reviewed plan with quota,
   placement, ownership, and recurrence checks; short-term relief is mitigation.

Expected result: accurate uncertainty, reduced evidence-gathering effort, and
no unsafe “double the memory and restart” loop.

### 10.17 Worked incident D — Unknown application failure, AI-assisted investigation

Starting state: Pods are Ready, but a configured error-rate signal increased after
a deployment. Kubernetes rules establish no infrastructure blocker.

1. Correlate error window, deployment revision, and approved bounded log signatures.
2. Present the unresolved application question and exact redacted API payload.
3. After disclosure approval, the model returns hypotheses citing real evidence
   and requests one allowed metrics/log template to distinguish them.
4. The broker checks scope, disclosure categories, time/byte budget, and arguments;
   it collects/redacts the result and returns it with evidence IDs.
5. The model suggests an application configuration correction, but it is executable
   only if a reviewed recipe and known intent exist. Otherwise produce a local
   source proposal/handoff with its assumptions clearly marked.
6. After the independently approved deployment, verify the application signal
   over its declared window. Ready Pods alone cannot close the incident.

Expected result: AI assists the reasoning gap while Sofka automates collection,
controls disclosure, preserves attribution, and verifies observable outcomes.

### 10.18 Worked incident E — Lost connection during a change

Starting state: an approved patch is submitted, the connection drops before its
response arrives, and the operator presses cancel.

1. Record `unknown-outcome`; stop queued plan steps and avoid an immediate retry.
2. If access returns, read the pinned target and reconcile the expected field
   values and current UID. If it was replaced, mark the old plan superseded.
3. If the patch is present, record accepted-but-unverified and offer fresh
   verification. If its effect cannot be identified, keep uncertainty explicit.
4. If Sofka exits, the minimal operation record permits later inspection; it
   does not resume execution or retain an approval token across restart.

Expected result: neither a fabricated success nor a duplicate mutation.

### 10.19 Risk register and implementation decisions

| Risk or decision            | Default direction                                             | Evidence needed before expansion                          |
| --------------------------- | ------------------------------------------------------------- | --------------------------------------------------------- |
| Overclaiming 80–90%         | Separate effort, diagnosis, eligibility, and recovery metrics | Representative held-out operator study                    |
| Wrong causal diagnosis      | Typed facts, contradictions, cautious inference strength      | Family-specific precision and negative cases              |
| Competing controllers       | Prefer verified source remedies and ownership checks          | Versioned controller integration tests                    |
| Sensitive data in AI        | Structured allowlist, category consent, exact payload preview | Adversarial serializer/transport tests                    |
| Prompt injection            | Fixed broker and execution boundary                           | Tests where model follows malicious evidence instructions |
| API/provider overload       | Global and subsystem budgets with backpressure                | Load and cancellation measurements                        |
| Multiple operators          | API preconditions; local locks only claim local scope         | Concurrent writers and unknown outcomes tested            |
| Provider/model selection    | One explicit adapter/model first                              | API contract, data policy, cost and quality evaluation    |
| Raw history retention       | Off by default; minimal operation records for writes          | Privacy review and recovery tests                         |
| Active probes               | Off until explicit source/destination/lifecycle capability    | Real network-perspective and cleanup tests                |
| Unattended repairs          | Exact reviewed deterministic recipe allowlist                 | Proven assisted outcomes and recurrence controls          |
| Generic plugin/Wasm support | Optional separate integration                                 | Versioned host capabilities and platform behavior         |
| Repository publication      | Local patch first; explicit write capability later            | Revision pinning and source-rendering tests               |
| Persistent/background agent | Out of interactive scope                                      | Separate ownership, lease, tenancy, and recovery design   |
| Unauditable coverage        | Appendix A/B rows define what may be called supported         | Per-rule fixtures and held-out results before a claim     |

Questions for the feature discussion: which incident families dominate the real
workload; which observability fields reliably identify cluster/Pod/container;
which source repositories and controller types must be supported first; which
AI endpoint/model and disclosure categories are acceptable; and which concrete
recipe is eligible for early policy automation. These decisions do not block
the passive first slice described above.

### 10.20 Implementation completion checklist

- [ ] `:fix` has a complete useful deterministic path with no external runtime/API.
- [ ] Every finding cites real evidence and distinguishes partial/forbidden/stale input.
- [ ] Every supported recipe states the intent kinds it accepts, impact,
      authorization, preconditions, verification, recovery, and failure handling.
- [ ] No value reaches display, history, export, or a provider without passing
      the sensitive-data reduction in `9.13`.
- [ ] Operation and disclosure records are durable before the request they
      authorize, and their absence blocks that request.
- [ ] Existing readonly and underlying action guardrails cannot be bypassed.
- [ ] No model/plugin/log/runbook text can directly select an executable command.
- [ ] AI is explicitly configured, disclosed, bounded, attributed, and optional.
- [ ] Context changes, cancellation, concurrency, and process failure preserve
      target identity and truthful operation outcomes.
- [ ] Evidence exports/replay preserve privacy and cannot restore execution authority.
- [ ] The real app and disposable-cluster scenarios pass, including negative cases.
- [ ] Performance and automation claims have a documented corpus and measurements.
- [ ] Help, configuration, safety, provider, and feature documentation match what ships.
- [ ] Appendices A and B describe exactly what shipped, with fixtures per row.
- [ ] Required access is documented and generated from collector declarations.
- [ ] Every AI request and every mutation has a durable local record.
- [ ] Feature PRs link the agreed discussion and include the relevant required checks.

### 10.21 Reference notes

External links in the relevant blocks support API/component behavior; budgets,
architecture, recipe policy, evaluation targets, and delivery phases are proposed
Sofka design choices. Verify the live cluster's discovered capabilities against
its versions; a current documentation page alone is not feature detection.

For implementation detail beyond the baseline source, use the official
[EndpointSlice reference](https://kubernetes.io/docs/concepts/services-networking/endpoint-slices/)
for endpoint identity/conditions and
[cert-manager troubleshooting guidance](https://cert-manager.io/docs/troubleshooting/)
for controller-specific issuance evidence. Keep controller field mappings and
rule fixtures versioned when those APIs differ.

The proposed architecture and coverage percentages have not been benchmarked
or implemented by this documentation change. The current deliverable is this
plan, with later engineering and evaluation work explicitly itemized above.

The primary local specifications remain [architecture](architecture.md),
[safety](safety.md), [provider behavior](providers.md),
[configuration](configuration.md), and [plugin authoring](plugin-authoring.md).
Recheck their actual implementation when a phase begins; the baseline will move
while this feature is developed.

## Appendix A — Rule registry

A family is supported when it has a row here, a stable ID, fixtures, and a
delivery phase. Prose in Blocks 3 and 4 describes how a rule reasons; this table
is what may be claimed. Nothing outside it is advertised, measured, or counted
toward coverage.

Rule IDs are public surface: they appear in findings, exported bundles, reports,
and in operators' own notes. They are therefore stable. A rule's behavior evolves
through its version, a rule that splits keeps the original ID for the original
meaning, and a removed rule's ID is retired rather than reused. A bundle
referencing an unknown rule ID replays as unrecognized evidence, never as a
different rule that happens to look similar.

`Tier` is the access level from `9.12`, and `Phase` is the Block 10 delivery
phase. `Outcomes` lists the session outcomes from `1.4` the rule can contribute
to; no rule contributes `verified-recovered`, which only verification establishes.

| Rule ID                                     | Targets                                        | Key evidence                          | Outcomes                  | Tier | Phase |
| ------------------------------------------- | ---------------------------------------------- | ------------------------------------- | ------------------------- | ---- | ----- |
| `workload.rollout.blocked`                  | Deployment, StatefulSet, DaemonSet, ReplicaSet | conditions, revisions, owned Pods     | diagnosed, blocked        | core | 3     |
| `pod.scheduling.unschedulable`              | Pod                                            | scheduling condition, events, Nodes   | diagnosed, inconclusive   | full | 3     |
| `container.image.pull`                      | Pod container                                  | waiting reason, events, pull secrets  | diagnosed                 | core | 3     |
| `container.configuration.missing`           | Pod container                                  | references, named reads, events       | diagnosed, awaiting-input | core | 3     |
| `container.crash.loop`                      | Pod container                                  | states, exit codes, previous logs     | diagnosed, inconclusive   | core | 3     |
| `container.memory.oom`                      | Pod container                                  | OOM reason, limits, history           | diagnosed, inconclusive   | full | 3     |
| `container.cpu.saturation`                  | Pod container                                  | throttling, requests, node load       | diagnosed, inconclusive   | full | 3     |
| `container.probe.failure`                   | Pod container                                  | probe spec, probe events, logs        | diagnosed                 | core | 3     |
| `container.create.failure`                  | Pod container                                  | waiting reason, kubelet events        | diagnosed                 | core | 3     |
| `container.init_sidecar.ordering`           | Pod                                            | init order, restart policy, readiness | diagnosed, healthy        | core | 3     |
| `container.termination.graceful`            | Pod container                                  | grace period, finish times, hooks     | diagnosed, healthy        | core | 3     |
| `workload.statefulset.ordinal_blocked`      | StatefulSet                                    | ordinals, revisions, claims           | diagnosed, blocked        | core | 3     |
| `workload.job.failure`                      | Job                                            | conditions, policy, owned Pods        | diagnosed                 | core | 3     |
| `workload.cronjob.missed`                   | CronJob                                        | schedule, last times, concurrency     | diagnosed, inconclusive   | core | 3     |
| `workload.autoscaling.blocked`              | HPA and its target                             | HPA conditions, metrics, requests     | diagnosed, blocked        | full | 3     |
| `workload.leader_election.lease_contention` | controller workloads                           | Lease holder, renew time, Pod UIDs    | diagnosed, healthy        | full | 3     |
| `workload.symptom.unexplained`              | any selection                                  | passing checks, change window         | healthy, inconclusive     | core | 3     |
| `pod.evicted`                               | Pod and its controller                         | eviction events, QoS, node pressure   | diagnosed                 | full | 3     |
| `pod.preempted`                             | Pod                                            | preemption events, priority class     | diagnosed                 | full | 3     |
| `network.service.backends`                  | Service                                        | selector, EndpointSlices, Pods        | diagnosed, awaiting-input | core | 4     |
| `network.dns.failure`                       | Pod, Service                                   | dnsPolicy, DNS endpoints, logs        | diagnosed, inconclusive   | full | 4     |
| `network.policy.path`                       | source and destination                         | policies both sides, labels           | diagnosed, unsupported    | full | 4     |
| `network.ingress.route`                     | Ingress                                        | class, rules, status conditions       | diagnosed, inconclusive   | full | 4     |
| `network.gateway.route`                     | Gateway, Route                                 | listeners, parentRefs, conditions     | diagnosed, inconclusive   | full | 4     |
| `mesh.sidecar.injection`                    | Pod, namespace                                 | injection config, proxy state         | diagnosed, healthy        | full | 4     |
| `security.certificate.expiry`               | Certificate                                    | controller status, renewal metadata   | diagnosed                 | full | 4     |
| `security.certificate.issuance`             | Certificate                                    | issuer, challenges, conditions        | diagnosed, blocked        | full | 4     |
| `storage.claim.pending`                     | PVC                                            | phase, class, topology, consumers     | diagnosed, healthy        | full | 4     |
| `storage.mount.attach`                      | Pod, PVC                                       | mount events, attachment, placement   | diagnosed                 | full | 4     |
| `storage.capacity`                          | PVC, PV                                        | usage metrics, provider conditions    | diagnosed, inconclusive   | full | 4     |
| `node.unhealthy`                            | Node                                           | conditions, lease, components         | diagnosed, blocked        | full | 4     |
| `node.pressure`                             | Node                                           | pressure conditions, evictions        | diagnosed                 | full | 4     |
| `node.capacity.autoscaler`                  | pending Pod                                    | provisioner status and claims         | diagnosed, blocked        | full | 4     |
| `platform.authorization.denied`             | any                                            | denied verb, access review            | blocked, unsupported      | core | 4     |
| `platform.admission.quota`                  | namespace, controller                          | quota, LimitRange, webhook health     | diagnosed, blocked        | full | 4     |
| `platform.admission.pod_security`           | namespace, workload                            | PSA labels, rejection message         | diagnosed, blocked        | full | 4     |
| `platform.api.unavailable`                  | context                                        | transport, discovery, throttling      | blocked, inconclusive     | core | 4     |
| `platform.api.removed_version`              | any                                            | discovery, server version             | diagnosed                 | core | 4     |
| `resource.terminating`                      | any                                            | deletion time, finalizers, owner      | diagnosed, unsupported    | core | 4     |

Unknown custom resources are not a rule. They receive the generic condition and
observed-generation analysis in `4.12`, which makes no family-specific claim.

## Appendix B — Recipe registry

A recipe is executable only with a row here. A finding, a model answer, a plugin
report, or an imported bundle may request one of these IDs; none of them may
supply an operation that is not one of these rows. `Intent` lists the source
kinds from `6.13` the recipe accepts, in the vocabulary defined there; a recipe
with no accepted intent record available produces a handoff, not a guess.

Risk classes are from `6.3`. `Phase` is when the row may first execute; rows
reachable earlier as preview-only say so.

| Recipe ID                           | From                       | Operation                 | Risk     | Intent                        | Verification                    | Phase |
| ----------------------------------- | -------------------------- | ------------------------- | -------- | ----------------------------- | ------------------------------- | ----- |
| `collect-additional-evidence`       | any rule                   | CollectAdditionalEvidence | D0       | none                          | evidence or recorded gap        | 2     |
| `run-approved-probe`                | network/probe rules        | RunApprovedProbe          | D1       | operator-input                | result with its perspective     | 4     |
| `restore-known-service-target-port` | `network.service.backends` | PatchKnownFields          | R1       | contract, git, helm, operator | endpoints converge, app check   | 6     |
| `propose-source-change`             | most rules                 | SourceChangeProposal      | R1 local | git, helm, operator-input     | revision deployed, checks pass  | 7     |
| `resume-paused-rollout`             | `workload.rollout.blocked` | PatchKnownFields          | R2       | operator-input                | rollout completes               | 6     |
| `request-rollout-restart`           | `container.crash.loop`     | RequestRolloutRestart     | R2       | operator-input                | availability floor, no restarts | 6     |
| `scale-workload`                    | autoscaling rules          | ScaleWorkload             | R2       | operator-input, git           | ready replicas, stated benefit  | 6     |
| `request-reconcile`                 | `5.2` ownership            | RequestReconcile          | R2       | operator-input                | expected revision reconciled    | 7     |
| `correct-image-reference`           | `container.image.pull`     | SourceChangeProposal      | R2       | git, helm, operator-input     | container starts, rollout done  | 7     |
| `adjust-resource-budget`            | `container.memory.oom`     | SourceChangeProposal      | R2       | operator-input                | no OOM in window (mitigation)   | 7     |

`restore-known-service-target-port` is preview-only from Phase 5 and executable
from Phase 6; every other row is preview-only until its listed phase. Intent
kinds abbreviate `6.13`'s vocabulary: `contract` is `approved-contract`, `git`
is `git-source`, `helm` is `helm-values`. No row accepts `runbook`,
`known-good-revision`, or `external-catalog` in the first release.

Deliberately not recipes, in any phase of this plan: Helm rollback, Lease
deletion, finalizer removal, force delete, PVC delete or recreate, node drain or
cordon, PSA or policy weakening, webhook deletion or failure-policy change,
NetworkPolicy allow-all, CoreDNS or upstream resolver edits, TLS Secret deletion,
credential or RBAC changes, and applying generated YAML. Each is either an
existing operator workflow with its own confirmation, or a decision with a named
owner. Their absence here is the boundary, not an oversight.

## Appendix C — Outcome matrix

The outcomes in `1.4` are not interchangeable, and each has exactly one
establishing authority. Rules propose, collectors observe, and only verification
may claim recovery.

| Outcome              | Meaning                                            | Established by                         | Never established by                    |
| -------------------- | -------------------------------------------------- | -------------------------------------- | --------------------------------------- |
| `healthy`            | No supported rule fires on fresh evidence          | Rules over complete collection         | Absence of evidence, or a failed read   |
| `diagnosed`          | A finding explains the symptom with cited evidence | Rules with sufficient coverage         | Model prose, or a plugin severity label |
| `awaiting-input`     | Diagnosis needs intent only the operator has       | Rules naming the missing intent        | Guessing a value to proceed             |
| `blocked`            | A capability, authority, or policy stops progress  | Typed denial or policy decision        | Retrying with another identity          |
| `mitigated`          | Impact dropped, root cause remains                 | Verification against declared checks   | A change being accepted by the API      |
| `verified-recovered` | Declared checks passed in a fresh window           | Verification evaluators only           | Rules, AI, dry-run, or a timeout        |
| `inconclusive`       | Evidence cannot distinguish the candidates         | Engine after budget or coverage limits | Treating a timeout as success           |
| `unsupported`        | No rule or recipe covers this case                 | Registry lookup in Appendix A and B    | Emitting a nearby family's finding      |

A session can hold a Kubernetes `healthy` state and an unexplained application
symptom at the same time (`3.17`); the session outcome is then `inconclusive`,
and the report says both. Mutation without verification is never more than
`mitigated`, and a verification that runs out of budget or window is
`inconclusive` rather than either success or failure.

## Appendix D — Rule and recipe lifecycle

Appendices A and B say what is supported today. This one says how a row gets
there, how it is promoted, and how it is removed when it turns out to be wrong.
Without it the registries are a snapshot with no process, and the first noisy
rule has no exit other than a release.

States, in order:

| State                 | Meaning                                              |
| --------------------- | ---------------------------------------------------- |
| `proposed`            | Agreed in discussion; no code                        |
| `fixtures-ready`      | Fixtures and negative cases exist; evaluator may not |
| `preview-only`        | Emits findings or compiles plans; cannot execute     |
| `assisted-executable` | Executes with approval; Appendix B row is live       |
| `policy-eligible`     | May be named by an automation policy (`8.6`)         |
| `deprecated`          | Still evaluates, marked; scheduled for removal       |
| `retired`             | Removed; ID never reused                             |

Entry requirements, each on top of the previous:

- `fixtures-ready`: positive, superficially-similar-healthy, missing-mandatory,
  forbidden-versus-absent, stale, replaced-object, and multi-fault fixtures from
  `9.6`, with the expected facts and the forbidden conclusions written down.
- `preview-only`: a versioned evaluator, a stable rule ID, declared evidence
  prerequisites and cost bound, declared unsupported cases, an Appendix A row,
  and user documentation.
- `assisted-executable`: a reviewed recipe with accepted intent kinds (`6.13`),
  preconditions, impact computation, authority mapping, verification, a
  its recovery declaration (`6.10`), the Block 9 executor tests, and a
  real-cluster scenario in `9.10`.
- `policy-eligible`: measured results on held-out incidents, a published
  verified-recovery rate for that recipe, no unsafe recommendation in the
  release suite, and demonstrated behavior under concurrent edits and unknown
  outcomes. Time in `assisted-executable` with real use is the evidence; a
  passing test suite is not.

Promotion is a maintainer decision recorded in the discussion that the repository
already requires for feature work, and it lands as a documented change to the
appendix row rather than as a quiet behavior change.

Demotion is not a scheduled activity. Any of these returns a row to
`preview-only` immediately, in a patch release if necessary: precision below the
published gate on the held-out cohort, a confirmed incorrect causal claim, an
unsafe recommendation, a false declaration of recovery, or an execution that
affected a target outside its computed impact set. A demoted recipe leaves its
rule in place; losing the ability to act is not a reason to lose the diagnosis.

Suspension is the faster, local lever: a noisy or wrong rule can be disabled per
rule ID in `[fix.rules]` without waiting for a release, and a disabled rule is
reported as disabled rather than silently passing. Operators should not have to
choose between a wrong finding and no `:fix`.

Versioning follows observable behavior, not code churn. A rule version changes
when what it claims or when it fires changes; a recipe version changes when its
accepted intent, touched fields, preconditions, impact, or verification change.
Automation policies pin both (`6.11`), so a version bump stops unattended
execution until the policy is deliberately updated — which is the intended
friction, not an inconvenience to design around.

Deprecation runs for one release with the marker visible in findings and
reports. Retirement removes the evaluator and retires the ID under Appendix A's
stability rule: a later bundle referencing it replays as unrecognized evidence,
never as whatever rule inherited its subject matter.

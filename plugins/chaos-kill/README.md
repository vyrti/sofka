# Chaos kill

Deletes pods of the selected workload and measures how long the workload takes
to become ready again. The measurement is the point: a workload that never comes
back, or takes minutes to, is the finding.

The decision logic runs as a WebAssembly guest. sofka keeps the operating-system
capabilities: it owns the context, the namespace, the workload identity and the
label selector, it refuses a delete unless the request turned off `dry_run`, and
a delete may name only pods sofka itself listed under the workload's own
selector.

`dry_run` defaults to on. Enter `:chaos-kill` with a Deployment, StatefulSet or
DaemonSet selected.

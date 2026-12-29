# Cranky Software Factory: credit holds

Try the factory on a prepaid checkout. A reservation moves funds from available
to pending. A capture posts the money, and a cancellation releases it. If the
client retries after a lost reply, the balance must change only once.

## Run locally

From the repository root on Linux, use Git, stable Rust with `rustfmt`
(`rustup component add rustfmt`), GNU `timeout` and `setpriv` from util-linux.
The first fetch needs crates.io or
a populated Cargo cache. No GPU, model credentials, cloud account, or tracker
is required.

```sh
sh .fabro/workflows/holds-check/check.sh
```

The script fetches locked dependencies, then runs offline. It checks the kit
against the embedded copy, traces all eight requirements, rejects shortcuts,
checks that the core is pure, runs the slice tests and tests the kit. Look in
`reference/holds/.csf/logs/holds/` for tool output. These checks do **not**
run the full proof and mutation suite or certify a change.

## Try a failing change

Read `reference/holds/slices/holds/slice.md` and the checks in
`reference/holds/slices/holds/core/tests/behaviour.rs`. In a disposable copy,
append `- R9. A reservation must expire after a day.` to the requirements
and rerun the command. The trace gate must reject the missing model and Rust
coverage. Discard the copy rather than disabling the gate.

## GitLab CI

The example repository has `reference/gitlab/.gitlab-ci.yml` copied to
`.gitlab-ci.yml` at the root. To use it in another copy of the factory, copy
the file there first. Two jobs can run in parallel on Linux container runners.
`holds-check` runs the same command as above and retains gate logs for seven
days. `factory-native` tests the Rust binaries and exercises the stage guard
against a disposable Git repository. Both cache locked dependency downloads
under separate keys, not binaries or past verdicts. Branch pipelines are
suppressed when the same push already triggers a merge request pipeline.
`FACTORY_REVISION` in the example identifies the upstream snapshot.

## Fabro without a model

Use a configured local Fabro server. Run from a fresh clone with a local bare
origin because preflight and run can push the starting branch. Start at the
root of a committed copy of this example:

```sh
work=$(mktemp -d)
git clone --bare --no-local . "$work/origin.git" &&
git clone "$work/origin.git" "$work/work" &&
cd "$work/work" &&
fabro validate .fabro/workflows/holds-check/workflow.toml &&
fabro run --environment local .fabro/workflows/holds-check/workflow.toml
```

For a new slice, see `skill/verified-slice/SKILL.md`. That separate workflow
uses models and the full verification toolchain. It supports `gpu_pair=normal`
and `gpu_pair=reverse` to alternate writing and review between cards.

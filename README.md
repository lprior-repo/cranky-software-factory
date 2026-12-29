# cranky-software-factory

A [Fabro](https://docs.fabro.sh) pipeline that takes one slice of work to verified
Rust, using coding agents on local GPUs. Agents write and review. Only the gates
decide whether a slice is done.

**Try it without a model:** run `sh .fabro/workflows/holds-check/check.sh`
from the repository root. The [GitLab example](reference/gitlab/README.md)
uses the same five gates and kit tests in CI and in Fabro. This is a quick
check of an existing slice, not certification.

**Status: working for new slices.** On 25 December 2026 a seat-booking slice with five
requirements went from `slice.md` to certified in 87 minutes, written and reviewed by
models on one RTX 5090 and one RTX 3090. It passed `csf certify` again in a clean
clone.

**Status: changes to an existing repository.** The `csf repo` gates are tested against
real landed changes, and that testing has found a defect for every gate it has
checked so far: `trace` accepted a hollow test, `linked` misjudged a Kani harness,
`tla` and `veil` looked for directories a repository does not use, `tla` let a
decoy area stand in for the model, `veil` judged only the first model it found and
settled for one whose path merely contained the item id, and `verus` silently used
a stale compiler from `PATH`. Those are fixed. No landed change in the
reference repository has yet passed every gate: `comments` fails on a comment that
was already merged, which is real and has to be fixed in that repository, not in
the gate.

```mermaid
flowchart LR
  A[slice.md] --> B[TLA+ and Veil model]
  B --> C{spec gates}
  C -- rejected --> B
  C --> D{spec review}
  D -- not satisfied --> B
  D --> E[freeze spec]
  E --> F[pure Rust core and proofs]
  F --> G{all gates}
  G -- rejected --> F
  G --> H{red team and judge}
  H -- rejected --> F
  H --> I{certify}
  I -- rejected --> F
  I --> J[done]
```

## AWS inventory: streamlined checks

The inventory workflow explicitly sets `CSF_REPO_PROFILE=streamlined`. It
uses a Veil specification and checks scope, shortcuts, comments, lint, affected
package tests, Veil, Flux, Kani and production linkage. Final validation also
checks the frozen spec. Titania and both independent review votes are required.
The results are **not full certification**: there is no mutation sweep, TLC
replay or Verus proof. Existing sealed model files remain locked. An explicit
request for an omitted gate is rejected, not reported as a pass.

Standalone `csf repo` defaults to `full`. Set `CSF_REPO_PROFILE=full` on a
separate checkout with the complete reviewed specification and proofs for
higher assurance. A Veil-only freeze is insufficient for that profile. New
slice workflows and standalone Titania verification are unchanged.

On a failed implementation or repair, Fabro records a bounded diff and log
summary in `.csf/resume-ID`. The next attempt works in place, rechecks the
existing files and returns to verification. The summary is never a verdict.

## Running several campaigns

For independent `verified-slice` runs, alternate `-I gpu_pair=normal` and
`-I gpu_pair=reverse` to swap the primary and review GPUs. The inventory
feeder balances the pair automatically when configured for both cards.

The inventory workflow sets `CARGO_BUILD_JOBS=4` and `RUST_TEST_THREADS=2`.
The deployment template budgets 106,496 context tokens and 16,384 output
tokens on both GPUs, leaving headroom for large tool results.

For full checks only, `CSF_MUTATION_SLOTS_DIR` can name a private, absolute
Linux directory shared by the workers on one host. Two mutation gates may run
at once; others wait up to three hours before failing. `CSF_MUTANT_JOBS=2`
separately caps workers per gate. With a ceiling (1 through 8), each ordinary,
focused or fallback pass checks Linux pressure before starting. At 10% full
I/O stalls, 40% CPU stalls, 1% full memory stalls over 60 seconds, or above
90% of a finite cgroup memory limit, it uses one worker. Moderate pressure
caps it at two. Missing readings do not raise or lower the requested budget.
The Cargo jobserver gets at most two tasks per worker, capped at available
CPUs. Use a cargo-mutants release supporting `--jobserver-tasks`. Leave the
ceiling unset outside the workflow to use ordinary automatic sizing.

`CARGO_TUNE_POOL=factory` opts into a separate leased build directory per
workspace on hosts with a matching Cargo launcher. Stock Cargo ignores this
setting. Reuse compiler intermediates, never test results. Do not point
mutation workers or separate workspaces at a common writable target.

`CSF_PARALLEL_TEST_PACKAGES` selects exact comma-separated package names for
two libtest threads in the repository test gate. The inventory workflow opts
in `inventory-assessment` only. Other packages, or all packages when unset,
run with one thread. Base and candidate use identical arguments. Empty names,
wildcards, duplicate entries and inconsistent failure totals are rejected.

On hosts with Mr Boxington (MBX), share compiled actions across checkouts
but keep each workspace's Cargo build directory private. Compare `mbx stats`
before and after a fresh checkout, then change a test to confirm it still
fails. Check the filesystem holding the mutation temporary directory, not
just the compiler cache: each concurrent worker builds its own tree. The
worker ceiling is per campaign, not a limit on active tickets or disk use.

Inventory agents use `CSF_REPO_STAGE=diagnostic`. The runner reserves freeze,
full package tests, verification and final checks for the workflow.
This prevents accidental duplicate gate runs, not direct shell commands.
Managed verify and certify stop on the first failed gate. They never accept a
partial run or reuse a prior verdict. Install the matching runner with
`cargo install --locked --path crates/csf`. Existing runs keep their settings.

Use `csf-feed --config FILE throughput` for a read-only snapshot of slots,
GPU assignments, queue age and 1/6/24-hour ticket rates. A kept ticket has a
retained branch, not necessarily a merge. Failed and withdrawn attempts are
separate. Check the scan age and retained history before comparing rates.

## What each gate proves

Run `csf list` for the current list.

| Gate | What must hold |
|---|---|
| `trace` | Every requirement in `slice.md` reaches a model and a Rust check |
| `shortcuts`, `pure` | No unapproved assumptions, admissions, trust or ignored checks. No Rust `unwrap`, `expect`, `unwrap_err` or `expect_err` calls, including in tests and proof harnesses. The core has no I/O. |
| `lint`, `test`, `mutants` | Clean code, passing tests, and tests that notice every mutation |
| `tla` | TLC finds no error and takes every action |
| `veil` | The invariants hold for unbounded state, checked by Lean's kernel |
| `conform` | Compiled Rust gives the model's answer on every transition TLC reaches |
| `verus`, `flux`, `kani` | The Rust meets its contracts for all inputs |
| `dst` | A deterministic simulator injects faults, and catches three planted bugs |
| `twin` | A real TCP server matches its twin while being killed with SIGKILL |
| `fuzz` | Coverage-guided fuzzing finds no crash |
| `locked` | The specification is the one that was approved |

A missing tool, empty output or a zero count is a failure, never a skip.

The link between the Veil model and the TLA+ model is checked by review, not by a
tool. The link between TLA+ and Rust is checked only within TLC's bounds.

## Layout

- `crates/csf`: the gate runner
- `crates/csf-kit`: write-ahead log, retries, simulator, server and twin for a slice
- `crates/csf-feed`: builds `csf-feed` for dispatch and `csf-contract` for Fabro workers
- `reference/holds`: a worked example, credit holds with eight requirements
- `template`: what `csf new` writes
- `.fabro/workflows`: the pipeline
- `skill/verified-slice`: instructions for coding agents

## Continuous local dispatch

Install both Rust binaries on the worker PATH before enabling dispatch:

```sh
cargo install --locked --path crates/csf-feed --bins
```

Both review workflows use `csf-contract tally`. Approval requires one successful
vote from each reviewer. A failed reviewer can block but never approve. The AWS
workflow also uses `csf-contract brief` to check the tracker response and seal
the matching issue and base commit.

`csf-feed run` takes one eligible task at a time through selection, claim and
launch, then watches the detached Fabro runs in parallel. It skips tasks
claimed by others, even when slots are free. `csf-feed once` finishes one
existing job or, if idle, takes one eligible task and finishes it, then exits.

The service uses `~/.local/share/csf/feeder.toml`, not the interactive
configuration. `max_parallel` accepts integers from 1 through 8 and defaults
to 1. The deployment templates set both this limit and Fabro's scheduler
limit (`max_concurrent_runs`) to 8. On restart the feeder automatically
upgrades legacy single-job state. Lowering the limit leaves existing jobs
running and pauses intake until the active count falls below the new limit.

`balance_gpus = true` in the deployment assigns new inventory jobs to the
less represented primary GPU. With eight new jobs, four write on the 5090
and four on the 3090. Review uses the opposite GPU. `status` shows the
saved assignment, not measured utilization. Existing jobs keep their sealed
workflow and count as 5090 primaries if they predate this setting. The
default is off for custom workflows. When enabled, the launch command must
include one standalone `{workflow}` and leave the `gpu_pair` input to the
feeder. Build and proof stages do not necessarily use either GPU.

Install `deploy/fabro-settings.toml` before using these workflows. Both GPU
providers go through `billion-token-router.service` on loopback port 11400,
using `/gpu/5090/v1` and `/gpu/3090/v1`. These paths pin inference to the
named card. On a retryable provider failure, the workflows try the opposite
router lane before the direct local endpoints on ports 11000 and 11001.
These paths do not require an API key or enable external model sellers.

All jobs share one catalog. If a new base requires a catalog rebuild, the
feeder defers intake until all active jobs finish before rebuilding it.

Set `tracker` to an independent Git workspace with the authoritative Beads
queue. The default is `~/.local/share/csf/live-tracker`. Do not point it at
a backup, a second copy of the queue, or the disposable base clone. The feeder
checks the `.beads` location and prefix with `bd --readonly where --json`.
These checks cannot tell a snapshot from the live database. If metadata is
missing, `run` waits without refreshing the clone or claiming work.

After installing `csf-feed` and the Fabro service, install the following
files on first setup. Check the plan against the live queue before enabling
dispatch:

```sh
install -Dm600 deploy/feeder.toml ~/.local/share/csf/feeder.toml
install -Dm644 deploy/csf-feed.service ~/.local/share/systemd/user/csf-feed.service
systemctl --user daemon-reload
csf-feed --config ~/.local/share/csf/feeder.toml plan
systemctl --user enable --now csf-feed.service
csf-feed --config ~/.local/share/csf/feeder.toml status
```

### Leaving the feeder unattended

`status` shows active jobs and the age of the last queue scan. Use `plan`
with the same `--config` for a fresh, read-only list of eligible items. Count
those items, not the `unblocks` numbers. Those count downstream dependencies,
including indirect ones that may still have other blockers. The feeder keeps
successful results on local `factory/*` branches for review. It does not close
their tickets or automatically make dependent work ready.

The shipped configuration checks active runs every 30 seconds and polls an
empty queue every 60 seconds. An active service can also be waiting for a
tracker. Check `journalctl --user -u csf-feed.service` for the reason. Before
logging out, check `loginctl show-user "$USER" -p Linger` for `Linger=yes`.

Stopping a separate status watcher leaves both Fabro and the feeder running.
To pause **new claims** instead, create `~/.local/state/csf-feed/stop`. The
active jobs continue. Remove the stop file to resume. Restart the feeder
after editing its configuration.

### Supplying reserve work

An optional `reserve_tracker` names a separate, authoritative Beads workspace
for **new** jobs, never a mirror of the main queue. For example:

```toml
reserve_tracker = "~/.local/share/csf/relation-reserve"
reserve_prefix = "reserve-"
```

Use a distinct prefix and lowercase alphanumeric short IDs beginning with
`rv`, such as `reserve-rv0001`. Reserve these short IDs across both trackers:
branch names and proof paths use the short ID. A missing or misdirected
tracker or a detected ID collision stops intake. `plan` shows both queues,
primary first. Within each queue the usual dependency and priority ordering
applies. Both share one `max_parallel` limit, disk check and stop file.
Use `{tracker}` in a custom `start` command so the workflow reads its brief
from the same workspace as the claim.

Keep both paths and prefixes stable until all active jobs have settled.
To remove the reserve, pause intake, drain active jobs, remove the reserve
settings and reload the feeder before resuming. A kept result is still a
local branch for review, not a merged change or a closed ticket.

### Small offline remaps

For the separate `reserve-` tracker, opt in with this additional feeder setting:

```toml
reserve_workflow = "~/src/cranky-software-factory/.fabro/workflows/offline-remap/workflow.toml"
```

Only reserve IDs `rv0001` through `rv0400` use this workflow. It requires an
offline remap title, production changes in catalog-tool's relations module and
a new `tests/rvNNNN.rs` target. It rejects file deletions, unrelated paths,
more than six files or more than 600 added lines. This is not formal certification.
The workflow checks the sealed brief, scope, shortcuts, comments, formatting,
Clippy, Titania and the ticket test before two independent reviews. The final
stage checks the reviewed tree, repeats policy and lint checks and runs the
whole catalog-tool package, requiring the ticket target to pass in that run.
Use `plan` to check routing without claiming a ticket. Remove `reserve_workflow`
and reload the feeder to restore default routing for future launches.

## Checking changes with Titania

New AWS inventory Fabro runs require Linux `bwrap` and a trusted
`~/.local/bin/titania-check` outside the project being reviewed. Build the
pinned Titania checkout with `moon-agent run titania:build --force` and install
`target/release/titania-check` there. Never install a candidate's binary as its
own checker.

Before `csf repo verify` and again before `csf repo certify`, `csf-contract
integrity BASE TREE` scans the base and staged trees concurrently in fresh,
network-disabled workspaces. The two checks do not replace any `csf` gates.
Only identical existing `BYPASS_CARGO_LINTS_WEAKENING` findings can carry
over, up to their original count. An increase, a changed test, a missing
receipt, or a failed scanner blocks the change. A pass means no new findings,
not a clean baseline. Compare the `before`, `after` and `new` arrays in
`.csf/logs/titania/`. Test with:

```sh
CSF_PROOF_DEFECTS=titania cargo test -p csf --test defects titania::
```

The separate `titania` workflow checks Titania itself. From a **disposable,
push-disabled local clone** of the trusted Titania revision, set `FACTORY` to
the factory's absolute path and `TITANIA_VERUS_ROOT` to the distribution in
`.titania/production-proof.lock`. Put the workspace-pinned Moon on PATH.

```sh
fabro --no-upgrade-check run --environment local \
  -I tree="$(git rev-parse 'HEAD^{tree}')" \
  -I moon_dir="$(dirname "$(command -v moon)")" \
  -I verus_root="$TITANIA_VERUS_ROOT" \
  "$FACTORY/.fabro/workflows/titania/workflow.toml"
```

The worker checks a private clone under `/var/tmp` so parent Cargo settings
and remapped directory owners cannot affect the release proof. It prints the
evidence path, removes the remote, and uses the Titania pin in `sources.tsv`
as the local comparison base. An independent policy check rejects unapproved
changes to protected files or existing tests before running candidate code.
Review its report under `.titania/out/factory-policy/` in that private clone.

After policy clearance, this runs Moon CI with `--force`, requires all 29 tasks including release,
checks fresh test results, and validates both production proof receipts against
their recorded inputs. It neither migrates the tracker nor claims a ticket.

## Repository mutation checks

For a single changed library with at least 16 `tests/*.rs` files including
`tests/<id>.rs`, the `mutants` gate lists
the complete mutation set for the diff, checks an unmodified baseline, then
runs the library and matching integration tests first. A failing test already
detects that mutation. Every other mutation, including one that did not build,
goes to the full package suite. The normal `test` gate still runs unchanged.
Other package layouts use the full suite from the start.

For inventory checkouts, the runner verifies the base gitlink, index, model
HEAD and `models.lock` before starting Cargo. It prepares the changed tree
and generated catalog outside the source checkout, fetching only the pinned
model revision from local Git storage. It does not copy the parent `.git`
directory or the submodule's remotes. These runs use `--copy-vcs=true` for
the isolated nested repository and require a passing unmodified baseline
before each test pass. Set `CSF_MUTATION_STAGE_DIR` to an existing absolute
directory outside the checkout to select a dedicated build volume. Set the
worker temporary location separately in the host launcher. Ordinary projects
without the model submodule retain the usual copy behavior.

Both passes share the original 180-minute limit. Missing, repeated or
unexpected results, timeouts, final survivors and zero catches fail the gate.
Each staged run reports a fresh directory under `.csf/mutants/`. Compare
`focus/mutants.out/caught.txt` with the remaining results in `full/mutants.out/`
when present. Do not count the first pass's misses or compile failures twice.
Exercise the fallback and a deliberately surviving mutation with:

```sh
CSF_PROOF_DEFECTS=mutants cargo test -p csf --test defects mutation::
```

## Reviewing a batch specification

Before freezing a model, compare its verdict with the brief, not just the
bucket totals. For example, if unknown evidence must prevent success, try a
valid row worth 10 followed by an unknown row worth 0. The unknown bucket
must be present with one row and the batch must not succeed. Reverse the rows
to catch a verdict that depends on the last row. Then submit a clean batch to
check that rejection does not carry over to the next call.

Check the same cases in Veil and the public caller using the shared
classifier. A proof of the per-row decision alone does not establish the batch
verdict or what the caller publishes. Record any disagreement with the exact
revision and failing input for review, even when the configured gates pass.

For a separate full-profile replay, `csf-contract batch aib16 TREE` reads
`AssessmentAib16.tla` from the specified Git tree and runs the embedded
`reference/contracts/aib16/FactoryBatch.tla` in a temporary directory, not
the writer's TLC configurations. Rebuild the worker after changing that model.

The replay checks batch verdicts and zero-value buckets, then requires six
reachable cases: unknown and unreadable in each order, rejection after success,
and clean recovery. Each attempt writes `.csf/logs/aib16/batch.*.log`.
This optional replay is not part of the streamlined workflow.

Run the factory regression with
`CSF_PROOF_DEFECTS=tla cargo test -p csf --test defects batch::`.

## Start a slice

```sh
csf new NAME
```

Then follow `skill/verified-slice/SKILL.md`. `fabro run` and `fabro preflight` push
your current branch to `origin`, so start them from a clone that cannot push.

## Get all the code

`crates/csf/sources.tsv` pins the exact commit of every tool: Fabro, Titania, Veil, Flux,
Verus, Kani, TLA+, `cargo-mutants`, `cargo-fuzz`, and the model servers Basalt and
NInfer-all.

```sh
csf sources ../csf-sources
```

It clones them all, and never overwrites a clone with local edits or commits. To
use your own changes to a tool, point its line at your fork and commit. This pulls
source code only: it does not build or install the tools.

`deploy/` holds the Fabro settings and the systemd user units.

## Try the gates

```sh
cargo install --path crates/csf
cd reference/holds
csf verify holds
```

You need TLC, Verus, Flux, Kani, `cargo-mutants`, `cargo-fuzz` and a
[Veil](https://github.com/verse-lab/veil) checkout in `~/.local/share/veil` or
`VEIL_HOME`. Logs go to `.csf/logs/`, one file per tool, and a failure also keeps a
per-process copy `TOOL.<pid>-<run>.log` so two gates running the same tool at once
keep their own evidence. A proof tool that times out with no output says so, because
the whole limit may have gone on waiting for a seat in the shared proof queue.
A wrapper banner such as target-reaper's `Scratch evidence:` line is not output,
so a queued tool is still reported as having printed nothing; the 30s heartbeat
says the same while the run is still going.

If Verus cannot compile the proof, the verdict gives the first error, its location
when available, and the error count. `Verus printed nothing` means the log is
empty or contains only wrapper banners. `Verus printed no results` means there
was other output but no verification summary or compiler diagnostic. Both fail
even if the tool exits zero. Read the per-run file named in the verdict, since a
later run can replace the shared log.

`csf repo verify ID` applies the same idea to a change in an existing repository.

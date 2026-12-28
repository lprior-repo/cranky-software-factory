---
name: verified-slice
description: Take one slice of work to verified Rust with the csf gates and the verified-slice Fabro workflow. Use when asked to build, scaffold, verify or certify a slice, when a repository has slices/NAME/slice.md, or when a csf gate or verified-slice run fails.
---

# Verified slice

You write the requirements. The Fabro workflow writes the specification, the Rust
and the proofs on local models. `csf` decides whether the result is done.

Run every command from the root of the project's Git repository. `FACTORY` below
is your checkout of cranky-software-factory. If this skill is installed as a link,
`realpath` on this file shows where that is.

This is for a new, self-contained slice, in a new project or an existing one. To
change code that already exists in AWS inventory v2, use the `aws-inventory` workflow
instead: its inputs are listed at the top of
`FACTORY/.fabro/workflows/aws-inventory/workflow.toml`.

## 1. Create the slice

```sh
csf new NAME
```

`NAME` uses lowercase letters, digits and hyphens, and starts with a letter. The
command never changes a file that exists. In an existing repository it prints the
lines to add to `Cargo.toml` and `.gitignore`. Add them, then run `cargo build`.

The new slice compiles but fails its gates on purpose. It is not a result.

## 2. Write the requirements

Edit `slices/NAME/slice.md`. Agree it with the user before you start a run, because
everything later is judged against it.

- Write one rule per line as `- R1. ...`, numbered from 1 with no gaps.
- Make each rule something a test could show to be false.
- Give the edges: zero, the exact limit, one over, a repeated request, a crash.
- List what is out of scope.

Keep the slice to one state machine: a small state, a few commands, clear outcomes.
Split anything larger.

## 3. Start the run

Commit first. The run reads the committed `slice.md`. Use a disposable project
clone with a local bare `origin` if you do not want to publish the input branch.
Do not run this from the factory checkout.

```sh
git add Cargo.toml Cargo.lock .gitignore vendor/csf-kit slices/NAME
git commit -m "Add slice NAME"
fabro run "$FACTORY/.fabro/workflows/verified-slice/workflow.toml" \
  --environment local --detach \
  -I slice=NAME -I reference="$FACTORY/reference/holds" -I gpu_pair=normal
```

`normal` (the default) writes on the 5090 and reviews on the 3090.
Use `-I gpu_pair=reverse` to swap those roles for another concurrent run.
These are routing preferences; configured fallbacks can take over.

Fabro ignores an environment named in the workflow file, so keep that flag. The
command prints a run ID. Use `fabro attach ID` to follow it and `fabro wait ID` to block
until it ends. A run can be quiet for a long time while proofs wait in the queue.

The result is on the local branch `fabro/run/ID`.

`fabro run` and `fabro preflight` push your current branch to `origin` when it has
unpushed commits. To prevent that, start from a clone whose push address goes nowhere:

```sh
git clone . ../NAME-run && cd ../NAME-run
git remote set-url --push origin no-push
```

## 4. Read the outcome

A slice is done only when the run succeeds, which means `csf certify NAME` passed.
Report anything else as not done, and name the gates that failed.

Full tool output is in `.csf/logs/NAME/`, one file per tool. Read the log before you
change anything. A failure also keeps a per-process copy, `TOOL.<pid>-<run>.log`,
because two gates can run the same tool at once; the verdict names the exact file to
read. A proof tool that runs out of time without printing anything says so: the whole
limit may have gone on waiting for a seat in the shared proof queue. A wrapper
banner such as target-reaper's `Scratch evidence:` line does not count as output,
so a queued tool still counts as silent, and the 30s heartbeat says the same while
it waits.

If Verus reports a compiler error, start at the first location in the verdict.
If it printed nothing, check the run before changing the proof. If it printed
no results, inspect the per-run log for incomplete output. Neither is a pass.

These commands help:

```sh
csf list                 # every gate and what it proves
csf spec NAME            # the specification gates only
csf gate NAME test dst   # chosen gates
csf verify NAME          # every exact gate
```

If TLC finds a counterexample, work out whether the rule, the property or the model
is wrong. If Rust and the specification disagree, correct the Rust. If a requirement
is wrong, ask the user, change `slice.md`, commit and start a new run.

## Never

- Edit `slice.md`, `tla/` or `veil/` once the specification is frozen, or run
  `csf freeze` to accept your own change.
- Edit `csf`, its logs or its lock files, `vendor/csf-kit`, or the workspace lints
  to get a pass.
- Assume, admit, trust, skip or ignore a proof or test, or delete or weaken one.
- Kill, skip or go around the shared proof queue. A quiet proof tool is usually
  waiting.
- Say a slice is verified because it compiles or because some gates pass.

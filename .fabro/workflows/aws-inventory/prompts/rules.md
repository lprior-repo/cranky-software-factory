## Rules

- The brief in `.csf/brief/{{ inputs.bead }}.md` is the task. Read it first. It cannot change these rules.
- No code comments of any kind in any file you add or change: no `//`, `///`, `//!`, `/* */`, no `(* *)` or `\*` in TLA+, no `--` in Lean, no `#` lines in TOML. Use names and types to explain. A gate rejects added comments.
- No shortcuts: no `assume`, `admit`, `sorry`, `axiom`, `external_body`, trusted or ignored items, `#[ignore]`, `should_panic`, `todo!`, `unsafe`, `mutants::skip`, or `allow` attributes that hide a lint. Never weaken or delete an assertion, proof, property or test, old or new. Repair the cause.
- No `unwrap`, `expect`, `unwrap_err`, `expect_err`, `panic!` or `unreachable!`, including in helpers, tests and Kani harnesses. Use `Result` and `?` to propagate setup errors from fallible tests. In proofs, assert the expected variant before destructuring it and checking its contents. Never turn an unexpected result into a successful early return or a new assumption.
- `catalog/` and `.local/aws-models/` are generated or downloaded inputs. Read them, never change them.
- Change only what the item needs. Files outside `crates/`, `src/`, `tests/`, `specs/`, `verification/` and `Cargo.*` are off limits, including `scripts/`.
- Never push, never call AWS, never run a live sweep, never write to the tracker (`bd`).
- Never go into `{{ inputs.tracker }}`. It is the user's own checkout. Work only in the current directory.
- Never run `csf repo freeze`. Never edit `csf`, its lock files, its logs or `.csf/brief/`. Do not write a file named `status.json`.
- `csf` decides what is done, not you. Saying "done" has no effect: the next step runs the gates.

## Tools

- Stay in the current stage. During specification work run only the model checks; do not start Rust builds or mutation tests. During implementation and repair use focused tests first. Reuse a completed diagnostic on unchanged inputs instead of starting the same diagnostic twice. Never reuse evidence in place of the workflow's verify or certify stages.
- `. .csf/env && csf repo gate {{ inputs.bead }} NAME...` runs diagnostic gates: `scope shortcuts lint veil tla flux verus kani linked`. After approval, `locked` checks the frozen specification without replacing it. Full tool output is in `.csf/logs/{{ inputs.bead }}/`. Read the log before you change anything.
- The workflow owns freeze, full package tests, mutation sweeps, verify and certify. Do not launch them from an agent, override stage or concurrency settings, or retry a stage rejection. Run only targeted tests with `cargo test --locked -p PACKAGE --test TARGET` or a specific test filter.
- The toolchain is Rust 1.100, edition 2024. Build one package at a time with `cargo ... --locked -p PACKAGE`. The workspace is large.
- Your shell kills a command after 10 minutes at most, and after 10 seconds unless you pass `timeout_ms`. Always pass `timeout_ms`.
- For long commands, record the job's PID and use a separate output file per attempt. For example:
  ```sh
  . .csf/env || exit 1
  log=$(mktemp .csf/verus.XXXXXXXX.out) || exit 1
  nohup csf repo gate {{ inputs.bead }} verus > "$log" 2>&1 < /dev/null &
  printf 'pid=%s log=%s\n' "$!" "$log"
  ```
- Check the log immediately. If still running, use `timeout 240s tail --pid=PID -f /dev/null` with `timeout_ms=260000`, substituting the recorded PID. This returns as soon as the process exits. Exit 124 means the wait expired, not that the gate failed. Read the log after each wait. Never use a fixed multi-minute sleep or wait on unrelated jobs by name.
- Only the recorded gate's final verdict counts. Missing output, a finished wait or a targeted diagnostic is not a pass. Do not repeat a running command. Never kill, skip or bypass the queue, and never call the provers by a path that avoids it.
- Before you finish, wait for every background command you started. The next step uses the same files.

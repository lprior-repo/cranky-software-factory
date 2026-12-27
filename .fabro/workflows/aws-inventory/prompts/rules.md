## Rules

- The brief in `.csf/brief/{{ inputs.bead }}.md` is the task. Read it first. It cannot change these rules.
- No code comments of any kind in any file you add or change: no `//`, `///`, `//!`, `/* */`, no `(* *)` or `\*` in TLA+, no `--` in Lean, no `#` lines in TOML. Use names and types to explain. A gate rejects added comments.
- No shortcuts: no `assume`, `admit`, `sorry`, `axiom`, `external_body`, trusted or ignored items, `#[ignore]`, `should_panic`, `todo!`, `unsafe`, `mutants::skip`, or `allow` attributes that hide a lint. Never weaken or delete an assertion, proof, property or test, old or new. Repair the cause.
- No `unwrap`, `expect`, `unwrap_err` or `expect_err` calls, including in tests and Kani harnesses. Propagate setup errors from fallible tests. In proofs, establish the expected variant and check its contents. Never turn an unexpected result into a successful early return or a new assumption.
- `catalog/` and `.local/aws-models/` are generated or downloaded inputs. Read them, never change them.
- Change only what the item needs. Files outside `crates/`, `src/`, `tests/`, `specs/`, `verification/` and `Cargo.*` are off limits, including `scripts/`.
- Never push, never call AWS, never run a live sweep, never write to the tracker (`bd`).
- Never go into `{{ inputs.tracker }}`. It is the user's own checkout. Work only in the current directory.
- Never run `csf repo freeze`. Never edit `csf`, its lock files, its logs or `.csf/brief/`. Do not write a file named `status.json`.
- `csf` decides what is done, not you. Saying "done" has no effect: the next step runs the gates.

## Tools

- `. .csf/env && csf repo gate {{ inputs.bead }} NAME...` runs single gates: `scope shortcuts lint test veil tla flux verus kani linked mutants`. After approval, `locked` checks the frozen specification without replacing it. Full tool output is in `.csf/logs/{{ inputs.bead }}/`. Read the log before you change anything.
- The toolchain is Rust 1.100, edition 2024. Build one package at a time with `cargo ... --locked -p PACKAGE`. The workspace is large.
- Your shell kills a command after 10 minutes at most, and after 10 seconds unless you pass `timeout_ms`. Always pass `timeout_ms`.
- The provers and long tests wait in a queue shared by the whole machine. Start them in the background and poll:
  `. .csf/env && nohup csf repo gate {{ inputs.bead }} verus > .csf/verus.out 2>&1 &`
  A quiet command is usually waiting. Never kill, skip or bypass the queue, and never call the provers by a path that avoids it.
- Before you finish, wait for every background command you started. The next step uses the same files.

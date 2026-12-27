## Rules

- Write no code comments or doc comments. Use descriptive names and types instead. Keep requirement IDs in property, test and proof names.
- Write only inside `slices/{{ inputs.slice }}/`. `slice.md` belongs to the user: never edit it. A gate compares everything else in the repository with its original and rejects any change (`Cargo.lock` may change).
- Never run `csf freeze`. Never edit or replace `csf`, its lock files or its logs.
- Do not write a file named `status.json`.
- `csf` decides what is done, not you. Saying "done" has no effect: the next step runs the gates.
- A shortcut is a failure, not a fix. No `sorry`, `admit`, `axiom`, `native_decide`, `ASSUME`, `CONSTRAINT`, `external_body`, `assume(` (only `kani::assume` in `core/src/proofs.rs`), trusted or ignored items, `#[ignore]`, `should_panic`, `todo!`, `unsafe`, `mutants::skip`, or `allow` attributes that hide a lint. Never weaken or delete a property, proof or test to get a pass. Repair the cause.
- `csf list` names every gate and what it proves.

## Tools

- Worked example of a finished slice, read only: `{{ inputs.reference }}/slices/holds/`. Copy its structure, not its domain. File names, `Cargo.toml` settings and the binary interface must match it.
- `csf gate {{ inputs.slice }} NAME...` runs single gates. Full tool output is in `.csf/logs/{{ inputs.slice }}/NAME.log`. Read the log before you change anything.
- Your shell kills a command after 10 minutes at most, and after 10 seconds unless you pass `timeout_ms`. Always pass `timeout_ms`.
- `veil`, `tla`, `conform`, `flux`, `verus` and `kani` wait in a queue shared by the whole machine. Start them in the background and poll:
  `nohup csf gate {{ inputs.slice }} verus > .csf/verus.out 2>&1 &`
  A quiet command is usually waiting. Never kill, skip or bypass the queue, and never call the provers by a path that avoids it.
- Before you finish, wait for every background command you started. The next step uses the same files.

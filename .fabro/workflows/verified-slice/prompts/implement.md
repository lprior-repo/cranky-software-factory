The specification of the slice `{{ inputs.slice }}` is approved and frozen. Implement it in Rust with its proofs.

Read, in this order: `slices/{{ inputs.slice }}/slice.md`, `tla/Spec.tla`, `tla/Export.tla`, then all of the worked example, including its `Cargo.toml` files.

`slice.md`, `tla/` and `veil/` are frozen. Any change to them is rejected.

Write, in `slices/{{ inputs.slice }}/`. Files that exist are placeholders that fail on purpose: replace their content, keep their package names.

1. `core/`, package `{{ inputs.slice }}-core`: the pure domain.
   - Types that make illegal states impossible to build: private fields, checked constructors, enums for commands and outcomes. No I/O, clock, randomness, globals or hash maps. `vstd` is the only dependency allowed.
   - `step(state, command) -> (state, outcome)`: total, with no panics, equal to `Apply` branch for branch.
   - `src/guards.rs`: the checked arithmetic, with Flux signatures and Verus contracts on the same functions.
   - Verus: `step` ensures it equals `step_spec`, and ensures each requirement.
   - `src/proofs.rs`: Kani harnesses over the compiled code. Every harness needs, in its own body and after its last `kani::assume`, at least one `kani::cover!` that is reached. Across the harnesses, cover both accepted and refused cases.
   - `tests/`: one example per requirement, with the exact edges on both sides. Mutation testing must find that every change to the core breaks a test.
2. `app/`, package `{{ inputs.slice }}-app`, binary `{{ inputs.slice }}`: implements `csf_kit::Machine` and calls `csf_kit::run`. It translates rows to domain types and decides nothing. Row and outcome codes must equal those in `Export.tla`.
3. `flux/`: checks the production `core/src/guards.rs` by path. In `src/lib.rs`, every `pub fn` of `guards.rs` needs one call that Flux accepts and one call in a `should_fail` function that Flux rejects, both written as `guards::name(...)`. Make the accepted call depend on the exact value, as `must_be_two` does in the worked example, so that a contract that only says a value exists is not enough.
4. `fuzz/`: the `machine` target, as in the worked example.

Prefix the name of each Rust test or Kani harness with the requirement IDs it checks, for example `r1_funds_are_conserved` or `r2_r6_reserve_moves_funds`. Keep both accepting and refusing examples in the named check.

Work in small steps: types, `step`, tests, app, then proofs. Run the quick gates often: `csf gate {{ inputs.slice }} trace shortcuts pure lint test`. Then `dst twin`, then `conform flux verus kani`, then `mutants`.

{% include "rules.md" %}

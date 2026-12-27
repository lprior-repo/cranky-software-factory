# Working in this repository

This is a factory. It takes one slice of work, described in plain requirements,
to Rust that has been checked by TLA+, Veil, Verus, Flux and Kani.

To use the factory on a project, follow `skill/verified-slice/SKILL.md`.
The rest of this file is for changing the factory itself.

## Layout

| Path | What it is |
| --- | --- |
| `crates/csf` | The gate runner. It alone decides whether a slice is done. |
| `crates/csf-kit` | The impure shell around a slice: log, server, simulator, twin. |
| `reference/holds` | A finished slice to copy from. |
| `template` | What `csf new` writes. It is embedded in the binary. |
| `.fabro/workflows/verified-slice` | The Fabro workflow for a new slice. |
| `.fabro/workflows/aws-inventory` | The Fabro workflow for a change to AWS inventory v2. |
| `crates/csf-feed` | Starts runs from tracker items. |
| `deploy` | Fabro settings and service units. |

## Rules

- Write no code comments, including doc comments, in the factory, reference or templates. Use names and types, and keep explanations in Markdown.
- Put requirement IDs in checked property names (`R1_Conservation`) and in Rust test and Kani harness names (`r1_funds_are_conserved`).
- A gate must fail when its tool is missing, silent, cut short or checked nothing.
- Never loosen a gate to make a slice pass. Repair the slice.
- When you change a gate, add a defect it must reject to
  `crates/csf/tests/defects.rs`.
- `csf` and `csf-kit` have no dependencies. Keep it that way.
- A new scaffold must compile and must fail `csf verify`.
- When you add a file to `template` or `csf-kit`, list it in `crates/csf/src/new.rs`.
  A test fails if you forget.
- The proof tools share one queue on each machine. A quiet tool is usually waiting.
  Do not kill it or go around it.
- Do not start Fabro from this checkout: `fabro run` and `fabro preflight` push the
  current branch to `origin`. Use a clone.
- This repository is public. Commit no secrets and no personal paths.

## Checks

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cd reference/holds && csf verify holds
```

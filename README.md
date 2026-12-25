# cranky-software-factory

Takes one slice of work and drives it to verified Rust, on local GPUs, through
[Fabro](https://github.com/fabro-sh/fabro).

**Status: under construction.** The deterministic kit works. The gates and the
Fabro workflow are being built.

The verifiers are TLA+, Veil (Lean 4), Verus, Flux and Kani.

| Path | What it is |
| --- | --- |
| `crates/csf-kit` | Write-ahead log, at-most-once sessions, deterministic simulator, real server and end-to-end twin. A slice supplies one pure `Machine`. |
| `crates/csf` | The gate runner (in progress). |

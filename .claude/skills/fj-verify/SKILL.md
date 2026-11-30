---
name: fj-verify
description: Run tiered Rust, WASM, and skills-sync verification checks for Fjord and return a compact pass/fail summary table.
---

# /fj-verify

Run verification sequentially and keep output token-efficient:

1. **Read Context:** Read `CURRENT_TASK.md` (if present) to note the active crate(s) and any task-specific acceptance tests.
2. **Run Required Checks:**
   - Formatting: `cargo fmt --all -- --check`
   - Lints: `cargo clippy --workspace --all-targets -- -D warnings`
   - Tests: `cargo test --workspace`
   - WASM Purity: `cargo check --target wasm32-unknown-unknown -p fjord-core`
   - WASM Tests: `cargo test --target wasm32-unknown-unknown -p fjord-core` (needs `wasm-bindgen-test-runner` matching `Cargo.lock`; see `CONTRIBUTING.md`)
   - Skills Parity: `./scripts/check-skills-sync.sh`
3. **Token-Saving Output Rule:**
   - Do **not** paste raw compiler or test walls into chat when checks pass.
   - Return a compact Markdown **Pass/Fail Summary Table** (`Check`, `Command`, `Status`).
   - If any check fails, include only the specific compiler error or failing assertion trace needed to fix it.
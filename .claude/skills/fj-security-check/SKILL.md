---
name: fj-security-check
description: Audit Fjord git diffs against zero-leakage encryption, WASM purity, PII redaction, MCP scope enforcement, and safe process spawning rules.
---

# /fj-security-check

Run this audit whenever a diff touches `fjord-core` (crypto/privacy), `fjord-git`, `fjord-mcp`, `fjord-backup`, `fjord-cli` auth/keys, or external CLI invocations:

1. **Inspect Scoped Diff:** Run `git diff develop...HEAD` (or `git diff` if working directly on `develop`) focusing only on modified security-relevant files.
2. **Audit Against Fjord Hard Rules:**
   - **Zero Plaintext Leaves Trusted Devices:** Confirm Git objects, remotes, backups, logs, and `/tmp` never receive plaintext when vault encryption is on (only memory and the owner's working tree may hold it). Confirm keys and decrypted buffers use `zeroize::Zeroizing<T>`.
   - **Server-Enforced Scopes (`fjord-mcp`):** Verify presets and scopes are resolved strictly from authenticated transport, OAuth grant, or token config—never from tool arguments, prompts, or unauthenticated headers—and that access defaults to deny.
   - **Pre-Serialization Redaction:** Verify notes above a client's `max_sensitivity` are invisible (`not_found`, no effect on search counts), and redacting presets pass through `fjord-core` privacy redaction *before* JSON serialization.
   - **No Secret/PII Logging:** Verify `tracing` statements (`info!`, `debug!`, `warn!`, `error!`) never emit decrypted note bodies, user prompts/queries with PII, Bearer tokens, or private keys.
   - **Safe Process Spawning (`fjord-backup` / `fjord-git`):** Confirm external commands (e.g., `rclone`, `git`) pass arguments via structured `Command::args` arrays—never shell string interpolation (`sh -c`).
3. **Output:** Return a concise **Security Audit Table** (`Area`, `Status`, `Findings`). Any violation **blocks** PR creation until resolved.
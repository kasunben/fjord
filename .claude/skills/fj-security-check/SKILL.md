---
name: fj-security-check
description: Audit Fjord git diffs against zero-leakage encryption, WASM purity, PII redaction, MCP trust-tier enforcement, and safe process spawning rules.
---

# /fj-security-check

Run this audit whenever a diff touches `fjord-core` (crypto/privacy), `fjord-git`, `fjord-mcp`, `fjord-backup`, `fjord-cli` auth/keys, or external CLI invocations:

1. **Inspect Scoped Diff:** Run `git diff develop...HEAD` (or `git diff` if working directly on `develop`) focusing only on modified security-relevant files.
2. **Audit Against Fjord Hard Rules:**
   - **Zero Plaintext on Encrypted Remotes:** Confirm encrypted paths are never written unencrypted to `/tmp`, Git trees, or logs. Confirm keys and decrypted buffers use `zeroize::Zeroizing<T>`.
   - **Server-Enforced Trust Boundaries (`fjord-mcp`):** Verify `TrustTier` (`High` vs. `Low`) is resolved strictly from authenticated transport/Bearer token config—never from tool arguments, prompts, or unauthenticated headers.
   - **Pre-Serialization Redaction:** Verify `TrustTier::Low` responses pass through `fjord-core::privacy` redaction *before* JSON serialization, and `sensitivity: high` notes are blocked.
   - **No Secret/PII Logging:** Verify `tracing` statements (`info!`, `debug!`, `warn!`, `error!`) never emit decrypted note bodies, user prompts/queries with PII, Bearer tokens, or private keys.
   - **Safe Process Spawning (`fjord-backup` / `fjord-git`):** Confirm external commands (e.g., `proton-drive`, `git`) pass arguments via structured `Command::args` arrays—never shell string interpolation (`sh -c`).
3. **Output:** Return a concise **Security Audit Table** (`Area`, `Status`, `Findings`). Any violation **blocks** PR creation until resolved.
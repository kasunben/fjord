# System Overview

Who talks to Fjord, and where vault data ends up. Your own devices hold keys; capture apps hold only public keys and can add but never read; AI agents and third-party apps hold tokens and see only what Fjord's access rules allow. See [`SPEC.md`](../../SPEC.md) §3, §4 and §12.

```mermaid
flowchart TB
    subgraph clients["Clients"]
        direction LR
        dev["<b>Your devices</b><br/>CLI, apps · hold keys"]
        cap["<b>Capture apps</b><br/>Public keys only"]
        ai["<b>AI agents and apps</b><br/>Tokens, no keys"]
    end

    fjord["<b>Fjord</b><br/>Core · MCP server · curator · access control"]
    vault[("<b>Vault (Git repository)</b><br/>raw · wiki · out · keys")]
    host["<b>Git host</b><br/>Ciphertext only"]
    backups["<b>Backups</b><br/>Encrypted git bundle"]

    dev --> fjord
    cap --> fjord
    ai --> fjord
    fjord --> vault
    vault --> host
    vault --> backups

    classDef client fill:#EEEDFE,stroke:#534AB7,color:#26215C
    classDef core fill:#E1F5EE,stroke:#0F6E56,color:#04342C
    classDef store fill:#F1EFE8,stroke:#5F5E5A,color:#2C2C2A
    class dev,cap,ai client
    class fjord core
    class vault,host,backups store
```

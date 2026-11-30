# Whiteboard Overview

The whole project on one page: who talks to Fjord, what lives in the vault, where encrypted data goes, and how the code is layered. This is a Mermaid copy of the [Fjord Project Overview whiteboard](https://claude.ai/artifact/1e862Sqqo6NUGAqXuryABF) (private until shared from its Share menu). When one changes, update the other.

```mermaid
flowchart TB
    subgraph clients["Clients"]
        direction LR
        dev["<b>Your devices</b><br/>CLI, apps · hold keys"]
        cap["<b>Capture apps</b><br/>Public keys only<br/>Can add, never read"]
        ai["<b>AI agents and apps</b><br/>Tokens, no keys<br/>See only what's allowed"]
        dev ~~~ cap ~~~ ai
    end

    fjord["<b>Fjord</b><br/>Core · MCP server<br/>Curator · access control"]

    subgraph vault["Vault (Git repository)"]
        direction TB
        subgraph flow[" "]
            direction LR
            rawz["<b>raw</b><br/>Any file type<br/>Write-once"]
            curator["<b>Curator</b><br/>AI, local<br/>or cloud"]
            wikiz["<b>wiki</b><br/>Markdown pages"]
            outz["<b>out</b><br/>Any format"]
            rawz --> curator --> wikiz --> outz
        end
        subgraph support[" "]
            direction LR
            index["<b>Index and search</b><br/>You and your agents ask<br/>questions across all zones"]
            keys["<b>keys/</b><br/>Wrapped keys<br/>Signed device list"]
            index ~~~ keys
        end
        flow ~~~ support
    end

    subgraph remote["Off your devices"]
        direction LR
        host["<b>Git host</b><br/>Sees ciphertext only"]
        backups["<b>Backups</b><br/>Encrypted git bundle"]
        host ~~~ backups
    end

    subgraph code["Code: Rust crates"]
        direction LR
        entry["<b>Entry</b><br/>fjord-cli · fjord-wasm"]
        services["<b>Services</b><br/>mcp · curator · git<br/>index · backup"]
        corecrate["<b>Core</b><br/>fjord-core: pure Rust,<br/>also runs in WebAssembly"]
        entry --> services --> corecrate
    end

    clients --> fjord
    fjord <--> vault
    vault --> remote
    remote ~~~ code

    classDef plain fill:#FFFFFF,stroke:#5F5E5A,color:#2C2C2A
    classDef core fill:#E6F1FB,stroke:#185FA5,color:#042C53
    classDef zone fill:#EEEDFE,stroke:#534AB7,color:#26215C
    class dev,cap,ai,curator,index,keys,host,backups,entry,services,corecrate plain
    class fjord core
    class rawz,wikiz,outz zone
    style flow fill:none,stroke:none
    style support fill:none,stroke:none
```

**Progress:** tasks 0.1 (workspace) and 0.2 (`fjord.json`) are done. The MVP is milestones M0 and M1 (see [`ROADMAP.md`](../ROADMAP.md)).

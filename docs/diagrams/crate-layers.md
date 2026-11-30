# Crate Layers

How the Cargo workspace is organised. Each layer builds only on the layers below it; `fjord-wasm` uses only `fjord-core`. `fjord-core` is shared by the CLI, the server and the apps, so it must stay pure Rust that also compiles to WebAssembly (no files, network, threads or processes). See [`SPEC.md`](../../SPEC.md) §2 and §5.

```mermaid
flowchart TB
    subgraph entry["Entry points"]
        direction LR
        cli["<b>fjord-cli</b><br/>The fjord command"]
        wasm["<b>fjord-wasm</b><br/>Web and mobile apps"]
        cli ~~~ wasm
    end

    subgraph services["Services"]
        direction LR
        mcp["<b>fjord-mcp</b><br/>MCP server"]
        curator["<b>fjord-curator</b><br/>AI digest"]
        git["<b>fjord-git</b><br/>Git and sync"]
        index["<b>fjord-index</b><br/>Search"]
        backup["<b>fjord-backup</b><br/>Backups"]
        mcp ~~~ curator ~~~ git ~~~ index ~~~ backup
    end

    core["<b>fjord-core</b><br/>Pure Rust, also runs in WebAssembly"]

    entry --> services --> core

    classDef entryStyle fill:#F1EFE8,stroke:#5F5E5A,color:#2C2C2A
    classDef serviceStyle fill:#E1F5EE,stroke:#0F6E56,color:#04342C
    classDef coreStyle fill:#FAECE7,stroke:#993C1D,color:#4A1B0C
    class cli,wasm entryStyle
    class mcp,curator,git,index,backup serviceStyle
    class core coreStyle
```

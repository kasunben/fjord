# Note Flow

How material moves through a vault. Anything captured lands in `raw` (write-once); the AI curator turns raw sources into Markdown `wiki` pages; deliverables built from the wiki go to `out`. The index lets you and your agents search all three zones. Every step is a Git commit. The `raw` and `out` folders can be renamed at `fjord init` (e.g. `stdin` and `stdout`). See [`SPEC.md`](../../SPEC.md) §6, §9 and §11.

```mermaid
flowchart TB
    subgraph vault["Vault"]
        direction LR
        capture["<b>Capture</b><br/>Any file type"]
        rawz["<b>raw</b><br/>Write-once"]
        curator["<b>Curator</b><br/>Local or cloud AI"]
        wikiz["<b>wiki</b><br/>Markdown"]
        outz["<b>out</b><br/>Any format"]
        capture --> rawz --> curator --> wikiz --> outz
    end

    index["<b>Index and search</b><br/>You and your agents ask questions here"]
    vault -. searched through .-> index

    classDef zone fill:#EEEDFE,stroke:#534AB7,color:#26215C
    classDef engine fill:#E1F5EE,stroke:#0F6E56,color:#04342C
    classDef plain fill:#F1EFE8,stroke:#5F5E5A,color:#2C2C2A
    class rawz,wikiz,outz zone
    class curator,index engine
    class capture plain
```

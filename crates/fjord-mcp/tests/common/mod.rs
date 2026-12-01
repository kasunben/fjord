//! A fixture vault and an MCP client talking to the server in memory.
#![allow(dead_code)]

use std::{fs, path::Path, time::Duration};

use fjord_core::{
    access::Preset,
    vault::{InitOptions, plan_init},
};
use fjord_git::Git;
use fjord_mcp::{FjordServer, tools::Context};
use rmcp::{
    RoleClient, ServiceExt,
    model::{CallToolRequestParams, Tool},
    service::RunningService,
};
use serde_json::{Value, json};

pub const PAGE_ID: &str = "01JDX6A1B2C3D4E5F6G7H8J9K0";
pub const RAW_ID: &str = "01JDX5Z0000000000000000000";

/// A committed vault whose raw folder is `stdin`, holding notes about
/// fjords in every zone and one secret page.
pub struct Vault {
    _tmp: tempfile::TempDir,
    pub git: Git,
}

impl Vault {
    pub fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_path_buf();
        let plan = plan_init(InitOptions {
            vault_id: "01JDX5W6Q8T2Z3N4M5P6R7S8T9".into(),
            device_id: "k7f3ab".into(),
            device_name: "Test".into(),
            raw_dir: "stdin".into(),
            out_dir: "out".into(),
        })
        .unwrap();
        for dir in &plan.dirs {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        for file in &plan.files {
            fs::write(root.join(&file.path), &file.contents).unwrap();
        }
        // Keep the developer's own Git settings (signing, hooks) out.
        let git = Git::at(&root)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1");
        git.init("main").unwrap();
        let vault = Self { _tmp: tmp, git };

        let sidecar = json!({
            "id": RAW_ID, "client": "cli", "device_id": "k7f3ab",
            "captured_at": "2026-11-30T19:00:00Z",
            "original_name": "Glacier Article.txt", "tags": ["clips"]
        })
        .to_string();
        let page = format!(
            "---\nid: {PAGE_ID}\ntitle: Fjords of Norway\ntype: concept\ntags: [geography]\nupdated: 2026-12-01T08:00:00Z\n---\n# Fjords\nA fjord is a long inlet carved by glaciers.\n"
        );
        let files = [
            ("wiki/concepts/fjords.md", page.as_str()),
            ("wiki/journal/trip.md", "# Bergen trip\nWe saw one fjord.\n"),
            (
                "wiki/bank.md",
                "---\nsensitivity: secret\n---\n# Bank\nfjord account 1234\n",
            ),
            ("stdin/cli/clip.txt", "Glaciers carved every fjord here."),
            ("stdin/cli/clip.txt.meta.json", sidecar.as_str()),
            ("out/itinerary.json", "{\"title\":\"Fjord cruise\"}"),
            ("out/brochure.pdf", "%PDF fjord"),
        ];
        for (path, text) in files {
            vault.write(path, text);
        }
        let mut paths: Vec<&str> = plan.committed_paths().collect();
        paths.extend(files.iter().map(|(path, _)| *path));
        vault
            .git
            .commit_paths(&paths, "seed", fjord_git::DEFAULT_WAIT)
            .unwrap();
        vault
    }

    pub fn root(&self) -> &Path {
        self.git.dir()
    }

    pub fn write(&self, path: &str, text: &str) {
        let full = self.root().join(path);
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        fs::write(full, text).unwrap();
    }

    pub fn text(&self, path: &str) -> String {
        fs::read_to_string(self.root().join(path)).unwrap()
    }

    /// Commits on the branch, newest first.
    pub fn subjects(&self) -> Vec<String> {
        self.git
            .log(50)
            .unwrap()
            .into_iter()
            .map(|entry| entry.subject)
            .collect()
    }

    pub fn uncommitted(&self) -> Vec<String> {
        self.git
            .status_entries()
            .unwrap()
            .into_iter()
            .map(|entry| entry.path)
            .collect()
    }

    pub fn context(&self, preset: Preset) -> Context {
        Context::new(self.root().to_path_buf(), preset)
            .with_git(self.git.clone())
            .with_lock_wait(Duration::from_millis(300))
    }

    /// A connected client acting as `preset`.
    pub async fn client(&self, preset: Preset) -> Client {
        self.client_in(self.context(preset)).await
    }

    /// A connected client of a server running its tools in `context`.
    pub async fn client_in(&self, context: Context) -> Client {
        let (client_io, server_io) = tokio::io::duplex(64 * 1024);
        let server = FjordServer::with_context(context);
        tokio::spawn(async move {
            if let Ok(running) = server.serve(server_io).await {
                let _ = running.waiting().await;
            }
        });
        Client(().serve(client_io).await.unwrap())
    }
}

/// An MCP client.
pub struct Client(RunningService<RoleClient, ()>);

impl Client {
    pub async fn tools(&self) -> Vec<Tool> {
        self.0.list_all_tools().await.unwrap()
    }

    /// Call a tool: its structured result, or its error code and message.
    pub async fn call(&self, name: &'static str, args: Value) -> Result<Value, (String, String)> {
        let Value::Object(args) = args else {
            panic!("arguments must be an object");
        };
        let result = self
            .0
            .call_tool(CallToolRequestParams::new(name).with_arguments(args))
            .await
            .unwrap();
        let value = result.structured_content.expect("structured content");
        if result.is_error == Some(true) {
            let error = &value["error"];
            Err((
                error["code"].as_str().unwrap().to_string(),
                error["message"].as_str().unwrap().to_string(),
            ))
        } else {
            Ok(value)
        }
    }

    pub async fn ok(&self, name: &'static str, args: Value) -> Value {
        self.call(name, args)
            .await
            .unwrap_or_else(|e| panic!("{name} failed: {e:?}"))
    }

    /// The error code of a call that must fail.
    pub async fn code(&self, name: &'static str, args: Value) -> String {
        match self.call(name, args.clone()).await {
            Ok(value) => panic!("{name} {args} should fail, got {value}"),
            Err((code, _)) => code,
        }
    }
}

/// The `path` of every item on a page.
pub fn paths(page: &Value) -> Vec<&str> {
    page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["path"].as_str().unwrap())
        .collect()
}

//! The agent kinds of the node: `[agents.kinds.<name>]` in `machine.toml` (see `docs/agents.md` of taco-editor).
//!
//! This is the one place that writes that file. The action is on the fixed list of system entries (`EntryKind::Agent`):
//! a package declares an agent kind, the installer writes the entry. It edits the file with `toml_edit`, so
//! comments, the order of keys and every table that is not the agent's own stay as the user wrote them. An entry
//! that the user wrote by hand (its program is not inside the install folder) is never replaced and never removed.
//!
//! Two files get the entry, because the editor reads `<config>/machine.toml` for the node it hosts itself and the
//! node program reads `<config>/node/machine.toml`.
//!
//! The program of a kind is the `node` of the `node-runtime` package, and its first argument is the agent's script
//! (`Entry::exe`, relative to the agent package), then `Entry::args`.
//!
//! Kilo (`name = "kilo"`) also needs the address of an OpenAI-compatible server and a model, which the user gives
//! when installing ([`KiloChoice`]). They go into `<config>/agents/kilo/kilo.json`. An API key is stored only when
//! the user gives one; it goes into the `env` table of the entry as `TACO_KILO_API_KEY` and nowhere else.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::json;
use toml_edit::{Array, DocumentMut, Item, Table, value};

use crate::error::{Error, IoContext, Result};
use crate::feed::Entry;
use crate::paths::Layout;
use crate::state::Applied;

/// The package that holds `node`.
pub const NODE_PACKAGE: &str = "node-runtime";
/// The name of the Kilo agent kind and of the package suffix.
pub const KILO_KIND: &str = "kilo";
/// The package of the Kilo agent.
pub const KILO_PACKAGE: &str = "agent-kilo";
/// The environment variable of the entry that carries the key of the model server.
pub const KILO_KEY_VAR: &str = "TACO_KILO_API_KEY";

/// What the user chose for Kilo. Not secret, so it is kept in `state.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KiloChoice {
    /// The base address of the OpenAI-compatible server, for example `http://192.0.2.10:8000/v1`.
    pub base_url: String,
    /// The model id the server knows.
    pub model: String,
}

impl KiloChoice {
    /// Checks and trims the input of the command line or the window.
    pub fn new(base_url: &str, model: &str) -> Result<KiloChoice> {
        let base_url = base_url.trim().to_string();
        let model = model.trim().to_string();
        let scheme_ok = base_url.starts_with("http://") || base_url.starts_with("https://");
        if !scheme_ok || base_url.len() < 9 || base_url.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(Error::Other(format!(
                "the address of the model server must be a URL such as http://192.0.2.10:8000/v1, not {base_url:?}"
            )));
        }
        if model.is_empty() || model.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(Error::Other("the model id must not be empty or hold spaces".into()));
        }
        Ok(KiloChoice { base_url, model })
    }
}

/// The choice for Kilo as the front ends hand it over: the server and model, and a key if the user gave one. The
/// key is secret, so `Debug` leaves it out.
#[derive(Clone)]
pub struct KiloSetup {
    pub choice: KiloChoice,
    pub key: Option<String>,
}

impl std::fmt::Debug for KiloSetup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KiloSetup")
            .field("choice", &self.choice)
            .field("key", &self.key.as_ref().map(|_| "[REDACTED_SECRET]"))
            .finish()
    }
}

/// The name of the Taco agent kind.
pub const TACO_KIND: &str = "taco";
/// The package of Taco's own agent, `taco-agent`. It is one program: no Node.js, no configuration file.
pub const TACO_PACKAGE: &str = "taco-agent";
/// The environment variable of the entry that carries the key for `provider = openai`.
pub const TACO_KEY_VAR: &str = "TACO_AGENT_KEY";
/// The one that carries the key for `provider = anthropic`.
pub const ANTHROPIC_KEY_VAR: &str = "ANTHROPIC_API_KEY";

/// What the user chose for Taco's agent. Not secret, so it is kept in `state.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TacoChoice {
    /// `openai` (any OpenAI-compatible server with tool calling) or `anthropic`.
    pub provider: String,
    /// The base address of the server. Empty for `anthropic`, which then uses the agent's own default.
    pub endpoint: String,
    /// The model id. Empty for `anthropic`, which then uses the agent's own default.
    pub model: String,
    /// The size of the model's window in tokens; `None` leaves the agent's default (32768).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_tokens: Option<u32>,
}

impl TacoChoice {
    /// Checks and trims the input of the command line or the window. An empty `provider` means `openai`.
    pub fn new(provider: &str, endpoint: &str, model: &str, context_tokens: Option<u32>) -> Result<TacoChoice> {
        let provider = match provider.trim().to_ascii_lowercase().as_str() {
            "" | "openai" => "openai",
            "anthropic" => "anthropic",
            other => {
                return Err(Error::Other(format!("the provider must be openai or anthropic, not {other:?}")));
            }
        };
        let endpoint = endpoint.trim().to_string();
        let model = model.trim().to_string();
        if provider == "openai" || !endpoint.is_empty() {
            let scheme_ok = endpoint.starts_with("http://") || endpoint.starts_with("https://");
            if !scheme_ok || endpoint.len() < 9 || endpoint.chars().any(|c| c.is_whitespace() || c.is_control()) {
                return Err(Error::Other(format!(
                    "the address of the model server must be a URL such as http://192.0.2.10:8000/v1, not {endpoint:?}"
                )));
            }
        }
        let model_bad = model.chars().any(|c| c.is_whitespace() || c.is_control());
        if (provider == "openai" && model.is_empty()) || model_bad {
            return Err(Error::Other("the model id must not be empty or hold spaces".into()));
        }
        if context_tokens == Some(0) {
            return Err(Error::Other("the context size must be a positive number of tokens".into()));
        }
        Ok(TacoChoice { provider: provider.into(), endpoint, model, context_tokens })
    }

    /// The environment variable that holds the key for this provider.
    pub fn key_var(&self) -> &'static str {
        if self.provider == "anthropic" { ANTHROPIC_KEY_VAR } else { TACO_KEY_VAR }
    }

    /// The `args` of the entry.
    fn args(&self) -> Vec<String> {
        let mut a = Vec::new();
        if self.provider == "anthropic" {
            a.extend(["--provider".to_string(), "anthropic".to_string()]);
        }
        if !self.endpoint.is_empty() {
            a.extend(["--endpoint".to_string(), self.endpoint.clone()]);
        }
        if !self.model.is_empty() {
            a.extend(["--model".to_string(), self.model.clone()]);
        }
        if let Some(n) = self.context_tokens {
            a.extend(["--context-tokens".to_string(), n.to_string()]);
        }
        a
    }
}

/// The choice for Taco's agent as the front ends hand it over, with a key if the user gave one. `Debug` leaves the
/// key out.
#[derive(Clone)]
pub struct TacoSetup {
    pub choice: TacoChoice,
    pub key: Option<String>,
}

impl std::fmt::Debug for TacoSetup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TacoSetup")
            .field("choice", &self.choice)
            .field("key", &self.key.as_ref().map(|_| "[REDACTED_SECRET]"))
            .finish()
    }
}

/// What the entries of agents need from the installer: where the packages are, and what was chosen for Kilo and
/// for Taco's agent.
#[derive(Debug, Clone, Default)]
pub struct AgentContext {
    /// The folder of the current version of each installed package (including the ones this run switches to).
    pub packages: BTreeMap<String, PathBuf>,
    pub kilo: Option<KiloChoice>,
    /// A key given in this run. Without one, the key of the existing entry is kept.
    pub kilo_key: Option<String>,
    pub taco: Option<TacoChoice>,
    pub taco_key: Option<String>,
}

fn node_program(ctx: &AgentContext) -> Result<PathBuf> {
    let dir = ctx
        .packages
        .get(NODE_PACKAGE)
        .ok_or_else(|| Error::Other(format!("an agent needs the {NODE_PACKAGE} package, which is not installed")))?;
    let exe = dir.join(if cfg!(windows) { "node.exe" } else { "node" });
    if !exe.is_file() {
        return Err(Error::Other(format!("{} is missing; repair {NODE_PACKAGE}", exe.display())));
    }
    Ok(exe)
}

/// The machine settings files that carry the entries.
pub fn machine_files(layout: &Layout) -> [PathBuf; 2] {
    [layout.config_dir.join("node").join("machine.toml"), layout.config_dir.join("machine.toml")]
}

/// Where the installer keeps the configuration of one agent.
pub fn agent_dir(layout: &Layout, name: &str) -> PathBuf {
    layout.config_dir.join("agents").join(name)
}

fn text(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// Makes the `[agents.kinds.<name>]` entry in both files, and for Kilo its configuration file.
/// `script` is the agent's script inside its package folder.
pub fn apply(
    layout: &Layout,
    ctx: &AgentContext,
    e: &Entry,
    script: &Path,
    warn: &dyn Fn(&str),
) -> Result<Vec<Applied>> {
    if e.name == TACO_KIND {
        return apply_taco(layout, ctx, e, script, warn);
    }
    let node = node_program(ctx)?;
    let mut args = vec![text(script)];
    args.extend(e.args.iter().map(|a| a.replace("{config}", &text(&layout.config_dir))));
    let mut env: BTreeMap<String, String> = BTreeMap::new();
    let mut out = Vec::new();
    let mut key = ctx.kilo_key.clone();
    if e.name == KILO_KIND {
        let choice = ctx.kilo.as_ref().ok_or(Error::KiloNeeded)?;
        if key.is_none() {
            key = existing_key(layout, &e.name);
        }
        let dir = agent_dir(layout, &e.name);
        for sub in ["home", "xdg/config", "xdg/data", "xdg/cache", "xdg/state"] {
            let p = dir.join(sub);
            fs::create_dir_all(&p).ctx(|| format!("create {}", p.display()))?;
        }
        let config = dir.join("kilo.json");
        write_atomic(&config, &kilo_json(choice, key.is_some()))?;
        out.push(Applied { kind: "file".into(), location: text(&config), unit: None });
        let var = |k: &str, v: String| (k.to_string(), v);
        env.extend([
            var("HOME", text(&dir.join("home"))),
            var("XDG_CONFIG_HOME", text(&dir.join("xdg").join("config"))),
            var("XDG_DATA_HOME", text(&dir.join("xdg").join("data"))),
            var("XDG_CACHE_HOME", text(&dir.join("xdg").join("cache"))),
            var("XDG_STATE_HOME", text(&dir.join("xdg").join("state"))),
            var("KILO_CONFIG", text(&config)),
        ]);
        // Switches off what would send anything anywhere but to the model server, and keeps the user's own Kilo
        // configuration (other providers, keys) out of the agent that Taco starts.
        for k in [
            "KILO_DISABLE_PROJECT_CONFIG",
            "KILO_DISABLE_CLAUDE_CODE",
            "KILO_DISABLE_EXTERNAL_SKILLS",
            "KILO_DISABLE_SESSION_INGEST",
            "KILO_DISABLE_MODELS_FETCH",
            "KILO_DISABLE_AUTOUPDATE",
            "KILO_DISABLE_SHARE",
            "KILO_DISABLE_PRESENCE",
            "KILO_DISABLE_CODEBASE_INDEXING",
        ] {
            env.insert(k.to_string(), "1".to_string());
        }
        env.insert("KILO_TELEMETRY_LEVEL".to_string(), "off".to_string());
        if let Some(k) = &key {
            env.insert(KILO_KEY_VAR.to_string(), k.clone());
        }
    }
    write_kind_files(layout, &e.name, &text(&node), &args, &env, &mut out, warn)?;
    Ok(out)
}

/// Writes the entry into both machine files, and records it in `out`.
fn write_kind_files(
    layout: &Layout,
    name: &str,
    program: &str,
    args: &[String],
    env: &BTreeMap<String, String>,
    out: &mut Vec<Applied>,
    warn: &dyn Fn(&str),
) -> Result<()> {
    for file in machine_files(layout) {
        match set_kind(layout, &file, name, program, args, env) {
            Ok(true) => out.push(Applied {
                kind: "toml".into(),
                location: format!("{}|agents.kinds.{}", file.display(), name),
                unit: None,
            }),
            Ok(false) => warn(&format!(
                "{} has an [agents.kinds.{}] entry that is not the installer's; it stays as it is",
                file.display(),
                name
            )),
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

/// `taco-agent`: the program is the package's binary, started with the options of the choice. A key given now, or
/// the one of the entry that is there already, goes into `env` and nowhere else.
fn apply_taco(
    layout: &Layout,
    ctx: &AgentContext,
    e: &Entry,
    program: &Path,
    warn: &dyn Fn(&str),
) -> Result<Vec<Applied>> {
    let choice = ctx.taco.as_ref().ok_or(Error::TacoNeeded)?;
    let var = choice.key_var();
    let key = ctx.taco_key.clone().or_else(|| existing_key_in(layout, &e.name, &[var]));
    let mut args = choice.args();
    args.extend(e.args.iter().map(|a| a.replace("{config}", &text(&layout.config_dir))));
    let mut env = BTreeMap::new();
    if let Some(k) = key {
        env.insert(var.to_string(), k);
    }
    let mut out = Vec::new();
    write_kind_files(layout, &e.name, &text(program), &args, &env, &mut out, warn)?;
    Ok(out)
}

/// Removes what `apply` made for the `toml` records. Only entries that still point into the install folder go.
pub fn remove(layout: &Layout, a: &Applied) -> Result<()> {
    let Some((file, table)) = a.location.rsplit_once('|') else { return Ok(()) };
    let Some(name) = table.strip_prefix("agents.kinds.") else { return Ok(()) };
    remove_kind(layout, Path::new(file), name)?;
    if name == KILO_KIND {
        // The configuration is the installer's; the sessions and caches under the same folder are the user's.
        let _ = fs::remove_file(agent_dir(layout, name).join("kilo.json"));
    }
    Ok(())
}

fn kilo_json(choice: &KiloChoice, with_key: bool) -> String {
    let api_key = if with_key { format!("{{env:{KILO_KEY_VAR}}}") } else { "none".to_string() };
    let doc = json!({
        "enabled_providers": ["local"],
        "model": format!("local/{}", choice.model),
        "small_model": format!("local/{}", choice.model),
        "autoupdate": false,
        "share": "disabled",
        "provider": {
            "local": {
                "npm": "@ai-sdk/openai-compatible",
                "name": "Local model",
                "options": { "baseURL": choice.base_url, "apiKey": api_key },
                "models": { choice.model.clone(): { "name": choice.model, "tool_call": true } }
            }
        },
        "permission": { "edit": "ask", "bash": "ask" }
    });
    let mut s = serde_json::to_string_pretty(&doc).expect("json serializes");
    s.push('\n');
    s
}

fn write_atomic(path: &Path, content: &str) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).ctx(|| format!("create {}", dir.display()))?;
    }
    let tmp = path.with_extension("tmp-taco");
    fs::write(&tmp, content).ctx(|| format!("write {}", tmp.display()))?;
    fs::rename(&tmp, path).ctx(|| format!("replace {}", path.display()))
}

fn read_document(path: &Path) -> Result<DocumentMut> {
    let content = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(Error::io(format!("read {}", path.display()), e)),
    };
    content.parse::<DocumentMut>().map_err(|e| {
        Error::Other(format!(
            "{} is not valid TOML ({}); the installer leaves it as it is",
            path.display(),
            e.message()
        ))
    })
}

/// Backslashes and case do not matter when comparing a path of the entry with the install folder.
fn norm(s: &str) -> String {
    s.replace('\\', "/").to_ascii_lowercase()
}

/// Whether the entry points into the install folder, which is how the installer knows it made the entry.
fn is_ours(layout: &Layout, kind: &Item) -> bool {
    let packages = norm(&text(&layout.packages_dir()));
    let program = kind.get("program").and_then(Item::as_str).map(norm).unwrap_or_default();
    program.starts_with(&packages)
}

fn existing_key(layout: &Layout, name: &str) -> Option<String> {
    existing_key_in(layout, name, &[KILO_KEY_VAR])
}

/// The key in the `env` of the installer's entry, under the first of `vars` that is there.
fn existing_key_in(layout: &Layout, name: &str, vars: &[&str]) -> Option<String> {
    for file in machine_files(layout) {
        let Ok(doc) = read_document(&file) else { continue };
        let Some(kind) = doc.get("agents").and_then(|a| a.get("kinds")).and_then(|k| k.get(name)) else { continue };
        if !is_ours(layout, kind) {
            continue;
        }
        for var in vars {
            if let Some(k) = kind.get("env").and_then(|e| e.get(var)).and_then(Item::as_str) {
                return Some(k.to_string());
            }
        }
    }
    None
}

/// Writes the entry. Returns false, and leaves the file alone, when an entry of that name exists that the
/// installer did not make.
fn set_kind(
    layout: &Layout,
    file: &Path,
    name: &str,
    program: &str,
    args: &[String],
    env: &BTreeMap<String, String>,
) -> Result<bool> {
    let mut doc = read_document(file)?;
    if !doc.contains_key("agents") {
        let mut t = Table::new();
        t.set_implicit(true);
        doc.insert("agents", Item::Table(t));
    }
    let agents = doc["agents"].as_table_mut().ok_or_else(|| {
        Error::Other(format!("{}: [agents] is not a table; the installer leaves the file as it is", file.display()))
    })?;
    if !agents.contains_key("kinds") {
        let mut t = Table::new();
        t.set_implicit(true);
        agents.insert("kinds", Item::Table(t));
    }
    let kinds = agents["kinds"].as_table_mut().ok_or_else(|| {
        Error::Other(format!(
            "{}: [agents.kinds] is not a table; the installer leaves the file as it is",
            file.display()
        ))
    })?;
    if let Some(existing) = kinds.get(name)
        && !is_ours(layout, existing)
    {
        return Ok(false);
    }
    let mut table = Table::new();
    table["program"] = value(program);
    let mut array = Array::new();
    for a in args {
        array.push(a.as_str());
    }
    table["args"] = value(array);
    if !env.is_empty() {
        let mut t = Table::new();
        for (k, v) in env {
            t[k.as_str()] = value(v.as_str());
        }
        table["env"] = Item::Table(t);
    }
    kinds.insert(name, Item::Table(table));
    write_atomic(file, &doc.to_string())?;
    Ok(true)
}

fn remove_kind(layout: &Layout, file: &Path, name: &str) -> Result<()> {
    if !file.is_file() {
        return Ok(());
    }
    let mut doc = read_document(file)?;
    let Some(kinds) = doc.get_mut("agents").and_then(Item::as_table_mut).and_then(|a| a.get_mut("kinds")) else {
        return Ok(());
    };
    let Some(kinds) = kinds.as_table_mut() else { return Ok(()) };
    match kinds.get(name) {
        Some(existing) if is_ours(layout, existing) => {}
        _ => return Ok(()),
    }
    kinds.remove(name);
    if kinds.is_empty()
        && let Some(agents) = doc["agents"].as_table_mut()
    {
        agents.remove("kinds");
        if agents.is_empty() {
            doc.remove("agents");
        }
    }
    let content = doc.to_string();
    if content.trim().is_empty() {
        // The installer made the file, or the user left nothing else in it.
        fs::remove_file(file).ctx(|| format!("remove {}", file.display()))
    } else {
        write_atomic(file, &content)
    }
}

/// The entries of an agent package that the installer declares itself (the feed does not need to).
pub fn default_entry(id: &str) -> Option<Entry> {
    let (name, script, args): (&str, &str, Vec<String>) = match id {
        "agent-kilo" => ("kilo", "node_modules/@kilocode/cli/bin/kilo", vec!["acp".into()]),
        "taco-agent" => (TACO_KIND, if cfg!(windows) { "taco-agent.exe" } else { "taco-agent" }, vec![]),
        _ => return None,
    };
    Some(Entry {
        kind: crate::feed::EntryKind::Agent,
        name: name.into(),
        exe: script.into(),
        title: None,
        args,
        when_exists: None,
        direct: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(dir: &Path) -> Layout {
        Layout {
            root: dir.join("root"),
            config_dir: dir.join("config"),
            shortcut_dir: dir.join("applications"),
            bin_dir: dir.join("bin"),
            unit_dir: dir.join("units"),
        }
    }

    fn context(layout: &Layout) -> (AgentContext, PathBuf) {
        let node_dir = layout.package_dir(NODE_PACKAGE, "1.0.0");
        fs::create_dir_all(&node_dir).unwrap();
        fs::write(node_dir.join(if cfg!(windows) { "node.exe" } else { "node" }), b"x").unwrap();
        let agent_dir = layout.package_dir(KILO_PACKAGE, "1.0.0");
        let script = agent_dir.join("node_modules/@kilocode/cli/bin/kilo");
        fs::create_dir_all(script.parent().unwrap()).unwrap();
        fs::write(&script, b"x").unwrap();
        let ctx = AgentContext {
            packages: BTreeMap::from([(NODE_PACKAGE.into(), node_dir)]),
            kilo: Some(KiloChoice::new("http://192.0.2.10:8000/v1", "demo-model").unwrap()),
            ..Default::default()
        };
        (ctx, script)
    }

    #[test]
    fn the_entry_is_added_and_removed_and_the_rest_of_the_file_stays() {
        let dir = tempfile::tempdir().unwrap();
        let layout = layout(dir.path());
        let (ctx, script) = context(&layout);
        let node = machine_files(&layout)[0].clone();
        fs::create_dir_all(node.parent().unwrap()).unwrap();
        let mine = "# my machine\nlabels = [\"build\"]\n\n[agents.repos]\ndemo = \"/home/me/demo\" # a repository\n\n[lsp]\nprograms = [\"rust-analyzer\"]\n";
        fs::write(&node, mine).unwrap();
        let entry = default_entry("agent-kilo").unwrap();
        let applied = apply(&layout, &ctx, &entry, &script, &|_| {}).unwrap();
        assert_eq!(applied.len(), 3, "kilo.json and the entry in both files");
        let written = fs::read_to_string(&node).unwrap();
        assert!(written.contains("# my machine") && written.contains("# a repository"), "{written}");
        let parsed: toml_edit::DocumentMut = written.parse().unwrap();
        assert_eq!(parsed["agents"]["repos"]["demo"].as_str(), Some("/home/me/demo"));
        assert!(parsed["agents"]["kinds"]["kilo"]["program"].as_str().unwrap().contains("node"));
        assert_eq!(parsed["agents"]["kinds"]["kilo"]["args"].as_array().unwrap().len(), 2);
        for a in &applied {
            remove(&layout, a).unwrap();
        }
        assert_eq!(fs::read_to_string(&node).unwrap(), mine);
        assert!(!machine_files(&layout)[1].exists(), "a file the installer made is removed when empty");
    }

    #[test]
    fn an_entry_the_user_wrote_is_neither_replaced_nor_removed() {
        let dir = tempfile::tempdir().unwrap();
        let layout = layout(dir.path());
        let (ctx, script) = context(&layout);
        let files = machine_files(&layout);
        fs::create_dir_all(files[0].parent().unwrap()).unwrap();
        let mine = "[agents.kinds.kilo]\nprogram = \"/usr/bin/node\"\nargs = [\"/opt/acp.js\"]\n";
        fs::write(&files[0], mine).unwrap();
        let warned = std::cell::RefCell::new(Vec::new());
        let entry = default_entry("agent-kilo").unwrap();
        let applied = apply(&layout, &ctx, &entry, &script, &|m| warned.borrow_mut().push(m.to_string())).unwrap();
        assert_eq!(applied.len(), 2, "kilo.json and the other file got the entry; this one did not");
        assert_eq!(warned.borrow().len(), 1);
        assert_eq!(fs::read_to_string(&files[0]).unwrap(), mine);
        remove_kind(&layout, &files[0], "kilo").unwrap();
        assert_eq!(fs::read_to_string(&files[0]).unwrap(), mine);
    }

    #[test]
    fn a_file_that_is_not_toml_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let layout = layout(dir.path());
        let (ctx, script) = context(&layout);
        let files = machine_files(&layout);
        fs::create_dir_all(files[0].parent().unwrap()).unwrap();
        fs::write(&files[0], "this = is not = toml").unwrap();
        let entry = default_entry("agent-kilo").unwrap();
        assert!(apply(&layout, &ctx, &entry, &script, &|_| {}).is_err());
        assert_eq!(fs::read_to_string(&files[0]).unwrap(), "this = is not = toml");
    }

    #[test]
    fn kilo_needs_a_server_and_keeps_a_key_only_when_given() {
        let dir = tempfile::tempdir().unwrap();
        let layout = layout(dir.path());
        let (mut ctx, _) = context(&layout);
        ctx.kilo = None;
        let kilo_dir = layout.package_dir("agent-kilo", "1.0.0");
        let script = kilo_dir.join("node_modules/@kilocode/cli/bin/kilo");
        fs::create_dir_all(script.parent().unwrap()).unwrap();
        fs::write(&script, b"x").unwrap();
        let entry = default_entry("agent-kilo").unwrap();
        assert!(apply(&layout, &ctx, &entry, &script, &|_| {}).is_err());
        ctx.kilo = Some(KiloChoice::new("http://192.0.2.10:8000/v1", "demo-model").unwrap());
        apply(&layout, &ctx, &entry, &script, &|_| {}).unwrap();
        let machine = fs::read_to_string(&machine_files(&layout)[0]).unwrap();
        assert!(machine.contains("KILO_CONFIG") && !machine.contains(KILO_KEY_VAR), "{machine}");
        let config = fs::read_to_string(agent_dir(&layout, "kilo").join("kilo.json")).unwrap();
        assert!(config.contains("http://192.0.2.10:8000/v1") && config.contains("\"apiKey\": \"none\""), "{config}");
        // A key goes into the entry and is kept by a later run that does not repeat it.
        ctx.kilo_key = Some("example-key".into());
        apply(&layout, &ctx, &entry, &script, &|_| {}).unwrap();
        assert!(fs::read_to_string(&machine_files(&layout)[0]).unwrap().contains("example-key"));
        ctx.kilo_key = None;
        apply(&layout, &ctx, &entry, &script, &|_| {}).unwrap();
        assert!(fs::read_to_string(&machine_files(&layout)[0]).unwrap().contains("example-key"));
        let config = fs::read_to_string(agent_dir(&layout, "kilo").join("kilo.json")).unwrap();
        assert!(config.contains("{env:TACO_KILO_API_KEY}") && !config.contains("example-key"));
    }

    fn taco_context(layout: &Layout) -> (AgentContext, PathBuf) {
        let dir = layout.package_dir(TACO_PACKAGE, "1.0.0");
        fs::create_dir_all(&dir).unwrap();
        let program = dir.join(if cfg!(windows) { "taco-agent.exe" } else { "taco-agent" });
        fs::write(&program, b"x").unwrap();
        let ctx = AgentContext {
            packages: BTreeMap::from([(TACO_PACKAGE.into(), dir)]),
            taco: Some(TacoChoice::new("openai", "http://192.0.2.10:8000/v1", "demo-model", Some(65536)).unwrap()),
            ..Default::default()
        };
        (ctx, program)
    }

    #[test]
    fn the_taco_agent_runs_its_own_binary_with_the_options_and_needs_no_node() {
        let dir = tempfile::tempdir().unwrap();
        let layout = layout(dir.path());
        let (ctx, program) = taco_context(&layout);
        let entry = default_entry("taco-agent").unwrap();
        let applied = apply(&layout, &ctx, &entry, &program, &|_| {}).unwrap();
        assert_eq!(applied.len(), 2, "the entry in both files and no other file");
        for file in machine_files(&layout) {
            let doc: toml_edit::DocumentMut = fs::read_to_string(&file).unwrap().parse().unwrap();
            let kind = &doc["agents"]["kinds"]["taco"];
            assert_eq!(kind["program"].as_str().unwrap(), program.to_string_lossy());
            let args: Vec<_> = kind["args"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect();
            assert_eq!(
                args,
                ["--endpoint", "http://192.0.2.10:8000/v1", "--model", "demo-model", "--context-tokens", "65536"]
            );
            assert!(kind.get("env").is_none(), "no key, no env table");
        }
        for a in &applied {
            remove(&layout, a).unwrap();
        }
        assert!(!machine_files(&layout)[0].exists() && !machine_files(&layout)[1].exists());
    }

    #[test]
    fn the_taco_key_goes_to_the_variable_of_its_provider_and_is_kept_but_not_moved_to_another_provider() {
        let dir = tempfile::tempdir().unwrap();
        let layout = layout(dir.path());
        let (mut ctx, program) = taco_context(&layout);
        let entry = default_entry("taco-agent").unwrap();
        ctx.taco_key = Some("example-key".into());
        apply(&layout, &ctx, &entry, &program, &|_| {}).unwrap();
        let node = machine_files(&layout)[0].clone();
        let text = fs::read_to_string(&node).unwrap();
        assert!(text.contains("TACO_AGENT_KEY = \"example-key\""), "{text}");
        ctx.taco_key = None;
        apply(&layout, &ctx, &entry, &program, &|_| {}).unwrap();
        assert!(fs::read_to_string(&node).unwrap().contains("example-key"), "kept by a run without a key");
        // Another provider is another service: the key of the first does not follow.
        ctx.taco = Some(TacoChoice::new("anthropic", "", "", None).unwrap());
        apply(&layout, &ctx, &entry, &program, &|_| {}).unwrap();
        let text = fs::read_to_string(&node).unwrap();
        assert!(!text.contains("example-key") && text.contains("--provider"), "{text}");
        ctx.taco_key = Some("other-key".into());
        apply(&layout, &ctx, &entry, &program, &|_| {}).unwrap();
        assert!(fs::read_to_string(&node).unwrap().contains("ANTHROPIC_API_KEY = \"other-key\""));
    }

    #[test]
    fn the_taco_agent_needs_a_choice() {
        let dir = tempfile::tempdir().unwrap();
        let layout = layout(dir.path());
        let (mut ctx, program) = taco_context(&layout);
        ctx.taco = None;
        let entry = default_entry("taco-agent").unwrap();
        assert!(matches!(apply(&layout, &ctx, &entry, &program, &|_| {}), Err(Error::TacoNeeded)));
        assert!(!machine_files(&layout)[0].exists());
    }

    #[test]
    fn the_taco_choice_is_checked() {
        assert!(TacoChoice::new("", "http://192.0.2.10:8000/v1", "m", None).is_ok());
        assert!(TacoChoice::new("openai", "", "m", None).is_err(), "openai has no default server");
        assert!(TacoChoice::new("openai", "http://192.0.2.10:8000/v1", "", None).is_err());
        assert!(TacoChoice::new("openai", "192.0.2.10:8000", "m", None).is_err());
        assert!(TacoChoice::new("gemini", "http://192.0.2.10:8000/v1", "m", None).is_err());
        assert!(TacoChoice::new("anthropic", "", "", None).is_ok(), "the agent has defaults for anthropic");
        assert!(TacoChoice::new("anthropic", "ftp://x", "", None).is_err());
        assert!(TacoChoice::new("openai", "http://192.0.2.10:8000/v1", "m", Some(0)).is_err());
    }

    #[test]
    fn the_server_address_is_checked() {
        assert!(KiloChoice::new("http://192.0.2.10:8000/v1", "m").is_ok());
        assert!(KiloChoice::new("192.0.2.10:8000", "m").is_err());
        assert!(KiloChoice::new("http://x y", "m").is_err());
        assert!(KiloChoice::new("https://example.com/v1", "").is_err());
    }
}

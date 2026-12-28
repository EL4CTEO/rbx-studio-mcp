//! Which Luau checker runs and with what: finding luau-lsp, Roblox's type
//! definitions, the base settings, and the process itself. What its output
//! means is `check`'s business.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::LazyLock;
use std::time::Duration;

const DEFS_URL: &str = "https://raw.githubusercontent.com/JohnnyMorganz/luau-lsp/main/scripts/globalTypes.PluginSecurity.d.luau";
const DEFS_TTL_MS: u64 = 7 * 24 * 3600 * 1000;
const RUN_TIMEOUT: Duration = Duration::from_secs(90);
const DEFS_FILE: &str = "globalTypes.d.luau";
/// Lints Studio switches off; the rest match Script Analysis.
const STUDIO_OFF_LINTS: [&str; 6] = [
    "LocalShadow",
    "SameLineStatement",
    "LocalUnused",
    "FunctionUnused",
    "ImportUnused",
    "ImplicitReturn",
];

pub enum Checker {
    Lsp(PathBuf),
    Analyze(PathBuf),
}

fn exe(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

fn on_path(name: &str) -> Option<PathBuf> {
    let file = exe(name);
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|d| d.join(&file))
        .find(|p| p.is_file())
}

/// A file shipped beside this server: the npm packages carry luau-lsp and its types.
fn bundled(file: &str) -> Option<PathBuf> {
    let own = std::env::current_exe().ok()?;
    // npm may reach the binary through a link; the files are beside the real one.
    let own = own.canonicalize().unwrap_or(own);
    // Windows answers with a `\\?\C:\…` path, which not every program accepts.
    let own = own
        .to_str()
        .and_then(|p| p.strip_prefix(r"\\?\"))
        .filter(|p| !p.starts_with("UNC"))
        .map(PathBuf::from)
        .unwrap_or(own);
    Some(own.parent()?.join(file)).filter(|p| p.is_file())
}

/// The checker to run: an explicit choice, the bundled luau-lsp, then whatever is installed.
pub fn find() -> Option<Checker> {
    if let Some(p) = std::env::var_os("RBX_STUDIO_MCP_LUAU_LSP")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
    {
        return Some(Checker::Lsp(p));
    }
    if let Some(p) = bundled(&exe("luau-lsp")).or_else(|| on_path("luau-lsp")) {
        return Some(Checker::Lsp(p));
    }
    let local = std::env::current_dir()
        .ok()
        .map(|d| d.join("tools").join(exe("luau-analyze")))
        .filter(|p| p.is_file());
    on_path("luau-analyze").or(local).map(Checker::Analyze)
}

fn cache_dir() -> PathBuf {
    std::env::temp_dir().join("roblox-studio-mcp").join("luau")
}

static DEFS_LOCK: LazyLock<tokio::sync::Mutex<()>> = LazyLock::new(Default::default);

fn age_ms(path: &Path) -> Option<u64> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    Some(
        modified
            .elapsed()
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0),
    )
}

/// Roblox's type definitions, fetched once a week; a stale copy beats none.
pub async fn definitions() -> Option<PathBuf> {
    let _guard = DEFS_LOCK.lock().await;
    let path = cache_dir().join(DEFS_FILE);
    let age = age_ms(&path);
    if age.is_some_and(|a| a < DEFS_TTL_MS) {
        return Some(path);
    }
    let fetched = async {
        let response = reqwest::Client::new()
            .get(DEFS_URL)
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .ok()?;
        if !response.status().is_success() {
            return None;
        }
        let bytes = response.bytes().await.ok()?;
        (bytes.len() > 10_000).then_some(bytes)
    }
    .await;
    if let Some(bytes) = fetched {
        let staging = path.with_extension(format!("{}.tmp", std::process::id()));
        let written = tokio::fs::create_dir_all(cache_dir()).await.is_ok()
            && tokio::fs::write(&staging, &bytes).await.is_ok()
            && tokio::fs::rename(&staging, &path).await.is_ok();
        if !written {
            let _ = tokio::fs::remove_file(&staging).await;
        }
    }
    // Offline on a first run: the copy that shipped with luau-lsp still has the types.
    age_ms(&path).map(|_| path).or_else(|| bundled(DEFS_FILE))
}

pub async fn base_luaurc() -> Option<PathBuf> {
    let path = cache_dir().join("base.luaurc");
    let lint: serde_json::Map<String, serde_json::Value> = STUDIO_OFF_LINTS
        .iter()
        .map(|l| (l.to_string(), false.into()))
        .collect();
    let text = serde_json::json!({ "languageMode": "strict", "lint": lint }).to_string();
    if tokio::fs::read_to_string(&path).await.ok().as_deref() != Some(text.as_str()) {
        tokio::fs::create_dir_all(cache_dir()).await.ok()?;
        tokio::fs::write(&path, text).await.ok()?;
    }
    Some(path)
}

pub async fn run(
    program: &Path,
    args: &[String],
    cwd: &Path,
) -> std::result::Result<String, String> {
    let mut command = tokio::process::Command::new(program);
    command
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let child = command
        .spawn()
        .map_err(|e| format!("could not start {}: {e}", program.display()))?;
    match tokio::time::timeout(RUN_TIMEOUT, child.wait_with_output()).await {
        Ok(Ok(o)) => Ok(format!(
            "{}\n{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        )),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err(format!("timed out after {}s", RUN_TIMEOUT.as_secs())),
    }
}

pub async fn version(program: &Path) -> Option<String> {
    let out = run(program, &["--version".into()], Path::new("."))
        .await
        .ok()?;
    out.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(str::to_string)
}

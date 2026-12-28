//! The folder side of `sync`: scanning, reading and writing files, the trash,
//! the manifest and the sourcemap.

use super::*;

/// Hashes by path, reused while a file's size and mtime have not moved.
pub(super) type HashCache = HashMap<PathBuf, (u64, SystemTime, String)>;
pub(super) static HASH_CACHE: LazyLock<Mutex<HashCache>> = LazyLock::new(Default::default);

#[derive(Default)]
pub struct DiskState {
    pub scripts: HashMap<String, String>,
    pub builds: HashMap<String, String>,
}

/// Every script and build file under `dir`; dot-folders, node_modules and symlinks skipped.
pub(super) async fn scan_disk(dir: &Path, check_only: bool) -> Result<DiskState> {
    let dir = dir.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let mut state = DiskState::default();
        let mut stack = vec![dir.clone()];
        while let Some(folder) = stack.pop() {
            let entries = match std::fs::read_dir(&folder) {
                Ok(e) => e,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(ToolError::from(e)),
            };
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                let config_module = (kind.is_dir() && name == ".config")
                    || (check_only && matches!(name.as_str(), ".config.luau" | ".config.lua"));
                if (name.starts_with('.') && !config_module)
                    || name == "node_modules"
                    || kind.is_symlink()
                {
                    continue;
                }
                let full = entry.path();
                if kind.is_dir() {
                    stack.push(full);
                    continue;
                }
                if !kind.is_file() {
                    continue;
                }
                let build = name.ends_with(BUILD_SUFFIX);
                if !build && plan::class_from_file(&name).is_none() {
                    continue;
                }
                let Ok(meta) = entry.metadata() else { continue };
                let (len, mtime) = (
                    meta.len(),
                    meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                );
                let cached = HASH_CACHE
                    .lock()
                    .get(&full)
                    .filter(|c| c.0 == len && c.1 == mtime)
                    .map(|c| c.2.clone());
                let hash = match cached {
                    Some(h) => h,
                    None => {
                        let Ok(text) = std::fs::read_to_string(&full) else {
                            continue;
                        };
                        let h = hash_of(&text);
                        HASH_CACHE
                            .lock()
                            .insert(full.clone(), (len, mtime, h.clone()));
                        h
                    }
                };
                let rel = posix(full.strip_prefix(&dir).unwrap_or(&full));
                if build {
                    state.builds.insert(rel, hash)
                } else {
                    state.scripts.insert(rel, hash)
                };
            }
        }
        Ok(state)
    })
    .await
    .map_err(ToolError::internal)?
}

pub(super) async fn read_text(dir: &Path, relative: &str) -> std::io::Result<String> {
    Ok(plan::normalise(
        &tokio::fs::read_to_string(absolute(dir, relative)).await?,
    ))
}

/// Writes through a staging file, so a crash never leaves half a script.
pub(super) async fn write_text(dir: &Path, relative: &str, text: &str) -> std::io::Result<()> {
    let target = absolute(dir, relative);
    if let Some(parent) = target.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let staging = PathBuf::from(format!("{}.{}.tmp", target.display(), std::process::id()));
    tokio::fs::write(&staging, text).await?;
    tokio::fs::rename(&staging, &target).await?;
    HASH_CACHE.lock().remove(&target);
    Ok(())
}

pub(super) async fn trash(dir: &Path, relative: &str, run: &str) -> std::io::Result<()> {
    let from = absolute(dir, relative);
    let to = absolute(&dir.join(STATE_DIR).join("trash").join(run), relative);
    if let Some(parent) = to.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    tokio::fs::rename(&from, &to).await?;
    HASH_CACHE.lock().remove(&from);
    Ok(())
}

pub(super) async fn prune_empty(dir: &Path, relatives: &[String]) {
    let mut folders: HashSet<PathBuf> = HashSet::new();
    for rel in relatives {
        let mut folder = absolute(dir, rel).parent().map(Path::to_path_buf);
        while let Some(f) = folder {
            if !f.starts_with(dir) || f == dir {
                break;
            }
            folder = f.parent().map(Path::to_path_buf);
            folders.insert(f);
        }
    }
    let mut ordered: Vec<PathBuf> = folders.into_iter().collect();
    ordered.sort_by_key(|f| std::cmp::Reverse(f.as_os_str().len()));
    for f in ordered {
        if let Ok(mut entries) = tokio::fs::read_dir(&f).await
            && entries.next_entry().await.ok().flatten().is_none()
        {
            let _ = tokio::fs::remove_dir(&f).await;
        }
    }
}

pub async fn load_manifest(dir: &Path) -> Option<Manifest> {
    let bytes = tokio::fs::read(dir.join(STATE_DIR).join(MANIFEST))
        .await
        .ok()?;
    let m: Manifest = serde_json::from_slice(&bytes).ok()?;
    (m.version == 1).then_some(m)
}

pub(super) async fn save_manifest(dir: &Path, manifest: &Manifest) -> std::io::Result<()> {
    let folder = dir.join(STATE_DIR);
    tokio::fs::create_dir_all(&folder).await?;
    // This machine's view of one Studio session; wrong anywhere else, so not committed.
    tokio::fs::write(folder.join(".gitignore"), "*\n").await?;
    let target = folder.join(MANIFEST);
    let staging = folder.join(format!("{MANIFEST}.tmp"));
    let mut text = serde_json::to_string_pretty(manifest).unwrap_or_default();
    text.push('\n');
    tokio::fs::write(&staging, text).await?;
    tokio::fs::rename(&staging, &target).await
}

/// A Rojo-style sourcemap so luau-lsp can follow requires between synced scripts.
pub(super) async fn write_sourcemap(dir: &Path, manifest: &Manifest, scan: &ScanResult) {
    #[derive(serde::Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Node {
        name: String,
        class_name: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        file_paths: Option<Vec<String>>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        children: Vec<Node>,
    }
    let class_of: HashMap<&str, &str> = scan
        .nodes
        .iter()
        .map(|n| (n.path.as_str(), n.class_name.as_str()))
        .collect();
    let mut root = Node {
        name: "Game".into(),
        class_name: "DataModel".into(),
        file_paths: None,
        children: vec![],
    };
    let base = dir.parent().unwrap_or(dir);
    static SUFFIX: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"~\d+$").unwrap());
    for (file, entry) in &manifest.files {
        let mut parts: Vec<&str> = file.split('/').collect();
        let leaf = parts.pop().unwrap_or("");
        let Some(parsed) = plan::class_from_file(leaf) else {
            continue;
        };
        let mut chain: Vec<String> = parts.iter().map(|s| s.to_string()).collect();
        if !parsed.init {
            chain.push(parsed.stem.clone());
        }
        let mut node = &mut root;
        let mut studio_path = String::new();
        let n = chain.len();
        for (i, segment) in chain.iter().enumerate() {
            let name = plan::decode_name(&SUFFIX.replace(segment, ""));
            studio_path = if studio_path.is_empty() {
                name.clone()
            } else {
                format!("{studio_path}.{name}")
            };
            let last = i == n - 1;
            let pos = node
                .children
                .iter()
                .position(|c| c.name == name && (!last || c.file_paths.is_none()));
            let idx = match pos {
                Some(p) => p,
                None => {
                    let class = if last {
                        entry.class_name.clone()
                    } else if i == 0 {
                        name.clone()
                    } else {
                        class_of
                            .get(studio_path.as_str())
                            .copied()
                            .unwrap_or("Folder")
                            .to_string()
                    };
                    node.children.push(Node {
                        name: name.clone(),
                        class_name: class,
                        file_paths: None,
                        children: vec![],
                    });
                    node.children.len() - 1
                }
            };
            let child = &mut node.children[idx];
            if last {
                child.class_name = entry.class_name.clone();
                let full = absolute(dir, file);
                child.file_paths = Some(vec![posix(full.strip_prefix(base).unwrap_or(&full))]);
            }
            node = child;
        }
    }
    let mut text = serde_json::to_string(&root).unwrap_or_default();
    text.push('\n');
    let current = tokio::fs::read_to_string(dir.join(SOURCEMAP)).await.ok();
    if current.as_deref() != Some(text.as_str()) {
        let _ = write_text(dir, SOURCEMAP, &text).await;
    }
}

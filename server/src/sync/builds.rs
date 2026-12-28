//! Instance trees as `*.build.json` files: export, build, and their part of a sync.

use super::*;

/// Keys in a fixed order, so an unchanged tree exports to the same bytes.
pub(super) fn canonical(value: &Value) -> Value {
    const ORDER: [&str; 6] = [
        "className",
        "name",
        "properties",
        "attributes",
        "tags",
        "children",
    ];
    match value {
        Value::Array(items) => Value::Array(items.iter().map(canonical).collect()),
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort_by(|a, b| {
                let ai = ORDER.iter().position(|o| o == a);
                let bi = ORDER.iter().position(|o| o == b);
                match (ai, bi) {
                    (None, None) => a.cmp(b),
                    _ => ai.unwrap_or(99).cmp(&bi.unwrap_or(99)),
                }
            });
            Value::Object(
                keys.into_iter()
                    .map(|k| (k.clone(), canonical(&map[k])))
                    .collect(),
            )
        }
        other => other.clone(),
    }
}

pub(super) struct Exported {
    pub(super) path: String,
    pub(super) text: String,
    pub(super) chain: Vec<Value>,
    pub(super) instances: Value,
    pub(super) scripts: Value,
    pub(super) skipped: Vec<Value>,
}

pub(super) static PROPERTY_LISTS: LazyLock<Mutex<HashMap<String, Value>>> =
    LazyLock::new(Default::default);

/// A tree as build-file text, or None when nothing is at that path any more.
pub(super) async fn export_tree(
    bridge: &Arc<StudioBridge>,
    studio: &str,
    target: &str,
    quiet: bool,
) -> Result<Option<Exported>> {
    let listed = match bridge
        .call(
            "sync.classes",
            json!({ "path": target, "quiet": quiet }),
            Some(studio),
            Some(30_000.0),
        )
        .await
    {
        Ok(v) => v,
        Err(e) if e.code == "NOT_FOUND" => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut properties = Map::new();
    for class in listed
        .get("classes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        let cached = PROPERTY_LISTS.lock().get(class).cloned();
        let list = match cached {
            Some(l) => l,
            None => {
                let l: Vec<Value> = crate::apidump::buildable_properties(class)
                    .await
                    .into_iter()
                    .map(|p| json!({ "name": p.name, "type": p.value_type }))
                    .collect();
                let l = Value::Array(l);
                PROPERTY_LISTS.lock().insert(class.to_string(), l.clone());
                l
            }
        };
        properties.insert(class.to_string(), list);
    }
    let path = listed
        .get("path")
        .and_then(Value::as_str)
        .unwrap_or(target)
        .to_string();
    let exported = bridge
        .call(
            "sync.export",
            json!({ "path": path, "properties": properties, "quiet": quiet }),
            Some(studio),
            Some(120_000.0),
        )
        .await?;
    let mut text =
        serde_json::to_string_pretty(&canonical(exported.get("spec").unwrap_or(&Value::Null)))
            .unwrap_or_default();
    text.push('\n');
    Ok(Some(Exported {
        path: exported
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or(&path)
            .to_string(),
        text,
        chain: listed
            .get("chain")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
        instances: exported.get("instances").cloned().unwrap_or(json!(0)),
        scripts: exported.get("scripts").cloned().unwrap_or(json!(0)),
        skipped: exported
            .get("skipped")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
    }))
}

pub(super) fn parent_of_build(file: &str, studio: &Layout) -> Option<String> {
    let folder = file.rsplit_once('/').map(|(f, _)| f).unwrap_or("");
    if folder.is_empty() {
        return None;
    }
    if let Some(known) = studio.path_of_dir.get(folder) {
        return Some(known.clone());
    }
    // A bare service folder with no scripts in it yet.
    (!folder.contains('/')).then(|| plan::decode_name(folder))
}

/// Replaces the tree at `parent` from a build file; returns the new tree's export.
pub(super) async fn build_from(
    bridge: &Arc<StudioBridge>,
    studio: &str,
    dir: &Path,
    file: &str,
    parent: &str,
    quiet: bool,
    replaces: Option<&str>,
) -> Result<(String, Option<Exported>, Vec<Value>)> {
    let text = read_text(dir, file).await?;
    let raw: Value = serde_json::from_str(&text).map_err(|e| {
        ToolError::hint(
            "BAD_BUILD_FILE",
            format!("{file} is not valid JSON: {e}"),
            "Fix the file and sync again.",
        )
    })?;
    let node: CreateNode = serde_json::from_value(raw.clone()).map_err(|e| {
        ToolError::hint(
            "BAD_PARAMS",
            format!("instances[0]: {e}."),
            "Every entry in `children` takes the same fields as a top-level entry, and needs its own `className`.",
        )
    })?;
    let typed = type_create_tree(node, file.to_string()).await?;
    let r = bridge
        .call(
            "sync.build",
            json!({ "parent": parent, "spec": typed, "replaces": replaces, "quiet": quiet }),
            Some(studio),
            Some(120_000.0),
        )
        .await?;
    let built = r
        .get("path")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| {
            let name = raw
                .get("name")
                .and_then(Value::as_str)
                .or_else(|| raw.get("className").and_then(Value::as_str))
                .unwrap_or("");
            format!("{parent}.{name}")
        });
    let exported = export_tree(bridge, studio, &built, quiet).await?;
    Ok((
        built,
        exported,
        r.get("carried")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
    ))
}

/// Build files both ways, with the same three-way logic as scripts.
#[allow(clippy::too_many_arguments)]
pub(super) async fn sync_builds(
    bridge: &Arc<StudioBridge>,
    studio_id: &str,
    manifest: &mut Manifest,
    disk: &DiskState,
    studio: &Layout,
    report: &mut SyncReport,
    options: &SyncOptions,
    only: Option<&[String]>,
) {
    let (dir, direction, prefer, dry, quiet) = (
        &options.dir,
        options.direction,
        options.prefer,
        options.dry_run,
        options.quiet,
    );
    let remembered = manifest.conflicts.clone();
    let files: Vec<String> = match only {
        Some(o) => o.to_vec(),
        None => {
            let mut all: Vec<String> = manifest
                .builds
                .keys()
                .cloned()
                .chain(disk.builds.keys().cloned())
                .collect();
            all.sort();
            all.dedup();
            all
        }
    };
    let run = run_stamp();
    for file in files {
        let outcome: Result<()> = async {
            let entry = manifest.builds.get(&file).cloned();
            let Some(disk_hash) = disk.builds.get(&file).cloned() else {
                if only.is_some() {
                    report.fail(&file, "no such build file");
                } else if entry.is_some() && !dry {
                    manifest.builds.remove(&file);
                    report.lines.push(format!("forget        {file} (file deleted; the tree in Studio is left as it is)"));
                }
                return Ok(());
            };
            let Some(parent) = entry.as_ref().map(|e| e.parent.clone()).or_else(|| parent_of_build(&file, studio)) else {
                report.fail(&file, "its folder does not match an instance in Studio; export the tree to place it");
                return Ok(());
            };
            let target = match &entry {
                Some(e) => e.path.clone(),
                None => {
                    let raw: Value = serde_json::from_str(&read_text(dir, &file).await?).unwrap_or_default();
                    let name = raw.get("name").and_then(Value::as_str).or_else(|| raw.get("className").and_then(Value::as_str)).unwrap_or("");
                    format!("{parent}.{name}")
                }
            };
            let current = export_tree(bridge, studio_id, &target, quiet).await?;
            let studio_hash = current.as_ref().map(|c| hash_of(&c.text));
            let disk_text = read_text(dir, &file).await?;
            let disk_changed = entry.as_ref().is_none_or(|e| disk_hash != e.hash);
            let studio_changed = entry.as_ref().is_some_and(|e| e.studio.is_some() && studio_hash != e.studio);
            let memory = remembered.get(&file);

            enum Step {
                Build,
                Pull,
                Conflict(&'static str),
                Nothing,
            }
            let step = match &current {
                None => {
                    if entry.is_none() || disk_changed || prefer == Some(Prefer::Disk) {
                        Step::Build
                    } else {
                        if !dry && direction != Direction::Push {
                            trash(dir, &file, &run).await?;
                            manifest.builds.remove(&file);
                            report.lines.push(format!("delete-disk   {file} (the tree was deleted in Studio)"));
                        }
                        Step::Nothing
                    }
                }
                Some(_) if only.is_some() => {
                    if studio_changed && prefer != Some(Prefer::Disk) {
                        Step::Conflict("the tree was edited in Studio since the last sync; pass prefer: \"disk\" to rebuild over it")
                    } else {
                        Step::Build
                    }
                }
                Some(cur) => {
                    if plan::normalise(&cur.text) == disk_text {
                        if !dry {
                            manifest.builds.insert(file.clone(), BuildEntry { path: cur.path.clone(), parent: parent.clone(), hash: disk_hash.clone(), studio: studio_hash.clone() });
                        }
                        Step::Nothing
                    } else {
                        if let Some(e) = manifest.builds.get_mut(&file).filter(|e| e.studio.is_none() && !dry) {
                            e.studio = studio_hash.clone();
                        }
                        let studio_moved = memory.is_some_and(|m| studio_hash.as_deref() != Some(m.studio.as_str()));
                        let disk_moved = memory.is_some_and(|m| disk_hash != m.disk);
                        if memory.is_some() && disk_moved && !studio_moved {
                            Step::Build
                        } else if memory.is_some() && studio_moved && !disk_moved {
                            Step::Pull
                        } else if disk_changed && !studio_changed {
                            Step::Build
                        } else if studio_changed && !disk_changed {
                            Step::Pull
                        } else if !disk_changed && !studio_changed {
                            Step::Nothing
                        } else if prefer == Some(Prefer::Disk) {
                            Step::Build
                        } else if prefer == Some(Prefer::Studio) {
                            Step::Pull
                        } else if entry.is_none() {
                            Step::Conflict("the file and the tree in Studio differ, and sync has no record of either")
                        } else {
                            Step::Conflict("changed in both Studio and the file since the last sync")
                        }
                    }
                }
            };
            match step {
                Step::Nothing => {}
                Step::Build => {
                    if direction == Direction::Pull {
                        report.held.push(format!("build         {file}"));
                    } else if dry {
                        report.builds.push(file.clone());
                    } else {
                        let replaces = current.as_ref().map(|c| c.path.clone());
                        let (path, exported, carried) = build_from(bridge, studio_id, dir, &file, &parent, quiet, replaces.as_deref()).await?;
                        manifest.builds.insert(
                            file.clone(),
                            BuildEntry { path, parent: parent.clone(), hash: disk_hash.clone(), studio: exported.as_ref().map(|e| hash_of(&e.text)) },
                        );
                        report.builds.push(file.clone());
                        report.lines.push(format!("build         {file}"));
                        for moved in carried.iter().filter(|c| c.get("exact") != Some(&Value::Bool(true))) {
                            report.fail(
                                &file,
                                format!("{} kept, but its folder is gone from the new tree; it now sits at the root", crate::tools::disp(moved.get("path"))),
                            );
                        }
                    }
                }
                Step::Pull => {
                    let cur = current.as_ref().unwrap();
                    if direction == Direction::Push {
                        report.held.push(format!("export        {file}"));
                    } else if dry {
                        report.tally(&Action::Pull { file: file.clone(), path: cur.path.clone(), revision: String::new(), class_name: String::new() });
                    } else {
                        write_text(dir, &file, &cur.text).await?;
                        let h = hash_of(&cur.text);
                        manifest.builds.insert(file.clone(), BuildEntry { path: cur.path.clone(), parent: parent.clone(), hash: h.clone(), studio: Some(h) });
                        report.lines.push(format!("export        {file}"));
                        *report.counts.entry("export".into()).or_default() += 1;
                    }
                }
                Step::Conflict(reason) => {
                    report.conflicts.push(Conflict {
                        file: file.clone(),
                        path: Some(target.clone()),
                        reason: format!("{reason}. Studio's version: {STATE_DIR}/conflicts/{file}."),
                    });
                    if let Some(cur) = &current {
                        report.build_conflicts.insert(file.clone(), (studio_hash.clone().unwrap_or_default(), disk_hash.clone(), cur.text.clone()));
                    }
                }
            }
            Ok(())
        }
        .await;
        if let Err(e) = outcome {
            report.fail(&file, format!("{}: {}", e.code, e.message));
        }
    }
}

/// Rebuilds named build files now (default: every changed one).
pub async fn run_build(
    bridge: &Arc<StudioBridge>,
    options: &SyncOptions,
    files: Option<Vec<String>>,
) -> Result<SyncReport> {
    let lock = lock_for(&options.dir);
    let _guard = lock.lock().await;
    let session = target_session(bridge, options.studio_id.as_deref()).await?;
    let mut manifest = load_manifest(&options.dir).await.unwrap_or_default();
    assert_place(options, &manifest, &session)?;
    let disk = scan_disk(&options.dir, false).await?;
    let scan = scan_studio(
        bridge,
        &session.identity.studio_id,
        options.roots.as_ref().or(manifest.roots.as_ref()),
        false,
        false,
    )
    .await?;
    let mut report = SyncReport::new(&options.dir, &session.identity.place_name);
    let only: Option<Vec<String>> =
        files.map(|f| f.into_iter().map(|x| x.replace('\\', "/")).collect());
    let opts = SyncOptions {
        direction: Direction::Push,
        ..options.clone()
    };
    sync_builds(
        bridge,
        &session.identity.studio_id,
        &mut manifest,
        &disk,
        &plan::layout(&scan),
        &mut report,
        &opts,
        only.as_deref(),
    )
    .await;
    let state = options.dir.join(STATE_DIR);
    for (file, (studio_hash, disk_hash, text)) in &report.build_conflicts {
        manifest.conflicts.insert(
            file.clone(),
            ConflictMemory {
                studio: studio_hash.clone(),
                disk: disk_hash.clone(),
            },
        );
        let _ = write_text(&state, &format!("conflicts/{file}"), text).await;
    }
    if manifest.place_id.is_none_or(|p| p == 0) {
        manifest.place_id = Some(session.identity.place_id);
    }
    if manifest.place_name.as_deref().is_none_or(str::is_empty) {
        manifest.place_name = Some(session.identity.place_name.clone());
    }
    save_manifest(&options.dir, &manifest).await?;
    Ok(report)
}

pub struct ExportedFile {
    pub path: String,
    pub file: String,
    pub instances: Value,
    pub scripts: Value,
    pub skipped: Vec<Value>,
}

/// Writes instance trees as build files beside the synced scripts.
pub async fn run_export(
    bridge: &Arc<StudioBridge>,
    options: &SyncOptions,
    paths: &[String],
) -> Result<Vec<ExportedFile>> {
    let lock = lock_for(&options.dir);
    let _guard = lock.lock().await;
    let session = target_session(bridge, options.studio_id.as_deref()).await?;
    let studio_id = session.identity.studio_id.clone();
    let mut manifest = load_manifest(&options.dir).await.unwrap_or_default();
    assert_place(options, &manifest, &session)?;
    let scan = scan_studio(
        bridge,
        &studio_id,
        options.roots.as_ref().or(manifest.roots.as_ref()),
        false,
        false,
    )
    .await?;
    let studio = plan::layout(&scan);
    let mut out = Vec::new();
    for wanted in paths {
        let exported = export_tree(bridge, &studio_id, wanted, false)
            .await?
            .ok_or_else(|| {
                ToolError::hint(
                    "NOT_FOUND",
                    format!("Nothing at {wanted}."),
                    "Check the path with find or tree.",
                )
            })?;
        let chain = &exported.chain;
        if chain.len() < 2 {
            return Err(ToolError::hint(
                "BAD_PATH",
                format!(
                    "{} is a service; a build file replaces its tree, and a service cannot be replaced.",
                    exported.path
                ),
                "Export the instances inside it instead, e.g. StarterGui.Shop.",
            ));
        }
        let segment = |link: &Value| {
            let name = link.get("name").and_then(Value::as_str).unwrap_or("");
            let ordinal = link
                .get("ordinal")
                .and_then(Value::as_u64)
                .filter(|o| *o > 1);
            format!(
                "{}{}",
                plan::encode_name(name, false),
                ordinal.map(|o| format!("~{o}")).unwrap_or_default()
            )
        };
        let mut folders: Vec<String> = Vec::new();
        for link in &chain[..chain.len() - 1] {
            let path = link.get("path").and_then(Value::as_str).unwrap_or("");
            folders.push(match studio.dir_of.get(path) {
                Some(known) => known.rsplit('/').next().unwrap_or(known).to_string(),
                None => segment(link),
            });
        }
        let stem = segment(&chain[chain.len() - 1]);
        folders.push(format!("{stem}{BUILD_SUFFIX}"));
        let file = folders.join("/");
        write_text(&options.dir, &file, &exported.text).await?;
        let hash = hash_of(&exported.text);
        let parent = chain[chain.len() - 2]
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        manifest.builds.insert(
            file.clone(),
            BuildEntry {
                path: exported.path.clone(),
                parent,
                hash: hash.clone(),
                studio: Some(hash),
            },
        );
        manifest.conflicts.remove(&file);
        out.push(ExportedFile {
            path: exported.path,
            file,
            instances: exported.instances,
            scripts: exported.scripts,
            skipped: exported.skipped,
        });
    }
    if manifest.place_id.is_none_or(|p| p == 0) {
        manifest.place_id = Some(session.identity.place_id);
    }
    if manifest.place_name.as_deref().is_none_or(str::is_empty) {
        manifest.place_name = Some(session.identity.place_name.clone());
    }
    save_manifest(&options.dir, &manifest).await?;
    Ok(out)
}

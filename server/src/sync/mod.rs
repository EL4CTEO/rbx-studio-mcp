//! `sync`: scripts mirrored between Studio and a folder on disk.
//!
//! `plan` decides what should move; this moves it. Every write into Studio is
//! conditional on the revision the last sync saw, every write to disk on the
//! file's last hash. Nothing is deleted on a first sync, disk deletions go to a
//! trash folder, and a folder remembers which place it belongs to.

mod aliases;
mod builds;
pub mod check;
pub mod checker;
mod disk;
pub mod plan;
mod watch;

use builds::*;
pub use builds::{run_build, run_export};
pub use disk::load_manifest;
use disk::*;

pub use watch::{start_watch, stop_all_watches, stop_watch, watch_state};

use crate::bridge::StudioBridge;
use crate::errors::{Result, ToolError};
use crate::protocol::StudioSession;
use crate::tools::instances::{CreateNode, type_create_tree};
use parking_lot::Mutex;
use plan::{
    Action, BuildEntry, ConflictMemory, Direction, Layout, Manifest, ManifestEntry, Prefer,
    ScanResult,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::SystemTime;

const STATE_DIR: &str = ".rbx-sync";
const MANIFEST: &str = "manifest.json";
pub const BUILD_SUFFIX: &str = ".build.json";
const SOURCEMAP: &str = "sourcemap.json";
const MASS_DELETE: usize = 10;
const BATCH_BYTES: usize = 1_500_000;
const BATCH_PATHS: usize = 200;

#[derive(Clone)]
pub struct SyncOptions {
    pub dir: PathBuf,
    pub roots: Option<Vec<String>>,
    pub studio_id: Option<String>,
    pub direction: Direction,
    pub prefer: Option<Prefer>,
    pub dry_run: bool,
    pub confirm_deletes: bool,
    pub rebind: bool,
    pub quiet: bool,
    pub builds: bool,
    /// Luau check on files headed for Studio.
    pub check: check::Mode,
    /// Hold back files with syntax errors instead of only reporting them.
    pub block_syntax: bool,
}

#[derive(Default, Clone)]
pub struct Conflict {
    pub file: String,
    #[allow(dead_code)] // kept for callers that report where a conflict lives
    pub path: Option<String>,
    pub reason: String,
}

#[derive(Default)]
pub struct SyncReport {
    pub dir: String,
    pub place: String,
    pub dry_run: bool,
    pub lines: Vec<String>,
    pub counts: BTreeMap<String, usize>,
    pub conflicts: Vec<Conflict>,
    pub held: Vec<String>,
    pub failures: Vec<(String, String)>,
    pub file_synced: Vec<String>,
    pub builds: Vec<String>,
    pub undo_step: Option<String>,
    pub new_conflicts: Vec<String>,
    pub build_conflicts: BTreeMap<String, (String, String, String)>,
    /// Script files whose text reached Studio this run.
    pub pushed: Vec<String>,
    pub check: Option<check::CheckResult>,
}

impl SyncReport {
    fn new(dir: &Path, place: &str) -> Self {
        Self {
            dir: dir.display().to_string(),
            place: place.into(),
            ..Default::default()
        }
    }

    fn fail(&mut self, file: &str, reason: impl Into<String>) {
        self.failures.push((file.into(), reason.into()));
    }

    fn tally(&mut self, action: &Action) {
        *self.counts.entry(action.kind().into()).or_default() += 1;
        self.lines.push(action.describe());
    }
}

pub fn hash_of(text: &str) -> String {
    use std::fmt::Write;
    let digest = Sha256::digest(plan::normalise(text).as_bytes());
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn absolute(dir: &Path, relative: &str) -> PathBuf {
    relative
        .split('/')
        .fold(dir.to_path_buf(), |p, s| p.join(s))
}

fn posix(relative: &Path) -> String {
    relative
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

pub fn resolve_dir(dir: Option<&str>) -> PathBuf {
    let cwd = std::env::current_dir().unwrap_or_default();
    let joined = cwd.join(dir.unwrap_or("studio"));
    std::path::absolute(&joined).unwrap_or(joined)
}

// --- target ------------------------------------------------------------------------

fn is_playtest(s: &StudioSession) -> bool {
    s.identity
        .context
        .as_deref()
        .is_some_and(|c| c.starts_with("playtest"))
}

/// The edit session a sync runs against: named, active, or the only one.
pub async fn target_session(
    bridge: &Arc<StudioBridge>,
    studio_id: Option<&str>,
) -> Result<StudioSession> {
    let view = bridge.sessions().await?;
    let session = match (studio_id, &view.active_id) {
        (Some(id), _) => view
            .list
            .iter()
            .find(|s| s.identity.studio_id == id)
            .cloned(),
        (None, Some(active)) => view
            .list
            .iter()
            .find(|s| &s.identity.studio_id == active)
            .cloned(),
        (None, None) => {
            let edits: Vec<&StudioSession> = view.list.iter().filter(|s| !is_playtest(s)).collect();
            (edits.len() == 1).then(|| edits[0].clone())
        }
    };
    let Some(session) = session else {
        if view.list.is_empty() {
            return Err(ToolError::hint(
                "NO_STUDIO",
                "No Studio is connected.",
                "Open Studio with the plugin enabled.",
            ));
        }
        return Err(ToolError::hint(
            "AMBIGUOUS_STUDIO",
            "Several Studio windows are connected and none is chosen.",
            "Pass `studioId` (see list_studios) or call set_active_studio.",
        ));
    };
    if is_playtest(&session) {
        return Err(ToolError::hint(
            "WRONG_CONTEXT",
            "That is a running playtest; anything synced into it is discarded on Stop.",
            "Pass the edit session's studioId (see list_studios).",
        ));
    }
    Ok(session)
}

// --- the run -------------------------------------------------------------------------

static LOCKS: LazyLock<Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>> =
    LazyLock::new(Default::default);

/// One run at a time per folder, so `watch` and a manual call never interleave.
fn lock_for(dir: &Path) -> Arc<tokio::sync::Mutex<()>> {
    LOCKS.lock().entry(dir.to_path_buf()).or_default().clone()
}

#[derive(Deserialize, Default)]
struct ReadItem {
    path: String,
    source: Option<String>,
    revision: Option<String>,
    #[serde(rename = "className")]
    class_name: Option<String>,
    message: Option<String>,
}

#[derive(Deserialize, Default)]
struct ApplyResult {
    #[serde(default)]
    ok: bool,
    path: Option<String>,
    revision: Option<String>,
    code: Option<String>,
    message: Option<String>,
}

impl ApplyResult {
    fn reason(&self) -> String {
        format!(
            "{}: {}",
            self.code.as_deref().unwrap_or("undefined"),
            self.message.as_deref().unwrap_or("undefined")
        )
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ApplyResponse {
    #[serde(default)]
    writes: Vec<ApplyResult>,
    #[serde(default)]
    creates: Vec<ApplyResult>,
    #[serde(default)]
    deletes: Vec<ApplyResult>,
    #[serde(default)]
    moves: Vec<ApplyResult>,
    undo_step: Option<String>,
}

async fn read_studio(
    bridge: &Arc<StudioBridge>,
    studio: &str,
    paths: &[String],
    quiet: bool,
) -> Result<HashMap<String, ReadItem>> {
    let mut out = HashMap::new();
    for chunk in paths.chunks(BATCH_PATHS) {
        let r = bridge
            .call(
                "sync.read",
                json!({ "paths": chunk, "quiet": quiet }),
                Some(studio),
                Some(60_000.0),
            )
            .await?;
        let items: Vec<ReadItem> =
            serde_json::from_value(r.get("items").cloned().unwrap_or(json!([])))
                .unwrap_or_default();
        for item in items {
            out.insert(item.path.clone(), item);
        }
    }
    Ok(out)
}

fn assert_place(options: &SyncOptions, manifest: &Manifest, session: &StudioSession) -> Result<()> {
    let (Some(stored), place) = (
        manifest.place_id.filter(|p| *p != 0),
        session.identity.place_id,
    ) else {
        return Ok(());
    };
    if place != 0 && stored != place && !options.rebind {
        return Err(ToolError::hint(
            "PLACE_MISMATCH",
            format!(
                "{} is synced with place {stored} ({}), not {place} ({}).",
                options.dir.display(),
                manifest.place_name.as_deref().unwrap_or("unnamed"),
                session.identity.place_name
            ),
            "Use a different `dir` for this place. Pass `rebind: true` only if this folder really should follow the new place.",
        ));
    }
    Ok(())
}

async fn scan_studio(
    bridge: &Arc<StudioBridge>,
    studio: &str,
    roots: Option<&Vec<String>>,
    revisions: bool,
    quiet: bool,
) -> Result<ScanResult> {
    let r = bridge
        .call(
            "sync.scan",
            json!({ "roots": roots, "revisions": revisions, "quiet": quiet }),
            Some(studio),
            Some(120_000.0),
        )
        .await?;
    serde_json::from_value(r)
        .map_err(|e| ToolError::new("PLUGIN_ERROR", format!("Unexpected sync.scan reply: {e}")))
}

/// One sync: scan both sides, plan, read what the plan needs, apply (or report).
/// Hands the check's findings to Studio's Script Analysis for `files` (file, Studio path),
/// each with the text it was checked against, so a script edited since shows nothing stale.
pub async fn publish_analysis(
    bridge: &Arc<StudioBridge>,
    studio_id: &str,
    result: &check::CheckResult,
    files: &[(String, String)],
) {
    if result.tool.is_empty() || files.is_empty() {
        return;
    }
    let items: Vec<Value> = files
        .iter()
        .filter_map(|(file, path)| {
            let source = result.sources.get(file)?;
            let diagnostics: Vec<Value> = check::for_studio(result, file)
                .into_iter()
                .map(|d| {
                    json!({
                        "line": d.line,
                        "col": d.col,
                        "endCol": d.end_col.max(d.col),
                        "code": d.rule,
                        "message": d.message,
                        "severity": if d.rule == "TypeError" { "Error" } else { "Warning" },
                        "href": d.href,
                    })
                })
                .collect();
            Some(json!({ "path": path, "source": source, "diagnostics": diagnostics }))
        })
        .collect();
    if !items.is_empty() {
        let _ = bridge
            .call(
                "analysis.publish",
                json!({ "items": items }),
                Some(studio_id),
                Some(10_000.0),
            )
            .await;
    }
}

/// The Studio path of each file whose text is what Studio has, per the manifest.
pub fn in_step(
    manifest: &Manifest,
    result: &check::CheckResult,
    files: &[String],
) -> Vec<(String, String)> {
    files
        .iter()
        .filter_map(|f| {
            let entry = manifest.files.get(f)?;
            let source = result.sources.get(f)?;
            (entry.hash == hash_of(source) && !entry.path.is_empty())
                .then(|| (f.clone(), entry.path.clone()))
        })
        .collect()
}

/// Luau check over the folder's script files (or just `only`), without syncing.
/// Findings for scripts in step with Studio also reach its Script Analysis.
pub async fn run_check(
    bridge: &Arc<StudioBridge>,
    studio_id: Option<&str>,
    dir: &Path,
    only: Option<&[String]>,
    mode: check::Mode,
) -> Result<Option<check::CheckResult>> {
    let disk = scan_disk(dir, true).await?;
    let mut files: Vec<String> = match only {
        Some(list) => list
            .iter()
            .map(|f| f.replace('\\', "/"))
            .filter(|f| disk.scripts.contains_key(f))
            .collect(),
        None => disk.scripts.keys().cloned().collect(),
    };
    files.sort();
    let result = check::check(
        dir,
        &files,
        &disk.scripts,
        if mode == check::Mode::Off {
            check::Mode::Default
        } else {
            mode
        },
    )
    .await;
    if let Some(r) = &result
        && let Some(manifest) = load_manifest(dir).await
        && let Ok(session) = target_session(bridge, studio_id).await
        && manifest.place_id == Some(session.identity.place_id)
    {
        publish_analysis(
            bridge,
            &session.identity.studio_id,
            r,
            &in_step(&manifest, r, &files),
        )
        .await;
    }
    Ok(result)
}

pub async fn run_sync(bridge: &Arc<StudioBridge>, options: &SyncOptions) -> Result<SyncReport> {
    let lock = lock_for(&options.dir);
    let _guard = lock.lock().await;
    sync_once(bridge, options).await
}

const LABELS: [(&str, &str); 9] = [
    ("push", "written to Studio"),
    ("pull", "written to disk"),
    ("create-studio", "created in Studio"),
    ("create-disk", "created on disk"),
    ("delete-studio", "deleted in Studio"),
    ("delete-disk", "moved to .rbx-sync/trash"),
    ("move-studio", "moved in Studio"),
    ("move-disk", "moved on disk"),
    ("export", "build files updated from Studio"),
];

fn label(kind: &str) -> Option<&'static str> {
    LABELS.iter().find(|(k, _)| *k == kind).map(|(_, l)| *l)
}

/// One line for the whole run, e.g. "3 written to Studio, 1 created on disk".
pub fn summarise(report: &SyncReport) -> String {
    let mut parts: Vec<String> = LABELS
        .iter()
        .filter_map(|(kind, text)| {
            report
                .counts
                .get(*kind)
                .filter(|c| **c > 0)
                .map(|c| format!("{c} {text}"))
        })
        .collect();
    if !report.builds.is_empty() {
        parts.push(format!(
            "{} {}",
            report.builds.len(),
            if report.dry_run { "to build" } else { "built" }
        ));
    }
    if !report.conflicts.is_empty() {
        parts.push(format!(
            "{} conflict{}",
            report.conflicts.len(),
            if report.conflicts.len() == 1 { "" } else { "s" }
        ));
    }
    if !report.failures.is_empty() {
        parts.push(format!("{} failed", report.failures.len()));
    }
    if parts.is_empty() {
        "nothing to do".into()
    } else {
        parts.join(", ")
    }
}

fn run_stamp() -> String {
    crate::tools::iso(crate::protocol::now_ms()).replace([':', '.'], "-")
}

fn depth_of(file: &str) -> usize {
    file.split('/').count()
}

fn is_init(file: &str) -> bool {
    plan::class_from_file(file.rsplit('/').next().unwrap_or("")).is_some_and(|c| c.init)
}

async fn sync_once(bridge: &Arc<StudioBridge>, options: &SyncOptions) -> Result<SyncReport> {
    let dir = &options.dir;
    let (direction, prefer, quiet) = (options.direction, options.prefer, options.quiet);
    let session = target_session(bridge, options.studio_id.as_deref()).await?;
    let studio_id = session.identity.studio_id.clone();
    let mut manifest = load_manifest(dir).await.unwrap_or_default();
    assert_place(options, &manifest, &session)?;

    let roots = options.roots.clone().or(manifest.roots.clone());
    let scan = scan_studio(bridge, &studio_id, roots.as_ref(), true, quiet).await?;
    let studio = plan::layout(&scan);
    let mut disk = scan_disk(dir, false).await?;
    let in_scope = |p: &str| {
        scan.roots
            .iter()
            .any(|r| p == r || p.starts_with(&format!("{r}.")))
    };
    // Files outside the roots are left alone, as scripts are.
    let root_dirs: Vec<String> = scan
        .roots
        .iter()
        .map(|r| {
            studio.dir_of.get(r).cloned().unwrap_or_else(|| {
                r.split('.')
                    .map(|n| plan::encode_name(n, false))
                    .collect::<Vec<_>>()
                    .join("/")
            })
        })
        .collect();
    let under_roots = |f: &str| root_dirs.iter().any(|r| f.starts_with(&format!("{r}/")));
    disk.scripts.retain(|f, _| under_roots(f));
    disk.builds.retain(|f, _| under_roots(f));

    let planned = plan::plan(plan::PlanInput {
        manifest: &manifest,
        studio: &studio,
        disk: &disk.scripts,
        in_scope: &in_scope,
        direction,
        prefer,
    });
    let mut report = SyncReport::new(dir, &session.identity.place_name);
    report.dry_run = options.dry_run;
    report.held = planned.held.iter().map(Action::describe).collect();
    report.file_synced = studio.file_synced.clone();

    // A run deleting most of what it tracks is far likelier a wrong dir than intent.
    let deletions = planned
        .actions
        .iter()
        .filter(|a| matches!(a, Action::DeleteDisk { .. } | Action::DeleteStudio { .. }))
        .count();
    let tracked = manifest.files.len();
    if deletions > MASS_DELETE
        && deletions * 2 > tracked
        && !options.confirm_deletes
        && !options.dry_run
    {
        return Err(ToolError::hint(
            "MASS_DELETE",
            format!("This sync would delete {deletions} of the {tracked} scripts it tracks."),
            "Check `dir` and `roots` with op=\"status\". If the deletions are intended, pass `confirmDeletes: true`.",
        ));
    }

    // Content ---------------------------------------------------------------
    let mut move_source: HashMap<String, String> = HashMap::new();
    for a in planned.actions.iter().chain(&planned.held) {
        if let Action::MoveDisk {
            file, from_file, ..
        } = a
        {
            move_source.insert(file.clone(), from_file.clone());
        }
    }
    let mut disk_text: HashMap<String, String> = HashMap::new();
    macro_rules! read_disk {
        ($file:expr) => {{
            let file: &str = $file;
            if !disk_text.contains_key(file) {
                let source = move_source
                    .get(file)
                    .cloned()
                    .unwrap_or_else(|| file.to_string());
                let text = read_text(dir, &source).await?;
                disk_text.insert(file.to_string(), text);
            }
            disk_text[file].clone()
        }};
    }

    let mut needs: Vec<String> = Vec::new();
    for a in &planned.actions {
        if let Action::Pull { path, .. }
        | Action::CreateDisk { path, .. }
        | Action::Merge { path, .. }
        | Action::Adopt { path, .. } = a
            && !needs.contains(path)
        {
            needs.push(path.clone());
        }
    }
    let studio_text = read_studio(bridge, &studio_id, &needs, quiet).await?;
    let remembered = manifest.conflicts.clone();
    let mut conflicts_now: BTreeMap<String, (String, String, String)> = BTreeMap::new();
    let mut disk_seen: HashMap<String, String> = HashMap::new();
    let mut settled: Vec<Action> = Vec::new();
    let mut recorded: Vec<(String, ManifestEntry)> = Vec::new();

    for action in planned.actions {
        let (file, path, class, adopt) = match &action {
            Action::Merge {
                file,
                path,
                class_name,
                ..
            } => (file.clone(), path.clone(), class_name.clone(), false),
            Action::Adopt {
                file,
                path,
                class_name,
                ..
            } => (file.clone(), path.clone(), class_name.clone(), true),
            _ => {
                settled.push(action);
                continue;
            }
        };
        let read = studio_text.get(&path);
        let Some(source) = read.and_then(|r| r.source.as_ref()) else {
            report.fail(
                &file,
                read.and_then(|r| r.message.clone())
                    .unwrap_or_else(|| "could not be read from Studio".into()),
            );
            continue;
        };
        let revision = read.and_then(|r| r.revision.clone()).unwrap_or_default();
        let on_disk = read_disk!(&file);
        let in_studio = plan::normalise(source);
        let memory = remembered.get(&file);
        let studio_moved = memory.is_some_and(|m| revision != m.studio);
        let disk_moved = memory.is_some_and(|m| hash_of(&on_disk) != m.disk);
        let push = Action::Push {
            file: file.clone(),
            path: path.clone(),
            revision: revision.clone(),
            class_name: class.clone(),
        };
        let pull = Action::Pull {
            file: file.clone(),
            path: path.clone(),
            revision: revision.clone(),
            class_name: class.clone(),
        };
        if on_disk == in_studio {
            recorded.push((
                file.clone(),
                ManifestEntry {
                    path,
                    class_name: class,
                    revision,
                    hash: hash_of(&on_disk),
                },
            ));
        } else if memory.is_some() && disk_moved && !studio_moved && direction != Direction::Pull {
            settled.push(push);
        } else if direction != Direction::Push
            && ((memory.is_some() && studio_moved && !disk_moved) || prefer == Some(Prefer::Studio))
        {
            disk_seen.insert(file.clone(), hash_of(&on_disk));
            settled.push(pull);
        } else if prefer == Some(Prefer::Disk) && direction != Direction::Pull {
            settled.push(push);
        } else {
            conflicts_now.insert(
                file.clone(),
                (revision.clone(), hash_of(&on_disk), in_studio),
            );
            settled.push(Action::Conflict {
                file: file.clone(),
                path: Some(path),
                reason: format!(
                    "{}. Studio's version: {STATE_DIR}/conflicts/{file}. Edit the file to the merged text (or fix it in Studio) and sync again.",
                    if adopt {
                        "exists in both places with different text, and sync has no record of either"
                    } else {
                        "changed in both Studio and on disk since the last sync"
                    }
                ),
            });
        }
    }
    for a in &settled {
        if let Action::Conflict { file, path, reason } = a {
            report.conflicts.push(Conflict {
                file: file.clone(),
                path: path.clone(),
                reason: reason.clone(),
            });
        }
    }
    let mut work: Vec<Action> = settled
        .into_iter()
        .filter(|a| !matches!(a, Action::Conflict { .. }))
        .collect();

    // Luau check on the text about to reach Studio; syntax errors are held back.
    let outgoing: Vec<String> = work
        .iter()
        .filter_map(|a| match a {
            Action::Push { file, .. } | Action::CreateStudio { file } => Some(file.clone()),
            _ => None,
        })
        .collect();
    if options.check != check::Mode::Off && !outgoing.is_empty() {
        // New scripts go into the sourcemap first, so requires of them resolve.
        let mut ahead = manifest.clone();
        for file in &outgoing {
            if !ahead.files.contains_key(file)
                && let Some(parsed) = plan::class_from_file(file.rsplit('/').next().unwrap_or(file))
            {
                ahead.files.insert(
                    file.clone(),
                    ManifestEntry {
                        path: String::new(),
                        class_name: parsed.class_name.to_string(),
                        revision: String::new(),
                        hash: String::new(),
                    },
                );
            }
        }
        write_sourcemap(dir, &ahead, &scan).await;
        report.check = check::check(dir, &outgoing, &disk.scripts, options.check).await;
        if options.block_syntax
            && !options.dry_run
            && let Some(result) = &report.check
        {
            let bad: HashMap<String, String> = result
                .syntax_errors()
                .into_iter()
                .map(|(f, d)| (f.to_string(), format!("{}:{} {}", d.line, d.col, d.message)))
                .collect();
            // A held-back init script holds back the new scripts inside its folder too.
            let bad_folders: Vec<String> = bad
                .keys()
                .filter(|f| is_init(f))
                .filter_map(|f| f.rsplit_once('/').map(|(d, _)| format!("{d}/")))
                .collect();
            work.retain(|a| {
                let file = match a {
                    Action::Push { file, .. } | Action::CreateStudio { file } => file,
                    _ => return true,
                };
                if let Some(why) = bad.get(file) {
                    report.fail(file, format!("not sent to Studio: syntax error at {why}. Fix the file and sync again."));
                    return false;
                }
                if matches!(a, Action::CreateStudio { .. }) && bad_folders.iter().any(|d| file.starts_with(d.as_str())) {
                    report.fail(file, "not sent to Studio: its folder's init script has a syntax error.");
                    return false;
                }
                true
            });
        }
    }

    if options.dry_run {
        for a in &work {
            report.tally(a);
        }
        if options.builds {
            sync_builds(
                bridge,
                &studio_id,
                &mut manifest,
                &disk,
                &studio,
                &mut report,
                options,
                None,
            )
            .await;
        }
        return Ok(report);
    }

    let run = run_stamp();
    let mut touched: Vec<String> = Vec::new();

    // 1. Files renamed on disk to follow Studio, first: later steps read them there.
    for a in &work {
        let Action::MoveDisk {
            file,
            from_file,
            path,
            revision,
            hash,
            class_name,
        } = a
        else {
            continue;
        };
        if tokio::fs::metadata(absolute(dir, file)).await.is_ok() {
            report.fail(file, format!("a file is already there, so {from_file} was not moved; sync again once it is gone"));
            continue;
        }
        let target = absolute(dir, file);
        let moved = async {
            if let Some(parent) = target.parent() {
                tokio::fs::create_dir_all(parent).await?;
            }
            tokio::fs::rename(absolute(dir, from_file), &target).await
        }
        .await;
        match moved {
            Ok(()) => {
                HASH_CACHE.lock().remove(&absolute(dir, from_file));
                move_source.remove(file);
                manifest.files.remove(from_file);
                manifest.files.insert(
                    file.clone(),
                    ManifestEntry {
                        path: path.clone(),
                        class_name: class_name.clone(),
                        revision: revision.clone(),
                        hash: hash.clone(),
                    },
                );
                touched.push(from_file.clone());
                report.tally(a);
            }
            Err(e) => report.fail(file, format!("could not move from {from_file}: {e}")),
        }
    }

    // 2. Studio: structure and text in batches, each checked against its revision.
    let init_class_of = |folder: &str| -> Option<&'static str> {
        disk.scripts.keys().find_map(|f| {
            let rest = f.strip_prefix(&format!("{folder}/"))?;
            if rest.contains('/') {
                return None;
            }
            plan::class_from_file(rest)
                .filter(|c| c.init)
                .map(|c| c.class_name)
        })
    };
    let mut placements: HashMap<String, std::result::Result<plan::Placement, String>> =
        HashMap::new();
    let mut creates: Vec<(Action, Value, String, &'static str)> = Vec::new();
    let mut moves: Vec<(Action, Value)> = Vec::new();
    let mut deletes: Vec<(Action, Value)> = Vec::new();
    let mut writes: Vec<(Action, Value, String)> = Vec::new();

    for a in &work {
        match a {
            Action::CreateStudio { file } | Action::MoveStudio { file, .. } => {
                let where_ = placements
                    .entry(file.clone())
                    .or_insert_with(|| plan::placement_of(file, &studio, &init_class_of))
                    .clone();
                let where_ = match where_ {
                    Ok(w) => w,
                    Err(e) => {
                        report.fail(file, e);
                        continue;
                    }
                };
                let parents: Vec<Value> = where_
                    .parents
                    .iter()
                    .map(|(n, c)| json!({ "name": n, "className": c }))
                    .collect();
                let mut item = Map::new();
                if let Some(p) = &where_.parent_path {
                    item.insert("parentPath".into(), json!(p));
                }
                item.insert("parents".into(), json!(parents));
                item.insert("name".into(), json!(where_.name));
                if let Action::MoveStudio { path, revision, .. } = a {
                    item.insert("path".into(), json!(path));
                    item.insert("revision".into(), json!(revision));
                    moves.push((a.clone(), Value::Object(item)));
                } else {
                    let text = read_disk!(file);
                    item.insert("className".into(), json!(where_.class_name));
                    item.insert("source".into(), json!(text));
                    creates.push((a.clone(), Value::Object(item), text, where_.class_name));
                }
            }
            Action::DeleteStudio { path, revision, .. } => {
                deletes.push((a.clone(), json!({ "path": path, "revision": revision })))
            }
            Action::Push {
                file,
                path,
                revision,
                ..
            } => {
                let text = read_disk!(file);
                writes.push((
                    a.clone(),
                    json!({ "path": path, "source": text, "revision": revision }),
                    text,
                ));
            }
            _ => {}
        }
    }
    // Outer scripts first, so a new folder's init script exists before its children.
    creates.sort_by(|x, y| {
        depth_of(x.0.file())
            .cmp(&depth_of(y.0.file()))
            .then(is_init(y.0.file()).cmp(&is_init(x.0.file())))
    });

    if !creates.is_empty() || !moves.is_empty() || !deletes.is_empty() {
        let r = bridge
            .call(
                "sync.apply",
                json!({
                    "creates": creates.iter().map(|c| &c.1).collect::<Vec<_>>(),
                    "moves": moves.iter().map(|m| &m.1).collect::<Vec<_>>(),
                    "deletes": deletes.iter().map(|d| &d.1).collect::<Vec<_>>(),
                    "quiet": quiet,
                }),
                Some(&studio_id),
                Some(120_000.0),
            )
            .await?;
        let r: ApplyResponse = serde_json::from_value(r).unwrap_or_default();
        report.undo_step = r.undo_step.clone();
        for (result, (action, _, text, class)) in r.creates.iter().zip(&creates) {
            match (&result.path, result.ok) {
                (Some(path), true) => {
                    manifest.files.insert(
                        action.file().to_string(),
                        ManifestEntry {
                            path: path.clone(),
                            class_name: class.to_string(),
                            revision: result.revision.clone().unwrap_or_default(),
                            hash: hash_of(text),
                        },
                    );
                    report.pushed.push(action.file().to_string());
                    report.tally(action);
                }
                _ => report.fail(action.file(), result.reason()),
            }
        }
        for (result, (action, _)) in r.moves.iter().zip(&moves) {
            let Action::MoveStudio {
                file,
                from_file,
                revision,
                hash,
                class_name,
                ..
            } = action
            else {
                continue;
            };
            match (&result.path, result.ok) {
                (Some(path), true) => {
                    manifest.files.remove(from_file);
                    manifest.files.insert(
                        file.clone(),
                        ManifestEntry {
                            path: path.clone(),
                            class_name: class_name.clone(),
                            revision: revision.clone(),
                            hash: hash.clone(),
                        },
                    );
                    report.tally(action);
                }
                _ => report.fail(file, result.reason()),
            }
        }
        for (result, (action, _)) in r.deletes.iter().zip(&deletes) {
            if result.ok {
                manifest.files.remove(action.file());
                report.tally(action);
            } else {
                report.fail(action.file(), result.reason());
            }
        }
    }

    // Writes, batched by size.
    let mut batch: Vec<&(Action, Value, String)> = Vec::new();
    let mut bytes = 0;
    let mut flush_points: Vec<Vec<&(Action, Value, String)>> = Vec::new();
    for w in &writes {
        if !batch.is_empty() && (bytes + w.2.len() > BATCH_BYTES || batch.len() >= BATCH_PATHS) {
            flush_points.push(std::mem::take(&mut batch));
            bytes = 0;
        }
        bytes += w.2.len();
        batch.push(w);
    }
    if !batch.is_empty() {
        flush_points.push(batch);
    }
    for chunk in flush_points {
        let items: Vec<&Value> = chunk.iter().map(|w| &w.1).collect();
        let r = bridge
            .call(
                "sync.apply",
                json!({ "writes": items, "quiet": quiet }),
                Some(&studio_id),
                Some(120_000.0),
            )
            .await?;
        let r: ApplyResponse = serde_json::from_value(r).unwrap_or_default();
        for (result, (action, _, text)) in r.writes.iter().zip(chunk) {
            let Action::Push {
                file,
                path,
                class_name,
                ..
            } = action
            else {
                continue;
            };
            if !result.ok {
                if result.code.as_deref() == Some("STALE_SCRIPT") {
                    report.conflicts.push(Conflict {
                        file: file.clone(),
                        path: Some(path.clone()),
                        reason: "changed in Studio while syncing".into(),
                    });
                } else {
                    report.fail(file, result.reason());
                }
                continue;
            }
            manifest.files.insert(
                file.clone(),
                ManifestEntry {
                    path: path.clone(),
                    class_name: class_name.clone(),
                    revision: result.revision.clone().unwrap_or_default(),
                    hash: hash_of(text),
                },
            );
            report.pushed.push(file.clone());
            report.tally(action);
        }
    }

    // 3. Disk: Studio's text into files, checked against the hash the plan saw.
    for a in &work {
        let (file, path, class, create) = match a {
            Action::Pull {
                file,
                path,
                class_name,
                ..
            } => (file, path, class_name, false),
            Action::CreateDisk {
                file,
                path,
                class_name,
                ..
            } => (file, path, class_name, true),
            _ => continue,
        };
        let read = studio_text.get(path);
        let (Some(source), Some(revision)) = (
            read.and_then(|r| r.source.as_ref()),
            read.and_then(|r| r.revision.as_ref()),
        ) else {
            report.fail(
                file,
                read.and_then(|r| r.message.clone())
                    .unwrap_or_else(|| "could not be read from Studio".into()),
            );
            continue;
        };
        // Re-read now: an editor may have saved in between.
        let expected = disk_seen.get(file).cloned().or_else(|| {
            (!create)
                .then(|| manifest.files.get(file).map(|e| e.hash.clone()))
                .flatten()
        });
        let current = read_text(dir, file).await.ok().map(|t| hash_of(&t));
        let overwrites = if create {
            current.is_some()
        } else {
            current.is_some() && current != expected
        };
        if overwrites && prefer != Some(Prefer::Studio) {
            report.conflicts.push(Conflict {
                file: file.clone(),
                path: Some(path.clone()),
                reason: "changed on disk while syncing".into(),
            });
            continue;
        }
        match write_text(dir, file, source).await {
            Ok(()) => {
                manifest.files.insert(
                    file.clone(),
                    ManifestEntry {
                        path: path.clone(),
                        class_name: read
                            .and_then(|r| r.class_name.clone())
                            .unwrap_or_else(|| class.clone()),
                        revision: revision.clone(),
                        hash: hash_of(source),
                    },
                );
                report.tally(a);
            }
            Err(e) => report.fail(file, e.to_string()),
        }
    }
    for (file, entry) in recorded {
        manifest.files.insert(file, entry);
    }
    for a in &work {
        match a {
            Action::DeleteDisk { file, .. } => match trash(dir, file, &run).await {
                Ok(()) => {
                    manifest.files.remove(file);
                    touched.push(file.clone());
                    report.tally(a);
                }
                Err(e) => report.fail(file, e.to_string()),
            },
            Action::Forget { file } => {
                manifest.files.remove(file);
            }
            _ => {}
        }
    }
    prune_empty(dir, &touched).await;

    // 4. Build files, both ways.
    if options.builds {
        sync_builds(
            bridge,
            &studio_id,
            &mut manifest,
            &disk,
            &studio,
            &mut report,
            options,
            None,
        )
        .await;
    }

    // 5. Conflicts: remember this run's with Studio's side beside them; forget settled ones.
    let state = dir.join(STATE_DIR);
    let mut new_conflicts: Vec<String> = conflicts_now
        .keys()
        .filter(|f| !remembered.contains_key(*f))
        .cloned()
        .collect();
    let mut next: BTreeMap<String, ConflictMemory> = BTreeMap::new();
    for (file, (studio_rev, disk_hash, text)) in &conflicts_now {
        next.insert(
            file.clone(),
            ConflictMemory {
                studio: studio_rev.clone(),
                disk: disk_hash.clone(),
            },
        );
        let _ = write_text(&state, &format!("conflicts/{file}"), text).await;
    }
    for (file, (studio_hash, disk_hash, text)) in &report.build_conflicts {
        next.insert(
            file.clone(),
            ConflictMemory {
                studio: studio_hash.clone(),
                disk: disk_hash.clone(),
            },
        );
        if !remembered.contains_key(file) {
            new_conflicts.push(file.clone());
        }
        let _ = write_text(&state, &format!("conflicts/{file}"), text).await;
    }
    if !options.builds {
        for (file, memory) in &remembered {
            if file.ends_with(BUILD_SUFFIX) {
                next.insert(file.clone(), memory.clone());
            }
        }
    }
    for file in remembered.keys() {
        if !next.contains_key(file) {
            let _ = tokio::fs::remove_file(absolute(&state.join("conflicts"), file)).await;
        }
    }
    manifest.conflicts = next;
    manifest.place_id = Some(session.identity.place_id);
    manifest.place_name = Some(session.identity.place_name.clone());
    if options.roots.is_some() {
        manifest.roots = options.roots.clone();
    }
    save_manifest(dir, &manifest).await?;
    write_sourcemap(dir, &manifest, &scan).await;
    if let Some(result) = &report.check {
        publish_analysis(
            bridge,
            &studio_id,
            result,
            &in_step(&manifest, result, &report.pushed),
        )
        .await;
    }

    let disk_side: Vec<String> = ["pull", "create-disk", "delete-disk", "move-disk"]
        .iter()
        .filter_map(|k| {
            report
                .counts
                .get(*k)
                .filter(|c| **c > 0)
                .map(|c| format!("{c} {}", label(k).unwrap_or(k)))
        })
        .collect();
    if !disk_side.is_empty() || !new_conflicts.is_empty() {
        let mut lines: Vec<Value> = Vec::new();
        if !disk_side.is_empty() {
            let base = dir
                .file_name()
                .map(|f| f.to_string_lossy().into_owned())
                .unwrap_or_default();
            lines.push(json!({ "level": "ok", "message": format!("sync to files: {}", disk_side.join(", ")), "detail": base }));
        }
        // Once per conflict, not once per run.
        for c in report
            .conflicts
            .iter()
            .filter(|c| new_conflicts.contains(&c.file))
            .take(5)
        {
            lines.push(json!({ "level": "warn", "message": format!("sync conflict: {}", c.file), "detail": "changed on both sides; see .rbx-sync/conflicts" }));
        }
        if !lines.is_empty() {
            let _ = bridge
                .call(
                    "sync.log",
                    json!({ "lines": lines }),
                    Some(&studio_id),
                    Some(5_000.0),
                )
                .await;
        }
    }
    report.new_conflicts = new_conflicts;
    Ok(report)
}

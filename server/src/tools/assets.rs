//! The `assets` tool: the store, uploads, sharing and publishing.

use super::{arr_of, call, disp, str_of, strs, u64_of};
use crate::cloud::{self, credentials, live};
use crate::errors::{Result, ToolError};
use crate::format::{PageMeta, ToolResult, error_text, json, table, text};
use crate::tool::{Ctx, Tool, define, spec};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

const TOOLBOX_SEARCH: &str = "https://apis.roblox.com/toolbox-service/v1/marketplace";
const TOOLBOX_DETAILS: &str = "https://apis.roblox.com/toolbox-service/v1/items/details";
const MAX_PAGES: usize = 4;

#[derive(Default)]
struct StoreFilters {
    exclude_scripts: bool,
    max_triangles: Option<u64>,
    verified_only: bool,
    free_only: bool,
    min_votes: Option<u64>,
}

struct Found {
    items: Vec<Value>,
    scanned: usize,
    total: Option<u64>,
}

/// Creator Store search; filtering and ranking happen here because the API ignores its own.
async fn search_store(
    keyword: &str,
    category: &str,
    limit: usize,
    f: &StoreFilters,
) -> Result<Found> {
    let category_id = match category {
        "decal" => 13,
        "mesh" => 40,
        "audio" => 3,
        _ => 10,
    };
    let client = cloud::client();
    let mut kept: Vec<Value> = Vec::new();
    let mut cursor = String::new();
    let mut scanned = 0;
    let mut total = None;
    for _ in 0..MAX_PAGES {
        if kept.len() >= limit {
            break;
        }
        let mut request = client
            .get(format!("{TOOLBOX_SEARCH}/{category_id}"))
            .query(&[("keyword", keyword), ("limit", "30")]);
        if !cursor.is_empty() {
            request = request.query(&[("cursor", &cursor)]);
        }
        let found = request
            .timeout(Duration::from_secs(15))
            .send()
            .await
            .map_err(ToolError::internal)?;
        if !found.status().is_success() {
            return Err(ToolError::internal(format!(
                "Creator Store search failed ({}). Roblox may be rate-limiting.",
                found.status().as_u16()
            )));
        }
        let results: Value = found.json().await.map_err(ToolError::internal)?;
        total = total.or_else(|| results.get("totalResults").and_then(Value::as_u64));
        let ids: Vec<String> = arr_of(&results, "data")
            .iter()
            .filter_map(|d| d.get("id"))
            .map(|id| disp(Some(id)))
            .collect();
        if ids.is_empty() {
            break;
        }
        scanned += ids.len();
        let detailed = client
            .get(TOOLBOX_DETAILS)
            .query(&[("assetIds", ids.join(","))])
            .timeout(Duration::from_secs(15))
            .send()
            .await
            .map_err(ToolError::internal)?;
        if !detailed.status().is_success() {
            return Err(ToolError::internal(format!(
                "Could not read asset details ({}).",
                detailed.status().as_u16()
            )));
        }
        let payload: Value = detailed.json().await.map_err(ToolError::internal)?;
        for entry in arr_of(&payload, "data") {
            let b = |p: &str| entry.pointer(p).and_then(Value::as_bool);
            if f.exclude_scripts && b("/asset/hasScripts") == Some(true) {
                continue;
            }
            if f.verified_only && b("/creator/isVerifiedCreator") != Some(true) {
                continue;
            }
            if f.free_only && b("/fiatProduct/isFree") == Some(false) {
                continue;
            }
            if let Some(min) = f.min_votes
                && entry
                    .pointer("/voting/voteCount")
                    .and_then(Value::as_u64)
                    .unwrap_or(0)
                    < min
            {
                continue;
            }
            if let Some(max) = f.max_triangles
                && entry
                    .pointer("/asset/modelTechnicalDetails/objectMeshSummary/triangles")
                    .and_then(Value::as_u64)
                    .is_some_and(|t| t > max)
            {
                continue;
            }
            kept.push(entry.clone());
        }
        cursor = str_of(&results, "nextPageCursor").unwrap_or("").to_string();
        if cursor.is_empty() {
            break;
        }
    }
    // Approval weighted by votes: 100% of two voters must not outrank 82% of five thousand.
    let score = |e: &Value| {
        let percent = e
            .pointer("/voting/upVotePercent")
            .and_then(Value::as_f64)
            .unwrap_or(50.0);
        let votes = e
            .pointer("/voting/voteCount")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        50.0 + (percent - 50.0) * (votes / (votes + 50.0))
    };
    kept.sort_by(|x, y| score(y).total_cmp(&score(x)));
    kept.truncate(limit);
    Ok(Found {
        items: kept,
        scanned,
        total,
    })
}

#[derive(Deserialize, Serialize, JsonSchema, PartialEq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum AssetOp {
    Search,
    Peek,
    Insert,
    Bake,
    Upload,
    Grant,
    Publish,
    Quota,
}

#[derive(Deserialize, Serialize, JsonSchema, Clone, Copy)]
enum UploadType {
    Audio,
    Decal,
    Model,
    Video,
}

#[derive(Deserialize, Serialize, JsonSchema, Clone, Copy, PartialEq)]
enum Subject {
    Universe,
    User,
    Group,
}

#[derive(Deserialize, Serialize, JsonSchema, Default, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Category {
    #[default]
    Model,
    Decal,
    Mesh,
    Audio,
}

#[derive(Deserialize, Serialize, JsonSchema, Default, Clone, Copy)]
enum AudioType {
    #[default]
    SoundEffect,
    Music,
}

fn d8u() -> usize {
    8
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct AssetArgs {
    /// 'search' finds assets, 'peek' shows what is inside one without inserting it, 'insert' adds one to the place, 'bake' makes in-memory mesh and image data replicate, 'upload' sends a local file to Roblox, 'grant' shares one you own with another game or person, 'publish' saves the open place, or a place file, to Roblox.
    op: AssetOp,
    /// upload/publish: path to the file on disk. Omit on `publish` to save the place open in Studio, on `upload` to only check the credentials.
    file: Option<String>,
    /// upload only: public description. Moderated.
    description: Option<String>,
    /// upload only: override the type derived from the extension. Rarely right — Roblox validates the type against the file's real content.
    asset_type: Option<UploadType>,
    /// upload only: put the finished asset in the place at this parent path once it is approved. Decals and Models only — an audio id belongs in an AudioPlayer, so use `audio op="graph"` with the id this returns.
    insert_as: Option<String>,
    /// grant only: the assets to share. You must own them.
    #[schemars(length(max = 50))]
    asset_ids: Option<Vec<i64>>,
    /// grant only: who gets access. 'Universe' is a game and is the usual one. Defaults to 'Universe'.
    subject_type: Option<Subject>,
    /// grant only: the universe, user or group id. Omit for a Universe grant to use the one set with `cloud universe <id>`.
    subject_id: Option<String>,
    /// publish with `file` only: which game. Omit to use `cloud universe`.
    universe_id: Option<String>,
    /// publish with `file` only: which place. Omit to use `cloud place`.
    place_id: Option<String>,
    /// publish only: also roll live servers onto the new version. Without this, players already in a server keep running the old code until it empties.
    restart: Option<bool>,
    /// insert only: delete every script from the asset on the way in. The safe way to take geometry from a free model.
    strip_scripts: Option<bool>,
    /// Required to make a `publish` go live rather than only save, and required for `grant`, whose effect Roblox cannot undo.
    confirm: Option<bool>,
    /// search only: what to look for, e.g. "medieval door".
    keyword: Option<String>,
    /// search only: what kind of asset. Only models insert as instances.
    #[serde(default)]
    category: Category,
    /// search only: how many results.
    #[serde(default = "d8u")]
    #[schemars(range(min = 1, max = 20))]
    limit: usize,
    /// search only: drop every result that contains scripts. The single safest filter — a free model's scripts run with your game's full permissions.
    #[serde(default)]
    exclude_scripts: bool,
    /// search only: drop models heavier than this. A prop you place fifty times wants to be in the hundreds, not the tens of thousands.
    #[schemars(range(min = 1))]
    max_triangles: Option<u64>,
    /// search only: only results from verified creators.
    #[serde(default)]
    verified_only: bool,
    /// search only: drop paid assets, which cannot just be inserted.
    #[serde(default)]
    free_only: bool,
    /// search only: require at least this many votes. Filters out models with a perfect score from three people.
    min_votes: Option<u64>,
    /// audio search only: shortest clip to return, in seconds.
    #[schemars(range(min = 0))]
    min_duration: Option<f64>,
    /// audio search only: longest clip to return, in seconds. Set it to 3 or so for effects — otherwise full-length music dominates the results.
    #[schemars(range(min = 0))]
    max_duration: Option<f64>,
    /// audio search only. Defaults to SoundEffect; ask for "Music" only when you want a track.
    #[serde(default)]
    audio_type: AudioType,
    /// insert and peek only: the asset id.
    #[schemars(range(min = 1))]
    asset_id: Option<u64>,
    /// insert only: where to put it. Defaults to Workspace.
    parent: Option<String>,
    /// insert only: where to place it, e.g. "0, 10, 0". Defaults to wherever it was saved.
    position: Option<String>,
    /// insert only: rename it on the way in.
    name: Option<String>,
    /// bake only: MeshParts to convert, or models containing them.
    #[schemars(length(max = 200))]
    paths: Option<Vec<String>>,
    /// Target Studio; omit for the active one.
    studio_id: Option<String>,
}

/// Saves the place open in Studio to Roblox, live with `confirm`. Unlike the Open
/// Cloud route it takes what Studio holds, editable meshes and unions included.
async fn publish_open_place(ctx: &Ctx, a: &AssetArgs, studio: Option<&str>) -> Result<ToolResult> {
    if a.universe_id.is_some() || a.place_id.is_some() {
        return Err(ToolError::bad_params(
            "Without `file`, publish saves the open place over itself; `universeId` and `placeId` only go with a `file`.",
        ));
    }
    let status = call(ctx, "studio.status", json!({}), studio, Some(10_000.0)).await?;
    let id = |key: &str| {
        status
            .get(key)
            .and_then(Value::as_f64)
            .filter(|n| *n > 0.0)
            .map(|n| n as i64)
    };
    let (Some(universe), Some(place)) = (id("universeId"), id("placeId")) else {
        return Err(ToolError::hint(
            "NOT_PUBLISHED",
            "The open place does not exist on Roblox yet, so there is nothing to save over.",
            "Ask the user to publish it once with File > Publish to Roblox. If they already have, their Studio plugin may be outdated.",
        ));
    };
    // The same permission the Open Cloud route needs: Studio must not be a way around it.
    cloud::permissions::check("universe-places:write", Some(&universe.to_string())).await?;
    let live = a.confirm == Some(true);
    // Checked before publishing: a missing key should not surface once the place is already live.
    let creds = if live && a.restart == Some(true) {
        Some(cloud::require_credentials().await?)
    } else {
        None
    };
    let mut saved = call(
        ctx,
        "assets.publish",
        json!({ "live": live, "placeId": place }),
        studio,
        Some(180_000.0),
    )
    .await?;
    if let Some(creds) = creds {
        // The place is out by now, so a failed restart is reported beside it, not instead of it.
        saved["restart"] =
            match live::restart_servers(&creds, &universe.to_string(), Some(vec![place]), None)
                .await
            {
                Ok(done) => done,
                Err(e) => json!({ "failed": e.full_message() }),
            };
    } else if a.restart == Some(true) {
        saved["restart"] = json!("Not restarted: the place was only saved, not published.");
    }
    let note = if live {
        "This is live to players now."
    } else {
        "Saved as a new version but NOT live. Publish again with confirm: true once the user agrees."
    };
    Ok(json(&saved, Some(note)))
}

async fn assets(ctx: Arc<Ctx>, a: AssetArgs) -> Result<ToolResult> {
    let studio = a.studio_id.as_deref();
    match a.op {
        AssetOp::Peek => {
            let Some(id) = a.asset_id else {
                return Ok(error_text("peek needs an `assetId`."));
            };
            let r = call(
                &ctx,
                "assets.peek",
                json!({ "assetId": id }),
                studio,
                Some(60_000.0),
            )
            .await?;
            let scripts = strs(&r, "scripts");
            let count = u64_of(&r, "scriptCount");
            let mut lines = vec![
                format!(
                    "Asset {}: {} instances, nothing inserted.",
                    disp(r.get("assetId")),
                    disp(r.get("descendants"))
                ),
                String::new(),
                format!("Top level: {}", strs(&r, "roots").join(", ")),
                String::new(),
                table(
                    &["className", "count"],
                    arr_of(&r, "classes"),
                    PageMeta::default(),
                )
                .text_of(),
            ];
            lines.push(if count == 0 {
                "\nNo scripts — safe to insert.".into()
            } else {
                format!(
                    "\n{count} script(s), and inserting runs them:\n  {}\nRead them with `script_read` after inserting, or leave this asset alone.",
                    scripts.join("\n  ")
                )
            });
            Ok(text(lines.join("\n")))
        }
        AssetOp::Search if a.category == Category::Audio => {
            let Some(keyword) = &a.keyword else {
                return Ok(error_text("search needs a `keyword`."));
            };
            let r = call(
                &ctx,
                "assets.audio",
                json!({
                    "keyword": keyword, "limit": a.limit, "minDuration": a.min_duration,
                    "maxDuration": a.max_duration, "audioType": a.audio_type,
                }),
                studio,
                Some(45_000.0),
            )
            .await?;
            let items = arr_of(&r, "items");
            if items.is_empty() {
                return Ok(text(format!(
                    "No audio matched \"{keyword}\".{}",
                    if a.min_duration.is_some() || a.max_duration.is_some() {
                        " The duration filter may be too narrow — try it without one."
                    } else {
                        ""
                    }
                )));
            }
            let kind = disp(r.get("audioType"));
            let more = format!(
                "{kind}s only; duration in seconds; use the assetId as a Sound's SoundId{}",
                if kind == "SoundEffect" {
                    ". Pass audioType=\"Music\" for tracks."
                } else {
                    "."
                }
            );
            Ok(table(
                &[
                    "assetId",
                    "title",
                    "artist",
                    "duration",
                    "audioType",
                    "endorsed",
                ],
                items,
                PageMeta {
                    more: Some(more),
                    ..Default::default()
                },
            ))
        }
        AssetOp::Search => {
            let Some(keyword) = &a.keyword else {
                return Ok(error_text("search needs a `keyword`."));
            };
            let category = serde_json::to_value(a.category)?
                .as_str()
                .unwrap_or("model")
                .to_string();
            let filters = StoreFilters {
                exclude_scripts: a.exclude_scripts,
                max_triangles: a.max_triangles,
                verified_only: a.verified_only,
                free_only: a.free_only,
                min_votes: a.min_votes,
            };
            let found = search_store(keyword, &category, a.limit, &filters).await?;
            if found.items.is_empty() {
                let filtered = a.exclude_scripts
                    || a.verified_only
                    || a.free_only
                    || a.max_triangles.is_some()
                    || a.min_votes.is_some_and(|v| v > 0);
                return Ok(text(format!(
                    "Nothing matched \"{keyword}\" in {category}s{}",
                    if filtered {
                        format!(
                            ". {} result(s) were checked and every one was filtered out — loosen a filter.",
                            found.scanned
                        )
                    } else {
                        ".".into()
                    }
                )));
            }
            let rows: Vec<Value> = found
                .items
                .iter()
                .map(|e| {
                    let p = |path: &str| e.pointer(path);
                    let has_scripts = p("/asset/hasScripts") == Some(&Value::Bool(true));
                    let kinds: Vec<String> = p("/asset/objectTypes").and_then(Value::as_array).map(|k| k.iter().map(|x| disp(Some(x))).collect()).unwrap_or_default();
                    json!({
                        "assetId": p("/asset/id").cloned().unwrap_or(json!(0)),
                        "name": p("/asset/name").and_then(Value::as_str).unwrap_or("?"),
                        "creator": format!(
                            "{}{}",
                            p("/creator/name").and_then(Value::as_str).unwrap_or("?"),
                            if p("/creator/isVerifiedCreator") == Some(&Value::Bool(true)) { " ✓" } else { "" }
                        ),
                        "approval": match p("/voting/upVotePercent").filter(|v| !v.is_null()) {
                            Some(pct) => format!("{}% ({})", disp(Some(pct)), p("/voting/voteCount").map(|c| disp(Some(c))).unwrap_or_else(|| "0".into())),
                            None => "—".into(),
                        },
                        "scripts": if has_scripts { p("/asset/scriptCount").cloned().filter(|v| !v.is_null()).unwrap_or(json!("yes")) } else { json!("no") },
                        "triangles": p("/asset/modelTechnicalDetails/objectMeshSummary/triangles").cloned().filter(|v| !v.is_null()).unwrap_or(json!("—")),
                        "free": if p("/fiatProduct/isFree") == Some(&Value::Bool(false)) { "PAID" } else { "free" },
                        "kind": if kinds.is_empty() { "—".to_string() } else { kinds.join("/") },
                    })
                })
                .collect();
            let names = |pred: &dyn Fn(&Value) -> bool| -> Vec<String> {
                rows.iter()
                    .filter(|r| pred(r))
                    .map(|r| disp(r.get("name")))
                    .collect()
            };
            let risky = names(&|r| r.get("scripts") != Some(&json!("no")));
            let paid = names(&|r| r.get("free") == Some(&json!("PAID")));
            let mut notes = vec![format!(
                "{} shown of {} checked{}; ranked by approval weighted by vote count.",
                found.items.len(),
                found.scanned,
                found
                    .total
                    .map(|t| format!(" ({t} exist)"))
                    .unwrap_or_default()
            )];
            notes.push(if risky.is_empty() {
                "None of these contain scripts.".into()
            } else {
                format!(
                    "{} contain scripts ({}). Inserting one runs whatever its author put in it — use `peek` to read them first, or pass excludeScripts.",
                    risky.len(),
                    risky.join(", ")
                )
            });
            if !paid.is_empty() {
                notes.push(format!(
                    "{} are PAID and cannot simply be inserted: {}.",
                    paid.len(),
                    paid.join(", ")
                ));
            }
            let listing = table(
                &[
                    "assetId",
                    "name",
                    "creator",
                    "approval",
                    "scripts",
                    "triangles",
                    "free",
                    "kind",
                ],
                &rows,
                PageMeta::default(),
            )
            .text_of();
            Ok(text(format!("{listing}\n\n{}", notes.join("\n"))))
        }
        AssetOp::Quota => Ok(json(
            &live::asset_quotas(&cloud::require_credentials().await?).await?,
            None,
        )),
        AssetOp::Upload => {
            let Some(file) = &a.file else {
                let status = credentials::status().await;
                if !status.has_key || status.creator_id.is_none() {
                    return Err(ToolError::hint(
                        "NO_CREDENTIALS",
                        "No Open Cloud key is set up, so nothing can be uploaded.",
                        "Ask the user to type `cloud` in the Studio panel — it walks through creating the key and stores it safely. Never ask them to paste a key into this conversation.",
                    ));
                }
                return Ok(text(format!(
                    "Ready to upload: key set, uploading as {} {}. Call again with `file`.",
                    status.creator_field.unwrap_or("userId"),
                    status.creator_id.unwrap_or_default()
                )));
            };
            let creds = cloud::require_credentials().await?;
            let kind = a
                .asset_type
                .map(|t| serde_json::to_value(t).unwrap_or_default());
            let mut uploaded = cloud::assets::upload(
                &creds,
                file,
                a.name.as_deref(),
                a.description.as_deref(),
                kind.as_ref().and_then(Value::as_str),
            )
            .await?;
            let asset_id = disp(uploaded.get("assetId"));
            let approved = uploaded.get("approved") == Some(&Value::Bool(true));
            // Only inserted once approved: a rejected asset would point at nothing.
            if let (Some(parent), true) = (&a.insert_as, approved) {
                let inserted = match str_of(&uploaded, "assetType") {
                    Some("Audio") => {
                        uploaded["note"] = json!(format!(
                            "Audio is not inserted on its own — the id goes into an AudioPlayer. Build one with `audio op=\"graph\" asset=\"rbxassetid://{asset_id}\"`."
                        ));
                        json!(false)
                    }
                    Some("Decal") => {
                        call(
                            &ctx,
                            "instances.create",
                            json!({ "instances": [{
                                "className": "Decal",
                                "name": a.name.clone().unwrap_or_else(|| "Decal".into()),
                                "parent": parent,
                                "properties": { "Texture": { "value": format!("rbxassetid://{asset_id}"), "type": "ContentId" } },
                            }] }),
                            studio,
                            Some(30_000.0),
                        )
                        .await?
                    }
                    _ => call(&ctx, "assets.insert", json!({ "assetId": asset_id.parse::<u64>().unwrap_or(0), "parent": parent }), studio, Some(90_000.0)).await?,
                };
                uploaded["inserted"] = inserted;
            }
            let note = if approved {
                format!("Use it as rbxassetid://{asset_id}.")
            } else {
                format!(
                    "Moderation says {}. The id exists but may not load until review finishes.",
                    disp(uploaded.get("moderation"))
                )
            };
            Ok(json(&uploaded, Some(&note)))
        }
        AssetOp::Grant => {
            let ids = a
                .asset_ids
                .clone()
                .filter(|i| !i.is_empty())
                .ok_or_else(|| ToolError::bad_params("grant needs `assetIds`."))?;
            let subject = a.subject_type.unwrap_or(Subject::Universe);
            let subject_name = serde_json::to_value(subject)?
                .as_str()
                .unwrap_or("Universe")
                .to_string();
            let subject_id = if subject == Subject::Universe {
                Some(cloud::require_universe(a.subject_id.as_deref()).await?)
            } else {
                a.subject_id.clone().filter(|s| !s.is_empty())
            };
            let Some(subject_id) = subject_id else {
                return Err(ToolError::bad_params(format!(
                    "grant to a {subject_name} needs a `subjectId`."
                )));
            };
            if a.confirm != Some(true) {
                return Err(ToolError::hint(
                    "NEEDS_CONFIRM",
                    "Granting a game access to an asset is permanent.",
                    "Roblox provides no way to revoke it. Pass confirm: true once you are sure of the asset ids and the subject.",
                ));
            }
            let creds = cloud::require_credentials().await?;
            Ok(json(
                &cloud::assets::grant(&creds, &ids, &subject_name, &subject_id).await?,
                None,
            ))
        }
        AssetOp::Publish => {
            let Some(file) = a.file.as_deref() else {
                return publish_open_place(&ctx, &a, studio).await;
            };
            let creds = cloud::require_credentials().await?;
            let universe = cloud::require_universe(a.universe_id.as_deref()).await?;
            let place = cloud::require_place(a.place_id.as_deref()).await?;
            let live_now = a.confirm == Some(true);
            let mut published =
                cloud::assets::publish_place(&creds, file, &universe, &place, live_now).await?;
            // Restarting after a mere save would roll servers onto the PREVIOUS version.
            if a.restart == Some(true) {
                published["restart"] = if live_now {
                    live::restart_servers(
                        &creds,
                        &universe,
                        Some(vec![place.parse().unwrap_or(0)]),
                        None,
                    )
                    .await?
                } else {
                    json!(
                        "Not restarted: the file was only saved, not published. A restart now would roll servers onto the PREVIOUS version."
                    )
                };
            }
            Ok(json(&published, None))
        }
        AssetOp::Bake => {
            let Some(paths) = a.paths.filter(|p| !p.is_empty()) else {
                return Ok(error_text(
                    "bake needs `paths` — the MeshParts or models to convert.",
                ));
            };
            let r = call(
                &ctx,
                "assets.bake",
                json!({ "paths": paths }),
                studio,
                Some(180_000.0),
            )
            .await?;
            let converted = strs(&r, "converted");
            let skipped = arr_of(&r, "skipped").len();
            let failed = strs(&r, "failed");
            let opaque = u64_of(&r, "opaque");
            let mut lines = vec![format!("Examined {} MeshPart(s).", disp(r.get("examined")))];
            if !converted.is_empty() {
                lines.push(format!(
                    "Converted {}: {}",
                    converted.len(),
                    converted.join(", ")
                ));
            }
            if skipped > 0 {
                lines.push(format!("Already replicating, left alone: {skipped}."));
            }
            if opaque > 0 {
                lines.push(format!(
                    "{opaque} hold opaque content, which the engine will not bake. That is what `generate` produces — those meshes are edit-mode only, and nothing here can change that yet."
                ));
            }
            if !failed.is_empty() {
                lines.push(format!("Refused: {}", failed.join("; ")));
            }
            if converted.is_empty() && failed.is_empty() && opaque == 0 {
                lines.push("Nothing needed baking — none of it was editable content.".into());
            }
            Ok(text(lines.join("\n")))
        }
        AssetOp::Insert => {
            let Some(id) = a.asset_id else {
                return Ok(error_text(
                    "insert needs an `assetId`. Use `op: \"search\"` to find one.",
                ));
            };
            let r = call(
                &ctx,
                "assets.insert",
                json!({ "assetId": id, "parent": a.parent, "position": a.position, "name": a.name, "stripScripts": a.strip_scripts }),
                studio,
                Some(90_000.0),
            )
            .await?;
            let mut notes = Vec::new();
            let count = u64_of(&r, "scriptCount");
            if count > 0 {
                notes.push(format!(
                    "WARNING: this asset contains {count} script(s): {}. They will run on the next playtest. Read them before playing, or delete them.",
                    strs(&r, "scripts").join(", ")
                ));
            }
            if r.get("undoable") != Some(&Value::Bool(true)) {
                notes.push("Not undoable as one step.".into());
            }
            let note = (!notes.is_empty()).then(|| notes.join("\n\n"));
            Ok(json(
                r.get("inserted").unwrap_or(&json!([])),
                note.as_deref(),
            ))
        }
    }
}

pub fn tools() -> Vec<Tool> {
    vec![define(
        // `publish` replaces the live place and `grant` cannot be revoked.
        spec("assets", "Creator Store").destructive(true),
        include_str!("descriptions/assets.md"),
        assets,
    )]
}

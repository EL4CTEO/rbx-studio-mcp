//! geometry, undo, collision.

use super::{arr_of, call, disp, str_of, strs};
use crate::errors::{Result, ToolError};
use crate::format::{PageMeta, ToolResult, error_text, json, table, text};
use crate::tool::{Ctx, Tool, define, spec};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;

// --- geometry --------------------------------------------------------------------

#[derive(Deserialize, Serialize, JsonSchema, PartialEq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum GeoOp {
    Union,
    Subtract,
    Intersect,
    Fragment,
    Sweep,
    Segment,
    Mesh,
    Mirror,
}

#[derive(Deserialize, Serialize, JsonSchema, Clone, Copy)]
enum Schema5 {
    Body1,
    Car5,
}

#[derive(Deserialize, Serialize, JsonSchema, Default, Clone, Copy)]
enum Fidelity {
    #[default]
    Default,
    Hull,
    Box,
    PreciseConvexDecomposition,
    Tunable,
}

fn d8() -> u32 {
    8
}
fn d12() -> u32 {
    12
}
fn half() -> f64 {
    0.5
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct GeoArgs {
    /// 'union' merges, 'subtract' cuts `with` out of `path`, 'intersect' keeps only the overlap, 'fragment' shatters into debris, 'sweep' builds a motion volume, 'segment' cuts a mesh into named parts, 'mesh' reads triangle counts, 'mirror' flips instances across a plane.
    op: GeoOp,
    /// The part being operated on - the one cut from, for subtract. Required for every op except mesh and mirror, which take `paths`.
    path: Option<String>,
    /// mirror only: the plane position, e.g. "0, 0, 0". Defaults to the middle of what is being mirrored, which flips it in place.
    about: Option<String>,
    /// mirror only: keep the originals and add mirrored copies (default true). False flips the originals in place.
    copy: Option<bool>,
    /// The other parts. Required for union, subtract and intersect.
    #[schemars(length(max = 50))]
    with: Option<Vec<String>>,
    /// fragment only: roughly how many pieces to break into.
    #[serde(default = "d8")]
    #[schemars(range(min = 2, max = 100))]
    pieces: u32,
    /// segment only: the part names to cut into, e.g. ["body", "lid"]. Overrides `schema`.
    #[schemars(length(max = 16))]
    groups: Option<Vec<String>>,
    /// segment only: a built-in split. 'Car5' gives a body and four wheels under fixed names; 'Body1' gives one mesh. Ignored when `groups` is set.
    schema: Option<Schema5>,
    /// segment only: leave the source MeshPart in place instead of replacing it.
    #[serde(default)]
    keep_original: bool,
    /// sweep only: slide to this position, e.g. "0, 10, 0".
    to: Option<String>,
    /// sweep only: rotate this many degrees. Use with `pivot` for a hinge.
    spin: Option<f64>,
    /// sweep: axis to spin around, e.g. "0, 1, 0" (defaults to up). mirror: which axis to flip across — "X", "Y" or "Z", defaulting to X.
    axis: Option<String>,
    /// sweep only: the hinge point. Defaults to the part's own centre, which spins it in place - a door needs its hinge edge here.
    pivot: Option<String>,
    /// sweep only: an explicit path of positions to sweep along.
    #[schemars(length(max = 64))]
    positions: Option<Vec<String>>,
    /// sweep only: how many samples along the motion. Too few cuts corners off an arc.
    #[serde(default = "d12")]
    #[schemars(range(min = 2, max = 64))]
    steps: u32,
    /// sweep only: report what the volume overlaps. An empty array checks against everything; a list checks only those.
    #[schemars(length(max = 50))]
    check_against: Option<Vec<String>>,
    /// sweep only: leave the volume as a part. Off measures and cleans up.
    #[serde(default = "super::d::t")]
    keep: bool,
    /// sweep only: how see-through the volume is.
    #[serde(default = "half")]
    #[schemars(range(min = 0, max = 1))]
    transparency: f64,
    /// Name for the result. Defaults to the original's.
    name: Option<String>,
    /// Where to put the result. Defaults to the original's parent.
    parent: Option<String>,
    /// segment only: where to place the result. Defaults to where the source was.
    position: Option<String>,
    /// segment only: scale so the longest side is this many studs.
    #[schemars(range(min = 0.000001))]
    scale_to: Option<f64>,
    /// segment only: anchor every part.
    #[serde(default = "super::d::t")]
    anchor: bool,
    /// Leave the input parts in place instead of consuming them.
    #[serde(default)]
    keep_originals: bool,
    /// How exactly the result collides. Precise is expensive - raise it only for a surface players walk on. Tunable picks a precision from the size and handles thin details better; adjust it afterwards with `modify` on CollisionPrecision.
    #[serde(default)]
    collision_fidelity: Fidelity,
    /// Return disconnected chunks as separate parts rather than one.
    #[serde(default)]
    split_apart: bool,
    /// mesh and mirror: the instances to read or flip.
    #[schemars(length(max = 50))]
    paths: Option<Vec<String>>,
    /// Target Studio; omit for the active one.
    studio_id: Option<String>,
}

fn undo_line(r: &Value) -> Option<String> {
    (r.get("undoable") != Some(&Value::Bool(true)))
        .then(|| "Studio would not open an undo recording, so this is not one Ctrl+Z.".to_string())
}

async fn geometry(ctx: Arc<Ctx>, a: GeoArgs) -> Result<ToolResult> {
    let studio = a.studio_id.as_deref();
    let targets = || {
        a.paths
            .clone()
            .unwrap_or_else(|| a.path.clone().into_iter().collect())
    };
    match a.op {
        GeoOp::Mirror => {
            let paths = targets();
            if paths.is_empty() {
                return Ok(error_text("mirror needs `paths` — the instances to flip."));
            }
            let r = call(
                &ctx,
                "geometry.mirror",
                json!({ "paths": paths, "axis": a.axis, "about": a.about, "copy": a.copy }),
                studio,
                Some(60_000.0),
            )
            .await?;
            return Ok(json(&r, None));
        }
        GeoOp::Mesh => {
            let paths = targets();
            if paths.is_empty() {
                return Ok(error_text(
                    "mesh needs `paths` — the MeshParts to read, e.g. [\"Workspace.Tree\"].",
                ));
            }
            // Each part is a separate download-and-open.
            let r = call(
                &ctx,
                "geometry.mesh",
                json!({ "paths": paths }),
                studio,
                Some(120_000.0),
            )
            .await?;
            let items = arr_of(&r, "items");
            let failures = strs(&r, "failures");
            if items.is_empty() {
                return Ok(text(if failures.is_empty() {
                    "No MeshParts in that list.".to_string()
                } else {
                    format!("Nothing readable:\n  {}", failures.join("\n  "))
                }));
            }
            let rendered = table(
                &[
                    "name",
                    "triangles",
                    "vertices",
                    "meshSize",
                    "partSize",
                    "renderFidelity",
                    "collisionFidelity",
                ],
                items,
                PageMeta {
                    more: Some(format!(
                        "{} triangles across {} part(s)",
                        disp(r.get("totalTriangles")),
                        items.len()
                    )),
                    ..Default::default()
                },
            )
            .text_of();
            return Ok(text(if failures.is_empty() {
                rendered
            } else {
                format!("{rendered}\n\nSkipped:\n  {}", failures.join("\n  "))
            }));
        }
        _ => {}
    }
    let Some(path) = a.path.clone().filter(|p| !p.is_empty()) else {
        let name = serde_json::to_value(a.op)?
            .as_str()
            .unwrap_or("")
            .to_string();
        return Err(ToolError::bad_params(format!(
            "{name} needs `path` — the part to operate on."
        )));
    };
    match a.op {
        GeoOp::Segment => {
            let r = call(
                &ctx,
                "generate.segment",
                json!({
                    "path": path, "groups": a.groups, "schema": a.schema.unwrap_or(Schema5::Body1),
                    "keepOriginal": a.keep_original, "name": a.name, "parent": a.parent, "position": a.position,
                    "scaleTo": a.scale_to, "anchor": a.anchor,
                }),
                studio,
                Some(240_000.0),
            )
            .await?;
            let mut lines = vec![
                format!(
                    "{}  ({}, {} studs)",
                    disp(r.get("path")),
                    disp(r.get("schema")),
                    disp(r.get("size"))
                ),
                format!("Parts: {}", strs(&r, "parts").join(", ")),
            ];
            if let Some(removed) = str_of(&r, "removed") {
                lines.push(format!("Replaced {removed}."));
            }
            if r.get("steps").and_then(Value::as_u64) == Some(2) {
                lines.push("Two undo steps: the placement, then removing the original.".into());
            }
            Ok(text(lines.join("\n")))
        }
        GeoOp::Sweep => {
            let r = call(
                &ctx,
                "geometry.sweep",
                json!({
                    "path": path, "to": a.to, "spin": a.spin, "axis": a.axis, "pivot": a.pivot, "positions": a.positions,
                    "steps": a.steps, "checkAgainst": a.check_against, "keep": a.keep, "transparency": a.transparency,
                    "name": a.name, "parent": a.parent, "collisionFidelity": a.collision_fidelity,
                }),
                studio,
                Some(120_000.0),
            )
            .await?;
            let frames = disp(r.get("frames"));
            let mut lines = vec![if r.get("kept") == Some(&Value::Bool(true)) {
                format!(
                    "{}  (swept through {frames} positions)",
                    strs(&r, "created").first().cloned().unwrap_or_default()
                )
            } else {
                format!("Measured a sweep through {frames} positions; the volume was not kept.")
            }];
            if r.get("checked") == Some(&Value::Bool(true)) {
                let hits = strs(&r, "hits");
                lines.push(if hits.is_empty() {
                    "Clear - the motion hits nothing.".into()
                } else {
                    format!("Hits {}: {}", hits.len(), hits.join(", "))
                });
            }
            lines.extend(undo_line(&r));
            Ok(text(lines.join("\n")))
        }
        op => {
            let fragment = op == GeoOp::Fragment;
            // Solid modelling on a complex mesh is genuinely slow.
            let r = call(
                &ctx,
                if fragment { "geometry.fragment" } else { "geometry.combine" },
                json!({
                    "op": op, "path": path, "with": a.with, "pieces": a.pieces, "name": a.name, "parent": a.parent,
                    "keepOriginals": a.keep_originals, "collisionFidelity": a.collision_fidelity, "splitApart": a.split_apart,
                }),
                studio,
                Some(120_000.0),
            )
            .await?;
            let mut notes = Vec::new();
            let removed = strs(&r, "removed");
            if !removed.is_empty() {
                notes.push(format!("Consumed: {}.", removed.join(", ")));
            }
            notes.extend(undo_line(&r));
            let note = (!notes.is_empty()).then(|| notes.join(" "));
            Ok(json(
                r.get("created").unwrap_or(&json!([])),
                note.as_deref(),
            ))
        }
    }
}

// --- undo ----------------------------------------------------------------------------

#[derive(Deserialize, Serialize, JsonSchema, Default, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum UndoAction {
    Undo,
    Redo,
    #[default]
    Status,
}

fn one() -> u32 {
    1
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct UndoArgs {
    /// 'status' reports what is available without changing anything.
    #[serde(default)]
    action: UndoAction,
    /// How many steps to take. Keep it to what you did yourself.
    #[serde(default = "one")]
    #[schemars(range(min = 1, max = 25))]
    steps: u32,
    /// Target Studio; omit for the active one.
    studio_id: Option<String>,
}

// --- collision -------------------------------------------------------------------------

#[derive(Deserialize, Serialize, JsonSchema, Default, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
enum CollisionAction {
    #[default]
    List,
    Create,
    Assign,
    Collidable,
    Remove,
    Cast,
    Overlap,
}

#[derive(Deserialize, Serialize, JsonSchema, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum CastShape {
    Ray,
    Block,
    Sphere,
    Part,
}

#[derive(Deserialize, Serialize, JsonSchema, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Region {
    Box,
    Radius,
    Part,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct CollisionArgs {
    /// Groups: 'list' shows them and changes nothing, then 'create', 'assign', 'collidable', 'remove' (which unregisters a group entirely — not the same as un-assigning parts). Queries: 'cast' fires a shape and reports the first hit, 'overlap' lists what is inside a volume.
    #[serde(default)]
    action: CollisionAction,
    /// cast only: 'ray' is a line (the usual choice); 'block'/'sphere' sweep a volume, for whether something with width fits; 'part' sweeps the real shape of the part at `path`, with `from` and `size` overriding its start and size.
    #[serde(skip_serializing_if = "Option::is_none")]
    shape: Option<CastShape>,
    /// cast only: inflate the swept shape by this many studs on every side. On a ray it makes a sphere cast of that radius.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0))]
    margin: Option<f64>,
    /// cast only: grow or shrink the shape along the cast. 0.5 ends 50% larger (a cone, e.g. vision checks), -0.5 at half size, -1 to nothing (a funnel).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = -1))]
    size_gradient: Option<f64>,
    /// cast only: turn on Studio's shapecast overlay so the user sees the sweep (green hit, red miss). Stays on until switched off in Visualization Modes.
    #[serde(skip_serializing_if = "Option::is_none")]
    visualize: Option<bool>,
    /// cast only: where the cast starts, e.g. "12, 0, 5".
    #[serde(skip_serializing_if = "Option::is_none")]
    from: Option<String>,
    /// cast only: a point to aim at. Use this for sightlines — it saves working out a direction vector, which is where sign errors live.
    #[serde(skip_serializing_if = "Option::is_none")]
    to: Option<String>,
    /// cast only: which way to go, e.g. "0, -1, 0" for down. Used with `distance`.
    #[serde(skip_serializing_if = "Option::is_none")]
    direction: Option<String>,
    /// cast only: how far along `direction`. Defaults to 100.
    #[serde(skip_serializing_if = "Option::is_none")]
    distance: Option<f64>,
    /// cast shape="block" or overlap region="box": the volume size. Defaults to "1, 1, 1" for a cast and "4, 4, 4" for an overlap.
    #[serde(skip_serializing_if = "Option::is_none")]
    size: Option<String>,
    /// cast shape="sphere" or overlap region="radius": the radius. Defaults to 1 for a cast and 4 for an overlap.
    #[serde(skip_serializing_if = "Option::is_none")]
    radius: Option<f64>,
    /// overlap only: 'box' and 'radius' need `at`; 'part' takes `path` and reports what overlaps that part — the fastest way to find things clipping through each other. Defaults to 'box'.
    #[serde(skip_serializing_if = "Option::is_none")]
    region: Option<Region>,
    /// overlap only: the centre, for region "box" or "radius".
    #[serde(skip_serializing_if = "Option::is_none")]
    at: Option<String>,
    /// overlap region="part": the part to test against. cast shape="part": the part to sweep.
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    /// cast/overlap: consider ONLY these instances and their descendants.
    #[serde(skip_serializing_if = "Option::is_none")]
    only: Option<Vec<String>>,
    /// cast/overlap: skip these and their descendants. The usual case is the character doing the looking, which otherwise blocks its own cast at zero distance.
    #[serde(skip_serializing_if = "Option::is_none")]
    ignore: Option<Vec<String>>,
    /// cast/overlap: run the query as if from a part in this group. Required for a truthful answer in any place that uses groups.
    #[serde(skip_serializing_if = "Option::is_none")]
    collision_group: Option<String>,
    /// cast/overlap: skip parts with CanCollide off. Off by default, matching the engine — leave it off to ask what is there, turn it on to ask what would stop a player.
    #[serde(skip_serializing_if = "Option::is_none")]
    respect_can_collide: Option<bool>,
    /// cast only: pass through terrain water instead of hitting it.
    #[serde(skip_serializing_if = "Option::is_none")]
    ignore_water: Option<bool>,
    /// overlap only: how many parts to list. Defaults to 50.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1, max = 500))]
    limit: Option<u32>,
    /// The group's name. Required for everything but list.
    #[serde(skip_serializing_if = "Option::is_none")]
    group: Option<String>,
    /// assign only: parts or models to put in the group.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(length(max = 100))]
    paths: Option<Vec<String>>,
    /// collidable only: the other group.
    #[serde(skip_serializing_if = "Option::is_none")]
    with: Option<String>,
    /// collidable only: whether the two groups collide. False makes them pass through.
    #[serde(default = "super::d::t")]
    collidable: bool,
    /// Path to a WorldModel whose own collision groups to use, for parts inside a ViewportFrame. Omit for the Workspace.
    #[serde(skip_serializing_if = "Option::is_none")]
    world_model: Option<String>,
    /// Target Studio; omit for the active one.
    #[serde(skip_serializing)]
    studio_id: Option<String>,
}

async fn collision(ctx: Arc<Ctx>, a: CollisionArgs) -> Result<ToolResult> {
    let studio = a.studio_id.as_deref();
    if matches!(a.action, CollisionAction::Cast | CollisionAction::Overlap) {
        let cast = a.action == CollisionAction::Cast;
        let mut params = serde_json::to_value(&a)?;
        if let Some(obj) = params.as_object_mut() {
            for k in ["action", "group", "paths", "with", "collidable"] {
                obj.remove(k);
            }
        }
        let q = call(
            &ctx,
            if cast {
                "spatial.cast"
            } else {
                "spatial.overlap"
            },
            params,
            studio,
            Some(30_000.0),
        )
        .await?;
        if !cast && let Some(items) = q.get("items").and_then(Value::as_array) {
            let where_ = match str_of(&q, "region") {
                Some("part") => format!(
                    "overlapping {}",
                    q.get("path")
                        .map(|p| disp(Some(p)))
                        .unwrap_or_else(|| a.path.clone().unwrap_or_default())
                ),
                Some("radius") => {
                    format!("within {} of {}", disp(q.get("radius")), disp(q.get("at")))
                }
                _ => format!("in box {} at {}", disp(q.get("size")), disp(q.get("at"))),
            };
            if items.is_empty() {
                return Ok(text(format!("Nothing {where_}.")));
            }
            let summary = format!(
                "{} part(s) {where_}, {}{}",
                q.get("count")
                    .map(|c| disp(Some(c)))
                    .unwrap_or_else(|| items.len().to_string()),
                str_of(&q, "world").unwrap_or("Workspace"),
                if q.get("truncated") == Some(&Value::Bool(true)) {
                    "; truncated — raise `limit` or narrow the region"
                } else {
                    ""
                }
            );
            return Ok(table(
                &[
                    "path",
                    "class",
                    "position",
                    "size",
                    "canCollide",
                    "collisionGroup",
                ],
                items,
                PageMeta {
                    more: Some(summary),
                    ..Default::default()
                },
            ));
        }
        if cast && q.get("hit") == Some(&Value::Bool(false)) {
            return Ok(json(
                &q,
                Some(
                    "Nothing was hit. If that is a surprise: a `direction` pointing the wrong way, a `distance` shorter than the gap, or an `only` filter excluding what you meant to find.",
                ),
            ));
        }
        return Ok(json(&q, None));
    }
    let r = call(
        &ctx,
        "world.collision",
        json!({ "action": a.action, "group": a.group, "paths": a.paths, "with": a.with, "collidable": a.collidable, "worldModel": a.world_model }),
        studio,
        None,
    )
    .await?;
    if a.action == CollisionAction::List {
        let groups = arr_of(&r, "groups");
        let world = str_of(&r, "world").unwrap_or("Workspace");
        if groups.is_empty() {
            return Ok(text(format!(
                "No collision groups are registered in {world}."
            )));
        }
        let rows: Vec<Value> = groups
            .iter()
            .map(|g| json!({ "name": g.get("name"), "passes through": str_of(g, "passesThrough").unwrap_or("?"), "mask": g.get("mask") }))
            .collect();
        let more = match r.get("max").filter(|m| !m.is_null()) {
            None => world.to_string(),
            Some(max) => format!(
                "{world}: {} of {} groups used",
                groups.len(),
                disp(Some(max))
            ),
        };
        return Ok(table(
            &["name", "passes through", "mask"],
            &rows,
            PageMeta {
                more: Some(more),
                ..Default::default()
            },
        ));
    }
    Ok(json(&r, None))
}

pub fn tools() -> Vec<Tool> {
    vec![
        define(
            spec("geometry", "Mesh operations").destructive(true),
            include_str!("descriptions/geometry.md"),
            geometry,
        ),
        define(
            spec("undo", "Undo and redo").destructive(true),
            include_str!("descriptions/undo.md"),
            |ctx, a: UndoArgs| async move {
                let r = call(
                    &ctx,
                    "world.history",
                    json!({ "action": a.action, "steps": a.steps }),
                    a.studio_id.as_deref(),
                    None,
                )
                .await?;
                let note = str_of(&r, "note").map(str::to_string);
                Ok(json(&r, note.as_deref()))
            },
        ),
        define(
            // `remove` unregisters a group, and group changes are not undoable.
            spec("collision", "Collision groups").destructive(true),
            include_str!("descriptions/collision.md"),
            collision,
        ),
    ]
}

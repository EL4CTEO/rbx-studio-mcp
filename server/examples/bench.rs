//! Offline workload for profiling the server's own work: planning a sync of a large
//! place, formatting big replies and building a screenshot's PNG. Prints a checksum
//! of everything produced, so a faster version can be shown to give the same output.
//!
//!     cargo run --release --example bench -- 20

#![allow(dead_code)]

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use serde_json::{Value, json};

#[path = "../src/errors.rs"]
mod errors;
#[path = "../src/format.rs"]
mod format;
#[path = "../src/sync/plan.rs"]
mod plan;
#[path = "../src/png.rs"]
mod png;

const FOLDERS: usize = 60;
const SCRIPTS: usize = 50;

/// A place of FOLDERS × SCRIPTS modules under the named top folder.
fn place(top: &str) -> plan::ScanResult {
    let mut nodes = vec![
        json!({ "path": "ReplicatedStorage", "name": "ReplicatedStorage", "className": "ReplicatedStorage", "parent": 0 }),
        json!({ "path": format!("ReplicatedStorage.{top}"), "name": top, "className": "Folder", "parent": 1 }),
    ];
    let mut items = Vec::new();
    for f in 0..FOLDERS {
        let folder = format!("ReplicatedStorage.{top}.Feature{f}");
        nodes.push(json!({ "path": folder, "name": format!("Feature{f}"), "className": "Folder", "parent": 2 }));
        let parent = nodes.len();
        for s in 0..SCRIPTS {
            nodes.push(json!({ "path": format!("{folder}.Module{s}"), "name": format!("Module{s}"), "className": "ModuleScript", "parent": parent }));
            items.push(json!({ "node": nodes.len(), "revision": format!("r{f}-{s}") }));
        }
    }
    serde_json::from_value(
        json!({ "nodes": nodes, "items": items, "roots": ["ReplicatedStorage"] }),
    )
    .unwrap()
}

fn sync(sum: &mut DefaultHasher, before: &plan::ScanResult, after: &plan::ScanResult) {
    let old = plan::layout(before);
    let mut manifest = plan::Manifest::default();
    let mut disk = HashMap::new();
    for (path, file) in &old.file_of {
        let (class_name, revision) = old.scripts[path].clone();
        let hash = format!("h{path}");
        disk.insert(file.clone(), hash.clone());
        manifest.files.insert(
            file.clone(),
            plan::ManifestEntry {
                path: path.clone(),
                class_name,
                revision: revision.unwrap(),
                hash,
            },
        );
    }
    let studio = plan::layout(after);
    let planned = plan::plan(plan::PlanInput {
        manifest: &manifest,
        studio: &studio,
        disk: &disk,
        in_scope: &|_| true,
        direction: plan::Direction::Both,
        prefer: None,
    });
    for action in &planned.actions {
        action.describe().hash(sum);
    }
}

fn instance(depth: usize, i: usize) -> Value {
    let children: Vec<Value> = if depth == 0 {
        vec![]
    } else {
        (0..4).map(|c| instance(depth - 1, i * 4 + c)).collect()
    };
    json!({
        "name": format!("Part{i}"), "className": "Part", "path": format!("Workspace.Map.Part{i}"),
        "properties": { "Position": [i as f64 * 1.5, 4.0, -12.25], "Material": "Enum.Material.Plastic", "Text": "line one\nsaid \"hi\"" },
        "children": children,
    })
}

fn main() {
    let rounds: usize = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(20);
    let before = place("Shared");
    // The top folder renamed in Studio, with the last features deleted.
    let mut after = place("Common");
    after.items.truncate(FOLDERS * SCRIPTS * 3 / 4);
    let tree = instance(5, 1);
    let rows: Vec<Value> = (0..400).map(|i| instance(0, i)).collect();
    let (w, h) = (1280usize, 720usize);
    let rgb: Vec<u8> = (0..w * h * 3)
        .map(|i| ((i / 3 % w) / 5 + (i / 3 / w) / 3 + i % 3 * 20) as u8)
        .collect();

    let mut sum = DefaultHasher::new();
    for round in 0..rounds {
        sync(&mut sum, &before, &after);
        for _ in 0..4 {
            format::stringify(&tree).hash(&mut sum);
            format::page(&rows, format::PageMeta::default())
                .text_of()
                .hash(&mut sum);
            format::table(
                &["name", "className", "path", "properties"],
                &rows,
                format::PageMeta::default(),
            )
            .text_of()
            .hash(&mut sum);
        }
        if round % 4 == 0 {
            let (small, sw, sh) = png::box_resample(&rgb, w, h, 1024);
            png::encode(&small, sw, sh).unwrap().hash(&mut sum);
        }
    }
    println!("checksum {:016x}", sum.finish());
}

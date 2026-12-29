//! Loads every map in the given files and folders and checks that saving and reloading keeps it intact.
//! Usage: check_maps [--every N] <file or folder>...

use ddmap::{LayerContent, Map, TILEFLAG_OPAQUE};
use rayon::prelude::*;

/// Saving recalculates the opaque flag like DDNet does, so it is not part of the comparison.
fn normalized(mut map: Map) -> Map {
    for layer in map.groups.iter_mut().flat_map(|g| &mut g.layers) {
        if let LayerContent::Tiles(tiles) = &mut layer.content {
            if matches!(
                tiles.kind,
                ddmap::TilesKind::Tiles | ddmap::TilesKind::Game | ddmap::TilesKind::Front
            ) {
                tiles
                    .cells_mut()
                    .iter_mut()
                    .for_each(|c| c.flags &= 0b1011 & !TILEFLAG_OPAQUE);
            }
        }
    }
    map
}

fn check(path: &std::path::Path) -> Result<Vec<String>, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let (map, warnings) = Map::parse(&bytes).map_err(|e| format!("load: {e}"))?;
    if map.images.iter().any(|i| !i.external && i.pixels.is_none()) {
        return Ok(warnings);
    }
    let saved = map.write().map_err(|e| format!("save: {e}"))?;
    let (reloaded, _) = Map::parse(&saved).map_err(|e| format!("reload: {e}"))?;
    let (a, b) = (normalized(map), normalized(reloaded));
    let same = [
        ("info", a.info == b.info),
        ("settings", a.settings == b.settings),
        ("images", a.images == b.images),
        ("sounds", a.sounds == b.sounds),
        ("groups", a.groups == b.groups),
        ("envelopes", a.envelopes == b.envelopes),
    ];
    if let Some((part, _)) = same.iter().find(|(_, same)| !same) {
        return Err(format!("{part} changed by saving and reloading"));
    }
    Ok(warnings)
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut every = 1;
    if args.first().is_some_and(|a| a == "--every") {
        every = args[1].parse().expect("number after --every");
        args.drain(..2);
    }
    let mut paths: Vec<_> = args
        .iter()
        .flat_map(|arg| match std::path::Path::new(arg) {
            file if file.is_file() => vec![file.to_owned()],
            dir => std::fs::read_dir(dir)
                .expect("readable folder")
                .map(|e| e.unwrap().path())
                .collect(),
        })
        .filter(|path| path.extension().is_some_and(|e| e == "map"))
        .collect();
    paths.sort();
    let paths: Vec<_> = paths.into_iter().step_by(every).collect();
    let results: Vec<_> = paths.par_iter().map(|p| (p, check(p))).collect();
    let mut failed = 0;
    for (path, result) in &results {
        let name = path.file_name().unwrap().to_string_lossy();
        match result {
            Err(e) => {
                failed += 1;
                println!("FAILED {name}: {e}");
            }
            Ok(warnings) => warnings
                .iter()
                .for_each(|w| println!("warning {name}: {w}")),
        }
    }
    println!("{} maps checked, {failed} failed", results.len());
    std::process::exit((failed > 0) as i32);
}

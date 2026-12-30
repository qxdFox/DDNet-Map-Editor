//! Files that are part of the program, and finding images on the disk.

use ddmap::Map;
use include_dir::{Dir, include_dir};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub static FONT: &[u8] = include_bytes!("../../../assets/fonts/DejaVuSans.ttf");
pub static ICON_FONT: &[u8] =
    include_bytes!("../../../assets/fonts/Font_Awesome_6_Free-Solid-900.otf");
static EDITOR: Dir = include_dir!("$CARGO_MANIFEST_DIR/../../assets/editor");
static AUTOMAP: Dir = include_dir!("$CARGO_MANIFEST_DIR/../../assets/automap");
static MAPRES: Dir = include_dir!("$CARGO_MANIFEST_DIR/../../assets/mapres");

pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

/// Shows a file or folder in the file browser of the system.
pub fn show_file(path: &Path) {
    #[cfg(windows)]
    let result = {
        use std::os::windows::process::CommandExt;
        // Explorer has its own rules for quotes. Paths cannot contain any.
        let select = if path.is_dir() { "" } else { "/select," };
        std::process::Command::new("explorer")
            .raw_arg(format!("{select}\"{}\"", path.display()))
            .spawn()
    };
    #[cfg(not(windows))]
    let result = {
        let open = if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        let folder = match path.is_dir() {
            true => path,
            false => path.parent().unwrap_or(path),
        };
        std::process::Command::new(open).arg(folder).spawn()
    };
    if let Err(e) = result {
        eprintln!("Could not show '{}': {e}", path.display());
    }
}

pub fn decode_png(bytes: &[u8]) -> Result<Pixels, String> {
    let image = image::load_from_memory(bytes)
        .map_err(|e| e.to_string())?
        .into_rgba8();
    Ok(Pixels {
        width: image.width(),
        height: image.height(),
        data: image.into_raw(),
    })
}

/// One of the images in `assets/editor`.
pub fn editor_image(name: &str) -> Pixels {
    let file = EDITOR
        .get_file(format!("{name}.png"))
        .expect("the image is included");
    decode_png(file.contents()).expect("included images are valid")
}

/// Whether the entities of a game are included
pub fn is_game(name: &str) -> bool {
    EDITOR.get_file(format!("entities/{name}.png")).is_some()
}

/// The names of the entities for different games
pub fn entities() -> Vec<String> {
    let files = EDITOR.get_dir("entities").expect("they are included");
    let names = files.files().filter_map(|f| f.path().file_stem());
    let mut names: Vec<String> = names.map(|n| n.to_string_lossy().into_owned()).collect();
    names.sort_by_key(|n| n.to_lowercase());
    names
}

/// DDNet's user folder, where people keep their maps and images.
pub fn ddnet_folder() -> Option<PathBuf> {
    let home = || std::env::var_os("HOME").map(PathBuf::from);
    let folder = if cfg!(windows) {
        PathBuf::from(std::env::var_os("APPDATA")?).join("DDNet")
    } else if cfg!(target_os = "macos") {
        home()?.join("Library/Application Support/DDNet")
    } else {
        let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
        data.or_else(|| Some(home()?.join(".local/share")))?
            .join("ddnet")
    };
    folder.is_dir().then_some(folder)
}

/// Loads the pixels of images that the map only refers to by name.
pub fn resolve_external_images(map: &mut Map) -> Vec<String> {
    let mut warnings = vec![];
    for image in map
        .images
        .iter_mut()
        .filter(|i| i.external && i.pixels.is_none())
    {
        match external_image(&image.name) {
            Some(pixels) => {
                (image.width, image.height) = (pixels.width, pixels.height);
                image.pixels = Some(Arc::new(pixels.data));
            }
            None => warnings.push(format!("External image '{}' was not found", image.name)),
        }
    }
    warnings
}

/// Names come from map files, so they must not lead out of the folder of their kind.
fn is_file_name(name: &str) -> bool {
    !name.contains(['/', '\\', ':'])
}

/// Where the user's own automapper rules for an image would be
pub fn own_rules(image: &str) -> Option<PathBuf> {
    let folder = ddnet_folder().filter(|_| is_file_name(image))?;
    Some(
        folder
            .join("editor")
            .join("automap")
            .join(format!("{image}.rules")),
    )
}

pub fn included_rules(image: &str) -> Option<&'static [u8]> {
    let file = AUTOMAP.get_file(format!("{image}.rules"))?;
    Some(file.contents())
}

fn external_image(name: &str) -> Option<Pixels> {
    if !is_file_name(name) {
        return None;
    }
    let file = format!("{name}.png");
    if let Some(file) = MAPRES.get_file(&file) {
        return decode_png(file.contents()).ok();
    }
    decode_png(&std::fs::read(ddnet_folder()?.join("mapres").join(file)).ok()?).ok()
}

pub fn load_pixels(path: &Path) -> Result<Pixels, String> {
    decode_png(&std::fs::read(path).map_err(|e| e.to_string())?)
}

/// Every file with this name in DDNet's folder for images and sounds
pub fn find_mapres(file: &str) -> Vec<PathBuf> {
    let mut found = vec![];
    if let Some(folder) = ddnet_folder().filter(|_| is_file_name(file)) {
        find_files(&folder.join("mapres"), file, 8, &mut found);
    }
    found
}

fn find_files(folder: &Path, file: &str, depth: u32, found: &mut Vec<PathBuf>) {
    let path = folder.join(file);
    if path.is_file() {
        found.push(path);
    }
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    // Links are not followed, as they can lead back.
    let folders = entries.filter(|e| e.file_type().is_ok_and(|t| t.is_dir()));
    for entry in folders.filter(|_| depth > 0) {
        find_files(&entry.path(), file, depth - 1, found);
    }
}

/// Asks where to save a file.
pub fn choose_target(kind: &str, extension: &str, name: &str) -> Option<PathBuf> {
    if cfg!(feature = "script") {
        return std::env::var_os("DDMAP_TARGET").map(PathBuf::from);
    }
    let dialog = rfd::FileDialog::new().add_filter(kind, &[extension]);
    in_ddnet(dialog, "mapres").set_file_name(name).save_file()
}

fn in_ddnet(dialog: rfd::FileDialog, folder: &str) -> rfd::FileDialog {
    let folder = ddnet_folder().map(|f| f.join(folder));
    match folder.filter(|f| f.is_dir()) {
        Some(folder) => dialog.set_directory(folder),
        None => dialog,
    }
}

/// Asks for a file, starting in a folder of DDNet.
pub fn choose_file(kind: &str, extensions: &[&str], folder: &str) -> Option<PathBuf> {
    // Scripted test runs cannot use the dialogs of the system.
    if cfg!(feature = "script") {
        return std::env::var_os("DDMAP_FILE").map(PathBuf::from);
    }
    let dialog = rfd::FileDialog::new().add_filter(kind, extensions);
    in_ddnet(dialog, folder).pick_file()
}

/// Where the editor keeps its own files, such as autosaves.
pub fn data_folder() -> Option<PathBuf> {
    // Scripted test runs must not change the user's files.
    if cfg!(feature = "script") {
        return Some(std::env::temp_dir().join("ddnet-map-editor-script"));
    }
    let variable = |name| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let base = if cfg!(windows) {
        variable("APPDATA")
    } else if cfg!(target_os = "macos") {
        variable("HOME").map(|home| home.join("Library/Application Support"))
    } else {
        variable("XDG_DATA_HOME").or_else(|| variable("HOME").map(|home| home.join(".local/share")))
    };
    Some(base?.join("DDNet Map Editor"))
}

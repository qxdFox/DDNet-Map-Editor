//! Files that are part of the program, and finding images on the disk.

use ddmap::{Image, Map};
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

pub fn load_image(path: &Path, id: ddmap::Id) -> Result<Image, String> {
    let pixels = decode_png(&std::fs::read(path).map_err(|e| e.to_string())?)?;
    let name = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    // Images that every client has do not need to be stored in the map.
    let external = MAPRES.get_file(format!("{name}.png")).is_some();
    Ok(Image {
        id,
        name,
        width: pixels.width,
        height: pixels.height,
        external,
        pixels: Some(Arc::new(pixels.data)),
    })
}

/// Asks for a file, starting in a folder of DDNet.
pub fn choose_file(kind: &str, extensions: &[&str], folder: &str) -> Option<PathBuf> {
    // Scripted test runs cannot use the dialogs of the system.
    if cfg!(feature = "script") {
        return std::env::var_os("DDMAP_FILE").map(PathBuf::from);
    }
    let mut dialog = rfd::FileDialog::new().add_filter(kind, extensions);
    let folder = ddnet_folder().map(|f| f.join(folder));
    if let Some(folder) = folder.filter(|f| f.is_dir()) {
        dialog = dialog.set_directory(folder);
    }
    dialog.pick_file()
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

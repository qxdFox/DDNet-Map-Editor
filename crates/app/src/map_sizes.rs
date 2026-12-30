//! How big the map and its parts are in its file, measured in the background.

use crate::app::{Editor, Mode};
use crate::list_search::group_label;
use crate::panels::popup;
use crate::widgets::*;
use ddmap::*;
use eframe::egui::{Align2, Color32, Context, FontId, Rect, RichText, Sense, Ui, vec2};
use rayon::{ThreadPool, ThreadPoolBuilder};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

/// The time between two measurements while the map is being changed
const PAUSE: Duration = Duration::from_secs(1);
/// How many of the biggest parts are listed
const BIGGEST: usize = 10;

/// A map and its revision
type Version = (u64, u64);

struct Measured {
    version: Version,
    /// Without it, only images and sounds were measured.
    sizes: Option<FileSizes>,
    /// The size of the file as it was last saved
    saved: Option<u64>,
}

#[derive(Default)]
pub struct MapSizes {
    known: Arc<KnownSizes>,
    /// Its own threads, as others would have to wait until the shared ones are done
    threads: Option<Arc<ThreadPool>>,
    running: Option<Receiver<Measured>>,
    last_start: Option<Instant>,
    /// Whose images and sounds are known
    files: Option<Version>,
    all: Option<Measured>,
    /// The popup is open.
    open: bool,
}

pub fn format_size(bytes: usize) -> String {
    const UNIT: f64 = 1024.0;
    let bytes = bytes as f64;
    match bytes {
        _ if bytes < UNIT => format!("{bytes} B"),
        _ if bytes < 100.0 * UNIT => format!("{:.1} KB", bytes / UNIT),
        _ if bytes < 1000.0 * UNIT => format!("{:.0} KB", bytes / UNIT),
        _ => format!("{:.2} MB", bytes / UNIT / UNIT),
    }
}

impl MapSizes {
    /// The size of an image or a sound in the file, as soon as it is known
    pub fn get(&self, data: &Arc<Vec<u8>>) -> Option<usize> {
        self.known.get(data)
    }

    /// Has to be called after a map was saved to its file, as that changes nothing in the map.
    pub fn file_saved(&mut self, document: u64, path: &std::path::Path) {
        // It may have looked at the old file.
        self.running = None;
        if let Some(all) = self.all.as_mut().filter(|m| m.version.0 == document) {
            all.saved = std::fs::metadata(path).ok().map(|m| m.len());
        }
    }

    fn start(
        &mut self,
        ctx: &Context,
        version: Version,
        map: Map,
        file: Option<std::path::PathBuf>,
    ) {
        let all = self.open;
        let threads = self.threads.get_or_insert_with(|| {
            let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
            let pool = ThreadPoolBuilder::new().num_threads((cores / 2).clamp(1, 4));
            Arc::new(pool.build().expect("threads"))
        });
        let (threads, known, ctx) = (threads.clone(), self.known.clone(), ctx.clone());
        let (sender, receiver) = channel();
        self.running = Some(receiver);
        self.last_start = Some(Instant::now());
        std::thread::spawn(move || {
            let sizes = threads.install(|| match all {
                true => Some(map.file_sizes(&known)),
                false => {
                    known.measure_files(&map);
                    None
                }
            });
            let saved = file
                .and_then(|f| std::fs::metadata(f).ok())
                .map(|m| m.len());
            let _ = sender.send(Measured {
                version,
                sizes,
                saved,
            });
            ctx.request_repaint();
        });
    }
}

impl Editor {
    /// Measures what is shown at the moment and has changed.
    pub fn update_map_sizes(&mut self) {
        let sizes = &mut self.map_sizes;
        match sizes.running.as_ref().map(Receiver::try_recv) {
            Some(Ok(measured)) => {
                sizes.running = None;
                sizes.files = Some(measured.version);
                if measured.sizes.is_some() {
                    sizes.all = Some(measured);
                }
            }
            Some(Err(TryRecvError::Disconnected)) => sizes.running = None,
            _ => {}
        }
        let version = (self.doc.id, self.doc.session.revision());
        let known = match sizes.open {
            true => sizes.all.as_ref().map(|m| m.version),
            false if self.mode == Mode::Layers || !self.show_interface => return,
            false => sizes.files,
        };
        if known != Some(version) && sizes.running.is_none() {
            let same_map = known.is_some_and(|k| k.0 == version.0);
            let since = sizes.last_start.map_or(PAUSE, |s| s.elapsed());
            if same_map && since < PAUSE {
                self.ctx.request_repaint_after(PAUSE - since);
            } else {
                let map = self.doc.session.map().clone();
                sizes.start(&self.ctx, version, map, self.doc.path.clone());
            }
        }
    }

    /// The button that shows how big everything is
    pub fn show_map_sizes(&mut self, ui: &mut Ui, rect: Rect) {
        let tooltip = "Show how big the map file is, and what takes up the space.";
        let response = Button::new("i", Look::Normal, tooltip).show(ui, rect, "sizes");
        self.map_sizes.open = false;
        popup(&response, false, 240.0, |ui| self.map_sizes_popup(ui));
    }

    fn map_sizes_popup(&mut self, ui: &mut Ui) {
        self.map_sizes.open = true;
        let measured = self.map_sizes.all.as_ref();
        let measured = measured.filter(|m| m.version.0 == self.doc.id);
        let Some((sizes, saved)) = measured.and_then(|m| Some((m.sizes.as_ref()?, m.saved))) else {
            ui.label("Measuring...");
            return;
        };
        let total = sizes.total();
        ui.label(RichText::new(format!("Map file: {}", format_size(total))).size(12.0));
        if let Some(saved) = saved.filter(|s| *s != total as u64) {
            let label = ui.label(format!(
                "On the disk at the moment: {}",
                format_size(saved as usize)
            ));
            if label.hovered() {
                let text = "Saving can change the size without other changes, as not every program packs maps the same way.";
                set_tooltip(ui.ctx(), text);
            }
        }
        ui.add_space(3.0);

        let map = self.doc.session.map();
        let sum = |parts: &[(Id, usize)]| parts.iter().map(|p| p.1).sum::<usize>();
        let layers = |wanted: fn(&LayerContent) -> bool| {
            let parts = map.layers().filter(|l| wanted(&l.content)).map(|l| l.id);
            let wanted: std::collections::HashSet<Id> = parts.collect();
            let parts = sizes.layers.iter().filter(|p| wanted.contains(&p.0));
            parts.map(|p| p.1).sum::<usize>()
        };
        for (name, size) in [
            ("Images", sum(&sizes.images)),
            ("Sounds", sum(&sizes.sounds)),
            (
                "Tile layers",
                layers(|c| matches!(c, LayerContent::Tiles(_))),
            ),
            (
                "Quad layers",
                layers(|c| matches!(c, LayerContent::Quads(_))),
            ),
            (
                "Sound layers",
                layers(|c| matches!(c, LayerContent::Sounds { .. })),
            ),
            ("Envelopes", sizes.envelopes),
            ("Server settings and details", sizes.info),
            ("Groups and file structure", sizes.other),
        ] {
            if size > 0 {
                part(ui, name, size, total, None);
            }
        }

        // What a click goes to
        let mut parts: Vec<(Mode, Id, usize)> = vec![];
        for (mode, list) in [
            (Mode::Images, &sizes.images),
            (Mode::Sounds, &sizes.sounds),
            (Mode::Layers, &sizes.layers),
        ] {
            parts.extend(list.iter().map(|p| (mode, p.0, p.1)));
        }
        parts.sort_by_key(|p| std::cmp::Reverse(p.2));
        ui.add_space(3.0);
        ui.label("Biggest parts");
        let mut chosen = None;
        for (mode, id, size) in parts.into_iter().take(BIGGEST) {
            // It may have been removed since the measurement.
            let name = match mode {
                Mode::Images => map
                    .images
                    .iter()
                    .find(|i| i.id == id)
                    .map(|i| i.name.clone()),
                Mode::Sounds => map
                    .sounds
                    .iter()
                    .find(|s| s.id == id)
                    .map(|s| s.name.clone()),
                Mode::Layers => map.locate(id).map(|(g, l)| {
                    let group = &map.groups[g];
                    let layer = self.layer_label(&group.layers[l]);
                    format!("{layer}  ({})", group_label(g, group))
                }),
            };
            let Some(name) = name else { continue };
            let (icon, tooltip) = match mode {
                Mode::Images => (icon::IMAGE, "Go to this image."),
                Mode::Sounds => (icon::MUSIC, "Go to this sound."),
                Mode::Layers => (icon::LAYERS, "Go to this layer."),
            };
            if part(ui, &name, size, total, Some((icon, tooltip))) {
                chosen = Some((mode, id));
            }
        }
        if let Some((mode, id)) = chosen {
            self.mode = mode;
            self.clear_search(mode);
            match mode {
                Mode::Images => self.doc.images.select(id),
                Mode::Sounds => self.doc.sounds.select(id),
                Mode::Layers => {
                    let map = self.doc.session.map();
                    if let Some((group, _)) = map.locate(id) {
                        let group = map.groups[group].id;
                        self.doc.collapsed.remove(&group);
                    }
                    self.doc.select_layers(vec![id]);
                }
            }
            ui.close();
        }
    }
}

/// A row with a bar for its share of the whole. Those with an icon can be clicked.
fn part(ui: &mut Ui, name: &str, size: usize, total: usize, icon: Option<(&str, &str)>) -> bool {
    let sense = if icon.is_some() {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 13.0), sense);
    let painter = ui.painter_at(rect);
    let share = size as f32 / total.max(1) as f32;
    let hovered = icon.is_some() && response.hovered();
    painter.rect_filled(
        rect,
        3.0,
        Color32::from_white_alpha(if hovered { 45 } else { 20 }),
    );
    let mut bar = rect;
    bar.set_width((rect.width() * share).max(1.0));
    painter
        .with_clip_rect(bar)
        .rect_filled(rect, 3.0, chosen_color());
    let mut inner = rect.shrink2(vec2(4.0, 0.0));
    let font = FontId::proportional(10.0);
    let text = format!("{}  {:.1}%", format_size(size), share * 100.0);
    let right = painter.text(
        inner.right_center(),
        Align2::RIGHT_CENTER,
        text,
        font.clone(),
        Color32::WHITE,
    );
    inner.set_right(right.left() - 6.0);
    if let Some((icon, tooltip)) = icon {
        let at = inner.cut_left(14.0).left_center();
        let family = eframe::egui::FontFamily::Name("icons".into());
        painter.text(
            at,
            Align2::LEFT_CENTER,
            icon,
            FontId::new(8.0, family),
            Color32::WHITE,
        );
        if hovered {
            set_tooltip(ui.ctx(), tooltip);
        }
    }
    let mut job =
        eframe::egui::text::LayoutJob::simple_singleline(name.into(), font, Color32::WHITE);
    job.wrap = eframe::egui::text::TextWrapping::truncate_at_width(inner.width());
    let galley = painter.layout_job(job);
    let at = Align2::LEFT_CENTER
        .align_size_within_rect(galley.size(), inner)
        .min;
    painter.galley(at, galley, Color32::WHITE);
    response.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_short() {
        for (size, text) in [
            (0, "0 B"),
            (1023, "1023 B"),
            (1536, "1.5 KB"),
            (200 << 10, "200 KB"),
            (1023 << 10, "1.00 MB"),
            (5 << 20, "5.00 MB"),
        ] {
            assert_eq!(format_size(size), text);
        }
    }
}

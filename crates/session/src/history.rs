//! Everything that was changed in a coop session, recorded by the host.
//!
//! It consists of the map at the start and all operations since. An earlier state is made by
//! applying them again, starting from the last snapshot before it. Snapshots share everything that
//! has not changed with each other, so they need little memory.

use crate::Op;
use crate::net::{FROM_SERVER, HISTORY_FORMAT, decode, encode};
use crate::secure::read_exactly;
use ddmap::{Id, Layer, LayerContent, Map};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

const MAGIC: &[u8] = b"DDNet map history\n";
const FIRST_INTERVAL: usize = 500;
const MAX_SNAPSHOTS: usize = 64;
/// Edits of the same kind within this many milliseconds are listed as one.
const PAUSE: u64 = 3000;

pub struct History {
    /// Everybody who took part, by their first client number
    people: BTreeMap<u32, String>,
    /// Who a client number belongs to. Whoever joins again gets a new one.
    clients: HashMap<u32, u32>,
    edits: Vec<Edit>,
    steps: Vec<Step>,
    /// Maps after a number of edits, beginning with the first one
    snapshots: Vec<(usize, Map)>,
    interval: usize,
    /// A restoration that the host has done, whose edits have not arrived yet
    announced: Option<(Op, Restoration)>,
    /// Who is restoring right now, and how many edits of that are still to come
    restoring: Option<(u32, usize)>,
    writer: Option<Writer>,
}

/// What an entry in the list says instead of its single edits
#[derive(Clone, Serialize, Deserialize)]
struct Restoration {
    edits: usize,
    text: String,
}

#[derive(Clone)]
struct Edit {
    person: u32,
    op: Arc<Op>,
}

/// Several edits that belong together, for showing them in a list
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub person: u32,
    /// Milliseconds since 1970, of the last edit
    pub time: u64,
    /// How many edits there are up to the end of this step
    pub end: usize,
    kind: Kind,
}

#[derive(Clone, Debug, PartialEq)]
struct Kind {
    text: &'static str,
    /// Which layer or the like it was about
    place: String,
    tiles: usize,
    continues: bool,
}

impl Step {
    pub fn text(&self) -> String {
        let Kind {
            text, place, tiles, ..
        } = &self.kind;
        match (tiles, place.is_empty()) {
            (0, false) if text.is_empty() => place.clone(),
            (0, true) => text.to_string(),
            (0, false) => format!("{text} {place}"),
            (1, _) => format!("Changed 1 tile in {place}"),
            _ => format!("Changed {tiles} tiles in {place}"),
        }
    }
}

#[derive(Serialize, Deserialize)]
enum Record {
    Start(Box<Map>),
    Person {
        client: u32,
        /// The number they had before they lost the connection
        previous: Option<u32>,
        name: String,
    },
    Edit {
        client: u32,
        time: u64,
        op: Arc<Op>,
    },
    /// The next edits belong to this
    Restoration(Restoration),
}

/// Writes to the file in the background.
struct Writer {
    records: Option<Sender<Record>>,
    thread: Option<JoinHandle<()>>,
    problem: Arc<Mutex<Option<String>>>,
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.records = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// A state that still has to be calculated, which can take a moment and does not need the history
pub struct Replay {
    map: Map,
    edits: Vec<Edit>,
    /// How many of them only lead to the state where it starts
    before: usize,
}

impl Replay {
    pub fn run(mut self) -> Map {
        for edit in &self.edits {
            edit.op.apply(&mut self.map);
        }
        self.map
    }

    /// The current map without what one person has done in the replayed time. What others have
    /// changed since stays.
    pub fn without(mut self, person: u32, mut current: Map) -> Map {
        let mut own = vec![];
        for (i, edit) in self.edits.iter().enumerate() {
            let inverse = edit.op.apply(&mut self.map);
            if let Some(inverse) = inverse.filter(|_| i >= self.before && edit.person == person) {
                own.push((&edit.op, inverse));
            }
        }
        for (op, inverse) in own.iter().rev() {
            if let Some(op) = op.guarded_inverse(inverse, &current) {
                op.apply(&mut current);
            }
        }
        current
    }
}

impl History {
    pub fn new(map: Map) -> Self {
        Self {
            people: BTreeMap::new(),
            clients: HashMap::new(),
            edits: vec![],
            steps: vec![],
            snapshots: vec![(0, map)],
            interval: FIRST_INTERVAL,
            announced: None,
            restoring: None,
            writer: None,
        }
    }

    /// Also writes everything to a file, which is created with the first edit. Has to be called
    /// before anything happens.
    pub fn write_to(&mut self, path: PathBuf) {
        let (records, receiver) = channel();
        let problem = Arc::new(Mutex::new(None));
        let _ = records.send(Record::Start(Box::new(self.snapshots[0].1.clone())));
        let shared = problem.clone();
        let thread = std::thread::spawn(move || {
            if let Err(e) = write_records(&path, receiver) {
                *shared.lock().unwrap() = Some(e.to_string());
            }
        });
        self.writer = Some(Writer {
            records: Some(records),
            thread: Some(thread),
            problem,
        });
    }

    /// Why the file is not complete
    pub fn problem(&self) -> Option<String> {
        self.writer.as_ref()?.problem.lock().unwrap().clone()
    }

    fn write(&self, record: Record) {
        if let Some(records) = self.writer.as_ref().and_then(|w| w.records.as_ref()) {
            let _ = records.send(record);
        }
    }

    /// Reads a file. If its end is damaged, everything before that is still there.
    pub fn read(path: &Path) -> io::Result<Self> {
        let invalid = |text: &str| io::Error::new(io::ErrorKind::InvalidData, text);
        let mut file = BufReader::new(File::open(path)?);
        let mut head = [0; MAGIC.len() + 4];
        let head_read = file.read_exact(&mut head);
        if head_read.is_err() || !head.starts_with(MAGIC) {
            return Err(invalid("this is not a history"));
        }
        if head[MAGIC.len()..] != HISTORY_FORMAT.to_le_bytes() {
            return Err(invalid("it is from another version of the editor"));
        }
        let mut next = || -> io::Result<Record> {
            let mut size = [0; 4];
            file.read_exact(&mut size)?;
            let size = u32::from_le_bytes(size) as usize;
            decode(
                read_exactly(&mut file, size, FROM_SERVER.bytes)?,
                FROM_SERVER,
            )
        };
        let Ok(Record::Start(map)) = next() else {
            return Err(invalid("the map at its start is damaged"));
        };
        let mut history = Self::new((*map).clone());
        let mut map = *map;
        let mut restoration = None;
        while let Ok(record) = next() {
            match record {
                Record::Start(_) => break,
                Record::Person {
                    client,
                    previous,
                    name,
                } => history.join(client, previous, name),
                Record::Restoration(next) => restoration = Some(next),
                Record::Edit { client, time, op } => {
                    let next = restoration.take();
                    history.announced = next.map(|r| ((*op).clone(), r)).or(history.announced);
                    history.record(&mut map, client, time, &op);
                }
            }
        }
        Ok(history)
    }

    pub(crate) fn join(&mut self, client: u32, previous: Option<u32>, name: String) {
        let person = previous.and_then(|p| self.clients.get(&p).copied());
        let person = person.unwrap_or(client);
        self.clients.insert(client, person);
        self.people.insert(person, name.clone());
        self.write(Record::Person {
            client,
            previous,
            name,
        });
    }

    /// Lists the next edits, which begin with `first`, as one with this text.
    pub fn announce(&mut self, first: Op, edits: usize, text: String) {
        self.announced = Some((first, Restoration { edits, text }));
    }

    /// Applies an edit to the current map and remembers it if it was possible.
    pub(crate) fn record(&mut self, map: &mut Map, client: u32, time: u64, op: &Op) {
        let person = self.clients.get(&client).copied().unwrap_or(client);
        let mut kind = Kind::of(op, map);
        let mut continues = true;
        if let Some((_, restoration)) = self.announced.take_if(|(first, _)| first == op) {
            self.restoring = Some((person, restoration.edits));
            kind = Kind::restoration(&restoration.text);
            continues = false;
            self.write(Record::Restoration(restoration));
        }
        if let Some((_, left)) = self.restoring.as_mut().filter(|r| r.0 == person) {
            *left = left.saturating_sub(1);
            if continues {
                let last = self.steps.iter().rfind(|s| s.person == person);
                kind = last.map_or(kind, |s| s.kind.clone());
            }
            if *left == 0 {
                self.restoring = None;
            }
        }
        if op.apply(map).is_none() {
            return;
        }
        let op = Arc::new(op.clone());
        self.edits.push(Edit {
            person,
            op: op.clone(),
        });
        self.write(Record::Edit { client, time, op });
        let end = self.edits.len();
        match self.steps.last_mut() {
            Some(last) if continues && last.person == person && last.goes_on(&kind, time) => {
                (last.time, last.end) = (time, end);
                last.kind.tiles += kind.tiles;
            }
            _ => self.steps.push(Step {
                person,
                time,
                end,
                kind,
            }),
        }
        let last = self.snapshots[self.snapshots.len() - 1].0;
        if end - last >= self.interval {
            self.snapshots.push((end, map.clone()));
        }
        if self.snapshots.len() > MAX_SNAPSHOTS {
            let mut keep = false;
            self.snapshots.retain(|_| {
                keep = !keep;
                keep
            });
            self.interval *= 2;
        }
    }

    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    pub fn name(&self, person: u32) -> &str {
        self.people.get(&person).map_or("?", |n| n)
    }

    /// Who has changed something after this many edits
    pub fn people_since(&self, edits: usize) -> Vec<(u32, String)> {
        let first = self.steps.partition_point(|s| s.end <= edits);
        let changed = |id: &u32| self.steps[first..].iter().any(|s| s.person == *id);
        let people = self.people.iter().filter(|(id, _)| changed(id));
        people.map(|(id, name)| (*id, name.clone())).collect()
    }

    /// The map after this many edits
    pub fn state(&self, edits: usize) -> Replay {
        self.replay(edits, edits)
    }

    /// Everything after this many edits, for [`Replay::without`]
    pub fn since(&self, edits: usize) -> Replay {
        self.replay(edits, self.edits.len())
    }

    fn replay(&self, from: usize, to: usize) -> Replay {
        let snapshot = self.snapshots.partition_point(|s| s.0 <= from) - 1;
        let (start, map) = &self.snapshots[snapshot];
        let to = to.min(self.edits.len());
        Replay {
            map: map.clone(),
            edits: self.edits[*start..to].to_vec(),
            before: from - start,
        }
    }
}

/// A map whose changes are recorded, without a server
pub struct Recorder {
    pub history: History,
    pub map: Map,
}

impl Recorder {
    pub fn new(map: Map) -> Self {
        let history = History::new(map.clone());
        Self { history, map }
    }

    pub fn join(&mut self, client: u32, name: &str) {
        self.history.join(client, None, name.into());
    }

    /// Returns whether the edit was possible.
    pub fn edit(&mut self, client: u32, op: &Op) -> bool {
        let before = self.history.edits.len();
        self.history.record(&mut self.map, client, 0, op);
        self.history.edits.len() > before
    }
}

impl Step {
    fn goes_on(&self, next: &Kind, time: u64) -> bool {
        let same = (self.kind.text, &self.kind.place) == (next.text, &next.place);
        same && next.continues && time.saturating_sub(self.time) <= PAUSE
    }
}

fn write_records(path: &Path, records: Receiver<Record>) -> io::Result<()> {
    let mut waiting = vec![];
    let mut file = None;
    for record in records {
        let is_edit = matches!(record, Record::Edit { .. });
        waiting.push(record);
        if file.is_none() && is_edit {
            if let Some(folder) = path.parent() {
                std::fs::create_dir_all(folder)?;
            }
            let mut new = File::create_new(path)?;
            new.write_all(MAGIC)?;
            new.write_all(&HISTORY_FORMAT.to_le_bytes())?;
            file = Some(new);
        }
        let Some(file) = &mut file else { continue };
        for record in waiting.drain(..) {
            let content = encode(&record)?;
            let mut frame = (content.len() as u32).to_le_bytes().to_vec();
            frame.extend(content);
            file.write_all(&frame)?;
        }
    }
    Ok(())
}

fn or(name: &str, otherwise: &str) -> String {
    let name = name.trim();
    if name.is_empty() { otherwise } else { name }.into()
}

pub(crate) fn layer_name(layer: &Layer) -> String {
    let kind = match &layer.content {
        LayerContent::Tiles(tiles) => tiles.kind.name(),
        LayerContent::Quads(_) => "Quads",
        LayerContent::Sounds { .. } => "Sounds",
    };
    or(&layer.props.name, kind)
}

impl Kind {
    fn restoration(text: &str) -> Self {
        Self {
            text: "",
            place: text.into(),
            tiles: 0,
            continues: true,
        }
    }

    /// Has to be called before the operation is applied, as it may remove what it is about.
    fn of(op: &Op, map: &Map) -> Self {
        let layer = |id: &Id| map.layer(*id).map(layer_name).unwrap_or_default();
        let group = |id: &Id| {
            let group = map.groups.iter().find(|g| g.id == *id);
            group.map(|g| or(&g.props.name, "without a name"))
        };
        let group = |id: &Id| group(id).unwrap_or_default();
        let image = |id: &Id| {
            let image = map.images.iter().find(|i| i.id == *id);
            image.map(|i| i.name.clone()).unwrap_or_default()
        };
        let sound = |id: &Id| {
            let sound = map.sounds.iter().find(|s| s.id == *id);
            sound.map(|s| s.name.clone()).unwrap_or_default()
        };
        let envelope = |id: &Id| {
            let envelope = map.envelope(*id);
            envelope.map(|e| or(&e.name, "")).unwrap_or_default()
        };
        let command = |c: &[u8]| String::from_utf8_lossy(c).into_owned();
        let setting = |id: &Id| {
            let setting = map.settings.iter().find(|s| s.id == *id);
            setting.map(|s| command(&s.command)).unwrap_or_default()
        };
        let mut tiles = 0;
        let (text, place) = match op {
            Op::SetCells { layer: id, cells } => {
                tiles = cells.len();
                ("", layer(id))
            }
            Op::Resize { layer: id, .. } => ("Resized layer", layer(id)),
            Op::SetTiles(new) => (
                "Replaced all tiles of",
                new.first().map(|t| layer(&t.0)).unwrap_or_default(),
            ),
            Op::SetLayerProps { layer: id, .. } => ("Changed properties of layer", layer(id)),
            Op::SetGroupProps { group: id, .. } => ("Changed properties of group", group(id)),
            Op::InsertLayer { layer, .. } => ("Added layer", layer_name(layer)),
            Op::RemoveLayer(id) => ("Removed layer", layer(id)),
            Op::MoveLayer { layer: id, .. } => ("Moved layer", layer(id)),
            Op::InsertGroup { group, .. } => {
                ("Added group", or(&group.props.name, "without a name"))
            }
            Op::RemoveGroup(id) => ("Removed group", group(id)),
            Op::MoveGroup { group: id, .. } => ("Moved group", group(id)),
            Op::InsertImage { image, .. } => ("Added image", image.name.clone()),
            Op::RemoveImage(id) => ("Removed image", image(id)),
            Op::SetImage(new) => ("Replaced image", new.name.clone()),
            Op::SetImageProps { image: id, .. } => ("Changed image", image(id)),
            Op::SetQuads { layer: id, .. } | Op::MoveQuad { layer: id, .. } => {
                ("Changed quads in", layer(id))
            }
            Op::InsertQuads { layer: id, .. } => ("Added quads to", layer(id)),
            Op::RemoveQuads { layer: id, .. } => ("Removed quads from", layer(id)),
            Op::SetLayerSound { layer: id, .. } => ("Changed the sound of", layer(id)),
            Op::SetSource { layer: id, .. } => ("Changed sound sources in", layer(id)),
            Op::InsertSources { layer: id, .. } => ("Added sound sources to", layer(id)),
            Op::RemoveSources { layer: id, .. } => ("Removed sound sources from", layer(id)),
            Op::InsertSound { sound, .. } => ("Added sound", sound.name.clone()),
            Op::RemoveSound(id) => ("Removed sound", sound(id)),
            Op::SetSound(new) => ("Replaced sound", new.name.clone()),
            Op::RenameSound { sound: id, .. } => ("Renamed sound", sound(id)),
            Op::InsertEnvelope { envelope, .. } => ("Added envelope", or(&envelope.name, "")),
            Op::RemoveEnvelope(id) => ("Removed envelope", envelope(id)),
            Op::MoveEnvelope { envelope: id, .. } => ("Moved envelope", envelope(id)),
            Op::SetEnvelope(new) => ("Changed envelope", or(&new.name, "")),
            Op::SetInfo(_) => ("Changed the map details", String::new()),
            Op::InsertSetting { setting, .. } => {
                ("Added server setting", command(&setting.command))
            }
            Op::RemoveSetting(id) => ("Removed server setting", setting(id)),
            Op::MoveSetting { setting: id, .. } => ("Moved server setting", setting(id)),
            Op::SetSetting(new) => ("Changed server setting to", command(&new.command)),
        };
        let continues = match op {
            Op::SetCells { .. } => true,
            _ => text.starts_with("Changed") || matches!(op, Op::InsertQuads { .. }),
        };
        Self {
            text,
            place,
            tiles,
            continues,
        }
    }
}

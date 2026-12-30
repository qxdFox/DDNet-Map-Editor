use crate::Op;
use ddmap::{Id, Layer, LayerContent, Map};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

const MAX_UNDO: usize = 500;
/// Dragging a value makes many small edits, which are undone together.
const MERGE_WITHIN: Duration = Duration::from_millis(700);
/// How often the others see something that is being dragged
const DRAG_INTERVAL: Duration = Duration::from_millis(30);
/// The upper bits of an id say which coop client created it, so ids never clash.
pub(crate) const CLIENT_SHIFT: u32 = 40;

/// Tells the renderer which part of the map it has to upload again.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    /// Tiles inside of the rectangle (both corners inclusive)
    Cells {
        layer: Id,
        min: [u16; 2],
        max: [u16; 2],
    },
    /// The whole content of a layer
    Layer(Id),
    /// Properties, or objects that were added, removed or moved
    Map,
}

struct Step {
    op: Op,
    inverse: Op,
    /// Of the edit that `inverse` reverts
    seq: u64,
    /// Of the edit that has set `op`, which can be a later one
    last_seq: u64,
}

/// What a single undo reverts, for example one brush stroke.
struct Transaction {
    label: String,
    steps: Vec<Step>,
    /// When this was last extended by an edit of the same property
    time: Instant,
}

impl Transaction {
    fn new(label: &str, steps: Vec<Step>) -> Self {
        Self {
            label: label.into(),
            steps,
            time: Instant::now(),
        }
    }

    /// Whether `op` continues what this has started, so that both are one step for the user.
    fn continues_with(&self, op: &Op) -> bool {
        let [step] = &self.steps[..] else {
            return false;
        };
        step.op.is_replaced_by(op) && self.time.elapsed() < MERGE_WITHIN
    }
}

struct Pending {
    seq: u64,
    op: Op,
    inverse: Option<Op>,
}

/// A map being edited, alone or together with others.
///
/// In coop, the server decides on the order of all operations. Local edits are shown right away
/// and stay `pending` until the server has sent them back. When an operation of someone else
/// arrives first, the pending ones are taken back, then applied again on top of it. That way
/// everybody ends up with the same map.
pub struct Session {
    map: Map,
    undo: Vec<Transaction>,
    redo: Vec<Transaction>,
    group_open: bool,
    pending: VecDeque<Pending>,
    outbox: Vec<(u64, Op)>,
    /// When the last part of a drag was sent
    drag_sent: Instant,
    /// How many edits each part of the current drag consists of
    drag_size: usize,
    online: bool,
    read_only: bool,
    /// Something was not done as the session is read-only.
    refused: bool,
    /// Nothing was undone or redone, as others have changed it since.
    overtaken: bool,
    next_seq: u64,
    next_id: u64,
    changes: Vec<Change>,
    revision: u64,
}

impl Session {
    pub fn new(map: Map) -> Self {
        let next_id = highest_id(&map) + 1;
        Self {
            map,
            undo: vec![],
            redo: vec![],
            group_open: false,
            pending: VecDeque::new(),
            outbox: vec![],
            drag_sent: Instant::now(),
            drag_size: 1,
            online: false,
            read_only: false,
            refused: false,
            overtaken: false,
            next_seq: 1,
            next_id,
            changes: vec![Change::Map],
            revision: 0,
        }
    }

    pub fn map(&self) -> &Map {
        &self.map
    }

    /// Changes with every edit, including those of others.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn new_id(&mut self) -> Id {
        self.next_id += 1;
        Id(self.next_id - 1)
    }

    pub fn take_changes(&mut self) -> Vec<Change> {
        std::mem::take(&mut self.changes)
    }

    /// Starts something that is undone as a whole, like a brush stroke. Edits up to
    /// [`Self::end_group`] belong to it.
    pub fn begin_group(&mut self, label: &str) {
        self.undo.push(Transaction::new(label, vec![]));
        self.group_open = true;
    }

    pub fn end_group(&mut self) {
        self.group_open = false;
        self.undo.pop_if(|t| t.steps.is_empty());
    }

    /// Reverts what was done since [`Self::begin_group`], as if it had never happened.
    pub fn cancel_group(&mut self) {
        if std::mem::take(&mut self.group_open) {
            // Without the right to edit, the server refuses what was done.
            if let Some(transaction) = self.undo.pop().filter(|_| !self.read_only) {
                self.revert(transaction);
            }
        }
    }

    /// While it is set, only the edits of others change the map.
    pub fn set_read_only(&mut self, read_only: bool) {
        self.read_only = read_only;
    }

    fn refuses(&mut self) -> bool {
        self.refused |= self.read_only;
        self.read_only
    }

    /// Whether something was not done since the last call, as the session is read-only
    pub fn take_refused(&mut self) -> bool {
        std::mem::take(&mut self.refused)
    }

    /// Whether undoing or redoing had no effect since the last call, as others have changed
    /// everything it was about
    pub fn take_overtaken(&mut self) -> bool {
        std::mem::take(&mut self.overtaken)
    }

    /// Applies a local edit. Returns whether it was possible.
    pub fn edit(&mut self, label: &str, op: Op) -> bool {
        if self.refuses() {
            return false;
        }
        self.drag_size = 1;
        // Dragging makes hundreds of edits per second, of which only the last one matters.
        let continued = self.undo.last().and_then(|t| {
            let step = t.steps.last()?;
            let continues = match self.group_open {
                true => step.op.is_replaced_by(&op),
                false => self.redo.is_empty() && t.label == label && t.continues_with(&op),
            };
            continues.then_some(step.last_seq)
        });
        let unsent = self.outbox.last().is_some_and(|o| Some(o.0) == continued);
        let performed = match continued {
            Some(seq) if unsent => self.replace_unsent(&op, 1).map(|inverse| (seq, inverse)),
            _ => self.perform(op.clone()),
        };
        let Some((seq, inverse)) = performed else {
            return false;
        };
        self.redo.clear();
        match self.undo.last_mut() {
            Some(transaction) if continued.is_some() => {
                let step = transaction.steps.last_mut().unwrap();
                (step.op, step.last_seq) = (op, seq);
                transaction.time = Instant::now();
            }
            last => {
                let step = Step {
                    op,
                    inverse,
                    seq,
                    last_seq: seq,
                };
                match last {
                    Some(transaction) if self.group_open => transaction.steps.push(step),
                    _ => self.undo.push(Transaction::new(label, vec![step])),
                }
            }
        }
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
        true
    }

    /// Applies edits of different objects that belong together, such as quads of several layers.
    /// Doing the same again continues the last one, like for a single edit.
    pub fn edit_all(&mut self, label: &str, ops: Vec<Op>) {
        let count = ops.len();
        if count > 0 && self.refuses() {
            return;
        }
        if self.continue_all(label, &ops) {
            self.drag_size = count;
            return;
        }
        let single = !self.group_open;
        if single {
            self.begin_group(label);
        }
        for op in ops {
            self.edit(label, op);
        }
        if single {
            self.end_group();
        }
        self.drag_size = count.max(1);
    }

    /// Replaces the last edits with new ones of the same objects. Returns whether that is what
    /// they are.
    fn continue_all(&mut self, label: &str, ops: &[Op]) -> bool {
        let Some(last) = self.undo.last() else {
            return false;
        };
        let count = ops.len();
        let Some(first) = last.steps.len().checked_sub(count).filter(|_| count > 0) else {
            return false;
        };
        let in_time = last.time.elapsed() < MERGE_WITHIN;
        let same = self.redo.is_empty() && last.label == label && first == 0 && in_time;
        let mut pairs = last.steps[first..].iter().zip(ops);
        if !(self.group_open || same) || !pairs.all(|(s, op)| s.op.is_replaced_by(op)) {
            return false;
        }
        let sent = last.steps[first..].iter().map(|s| s.last_seq);
        let unsent = self.outbox.len() >= count
            && sent.eq(self.outbox[self.outbox.len() - count..].iter().map(|o| o.0));
        for (i, op) in ops.iter().enumerate() {
            let seq = match unsent {
                true => self.replace_unsent(op, count - i).map(|_| None),
                false => self.perform(op.clone()).map(|(seq, _)| Some(seq)),
            };
            if let (Some(seq), Some(last)) = (seq, self.undo.last_mut()) {
                let step = &mut last.steps[first + i];
                step.last_seq = seq.unwrap_or(step.last_seq);
                step.op = op.clone();
                last.time = Instant::now();
            }
        }
        self.redo.clear();
        true
    }

    /// Applies an edit in place of an earlier one that the server does not know about yet, which
    /// is the last one for `back` = 1. The edits after it must be about other objects.
    fn replace_unsent(&mut self, op: &Op, back: usize) -> Option<Op> {
        let inverse = self.apply(op)?;
        let unsent = self.outbox.iter_mut().rev().nth(back - 1);
        let pending = self.pending.iter_mut().rev().nth(back - 1);
        if let (Some(unsent), Some(pending)) = (unsent, pending) {
            unsent.1 = op.clone();
            pending.op = op.clone();
            pending.inverse.get_or_insert_with(|| inverse.clone());
        }
        Some(inverse)
    }

    fn perform(&mut self, op: Op) -> Option<(u64, Op)> {
        let inverse = self.apply(&op)?;
        let seq = self.next_seq;
        self.next_seq += 1;
        if self.online {
            self.outbox.push((seq, op.clone()));
            self.pending.push_back(Pending {
                seq,
                op,
                inverse: Some(inverse.clone()),
            });
        }
        Some((seq, inverse))
    }

    fn apply(&mut self, op: &Op) -> Option<Op> {
        let inverse = op.apply(&mut self.map)?;
        self.revision += 1;
        // Resizing one layer can affect others, all of which are part of the inverse.
        if let Op::SetTiles(old) = &inverse {
            self.changes
                .extend(old.iter().map(|(id, _)| Change::Layer(*id)));
            return Some(inverse);
        }
        self.changes.push(match op {
            Op::SetCells { layer, cells } => {
                let (mut min, mut max) = ([u16::MAX; 2], [0; 2]);
                for (x, y, _) in cells {
                    min = [min[0].min(*x), min[1].min(*y)];
                    max = [max[0].max(*x), max[1].max(*y)];
                }
                Change::Cells {
                    layer: *layer,
                    min,
                    max,
                }
            }
            Op::SetQuads { layer, .. }
            | Op::InsertQuads { layer, .. }
            | Op::RemoveQuads { layer, .. }
            | Op::MoveQuad { layer, .. } => Change::Layer(*layer),
            // Envelopes are looked up whenever the map is drawn, the others are not part of it.
            Op::SetEnvelope(_)
            | Op::InsertEnvelope { .. }
            | Op::RemoveEnvelope(_)
            | Op::MoveEnvelope { .. }
            | Op::SetLayerSound { .. }
            | Op::SetSource { .. }
            | Op::InsertSources { .. }
            | Op::RemoveSources { .. }
            | Op::InsertSound { .. }
            | Op::RemoveSound(_)
            | Op::SetSound(_)
            | Op::RenameSound { .. }
            | Op::SetImageProps { .. }
            | Op::SetInfo(_)
            | Op::InsertSetting { .. }
            | Op::RemoveSetting(_)
            | Op::MoveSetting { .. }
            | Op::SetSetting(_) => return Some(inverse),
            _ => Change::Map,
        });
        Some(inverse)
    }

    pub fn undo(&mut self) -> bool {
        if self.refuses() {
            return false;
        }
        self.end_group();
        let Some(transaction) = self.undo.pop() else {
            return false;
        };
        let reverted = self.revert(transaction);
        match reverted.steps.is_empty() {
            true => self.overtaken = true,
            false => self.redo.push(reverted),
        }
        true
    }

    pub fn redo(&mut self) -> bool {
        if self.refuses() {
            return false;
        }
        self.end_group();
        let Some(transaction) = self.redo.pop() else {
            return false;
        };
        let reverted = self.revert(transaction);
        match reverted.steps.is_empty() {
            true => self.overtaken = true,
            false => self.undo.push(reverted),
        }
        true
    }

    fn revert(&mut self, transaction: Transaction) -> Transaction {
        let mut steps = vec![];
        for step in transaction.steps.into_iter().rev() {
            let Some(op) = step.op.guarded_inverse(&step.inverse, &self.map) else {
                continue;
            };
            if let Some((seq, inverse)) = self.perform(op.clone()) {
                steps.push(Step {
                    op,
                    inverse,
                    seq,
                    last_seq: seq,
                });
            }
        }
        Transaction::new(&transaction.label, steps)
    }

    /// Labels of what can be undone (oldest first) and redone (next one first).
    pub fn history(&self) -> (impl Iterator<Item = &str>, impl Iterator<Item = &str>) {
        (
            self.undo.iter().map(|t| t.label.as_str()),
            self.redo.iter().rev().map(|t| t.label.as_str()),
        )
    }

    /// Whether a group was begun and not ended
    pub fn is_editing(&self) -> bool {
        self.group_open
    }

    pub fn is_online(&self) -> bool {
        self.online
    }

    /// Edits from now on are collected for the server. The server must have the same map.
    pub fn go_online(&mut self) {
        self.online = true;
    }

    /// The server has assigned a client number, which makes new ids unique.
    pub fn set_client(&mut self, client: u32) {
        self.next_id = self.next_id.max(((client as u64) << CLIENT_SHIFT) + 1);
    }

    /// Continues alone with the current map.
    pub fn go_offline(&mut self) {
        self.online = false;
        self.read_only = false;
        self.pending.clear();
        self.outbox.clear();
    }

    /// Continues with the server's map after the connection was lost. Of the local edits, it has
    /// those up to `applied`. The others are applied to it and sent again.
    pub fn rejoin(&mut self, mut map: Map, client: u32, applied: u64) {
        // What is still the same does not have to be uploaded again.
        for image in &mut map.images {
            let old = self.map.images.iter().find(|i| i.id == image.id);
            if let Some(old) = old.filter(|old| old.pixels == image.pixels) {
                image.pixels.clone_from(&old.pixels);
            }
        }
        let old = std::mem::replace(&mut self.map, map);
        self.revision += 1;
        let mut pending = std::mem::take(&mut self.pending);
        pending.retain(|p| p.seq > applied);
        self.reapply(pending);
        self.outbox = self.pending.iter().map(|p| (p.seq, p.op.clone())).collect();
        self.changes.push(Change::Map);
        for layer in self.map.layers() {
            let same = |old: &Layer| old.content == layer.content;
            if !old.layer(layer.id).is_some_and(same) {
                self.changes.push(Change::Layer(layer.id));
            }
        }
        self.online = true;
        self.set_client(client);
    }

    /// Local edits that have to be sent to the server. While something is being dragged, its
    /// newest position is held back for a moment, as the next one will replace it.
    pub fn take_outbox(&mut self) -> Vec<(u64, Op)> {
        let dragged = matches!(
            self.outbox.last(),
            Some((
                _,
                Op::SetQuads { .. } | Op::SetSource { .. } | Op::SetEnvelope(_)
            ))
        );
        if !dragged || !self.group_open {
            return std::mem::take(&mut self.outbox);
        }
        if self.drag_sent.elapsed() < DRAG_INTERVAL {
            let kept = self.outbox.len().saturating_sub(self.drag_size);
            let newest = self.outbox.split_off(kept);
            return std::mem::replace(&mut self.outbox, newest);
        }
        self.drag_sent = Instant::now();
        std::mem::take(&mut self.outbox)
    }

    /// The server has confirmed the oldest pending local edit.
    pub fn acknowledge(&mut self, seq: u64) {
        if self.pending.front().is_some_and(|p| p.seq == seq) {
            self.pending.pop_front();
        }
    }

    /// The map without the local edits that the server has not confirmed yet
    pub fn confirmed(&self) -> Map {
        let mut map = self.map.clone();
        for pending in self.pending.iter().rev() {
            if let Some(inverse) = &pending.inverse {
                inverse.apply(&mut map);
            }
        }
        map
    }

    /// Applies an operation of someone else.
    pub fn receive(&mut self, op: &Op) {
        let pending = self.take_back();
        self.apply(op);
        self.reapply(pending);
    }

    /// The server has not accepted a local edit, so it is reverted and forgotten.
    pub fn deny(&mut self, seq: u64) {
        let mut pending = self.take_back();
        pending.retain(|p| p.seq != seq);
        self.reapply(pending);
        let group = self.group_open.then(|| self.undo.pop()).flatten();
        for list in [&mut self.undo, &mut self.redo] {
            for transaction in list.iter_mut() {
                transaction.steps.retain(|s| s.seq != seq);
            }
            list.retain(|t| !t.steps.is_empty());
        }
        if let Some(mut group) = group {
            group.steps.retain(|s| s.seq != seq);
            self.undo.push(group);
        }
    }

    /// Reverts all local edits that the server has not confirmed yet.
    fn take_back(&mut self) -> VecDeque<Pending> {
        let mut pending = std::mem::take(&mut self.pending);
        for p in pending.iter_mut().rev() {
            if let Some(inverse) = p.inverse.take() {
                self.apply(&inverse);
            }
        }
        pending
    }

    /// Applies local edits again, on top of a map that has changed.
    fn reapply(&mut self, mut pending: VecDeque<Pending>) {
        for p in &mut pending {
            p.inverse = self.apply(&p.op);
            // What undoing has to restore may be different now.
            if let Some(inverse) = &p.inverse {
                let steps = self
                    .undo
                    .iter_mut()
                    .chain(&mut self.redo)
                    .rev()
                    .flat_map(|t| &mut t.steps);
                if let Some(step) = steps.into_iter().find(|s| s.seq == p.seq) {
                    step.inverse = inverse.clone();
                }
            }
        }
        self.pending = pending;
    }
}

fn content_ids(layer: &Layer) -> impl Iterator<Item = Id> {
    let (quads, sources) = match &layer.content {
        LayerContent::Quads(quads) => (&quads[..], &[][..]),
        LayerContent::Sounds { sources, .. } => (&[][..], &sources[..]),
        LayerContent::Tiles(_) => (&[][..], &[][..]),
    };
    let sources = sources.iter().map(|s| s.id);
    quads.iter().map(|q| q.id).chain(sources)
}

pub(crate) fn highest_id(map: &Map) -> u64 {
    let groups = map.groups.iter().map(|g| g.id);
    let ids = groups
        .chain(map.layers().map(|l| l.id))
        .chain(map.images.iter().map(|i| i.id))
        .chain(map.sounds.iter().map(|s| s.id))
        .chain(map.envelopes.iter().map(|e| e.id))
        .chain(map.settings.iter().map(|s| s.id))
        .chain(map.layers().flat_map(content_ids));
    ids.map(|id| id.0).max().unwrap_or(0)
}

use crate::Op;
use ddmap::{Id, Map};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

const MAX_UNDO: usize = 500;
/// Dragging a value makes many small edits, which are undone together.
const MERGE_WITHIN: Duration = Duration::from_millis(700);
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
    seq: u64,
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
        let same_target = match (&step.op, op) {
            (Op::SetLayerProps { layer: a, .. }, Op::SetLayerProps { layer: b, .. }) => a == b,
            (Op::SetGroupProps { group: a, .. }, Op::SetGroupProps { group: b, .. }) => a == b,
            _ => false,
        };
        same_target && self.time.elapsed() < MERGE_WITHIN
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
    online: bool,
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
            online: false,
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

    /// Applies a local edit. Returns whether it was possible.
    pub fn edit(&mut self, label: &str, op: Op) -> bool {
        let Some((seq, inverse)) = self.perform(op.clone()) else {
            return false;
        };
        let after_undo = !self.redo.is_empty();
        self.redo.clear();
        let step = Step { op, inverse, seq };
        match self.undo.last_mut() {
            Some(transaction) if self.group_open => transaction.steps.push(step),
            Some(last) if !after_undo && last.label == label && last.continues_with(&step.op) => {
                last.steps[0].op = step.op;
                last.time = Instant::now();
            }
            _ => self.undo.push(Transaction::new(label, vec![step])),
        }
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
        true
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
            _ => Change::Map,
        });
        Some(inverse)
    }

    pub fn undo(&mut self) -> bool {
        self.end_group();
        let Some(transaction) = self.undo.pop() else {
            return false;
        };
        let reverted = self.revert(transaction);
        self.redo.push(reverted);
        true
    }

    pub fn redo(&mut self) -> bool {
        self.end_group();
        let Some(transaction) = self.redo.pop() else {
            return false;
        };
        let reverted = self.revert(transaction);
        self.undo.push(reverted);
        true
    }

    fn revert(&mut self, transaction: Transaction) -> Transaction {
        let mut steps = vec![];
        for step in transaction.steps.into_iter().rev() {
            let Some(op) = step.op.guarded_inverse(&step.inverse, &self.map) else {
                continue;
            };
            if let Some((seq, inverse)) = self.perform(op.clone()) {
                steps.push(Step { op, inverse, seq });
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
        self.pending.clear();
        self.outbox.clear();
    }

    /// Local edits that have to be sent to the server.
    pub fn take_outbox(&mut self) -> Vec<(u64, Op)> {
        std::mem::take(&mut self.outbox)
    }

    /// The server has confirmed the oldest pending local edit.
    pub fn acknowledge(&mut self, seq: u64) {
        if self.pending.front().is_some_and(|p| p.seq == seq) {
            self.pending.pop_front();
        }
    }

    /// Applies an operation of someone else.
    pub fn receive(&mut self, op: &Op) {
        let mut pending = std::mem::take(&mut self.pending);
        for p in pending.iter_mut().rev() {
            if let Some(inverse) = p.inverse.take() {
                self.apply(&inverse);
            }
        }
        self.apply(op);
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

pub(crate) fn highest_id(map: &Map) -> u64 {
    let groups = map.groups.iter().map(|g| g.id);
    let ids = groups
        .chain(map.layers().map(|l| l.id))
        .chain(map.images.iter().map(|i| i.id));
    ids.map(|id| id.0).max().unwrap_or(0)
}

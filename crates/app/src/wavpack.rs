//! Reads WavPack files, which DDNet's sounds are. Only what DDNet plays as well is supported:
//! sounds with 16 bits, packed with or without losses.

/// The rates that have a number of their own
const RATES: [u32; 15] = [
    6000, 8000, 9600, 11025, 12000, 16000, 22050, 24000, 32000, 44100, 48000, 64000, 88200, 96000,
    192_000,
];
/// Longer sounds are cut off, so that a broken file cannot fill the memory.
const MAX_SAMPLES: usize = 192_000 * 60;
const MAX_TERMS: usize = 16;

pub struct Sound {
    pub rate: u32,
    /// A left and a right value for each point in time
    pub samples: Vec<[i16; 2]>,
}

/// Bits from the lowest one of each byte on. After the end there are only zeros.
struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn bit(&mut self) -> u32 {
        let byte = self.bytes.get(self.at / 8).copied().unwrap_or(0);
        let bit = byte >> (self.at % 8) & 1;
        self.at += 1;
        bit as u32
    }

    fn number(&mut self, bits: u32) -> u32 {
        (0..bits).fold(0, |number, i| number | self.bit() << i)
    }

    /// Counts how many ones there are before a zero.
    fn ones(&mut self) -> u32 {
        (0..33).take_while(|_| self.bit() == 1).count() as u32
    }

    /// A number that is longer the more ones there are
    fn long(&mut self) -> Option<u32> {
        match self.ones() {
            short @ 0..2 => Some(short),
            length @ 2..32 => Some(self.number(length - 1) | 1 << (length - 1)),
            _ => None,
        }
    }

    /// A number from 0 to `max`, where small ones are shorter
    fn up_to(&mut self, max: u32) -> u32 {
        if max == 0 {
            return 0;
        }
        let bits = max.ilog2();
        let short = (2u64 << bits) - max as u64 - 1;
        let number = self.number(bits) as u64;
        match number < short {
            true => number as u32,
            false => (number * 2 - short) as u32 + self.bit(),
        }
    }
}

/// How big the numbers of a side usually are, in three steps
type Medians = [u32; 3];

fn grow(medians: &mut Medians, i: usize) {
    let step = 128 >> i;
    medians[i] = medians[i].wrapping_add((medians[i].wrapping_add(step) / step).wrapping_mul(5));
}

fn shrink(medians: &mut Medians, i: usize) {
    let step = 128 >> i;
    medians[i] =
        medians[i].wrapping_sub((medians[i].wrapping_add(step - 2) / step).wrapping_mul(2));
}

/// How exact the numbers of a side are, if they were packed with losses
#[derive(Clone, Copy, Default)]
struct Exactness {
    /// The logarithm of how big the numbers are, which changes slowly
    level: i32,
    /// The bits for each number, times 65536, and how much that changes each time
    rate: u32,
    change: u32,
    /// The biggest difference to the real number
    limit: u32,
}

impl Exactness {
    fn step(&self) -> i32 {
        (self.level + 0x80) >> 8
    }
}

/// Reads the numbers that remain when all predictions are taken away.
struct Rests<'a> {
    bits: Bits<'a>,
    medians: [Medians; 2],
    /// How many zeros follow
    zeros: u32,
    is_zero: bool,
    is_more: bool,
    /// Only if there are losses
    exactness: Option<[Exactness; 2]>,
    /// Whether the size of the numbers decides about the losses
    follows_level: bool,
    sides: usize,
}

impl Rests<'_> {
    fn update_limits(&mut self) {
        let Some(sides) = &mut self.exactness else {
            return;
        };
        let sides = &mut sides[..self.sides];
        for side in &mut *sides {
            side.rate = side.rate.wrapping_add(side.change);
        }
        let mut rates = [0; 2];
        for (rate, side) in rates.iter_mut().zip(&*sides) {
            *rate = (side.rate >> 16) as i32;
        }
        if let ([a, b], true) = (&*sides, self.follows_level) {
            // Both share the bits, where the louder one gets more.
            let more = (b.step() - a.step() + rates[1] + 1) >> 1;
            rates = match rates[0] {
                all if more > all => [0, all * 2],
                all if -more > all => [all * 2, 0],
                all => [all - more, all + more],
            };
        }
        for (side, rate) in sides.iter_mut().zip(rates) {
            let size = match self.follows_level {
                true => side.step() - rate + 0x100,
                false => rate,
            };
            let is_exact = self.follows_level && size <= 0;
            side.limit = if is_exact {
                0
            } else {
                exp2(size as i16) as u32
            };
        }
    }

    fn quieter(&mut self, side: usize) {
        if let Some(sides) = &mut self.exactness {
            sides[side].level -= sides[side].step();
        }
    }

    fn next(&mut self, side: usize) -> Option<i32> {
        let is_quiet = self.medians.iter().all(|m| m[0] < 2);
        if is_quiet && !self.is_zero && !self.is_more {
            if self.zeros > 0 {
                self.zeros -= 1;
                if self.zeros > 0 {
                    self.quieter(side);
                    return Some(0);
                }
            } else {
                self.zeros = self.bits.long()?;
                if self.zeros > 0 {
                    self.medians = Default::default();
                    self.quieter(side);
                    return Some(0);
                }
            }
        }
        let mut count = 0;
        if !std::mem::take(&mut self.is_zero) {
            count = self.bits.ones();
            if count == 16 {
                count = count.checked_add(self.bits.long()?)?;
            }
            let was_more = std::mem::replace(&mut self.is_more, count & 1 == 1);
            count = count / 2 + was_more as u32;
            self.is_zero = !self.is_more;
        }
        if side == 0 {
            self.update_limits();
        }
        let medians = &mut self.medians[side];
        let size = |medians: &Medians, i: usize| (medians[i] >> 4) + 1;
        let mut base = 0u32;
        for i in 0..2.min(count as usize) {
            base = base.wrapping_add(size(medians, i));
        }
        let last = 2.min(count as usize);
        let range = size(medians, last);
        base = base.wrapping_add(range.wrapping_mul(count.saturating_sub(2)));
        (0..last).for_each(|i| grow(medians, i));
        match count {
            0..=2 => shrink(medians, last),
            _ => grow(medians, last),
        }
        let mut range = range - 1;
        let exactness = self.exactness.as_mut().map(|e| &mut e[side]);
        let limit = exactness.as_ref().map_or(0, |e| e.limit);
        let value = if limit == 0 {
            base.wrapping_add(self.bits.up_to(range))
        } else {
            // Halves the range until it is exact enough.
            loop {
                let half = range.div_ceil(2);
                if range <= limit {
                    break base.wrapping_add(half);
                }
                if self.bits.bit() == 1 {
                    range -= half;
                    base = base.wrapping_add(half);
                } else {
                    range = half - 1;
                }
            }
        };
        let is_negative = self.bits.bit() == 1;
        if let (Some(side), true) = (exactness, self.follows_level) {
            side.level += log2(value) - side.step();
        }
        let value = value as i32;
        Some(if is_negative { !value } else { value })
    }
}

/// Predicts a value from those before it, or from the other side.
#[derive(Default)]
struct Term {
    kind: i32,
    delta: i32,
    weights: [i32; 2],
    history: [[i32; 8]; 2],
}

fn weighted(weight: i32, value: i32) -> i32 {
    ((weight as i64 * value as i64 + 512) >> 10) as i32
}

impl Term {
    /// Undoes the prediction for the point in time `at`.
    fn apply(&mut self, at: usize, values: &mut [i32; 2], sides: usize) {
        if self.kind > 0 {
            for side in 0..sides {
                let old = &mut self.history[side];
                let (guess, to) = match self.kind {
                    17 => (old[0].wrapping_mul(2).wrapping_sub(old[1]), 0),
                    18 => (old[0].wrapping_mul(3).wrapping_sub(old[1]) >> 1, 0),
                    back => (old[at % 8], (at + back as usize) % 8),
                };
                if self.kind > 8 {
                    old[1] = old[0];
                }
                let rest = values[side];
                values[side] = rest.wrapping_add(weighted(self.weights[side], guess));
                if guess != 0 && rest != 0 {
                    let same = (guess ^ rest) >= 0;
                    self.weights[side] += if same { self.delta } else { -self.delta };
                }
                old[to] = values[side];
            }
            return;
        }
        // One side is predicted from the last value of the other one, and in some kinds the other
        // side from the new value of it.
        let first = (self.kind != -1) as usize;
        for side in [first, 1 - first] {
            let guess = match side == first || self.kind == -3 {
                true => self.history[side][0],
                false => values[1 - side],
            };
            let rest = values[side];
            values[side] = rest.wrapping_add(weighted(self.weights[side], guess));
            if guess != 0 && rest != 0 {
                let same = (guess ^ rest) >= 0;
                let weight = self.weights[side] + if same { self.delta } else { -self.delta };
                self.weights[side] = weight.clamp(-1024, 1024);
            }
        }
        self.history[0][0] = values[1];
        self.history[1][0] = values[0];
    }
}

/// Numbers are stored by their logarithm.
fn exp2(value: i16) -> i32 {
    let size = value.unsigned_abs() as u32;
    let part = (((size & 255) as f64 / 256.0).exp2() * 256.0).round() as i64;
    let shift = (size >> 8).min(31);
    let result = if shift > 9 {
        part << (shift - 9)
    } else {
        part >> (9 - shift)
    };
    (if value < 0 { -result } else { result }) as i32
}

fn log2(value: u32) -> i32 {
    if value < 2 {
        return value as i32 * 256;
    }
    let value = value.saturating_add(value >> 9);
    let bits = value.ilog2() + 1;
    let part = match bits < 9 {
        true => value << (9 - bits),
        false => value >> (bits - 9),
    };
    let part = (1.0 + (part & 255) as f64 / 256.0).log2() * 256.0;
    ((bits << 8) + part.round() as u32) as i32
}

fn words(bytes: &[u8]) -> impl Iterator<Item = i32> {
    let words = bytes.chunks_exact(2);
    words.map(|w| exp2(i16::from_le_bytes([w[0], w[1]])))
}

struct Block<'a> {
    flags: u32,
    count: usize,
    checksum: u32,
    body: &'a [u8],
}

fn blocks(mut bytes: &[u8]) -> impl Iterator<Item = Block<'_>> {
    std::iter::from_fn(move || {
        let number = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
        let size = number(4)? as usize;
        let block = Block {
            count: number(20)? as usize,
            flags: number(24)?,
            checksum: number(28)?,
            body: bytes.get(32..size.checked_add(8)?)?,
        };
        let is_known = bytes.starts_with(b"wvpk");
        bytes = &bytes[size + 8..];
        is_known.then_some(block)
    })
}

/// The parts of a block with their kinds
fn parts(mut bytes: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    std::iter::from_fn(move || {
        let kind = *bytes.first()?;
        let (size, start) = match kind & 0x80 {
            0 => (*bytes.get(1)? as usize, 2),
            _ => {
                let size = bytes.get(1..4)?;
                (
                    u32::from_le_bytes([size[0], size[1], size[2], 0]) as usize,
                    4,
                )
            }
        };
        let is_odd = (kind & 0x40 != 0) as usize;
        let part = bytes.get(start..start + (size * 2).checked_sub(is_odd)?)?;
        bytes = bytes.get(start + size * 2..).unwrap_or_default();
        Some((kind & 0x3f, part))
    })
}

fn decode_block(block: &Block, samples: &mut Vec<[i16; 2]>) -> Option<()> {
    let has = |bit: u32| block.flags >> bit & 1 == 1;
    // A block can have one side only because both are the same.
    let sides = if has(2) || has(30) { 1 } else { 2 };
    let mut terms: Vec<Term> = vec![];
    let mut medians = [Medians::default(); 2];
    let mut exactness = [Exactness::default(); 2];
    let mut bits = None;
    for (kind, part) in parts(block.body) {
        match kind {
            // They are stored in the opposite order.
            2 => {
                let term = |byte: &u8| Term {
                    kind: (byte & 31) as i32 - 5,
                    delta: (byte >> 5) as i32,
                    ..Term::default()
                };
                terms = part.iter().rev().map(term).collect();
                let is_known = |t: &Term| {
                    matches!(t.kind, 1..=8 | 17 | 18) || sides == 2 && matches!(t.kind, -3..=-1)
                };
                if terms.len() > MAX_TERMS || !terms.iter().all(is_known) {
                    return None;
                }
            }
            3 => {
                for (term, weights) in terms.iter_mut().rev().zip(part.chunks_exact(sides)) {
                    for (weight, byte) in term.weights.iter_mut().zip(weights) {
                        *weight = *byte as i8 as i32 * 8;
                        if *weight > 0 {
                            *weight += (*weight + 64) >> 7;
                        }
                    }
                }
            }
            4 => {
                let mut values = words(part);
                for term in terms.iter_mut().rev() {
                    let count = match term.kind {
                        17 | 18 => 2,
                        ..0 => 1,
                        back => back as usize,
                    };
                    // Those with several values have all of a side first only for the two special
                    // kinds.
                    if term.kind > 8 {
                        for side in 0..sides {
                            for i in 0..count {
                                term.history[side][i] = values.next().unwrap_or(0);
                            }
                        }
                    } else {
                        for i in 0..count {
                            for side in 0..sides {
                                term.history[side][i] = values.next().unwrap_or(0);
                            }
                        }
                    }
                }
            }
            5 => {
                let mut values = words(part);
                for medians in &mut medians[..sides] {
                    *medians = [0; 3].map(|_| values.next().unwrap_or(0) as u32);
                }
            }
            6 => {
                let mut values = part
                    .chunks_exact(2)
                    .map(|w| i16::from_le_bytes([w[0], w[1]]));
                if has(9) {
                    for side in &mut exactness[..sides] {
                        side.level = exp2(values.next()?);
                    }
                }
                for side in &mut exactness[..sides] {
                    side.rate = (values.next()? as u16 as u32) << 16;
                }
                for side in &mut exactness[..sides] {
                    side.change = exp2(values.next().unwrap_or(0)) as u32;
                }
            }
            10 => bits = Some(part),
            _ => {}
        }
    }
    let bits = Bits {
        bytes: bits?,
        at: 0,
    };
    let mut rests = Rests {
        bits,
        medians,
        zeros: 0,
        is_zero: false,
        is_more: false,
        exactness: has(3).then_some(exactness),
        follows_level: has(9),
        sides,
    };
    let shift = block.flags >> 13 & 31;
    let mut checksum = u32::MAX;
    let start = samples.len();
    for at in 0..block.count.min(MAX_SAMPLES.saturating_sub(start)) {
        // A broken file could promise more than it has.
        if rests.bits.at > rests.bits.bytes.len() * 8 + 64 && rests.zeros == 0 {
            return None;
        }
        let mut values = [0; 2];
        for (side, value) in values[..sides].iter_mut().enumerate() {
            *value = rests.next(side)?;
        }
        for term in &mut terms {
            term.apply(at, &mut values, sides);
        }
        if sides == 2 && has(4) {
            values[1] = values[1].wrapping_sub(values[0] >> 1);
            values[0] = values[0].wrapping_add(values[1]);
        }
        for value in &values[..sides] {
            checksum = checksum.wrapping_mul(3).wrapping_add(*value as u32);
        }
        if sides == 1 {
            values[1] = values[0];
        }
        let limit = 0x8000 >> shift.min(15);
        let values = values.map(|v| {
            if has(3) {
                v.clamp(-limit, limit - 1)
            } else {
                v
            }
        });
        samples.push(values.map(|v| (v << shift) as i16));
    }
    if checksum != block.checksum && samples.len() < MAX_SAMPLES {
        samples.truncate(start);
        return None;
    }
    Some(())
}

pub fn decode(bytes: &[u8]) -> Option<Sound> {
    let mut samples = vec![];
    let mut rate = None;
    // Some have a last block with only a comment.
    for block in blocks(bytes).filter(|b| b.count > 0) {
        let is_16_bit = block.flags & 3 == 1;
        // With fractions or numbers that are longer
        let is_other = block.flags & (1 << 7 | 1 << 8) != 0;
        // More than two channels
        let is_part = block.flags >> 11 & 3 != 3;
        if !is_16_bit || is_other || is_part {
            return None;
        }
        rate = rate.or(Some(*RATES.get((block.flags >> 23 & 15) as usize)?));
        decode_block(&block, &mut samples)?;
    }
    let rate = rate.filter(|_| !samples.is_empty())?;
    Some(Sound { rate, samples })
}

#[cfg(test)]
mod tests {
    use super::*;

    // Whether the files are read correctly is known from their checksums, which `decode` compares.
    #[test]
    fn broken_files_do_no_harm() {
        let file = crate::assets::sound("foley_dbljump-01.wv").unwrap();
        let sound = decode(file).unwrap();
        assert_eq!((sound.rate, sound.samples.len()), (48000, 3203));
        assert!(decode(b"").is_none() && decode(b"wvpk").is_none());
        for end in (0..file.len()).step_by(13) {
            assert!(decode(&file[..end]).is_none());
        }
        for at in 0..file.len() {
            let mut file = file.to_vec();
            file[at] ^= 0x55;
            let _ = decode(&file);
        }
    }
}

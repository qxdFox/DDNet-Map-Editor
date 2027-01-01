//! Changing the points of envelopes, and where they are in the envelope editor.
//!
//! Everything that is dragged is calculated from how the envelope was at the start of the drag, so
//! that nothing gets lost by rounding or by moving points to a limit and back.

use ddmap::{CURVE_BEZIER, EnvPoint, Envelope, Id};
use eframe::egui::{Pos2, Rect, pos2};

pub const CURVES: [&str; 6] = ["Step", "Linear", "Slow", "Fast", "Smooth", "Bezier"];
/// Seconds and values that can be shown at once
const ZOOM_LIMITS: [[f64; 2]; 2] = [[0.1, 600.0], [0.1, 32000.0]];
/// Values of sounds and colors have to be between 0 and this.
const ONE: i32 = 1024;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Part {
    Value,
    /// The ends of the lines that shape a bezier curve
    In,
    Out,
}

/// Something that can be dragged
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Handle {
    pub part: Part,
    pub point: usize,
    pub channel: usize,
}

/// Index and channel of a point
pub type Selected = (usize, usize);

/// Which part of an envelope is shown: x is the time in seconds, y the value.
#[derive(Debug, Clone, Copy)]
pub struct View {
    /// Where the origin is, as a part of the shown area from the bottom left
    pub offset: [f64; 2],
    /// How much is shown at once
    pub zoom: [f64; 2],
}

impl View {
    pub fn screen(&self, area: Rect, time: f64, value: f64) -> Pos2 {
        let at = |i: usize, v: f64| (self.offset[i] + v / self.zoom[i]) as f32;
        pos2(
            area.left() + at(0, time) * area.width(),
            area.bottom() - at(1, value) * area.height(),
        )
    }

    /// Time and value at a position
    pub fn at(&self, area: Rect, position: Pos2) -> [f64; 2] {
        let part = [
            (position.x - area.left()) / area.width(),
            (area.bottom() - position.y) / area.height(),
        ];
        [0, 1].map(|i| (part[i] as f64 - self.offset[i]) * self.zoom[i])
    }

    /// Zooms in one direction. What is at `anchor`, a part of the shown area, stays there.
    pub fn zoom_by(&mut self, axis: usize, factor: f64, anchor: f64) {
        let old = self.zoom[axis];
        let [min, max] = ZOOM_LIMITS[axis];
        self.zoom[axis] = (old * factor).clamp(min, max);
        self.offset[axis] = anchor - (anchor - self.offset[axis]) * old / self.zoom[axis];
    }

    /// Shows all of an envelope with some space around it.
    pub fn fit(envelope: &Envelope, active: [bool; 4]) -> Self {
        let shown = handles(envelope, active).filter_map(|h| position(envelope, h));
        let values = shown.map(|(_, value)| value as f64 / ONE as f64);
        let range = values.fold(None, |range: Option<[f64; 2]>, v| {
            let [min, max] = range.unwrap_or([v, v]);
            Some([min.min(v), max.max(v)])
        });
        // A single point still needs room for the next one.
        let end = match end(envelope) {
            0 => 2.0,
            end => end as f64 / 1000.0,
        };
        let ranges = [[0.0, end], range.unwrap_or([0.0, 1.0])];
        let zoom = [0, 1].map(|i| {
            let [min, max] = ZOOM_LIMITS[i];
            ((ranges[i][1] - ranges[i][0]) * 1.25).clamp(min, max)
        });
        let center = ranges.map(|r| (r[0] + r[1]) / 2.0);
        Self {
            offset: [0, 1].map(|i| 0.5 - center[i] / zoom[i]),
            zoom,
        }
    }
}

/// When it starts again, in milliseconds
pub fn end(envelope: &Envelope) -> i32 {
    envelope.points.last().map_or(0, |p| p.time)
}

/// The values at a time. Behind the end, it stays there instead of starting again.
pub fn held(envelope: &Envelope, millis: f64) -> Option<[f32; 4]> {
    let last = envelope.points.last()?;
    match millis >= last.time as f64 {
        true => Some(std::array::from_fn(|c| last.values[c] as f32 / ONE as f32)),
        false => envelope.eval(millis),
    }
}

/// The first time at which an envelope is at the same place as now
pub fn wrapped(millis: f64, offset: i32, end: i32) -> f64 {
    let (offset, end) = (offset as f64, end as f64);
    if end <= 0.0 || millis + offset <= end {
        return millis;
    }
    let time = (millis + offset) % end - offset;
    match time < 0.0 {
        true => time + (-time / end).ceil() * end,
        false => time,
    }
}

/// Sets the values at a time. If there is no point yet, it gets one with the curve that it is on.
pub fn set_key(start: &Envelope, time: i32, values: [i32; 4]) -> Envelope {
    let mut new = start.clone();
    if let Some((mut more, _)) = add_point(start, time.max(0)) {
        let index = more.points.partition_point(|p| p.time < time);
        if index > 0 && index < more.points.len() {
            more.points[index].curve = more.points[index - 1].curve;
        }
        new = more;
    }
    let time = time.clamp(0, end(&new));
    if let Some(point) = new.points.iter_mut().find(|p| p.time == time) {
        for c in 0..start.channels as usize {
            point.values[c] = limited(start, values[c] as f64);
        }
    }
    new
}

/// Time and value of a handle, or `None` if it is not shown.
pub fn position(envelope: &Envelope, handle: Handle) -> Option<(i32, i32)> {
    let c = handle.channel;
    let point = envelope.points.get(handle.point)?;
    let is_bezier = |i: usize| envelope.points[i].curve == CURVE_BEZIER;
    let tangent = match handle.part {
        Part::Value => return Some((point.time, point.values[c])),
        Part::In if handle.point > 0 && is_bezier(handle.point - 1) => 0,
        Part::Out if handle.point + 1 < envelope.points.len() && is_bezier(handle.point) => 2,
        _ => return None,
    };
    Some((
        point.time.saturating_add(point.bezier[tangent][c]),
        point.values[c].saturating_add(point.bezier[tangent + 1][c]),
    ))
}

/// Everything that could be dragged, in the order in which it is drawn
pub fn handles(envelope: &Envelope, active: [bool; 4]) -> impl Iterator<Item = Handle> {
    let points = envelope.points.len();
    let channels = (0..envelope.channels as usize).filter(move |c| active[*c]);
    channels.flat_map(move |channel| {
        (0..points).flat_map(move |point| {
            [Part::Value, Part::Out, Part::In].map(|part| Handle {
                part,
                point,
                channel,
            })
        })
    })
}

fn has_limits(envelope: &Envelope) -> bool {
    envelope.channels != 3
}

fn limited(envelope: &Envelope, value: f64) -> i32 {
    let value = value.round() as i32;
    match has_limits(envelope) {
        true => value.clamp(0, ONE),
        false => value,
    }
}

/// Envelopes start at 0. Returns by how much all points were moved for that.
fn start_at_zero(envelope: &mut Envelope) -> i32 {
    let offset = envelope.points.first().map_or(0, |p| p.time);
    for point in &mut envelope.points {
        point.time = point.time.saturating_sub(offset);
    }
    offset
}

/// Between which times a selected point can be moved without passing one that is not selected
fn time_limits(envelope: &Envelope, selected: &[Selected], shown: [i32; 2]) -> Vec<[i64; 2]> {
    let mut is_selected = vec![false; envelope.points.len()];
    selected.iter().for_each(|(i, _)| is_selected[*i] = true);
    let mut limits = vec![shown.map(i64::from); envelope.points.len()];
    let mut low = shown[0] as i64;
    for (i, point) in envelope.points.iter().enumerate() {
        limits[i][0] = low.min(point.time as i64);
        if !is_selected[i] {
            low = low.max(point.time as i64 + 1);
        }
    }
    let mut high = shown[1] as i64;
    for (i, point) in envelope.points.iter().enumerate().rev() {
        limits[i][1] = high.max(point.time as i64);
        if !is_selected[i] {
            high = high.min(point.time as i64 - 1);
        }
    }
    limits
}

/// Moves points by milliseconds and 1/1024 of a value. `by` is changed to how far that is possible.
/// `shown` are the first and last time that can be seen. The second result is by how much the
/// whole envelope had to be moved, as it starts at 0.
pub fn move_points(
    start: &Envelope,
    selected: &[Selected],
    by: &mut [f64; 2],
    shown: [i32; 2],
) -> (Envelope, i32) {
    let limits = time_limits(start, selected, shown);
    for (i, _) in selected {
        let time = start.points[*i].time as i64;
        let [low, high] = limits[*i].map(|limit| (limit - time) as f64);
        by[0] = by[0].clamp(low, high);
    }
    let mut new = start.clone();
    for (i, channel) in selected {
        let old = &start.points[*i];
        new.points[*i].time = (old.time as f64 + by[0]).round() as i32;
        let value = &mut new.points[*i].values[*channel];
        *value = limited(start, old.values[*channel] as f64 + by[1]);
    }
    let moved = start_at_zero(&mut new);
    (new, moved)
}

/// Multiplies times and values of points, seen from 0 or from the middle of them.
pub fn scale_points(
    start: &Envelope,
    selected: &[Selected],
    by: &mut [f64; 2],
    from_middle: bool,
    shown: [i32; 2],
) -> (Envelope, i32) {
    let times = selected.iter().map(|(i, _)| start.points[*i].time);
    let values = selected.iter().map(|(i, c)| start.points[*i].values[*c]);
    let middle = |min: Option<i32>, max: Option<i32>| match (min, max) {
        (Some(min), Some(max)) if from_middle => (min as f64 + max as f64) / 2.0,
        _ => 0.0,
    };
    let center = [
        middle(times.clone().min(), times.max()),
        middle(values.clone().min(), values.max()),
    ];
    let limits = time_limits(start, selected, shown);
    by[0] = by[0].max(0.0);
    for (i, _) in selected {
        let distance = start.points[*i].time as f64 - center[0];
        if distance != 0.0 {
            let [a, b] = limits[*i].map(|limit| (limit as f64 - center[0]) / distance);
            by[0] = by[0].clamp(a.min(b), a.max(b));
        }
    }
    let scaled = |value: i32, axis: usize| (value as f64 - center[axis]) * by[axis] + center[axis];
    let mut new = start.clone();
    for (i, channel) in selected {
        let old = &start.points[*i];
        new.points[*i].time = scaled(old.time, 0).round() as i32;
        new.points[*i].values[*channel] = limited(start, scaled(old.values[*channel], 1));
    }
    for i in 1..new.points.len() {
        let after = new.points[i - 1].time.saturating_add(1);
        new.points[i].time = new.points[i].time.max(after);
    }
    let moved = start_at_zero(&mut new);
    (new, moved)
}

/// Moves the end of a line that shapes a bezier curve.
pub fn move_tangent(start: &Envelope, handle: Handle, by: [f64; 2]) -> Envelope {
    let mut new = start.clone();
    let point = &mut new.points[handle.point];
    let side = if handle.part == Part::In { 0 } else { 2 };
    let moved = |axis: usize| point.bezier[side + axis][handle.channel] as f64 + by[axis];
    // They cannot be on the other side of their point.
    let time = match handle.part {
        Part::In => moved(0).min(0.0),
        _ => moved(0).max(0.0),
    };
    let values = [time, moved(1)].map(|v| v.round() as i32);
    for (axis, value) in values.into_iter().enumerate() {
        point.bezier[side + axis][handle.channel] = value;
    }
    new
}

/// Sets time and value of a handle, as far as that is possible.
pub fn place(start: &Envelope, handle: Handle, time: i32, value: i32) -> Envelope {
    let Handle { point, channel, .. } = handle;
    if handle.part != Part::Value {
        let old = position(start, handle).unwrap_or_default();
        let by = [time as f64 - old.0 as f64, value as f64 - old.1 as f64];
        return move_tangent(start, handle, by);
    }
    let mut new = start.clone();
    new.points[point].values[channel] = limited(start, value as f64);
    if point > 0 {
        let low = start.points[point - 1].time.saturating_add(1);
        let next = start.points.get(point + 1);
        let high = next.map_or(i32::MAX, |p| p.time.saturating_sub(1));
        new.points[point].time = time.clamp(low, high.max(low));
    }
    // Without any space between its neighbors, it has to stay.
    if new.points.windows(2).any(|p| p[0].time > p[1].time) {
        new.points[point].time = start.points[point].time;
    }
    new
}

/// Adds a point on the curve. Returns nothing if there is one at that time already.
pub fn add_point(start: &Envelope, time: i32) -> Option<(Envelope, i32)> {
    if start.points.iter().any(|p| p.time == time) {
        return None;
    }
    let mut point = EnvPoint {
        time,
        curve: 1,
        ..Default::default()
    };
    if let (Some(first), Some(last)) = (start.points.first(), start.points.last()) {
        point.values = match time {
            t if t < first.time => first.values,
            t if t > last.time => last.values,
            _ => start
                .eval(time as f64)?
                .map(|v| limited(start, v as f64 * ONE as f64)),
        };
    }
    let mut new = start.clone();
    let index = new.points.partition_point(|p| p.time < time);
    new.points.insert(index, point);
    let moved = start_at_zero(&mut new);
    Some((new, moved))
}

/// Points that were copied. Their times start at 0.
#[derive(Debug, Clone, Default)]
pub struct Copied(Vec<(EnvPoint, [bool; 4])>);

impl Copied {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

pub fn copy_points(envelope: &Envelope, selected: &[Selected]) -> Copied {
    let mut copied = vec![];
    for (i, point) in envelope.points.iter().enumerate() {
        let channels = std::array::from_fn(|c| selected.contains(&(i, c)));
        if channels.contains(&true) {
            copied.push((*point, channels));
        }
    }
    let first = copied.first().map_or(0, |c| c.0.time);
    copied.iter_mut().for_each(|c| c.0.time -= first);
    Copied(copied)
}

/// Inserts copied points, which then are the selected ones. Those that are at the same time as
/// another one replace its values.
pub fn paste_points(start: &Envelope, copied: &Copied, time: i32) -> (Envelope, Vec<Selected>) {
    let mut new = start.clone();
    let mut times = vec![];
    for (point, channels) in &copied.0 {
        let time = time.max(0).saturating_add(point.time);
        // The other channels stay as they are.
        if let Some((more, _)) = add_point(&new, time) {
            new = more;
        }
        // An empty envelope starts with its first point, wherever that should be.
        let time = time.min(end(&new));
        let Some(target) = new.points.iter_mut().find(|p| p.time == time) else {
            continue;
        };
        target.curve = point.curve;
        for c in (0..start.channels as usize).filter(|c| channels[*c]) {
            target.values[c] = limited(start, point.values[c] as f64);
            (0..4).for_each(|i| target.bezier[i][c] = point.bezier[i][c]);
            times.push((time, c));
        }
    }
    let index = |time| new.points.iter().position(|p| p.time == time);
    let selected = times.iter().filter_map(|(t, c)| Some((index(*t)?, *c)));
    let selected = selected.collect();
    (new, selected)
}

/// Repeats the selected points right after the last one of them. What comes later makes room.
pub fn repeat_points(start: &Envelope, selected: &[Selected]) -> Option<(Envelope, Vec<Selected>)> {
    let times = selected.iter().map(|(i, _)| start.points[*i].time);
    let (first, last) = (times.clone().min()?, times.max()?);
    if first == last {
        return None;
    }
    let mut new = start.clone();
    for point in new.points.iter_mut().filter(|p| p.time > last) {
        point.time = point.time.saturating_add(last - first);
    }
    Some(paste_points(&new, &copy_points(start, selected), last))
}

pub fn delete_points(start: &Envelope, selected: &[Selected]) -> Envelope {
    let mut new = start.clone();
    let mut index = 0..;
    new.points.retain(|_| {
        index
            .next()
            .is_some_and(|i| !selected.iter().any(|s| s.0 == i))
    });
    new
}

pub fn set_curves(start: &Envelope, selected: &[Selected], curve: i32) -> Envelope {
    let mut new = start.clone();
    selected
        .iter()
        .for_each(|(i, _)| new.points[*i].curve = curve);
    new
}

/// How far something has to move to be at the nearest target, or 0 if none is in reach
pub fn snap_by(at: f64, targets: impl IntoIterator<Item = f64>, reach: f64) -> f64 {
    let distances = targets.into_iter().map(|t| t - at);
    let near = distances.filter(|d| d.abs() <= reach);
    near.min_by(|a, b| a.abs().total_cmp(&b.abs()))
        .unwrap_or(0.0)
}

/// Puts the selected points of each channel on a curve from the first to the last one of them.
pub fn project(start: &Envelope, selected: &[Selected], curve: i32) -> Envelope {
    let mut new = start.clone();
    for channel in 0..start.channels as usize {
        let mut points: Vec<usize> = selected
            .iter()
            .filter(|(_, c)| *c == channel)
            .map(|(i, _)| *i)
            .collect();
        points.sort_unstable();
        let [first, between @ .., last] = &points[..] else {
            continue;
        };
        let mut line = Envelope {
            points: vec![start.points[*first], start.points[*last]],
            ..start.clone()
        };
        line.points[0].curve = curve;
        for i in between {
            if let Some(values) = line.eval(start.points[*i].time as f64) {
                let value = values[channel] as f64 * ONE as f64;
                new.points[*i].values[channel] = limited(start, value);
            }
        }
    }
    new
}

/// The points that lines have to connect to draw all channels of an envelope between two times.
/// All times are in milliseconds. `step` is how far points of curves are apart.
pub fn polyline(envelope: &Envelope, from: f64, to: f64, step: f64) -> Vec<(f64, [f32; 4])> {
    let mut line = vec![];
    let end = end(envelope) as f64;
    let (from, values) = (from.max(0.0), |p: &EnvPoint| {
        p.values.map(|v| v as f32 / ONE as f32)
    });
    let Some(first) = envelope.points.first().filter(|_| to > from) else {
        return line;
    };
    if end <= 0.0 {
        return vec![(from, values(first)), (to, values(first))];
    }
    // It starts again at its end. That is left out where it would only be a colored area.
    let last = match end < 4.0 * step {
        true => 0,
        false => (to / end) as i64,
    };
    for repetition in (from / end) as i64..=last {
        let start = repetition as f64 * end;
        line.push((start, values(first)));
        for pair in envelope.points.windows(2) {
            let [a, b] = [0, 1].map(|i| start + pair[i].time as f64);
            if b < from || a > to {
                continue;
            }
            line.push((a, values(&pair[0])));
            match pair[0].curve {
                0 => line.push((b, values(&pair[0]))),
                2..=5 => {
                    let (from, to) = (a.max(from), b.min(to));
                    let steps = ((to - from) / step).ceil().clamp(1.0, 2000.0) as i32;
                    line.extend((0..steps).filter_map(|i| {
                        let time = from + (to - from) * i as f64 / steps as f64;
                        // The end itself would already be the start of the next repetition.
                        let inside = (time - start).clamp(0.0, end - 0.001);
                        Some((time, envelope.eval(inside)?))
                    }));
                }
                _ => {}
            }
            line.push((b, values(&pair[1])));
        }
    }
    line
}

/// What DDNet creates for each number of channels
pub fn new_envelope(id: Id, channels: i32) -> Envelope {
    let value = if channels == 4 { ONE } else { 0 };
    let point = |time| EnvPoint {
        time,
        curve: 1,
        values: [value; 4],
        ..Default::default()
    };
    Envelope {
        id,
        name: String::new(),
        channels,
        synchronized: true,
        points: vec![point(0), point(1000)],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVERYTHING: [i32; 2] = [-1_000_000, 1_000_000];

    /// One second between points
    fn envelope(channels: i32, values: &[i32]) -> Envelope {
        let points = values.iter().enumerate().map(|(i, value)| EnvPoint {
            time: i as i32 * 1000,
            curve: 1,
            values: [*value; 4],
            ..Default::default()
        });
        Envelope {
            points: points.collect(),
            ..new_envelope(Id(1), channels)
        }
    }

    fn times(envelope: &Envelope) -> Vec<i32> {
        envelope.points.iter().map(|p| p.time).collect()
    }

    fn values(envelope: &Envelope) -> Vec<i32> {
        envelope.points.iter().map(|p| p.values[0]).collect()
    }

    #[test]
    fn positions_in_the_window_can_be_converted_back() {
        let area = Rect::from_min_max(pos2(100.0, 400.0), pos2(900.0, 580.0));
        let mut view = View::fit(&envelope(3, &[-2048, 1024, 5120]), [true; 4]);
        for (time, value) in [(0.0, -2.0), (2.0, 5.0)] {
            assert!(area.contains(view.screen(area, time, value)));
        }
        view.zoom_by(0, 0.5, 0.25);
        let at = view.screen(area, 0.7, 3.0);
        let [time, value] = view.at(area, at);
        assert!((time - 0.7).abs() < 1e-3 && (value - 3.0).abs() < 1e-2);
        // What is below the mouse stays there.
        let before = view.at(area, pos2(300.0, 500.0));
        view.zoom_by(0, 1.7, 0.25);
        assert!((view.at(area, pos2(300.0, 500.0))[0] - before[0]).abs() < 1e-6);
    }

    #[test]
    fn points_stay_between_their_neighbors() {
        let start = envelope(3, &[0, 0, 0, 0]);
        let mut by = [5000.0, 100.0];
        let (new, _) = move_points(&start, &[(1, 0), (2, 1)], &mut by, EVERYTHING);
        assert_eq!(by[0], 999.0);
        assert_eq!(times(&new), [0, 1999, 2999, 3000]);
        assert_eq!(new.points[1].values, [100, 0, 0, 0]);
        assert_eq!(new.points[2].values, [0, 100, 0, 0]);
        let (new, _) = move_points(&start, &[(3, 0)], &mut [9000.0, 0.0], [0, 5000]);
        assert_eq!(times(&new), [0, 1000, 2000, 5000]);
    }

    #[test]
    fn moving_the_first_point_moves_the_envelope() {
        let start = envelope(3, &[0, 0, 0]);
        let (new, moved) = move_points(&start, &[(0, 0)], &mut [-500.0, 0.0], EVERYTHING);
        assert_eq!((times(&new), moved), (vec![0, 1500, 2500], -500));
        let (new, moved) = add_point(&start, -200).unwrap();
        assert_eq!((times(&new), moved), (vec![0, 200, 1200, 2200], -200));
    }

    #[test]
    fn colors_and_volumes_have_limits() {
        for (channels, expected) in [(1, 1024), (3, 1500), (4, 1024)] {
            let start = envelope(channels, &[500, 500]);
            let (new, _) = move_points(&start, &[(1, 0)], &mut [0.0, 1000.0], EVERYTHING);
            assert_eq!(values(&new), [500, expected]);
            let (new, _) = scale_points(&start, &[(1, 0)], &mut [1.0, 3.0], false, EVERYTHING);
            assert_eq!(values(&new), [500, expected]);
        }
    }

    #[test]
    fn scaling_starts_at_zero_or_in_the_middle() {
        let start = envelope(3, &[100, 200, 400]);
        let selected = [(1, 0), (2, 0)];
        let (new, _) = scale_points(&start, &selected, &mut [1.5, 2.0], false, EVERYTHING);
        assert_eq!(
            (times(&new), values(&new)),
            (vec![0, 1500, 3000], vec![100, 400, 800])
        );
        let (new, _) = scale_points(&start, &selected, &mut [1.0, 2.0], true, EVERYTHING);
        assert_eq!(values(&new), [100, 100, 500]);
        // The times keep their order, even if there is no space left.
        let all = [(0, 0), (1, 0), (2, 0)];
        let (new, _) = scale_points(&start, &all, &mut [0.0, 1.0], false, EVERYTHING);
        assert_eq!(times(&new), [0, 1, 2]);
    }

    #[test]
    fn tangents_stay_on_their_side() {
        let mut start = envelope(3, &[0, 1024, 0]);
        let handle = |part, point| Handle {
            part,
            point,
            channel: 1,
        };
        assert_eq!(position(&start, handle(Part::Out, 0)), None);
        start.points[0].curve = CURVE_BEZIER;
        assert_eq!(position(&start, handle(Part::Out, 0)), Some((0, 0)));
        assert_eq!(position(&start, handle(Part::Out, 1)), None);
        let new = place(&start, handle(Part::In, 1), 800, 1500);
        assert_eq!(position(&new, handle(Part::In, 1)), Some((800, 1500)));
        let new = place(&start, handle(Part::In, 1), 1200, 0);
        assert_eq!(position(&new, handle(Part::In, 1)), Some((1000, 0)));
    }

    #[test]
    fn placed_points_keep_the_order() {
        let mut start = envelope(3, &[0, 0, 0]);
        let handle = |point| Handle {
            part: Part::Value,
            point,
            channel: 0,
        };
        assert_eq!(times(&place(&start, handle(1), 5000, 7)), [0, 1999, 2000]);
        assert_eq!(times(&place(&start, handle(0), 500, 7)), [0, 1000, 2000]);
        // Without any space between the neighbors
        start.points.iter_mut().for_each(|p| p.time = 0);
        assert_eq!(times(&place(&start, handle(1), 1500, 7)), [0, 0, 0]);
    }

    #[test]
    fn new_points_are_on_the_curve() {
        let start = envelope(3, &[0, 1000]);
        assert_eq!(values(&add_point(&start, 250).unwrap().0), [0, 250, 1000]);
        assert_eq!(values(&add_point(&start, 3000).unwrap().0), [0, 1000, 1000]);
        assert!(add_point(&start, 1000).is_none());
        let empty = envelope(4, &[]);
        assert_eq!(add_point(&empty, 700).unwrap().0.points.len(), 1);
    }

    #[test]
    fn copied_points_keep_their_shape() {
        let mut start = envelope(3, &[0, 100, 300, 50]);
        start.points[1].curve = 4;
        let copied = copy_points(&start, &[(2, 0), (1, 0)]);
        let (new, selected) = paste_points(&start, &copied, 3000);
        assert_eq!(times(&new), [0, 1000, 2000, 3000, 4000]);
        assert_eq!(values(&new), [0, 100, 300, 100, 300]);
        // Only the copied channel changes.
        assert_eq!(new.points[3].values[1], 50);
        assert_eq!((new.points[3].curve, selected), (4, vec![(3, 0), (4, 0)]));
        // Colors have limits, and an empty envelope starts at 0.
        let high = copy_points(&envelope(3, &[5000, 0]), &[(0, 0), (1, 0)]);
        let (new, selected) = paste_points(&envelope(4, &[]), &high, 700);
        assert_eq!((times(&new)[0], values(&new)[0]), (0, 1024));
        assert!(selected.iter().all(|s| s.0 < new.points.len()));
    }

    #[test]
    fn repeating_makes_room() {
        let start = envelope(3, &[0, 100, 0, 700]);
        let (new, selected) = repeat_points(&start, &[(0, 0), (1, 0), (2, 0)]).unwrap();
        assert_eq!(times(&new), [0, 1000, 2000, 3000, 4000, 5000]);
        assert_eq!(values(&new), [0, 100, 0, 100, 0, 700]);
        assert_eq!(selected, [(2, 0), (3, 0), (4, 0)]);
        assert!(repeat_points(&start, &[(1, 0), (1, 1)]).is_none());
        let less = delete_points(&new, &selected);
        assert_eq!(
            (times(&less), values(&less)),
            (vec![0, 1000, 5000], vec![0, 100, 700])
        );
    }

    #[test]
    fn snapping_takes_the_nearest() {
        assert_eq!(snap_by(10.0, [0.0, 13.0, 8.0], 5.0), -2.0);
        assert_eq!(snap_by(10.0, [0.0, 20.0], 5.0), 0.0);
    }

    #[test]
    fn recording_adds_or_changes_a_point() {
        let mut start = envelope(3, &[0, 1000]);
        start.points[0].curve = 4;
        let new = set_key(&start, 400, [7, 8, 9, 0]);
        assert_eq!(
            (times(&new), values(&new)),
            (vec![0, 400, 1000], vec![0, 7, 1000])
        );
        assert_eq!(new.points[1].curve, 4);
        // Again at the same time, and behind the end
        let new = set_key(&new, 400, [5; 4]);
        let new = set_key(&new, 2500, [70; 4]);
        assert_eq!(
            (times(&new), values(&new)),
            (vec![0, 400, 1000, 2500], vec![0, 5, 1000, 70])
        );
        // There it can be seen, and does not start again.
        assert_eq!(held(&new, 2500.0), held(&new, 9999.0));
        assert_eq!(held(&new, 2500.0).unwrap()[0], 70.0 / 1024.0);
        assert_eq!(values(&set_key(&envelope(4, &[]), 300, [3000; 4])), [1024]);
    }

    #[test]
    fn times_are_found_in_the_first_run() {
        assert_eq!(wrapped(37_200.0, 0, 1000), 200.0);
        assert_eq!(wrapped(1000.0, 0, 1000), 1000.0);
        assert_eq!(wrapped(700.0, 0, 0), 700.0);
        // 37.5 s with an offset of 300 ms is at 800 ms, which is at 500 ms without it.
        assert_eq!(wrapped(37_500.0, 300, 1000), 500.0);
        assert_eq!(wrapped(2000.0, 300, 1000), 0.0);
        assert_eq!(wrapped(1900.0, 300, 1000), 900.0);
    }

    #[test]
    fn projecting_uses_the_first_and_last_point() {
        let start = envelope(3, &[0, 900, 900, 300]);
        let selected = [(3, 0), (1, 0), (0, 0), (2, 0), (1, 1)];
        let new = project(&start, &selected, 1);
        assert_eq!(values(&new), [0, 100, 200, 300]);
        assert_eq!(new.points[1].values[1], 900);
    }

    #[test]
    fn lines_follow_the_envelope() {
        let mut envelope = envelope(3, &[0, 1024, 512]);
        for curve in 0..6 {
            envelope.points[0].curve = curve;
            let line = polyline(&envelope, 0.0, 5000.0, 5.0);
            assert!(line.is_sorted_by(|a, b| a.0 <= b.0), "{curve}");
            assert!(line.last().unwrap().0 >= 5000.0);
            for time in (1..5000).step_by(77).map(f64::from) {
                let next = line.partition_point(|p| p.0 <= time);
                let ([a, b], expected) = (
                    [line[next - 1], line[next]],
                    envelope.eval(time).unwrap()[0],
                );
                let part = ((time - a.0) / (b.0 - a.0)) as f32;
                let shown = a.1[0] + (b.1[0] - a.1[0]) * part;
                assert!((shown - expected).abs() < 0.01, "{curve} {time}");
            }
        }
        // Far zoomed out, there are not more points than can be seen.
        assert!(polyline(&envelope, 0.0, 1e9, 1e6).len() < 20);
    }
}

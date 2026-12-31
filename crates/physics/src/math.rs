use serde::{Deserialize, Serialize};
use std::ops::{Add, AddAssign, Mul, MulAssign, Neg, Sub, SubAssign};

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

pub const fn vec2(x: f32, y: f32) -> Vec2 {
    Vec2 { x, y }
}

impl Vec2 {
    pub const ZERO: Self = vec2(0.0, 0.0);

    pub fn dot(self, other: Self) -> f32 {
        self.x * other.x + self.y * other.y
    }

    pub fn length(self) -> f32 {
        self.dot(self).sqrt()
    }

    pub fn distance(self, other: Self) -> f32 {
        (self - other).length()
    }

    pub fn normalize(self) -> Self {
        let length = self.length();
        if length == 0.0 {
            return Self::ZERO;
        }
        self * (1.0 / length)
    }

    /// The closest whole numbers
    pub(crate) fn rounded(self) -> Self {
        vec2(round(self.x) as f32, round(self.y) as f32)
    }

    pub fn mix(self, other: Self, amount: f32) -> Self {
        self + (other - self) * amount
    }

    /// The closest point to this one on a line, unless the line has no length
    pub fn closest_on_line(self, from: Self, to: Self) -> Option<Self> {
        let line = to - from;
        let squared = line.dot(line);
        (squared > 0.0).then(|| {
            let t = (self - from).dot(line) / squared;
            from + line * t.clamp(0.0, 1.0)
        })
    }
}

impl Add for Vec2 {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        vec2(self.x + other.x, self.y + other.y)
    }
}
impl Sub for Vec2 {
    type Output = Self;
    fn sub(self, other: Self) -> Self {
        vec2(self.x - other.x, self.y - other.y)
    }
}
impl Mul<f32> for Vec2 {
    type Output = Self;
    fn mul(self, factor: f32) -> Self {
        vec2(self.x * factor, self.y * factor)
    }
}
impl Neg for Vec2 {
    type Output = Self;
    fn neg(self) -> Self {
        vec2(-self.x, -self.y)
    }
}
impl AddAssign for Vec2 {
    fn add_assign(&mut self, other: Self) {
        *self = *self + other;
    }
}
impl SubAssign for Vec2 {
    fn sub_assign(&mut self, other: Self) {
        *self = *self - other;
    }
}
impl MulAssign<f32> for Vec2 {
    fn mul_assign(&mut self, factor: f32) {
        *self = *self * factor;
    }
}

/// Numbers that do not fit become the lowest one, also the high ones.
pub fn truncate(v: f32) -> i32 {
    const LIMIT: f32 = i32::MIN as f32;
    if (LIMIT..-LIMIT).contains(&v) {
        v as i32
    } else {
        i32::MIN
    }
}

pub fn round(v: f32) -> i32 {
    truncate(if v > 0.0 { v + 0.5 } else { v - 0.5 })
}

/// The systems differ in the last bit of `powf`. Calculated with more digits, the result is the same
/// on all of them.
pub fn pow(base: f32, exponent: f32) -> f32 {
    (base as f64).powf(exponent as f64) as f32
}

pub fn sin(angle: f32) -> f32 {
    (angle as f64).sin() as f32
}

pub fn cos(angle: f32) -> f32 {
    (angle as f64).cos() as f32
}

pub fn atan(v: f32) -> f32 {
    (v as f64).atan() as f32
}

pub fn ln(v: f32) -> f32 {
    (v as f64).ln() as f32
}

/// Adds to a value without getting further beyond the limits.
pub fn saturated_add(min: f32, max: f32, current: f32, change: f32) -> f32 {
    if change < 0.0 {
        if current < min {
            return current;
        }
        let new = current + change;
        if new < min { min } else { new }
    } else {
        if current > max {
            return current;
        }
        let new = current + change;
        if new > max { max } else { new }
    }
}

//! Shows more about the others while the player stands still, as it would be in the way otherwise.

use eframe::egui::Vec2;

/// How far the player can move and still counts as standing, a quarter of a tile
const NEAR: f32 = 8.0;
/// Seconds until something is shown
const WAIT: f32 = 0.5;
/// Seconds until it is shown completely, or gone
const FADE: f32 = 0.15;

#[derive(Default)]
pub(super) struct Stillness {
    at: Vec2,
    seconds: f32,
    /// How much is shown, up to 1
    pub strength: f32,
}

impl Stillness {
    /// `seconds` have passed since the last time.
    pub fn update(&mut self, at: Vec2, seconds: f32) {
        if (at - self.at).length() > NEAR {
            (self.at, self.seconds) = (at, 0.0);
        } else {
            self.seconds += seconds;
        }
        let way = if self.seconds >= WAIT { 1.0 } else { -1.0 };
        self.strength = (self.strength + way * seconds / FADE).clamp(0.0, 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::vec2;

    #[test]
    fn only_standing_still_counts() {
        let mut stillness = Stillness::default();
        let mut run = |speed: f32, seconds: f32| {
            let mut at = stillness.at;
            for _ in 0..(seconds * 100.0) as i32 {
                at += vec2(speed / 100.0, 0.0);
                stillness.update(at, 0.01);
            }
            stillness.strength
        };
        assert_eq!(run(500.0, 2.0), 0.0);
        assert_eq!(run(0.0, 0.4), 0.0);
        assert_eq!(run(0.0, 0.5), 1.0);
        // It does not vanish at once.
        let fading = run(500.0, 0.07);
        assert!(fading > 0.0 && fading < 1.0);
        assert_eq!(run(500.0, 0.3), 0.0);
    }
}

//! Draws tees like DDNet: its skins, the animations from its `content.py`, and the hand at the hook.

use crate::app::load_texture;
use crate::canvas::Transform;
use eframe::egui::*;
use physics::{Core, HookState};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// Time, x, y and angle in turns
type Frame = [f32; 4];

/// The body, the foot behind it and the one in front of it
type Animation = [&'static [Frame]; 3];

const BASE: [[f32; 3]; 3] = [[0.0, -4.0, 0.0], [0.0, 10.0, 0.0], [0.0, 10.0, 0.0]];
const NONE: Animation = [&[], &[], &[]];
const IDLE: Animation = [&[], &[[0.0, -7.0, 0.0, 0.0]], &[[0.0, 7.0, 0.0, 0.0]]];
const IN_AIR: Animation = [&[], &[[0.0, -3.0, 0.0, -0.1]], &[[0.0, 3.0, 0.0, -0.1]]];
const WALK: Animation = [
    &[
        [0.0, 0.0, 0.0, 0.0],
        [0.2, 0.0, -1.0, 0.0],
        [0.4, 0.0, 0.0, 0.0],
        [0.6, 0.0, 0.0, 0.0],
        [0.8, 0.0, -1.0, 0.0],
        [1.0, 0.0, 0.0, 0.0],
    ],
    &[
        [0.0, 8.0, 0.0, 0.0],
        [0.2, -8.0, 0.0, 0.0],
        [0.4, -10.0, -4.0, 0.2],
        [0.6, -8.0, -8.0, 0.3],
        [0.8, 4.0, -4.0, -0.2],
        [1.0, 8.0, 0.0, 0.0],
    ],
    &[
        [0.0, -10.0, -4.0, 0.2],
        [0.2, -8.0, -8.0, 0.3],
        [0.4, 4.0, -4.0, -0.2],
        [0.6, 8.0, 0.0, 0.0],
        [0.8, 8.0, 0.0, 0.0],
        [1.0, -10.0, -4.0, 0.2],
    ],
];
const RUN_LEFT: Animation = [
    &[
        [0.0, 0.0, -1.0, 0.0],
        [0.2, 0.0, 0.0, 0.0],
        [0.4, 0.0, -1.0, 0.0],
        [0.6, 0.0, 0.0, 0.0],
        [0.8, 0.0, 0.0, 0.0],
        [1.0, 0.0, -1.0, 0.0],
    ],
    &[
        [0.0, 18.0, -8.0, -0.27],
        [0.2, 6.0, 0.0, 0.0],
        [0.4, -7.0, 0.0, 0.0],
        [0.6, -13.0, -4.5, 0.05],
        [0.8, 0.0, -8.0, -0.2],
        [1.0, 18.0, -8.0, -0.27],
    ],
    &[
        [0.0, -11.0, -2.5, 0.05],
        [0.2, -14.0, -5.0, 0.1],
        [0.4, 11.0, -8.0, -0.3],
        [0.6, 18.0, -8.0, -0.27],
        [0.8, 3.0, 0.0, 0.0],
        [1.0, -11.0, -2.5, 0.05],
    ],
];
const RUN_RIGHT: Animation = [
    &[
        [0.0, 0.0, -1.0, 0.0],
        [0.2, 0.0, 0.0, 0.0],
        [0.4, 0.0, 0.0, 0.0],
        [0.6, 0.0, -1.0, 0.0],
        [0.8, 0.0, 0.0, 0.0],
        [1.0, 0.0, -1.0, 0.0],
    ],
    &[
        [0.0, -18.0, -8.0, 0.27],
        [0.2, 0.0, -8.0, 0.2],
        [0.4, 13.0, -4.5, -0.05],
        [0.6, 7.0, 0.0, 0.0],
        [0.8, -6.0, 0.0, 0.0],
        [1.0, -18.0, -8.0, 0.27],
    ],
    &[
        [0.0, 11.0, -2.5, -0.05],
        [0.2, -3.0, 0.0, 0.0],
        [0.4, -18.0, -8.0, 0.27],
        [0.6, -11.0, -8.0, 0.3],
        [0.8, 14.0, -5.0, -0.1],
        [1.0, 11.0, -2.5, -0.05],
    ],
];

/// The width and height of a tee's picture in the world
const SIZE: f32 = 64.0;
/// Speed in units per tick from which a tee runs instead of walking
const RUNNING: f32 = 5000.0 / 256.0;

/// Parts of a skin: x, y, width and height in its 8 x 4 squares. The outline is a separate part.
const BODY: [[u8; 4]; 2] = [[3, 0, 3, 3], [0, 0, 3, 3]];
const FOOT: [[u8; 4]; 2] = [[6, 2, 2, 1], [6, 1, 2, 1]];
const HAND: [[u8; 4]; 2] = [[7, 0, 1, 1], [6, 0, 1, 1]];
const NORMAL_EYE: [u8; 4] = [2, 3, 1, 1];
const PAIN_EYE: [u8; 4] = [4, 3, 1, 1];

#[derive(Clone, Copy, PartialEq)]
pub enum Eyes {
    Normal,
    Blink,
    Pain,
}

/// What is not in the core
pub struct Look {
    pub position: Vec2,
    /// Between the last two ticks, like the position
    pub speed: f32,
    /// Where it looks, with a length of 1
    pub direction: Vec2,
    /// DDNet shows frozen tees as ninjas.
    pub frozen: bool,
    pub eyes: Eyes,
    pub in_air: bool,
}

pub struct Pictures {
    game: TextureHandle,
    skin: TextureHandle,
    frozen: TextureHandle,
}

/// Where a part is at a time, as x, y and angle
fn evaluate(frames: &[Frame], time: f32) -> [f32; 3] {
    if let [[_, rest @ ..]] = frames {
        return *rest;
    }
    let pair = frames
        .windows(2)
        .find(|p| p[0][0] <= time && p[1][0] >= time);
    let Some([from, to]) = pair.and_then(|p| <&[Frame; 2]>::try_from(p).ok()) else {
        return [0.0; 3];
    };
    let amount = (time - from[0]) / (to[0] - from[0]);
    std::array::from_fn(|i| from[i + 1] + (to[i + 1] - from[i + 1]) * amount)
}

/// Which animation a tee has, and the time in it
fn animation(core: &Core, look: &Look) -> (Animation, f32) {
    let speed = core.velocity.x;
    let turns = core.direction == -1 && look.speed > 0.0 || core.direction == 1 && look.speed < 0.0;
    // The steps depend on the place, not on the time.
    let time = |length: f32| look.position.x.rem_euclid(length) / length;
    if look.in_air {
        (IN_AIR, 0.0)
    } else if speed.abs() <= 1.0 / 256.0 {
        (IDLE, 0.0)
    } else if turns {
        (NONE, 0.0)
    } else if speed <= -RUNNING {
        (RUN_LEFT, time(200.0))
    } else if speed >= RUNNING {
        (RUN_RIGHT, time(200.0))
    } else {
        (WALK, time(100.0))
    }
}

/// Draws a part of a picture that is divided into squares. Its size can be negative to flip it.
#[allow(clippy::too_many_arguments)]
fn sprite(
    painter: &Painter,
    picture: &TextureHandle,
    squares: [f32; 2],
    part: [u8; 4],
    at: Pos2,
    size: Vec2,
    angle: f32,
    tint: Color32,
) {
    let [x, y, w, h] = part.map(f32::from);
    let corner = |x: f32, y: f32| pos2(x / squares[0], y / squares[1]);
    let uv = Rect::from_min_max(corner(x, y), corner(x + w, y + h));
    let mut mesh = Mesh::with_texture(picture.id());
    let rect = Rect::from_min_max(at - size / 2.0, at + size / 2.0);
    mesh.add_rect_with_uv(rect, uv, tint);
    mesh.rotate(emath::Rot2::from_angle(angle), at);
    painter.add(mesh);
}

impl Pictures {
    pub fn new(ctx: &Context) -> Self {
        let load = |name| load_texture(ctx, name);
        Self {
            game: load("game"),
            skin: load("skins/default"),
            frozen: load("skins/x_ninja"),
        }
    }

    /// Draws a part of game.png, given in its 32 x 16 squares.
    pub fn game_sprite(&self, painter: &Painter, part: [u8; 4], at: Pos2, size: Vec2, angle: f32) {
        let squares = [32.0, 16.0];
        let white = Color32::WHITE;
        sprite(painter, &self.game, squares, part, at, size, angle, white);
    }

    /// Belongs behind all tees.
    pub fn draw_hook(
        &self,
        painter: &Painter,
        t: &Transform,
        core: &Core,
        look: &Look,
        hook: Vec2,
    ) {
        // It stays for some ticks when it is let go.
        if matches!(core.hook_state, HookState::Idle | HookState::Retracted) {
            return;
        }
        let way = look.position - hook;
        let direction = way.normalized();
        let size = vec2(24.0, 16.0) / t.scale();
        let angle = way.angle() + PI;
        let at = |distance: f32| t.screen((hook + direction * distance).into());
        self.game_sprite(painter, [3, 0, 2, 1], at(0.0), size, angle);
        let links = (way.length() / 24.0).ceil() as i32;
        for i in 1..links {
            self.game_sprite(painter, [2, 0, 1, 1], at(i as f32 * 24.0), size, angle);
        }

        // The hand is 20 units in front of the middle, and one more as in DDNet.
        let at = t.screen((look.position - direction * 21.0).into());
        let turn = if direction.x > 0.0 {
            FRAC_PI_2
        } else {
            -FRAC_PI_2
        };
        let size = Vec2::splat(20.0) / t.scale();
        for part in HAND {
            self.skin_sprite(painter, look, part, at, size, angle + turn, Color32::WHITE);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn skin_sprite(
        &self,
        painter: &Painter,
        look: &Look,
        part: [u8; 4],
        at: Pos2,
        size: Vec2,
        angle: f32,
        tint: Color32,
    ) {
        let skin = if look.frozen {
            &self.frozen
        } else {
            &self.skin
        };
        sprite(painter, skin, [8.0, 4.0], part, at, size, angle, tint);
    }

    pub fn draw_tee(&self, painter: &Painter, t: &Transform, core: &Core, look: &Look) {
        let (animation, time) = animation(core, look);
        let [body, back, front] = [0, 1, 2].map(|i| {
            let added = evaluate(animation[i], time);
            let [x, y, angle]: [f32; 3] = std::array::from_fn(|n| BASE[i][n] + added[n]);
            (vec2(x, y), angle * TAU)
        });
        let draw = |part, offset: Vec2, size: Vec2, angle, tint| {
            let at = t.screen((look.position + offset).into());
            self.skin_sprite(painter, look, part, at, size / t.scale(), angle, tint);
        };
        // Dark feet mean that there is no jump left.
        let feet = match core.jumped & 2 != 0 {
            true => Color32::from_gray(128),
            false => Color32::WHITE,
        };
        // First all outlines, then what is inside of them
        for (pass, tint) in [Color32::WHITE, feet].into_iter().enumerate() {
            let foot = vec2(SIZE, SIZE / 2.0);
            draw(FOOT[pass], back.0, foot, back.1, tint);
            draw(
                BODY[pass],
                body.0,
                Vec2::splat(SIZE),
                body.1,
                Color32::WHITE,
            );
            if pass == 1 {
                let d = look.direction;
                let middle = body.0 + vec2(d.x * 0.125, d.y * 0.1 - 0.05) * SIZE;
                let apart = (0.075 - 0.01 * d.x.abs()) * SIZE;
                let width = SIZE * 0.4;
                let height = match look.eyes {
                    Eyes::Blink => SIZE * 0.15,
                    _ => width,
                };
                let eye = match look.eyes {
                    Eyes::Pain => PAIN_EYE,
                    _ => NORMAL_EYE,
                };
                for side in [-1.0, 1.0] {
                    let size = vec2(-side * width, height);
                    let at = middle + vec2(side * apart, 0.0);
                    draw(eye, at, size, body.1, Color32::WHITE);
                }
            }
            draw(FOOT[pass], front.0, foot, front.1, tint);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_repeat_without_a_jump() {
        for frames in [WALK, RUN_LEFT, RUN_RIGHT].into_iter().flatten() {
            assert_eq!(evaluate(frames, 0.0), evaluate(frames, 1.0));
        }
        assert_eq!(evaluate(WALK[1], 0.1), [0.0, 0.0, 0.0]);
        assert_eq!(evaluate(IDLE[1], 0.7), [-7.0, 0.0, 0.0]);
        assert_eq!(evaluate(NONE[1], 0.7), [0.0; 3]);
    }

    #[test]
    fn tees_walk_run_and_turn() {
        let chosen = |speed: f32, direction, in_air| {
            let mut core = Core::new(physics::vec2(0.0, 0.0));
            (core.velocity.x, core.direction) = (speed, direction);
            let look = Look {
                position: vec2(-25.0, 0.0),
                speed,
                direction: vec2(1.0, 0.0),
                frozen: false,
                eyes: Eyes::Normal,
                in_air,
            };
            animation(&core, &look)
        };
        assert!(chosen(0.0, 0, false) == (IDLE, 0.0));
        assert!(chosen(10.0, 1, false) == (WALK, 0.75));
        assert!(chosen(-20.0, -1, false) == (RUN_LEFT, 0.875));
        assert!(chosen(20.0, 1, false) == (RUN_RIGHT, 0.875));
        assert!(chosen(10.0, -1, false) == (NONE, 0.0));
        assert!(chosen(10.0, 1, true) == (IN_AIR, 0.0));
    }
}

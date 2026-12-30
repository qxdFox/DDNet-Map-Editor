//! Draws tees like DDNet: its skins, the animations from its `content.py`, and the hand at the hook.

use crate::canvas::Transform;
use crate::name_picture::NamePictures;
use crate::player_assets::Picture;
use crate::render::Mipmapped;
use eframe::egui::*;
use eframe::egui_wgpu::RenderState;
use physics::{Core, Eyes, HookState, Weapon};
use rayon::prelude::*;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// Time, x, y and angle in turns
type Frame = [f32; 4];

/// The body, the foot behind it and the one in front of it
type Animation = [&'static [Frame]; 3];

const BASE: [[f32; 3]; 3] = [[0.0, -4.0, 0.0], [0.0, 10.0, 0.0], [0.0, 10.0, 0.0]];
const NONE: Animation = [&[], &[], &[]];
const IDLE: Animation = [&[], &[[0.0, -7.0, 0.0, 0.0]], &[[0.0, 7.0, 0.0, 0.0]]];
const SIT_LEFT: Animation = [
    &[[0.0, 0.0, 3.0, 0.0]],
    &[[0.0, -12.0, 0.0, 0.1]],
    &[[0.0, -8.0, 0.0, 0.1]],
];
const SIT_RIGHT: Animation = [
    &[[0.0, 0.0, 3.0, 0.0]],
    &[[0.0, 12.0, 0.0, -0.1]],
    &[[0.0, 8.0, 0.0, -0.1]],
];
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

/// What is not in the core
pub struct Look {
    pub position: Vec2,
    /// Between the last two ticks, like the position
    pub speed: f32,
    /// The way of the last tick
    pub moved: Vec2,
    /// Where it looks, with a length of 1
    pub direction: Vec2,
    /// DDNet shows frozen tees as ninjas, without a weapon.
    pub frozen: bool,
    /// Whether the player only looks around at the moment
    pub spectates: bool,
    /// The same, while its tee is still in the game and sits
    pub sits: bool,
    pub weapon: Weapon,
    /// Ticks since the last shot
    pub since_shot: f32,
    /// Changes all the time, to choose between pictures
    pub random: usize,
    pub eyes: Eyes,
    pub in_air: bool,
}

pub struct Pictures {
    game: Picture,
    /// Those of [`cut_parts`]
    cut: Vec<([u8; 4], Picture)>,
    skin: Picture,
    frozen: Picture,
    spectator: Picture,
    particles: Picture,
    extras: Picture,
    emoticons: Picture,
    arrow: Picture,
    /// Who has the strong hook
    hooks: Picture,
    pub hud: Picture,
    pub names: NamePictures,
}

/// The angle of the hammer and the ninja sword while swinging
const HAMMER_SWING: &[Frame] = &[
    [0.0, 0.0, 0.0, -0.10],
    [0.3, 0.0, 0.0, 0.25],
    [0.4, 0.0, 0.0, 0.30],
    [0.5, 0.0, 0.0, 0.25],
    [1.0, 0.0, 0.0, -0.10],
];
const NINJA_SWING: &[Frame] = &[
    [0.00, 0.0, 0.0, -0.25],
    [0.10, 0.0, 0.0, -0.05],
    [0.15, 0.0, 0.0, 0.35],
    [0.42, 0.0, 0.0, 0.40],
    [0.50, 0.0, 0.0, 0.35],
    [1.00, 0.0, 0.0, -0.25],
];

/// How a weapon looks
pub struct WeaponLook {
    /// In game.png
    pub part: [u8; 4],
    pub size: f32,
    /// From the middle of the tee
    pub offset: Vec2,
    /// The first of three pictures of the flash next to each other or below, and where it is
    muzzle: Option<([u8; 4], Vec2)>,
    /// The turn of the hand and its place, seen from the weapon
    hand: Option<(f32, Vec2)>,
}

const fn weapon(part: [u8; 4], size: f32, x: f32, y: f32) -> WeaponLook {
    WeaponLook {
        part,
        size,
        offset: vec2(x, y),
        muzzle: None,
        hand: None,
    }
}

/// By the order of [`Weapon::ALL`]
pub const WEAPONS: [WeaponLook; 6] = [
    weapon([2, 1, 4, 3], 96.0, 4.0, -20.0),
    WeaponLook {
        muzzle: Some(([8, 4, 4, 2], vec2(58.8752, 6.0))),
        hand: Some((-3.0 * PI / 4.0, vec2(-15.0, 4.0))),
        ..weapon([2, 4, 4, 2], 64.0, 32.0, 4.0)
    },
    WeaponLook {
        muzzle: Some(([12, 6, 4, 2], vec2(83.3128, 6.0))),
        hand: Some((-FRAC_PI_2, vec2(-5.0, 4.0))),
        ..weapon([2, 6, 8, 2], 96.0, 24.0, -2.0)
    },
    WeaponLook {
        hand: Some((-FRAC_PI_2, vec2(-4.0, 7.0))),
        ..weapon([2, 8, 7, 2], 96.0, 24.0, -2.0)
    },
    weapon([2, 12, 7, 3], 92.0, 24.0, -2.0),
    weapon([2, 10, 8, 2], 96.0, 0.0, 0.0),
];

/// The size of a part of game.png whose diagonal has a length
pub fn fit(part: [u8; 4], diagonal: f32) -> Vec2 {
    vec2(part[2] as f32, part[3] as f32).normalized() * diagonal
}

/// The crosshair in game.png for a weapon
pub fn crosshair(weapon: Option<Weapon>) -> [u8; 4] {
    match weapon {
        Some(Weapon::Hammer) | None => [0, 0, 2, 2],
        Some(Weapon::Gun) => [0, 4, 2, 2],
        Some(Weapon::Shotgun) => [0, 6, 2, 2],
        Some(Weapon::Grenade) => [0, 8, 2, 2],
        Some(Weapon::Laser) => [0, 12, 2, 2],
        Some(Weapon::Ninja) => [0, 10, 2, 2],
    }
}

const HOOK: [u8; 4] = [3, 0, 2, 1];
const CHAIN: [u8; 4] = [2, 0, 1, 1];
const GAME_SQUARES: [usize; 2] = [32, 16];

/// The parts of game.png that need a picture of their own, like all have in DDNet. Otherwise, what
/// is next to them in game.png can be seen at their edges, depending on where they are.
pub fn cut_parts(game: &Mipmapped) -> Vec<([u8; 4], Mipmapped)> {
    let crosshairs = Weapon::ALL.map(|w| crosshair(Some(w)));
    let parts = crosshairs.into_iter().chain(WEAPONS.map(|w| w.part));
    let parts: Vec<_> = parts.chain([HOOK, CHAIN]).collect();
    let cut = |part: [u8; 4]| (part, game.cut(part, GAME_SQUARES));
    parts.into_par_iter().map(cut).collect()
}

/// Pictures that are divided into squares
#[derive(Clone, Copy, PartialEq)]
pub enum Sheet {
    Game,
    Particles,
    Extras,
    Emoticons,
    Hud,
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

fn stands(core: &Core, look: &Look) -> bool {
    !look.in_air && core.velocity.x.abs() <= 1.0 / 256.0
}

/// Which animation a tee has, and the time in it
fn animation(core: &Core, look: &Look) -> (Animation, f32) {
    let speed = core.velocity.x;
    let turns = core.direction == -1 && look.speed > 0.0 || core.direction == 1 && look.speed < 0.0;
    // The steps depend on the place, not on the time.
    let time = |length: f32| look.position.x.rem_euclid(length) / length;
    if look.in_air {
        (IN_AIR, 0.0)
    } else if stands(core, look) {
        match (look.sits, look.direction.x < 0.0) {
            (false, _) => (IDLE, 0.0),
            (true, true) => (SIT_LEFT, 0.0),
            (true, false) => (SIT_RIGHT, 0.0),
        }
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
    picture: &Picture,
    squares: [f32; 2],
    part: [u8; 4],
    at: Pos2,
    size: Vec2,
    angle: f32,
    tint: Color32,
) {
    let mut mesh = Mesh::with_texture(picture.id());
    add_sprite(&mut mesh, squares, part, at, size, angle, tint);
    painter.add(mesh);
}

fn add_sprite(
    mesh: &mut Mesh,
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
    let rect = Rect::from_min_max(at - size / 2.0, at + size / 2.0);
    let first = mesh.vertices.len();
    mesh.add_rect_with_uv(rect, uv, tint);
    let turn = emath::Rot2::from_angle(angle);
    for vertex in &mut mesh.vertices[first..] {
        vertex.pos = at + turn * (vertex.pos - at);
    }
}

impl Pictures {
    /// The sheets are the game, particles, extras, emoticons and the HUD.
    pub fn new(state: &RenderState, sheets: &[Mipmapped; 5], cut: &[([u8; 4], Mipmapped)]) -> Self {
        let load = |name| Picture::included(state, name);
        let [game, particles, extras, emoticons, hud] =
            sheets.each_ref().map(|sheet| Picture::new(state, sheet));
        let cut = cut.iter().map(|(part, p)| (*part, Picture::new(state, p)));
        Self {
            game,
            cut: cut.collect(),
            skin: load("skins/default"),
            frozen: load("skins/x_ninja"),
            spectator: load("skins/x_spec"),
            particles,
            extras,
            emoticons,
            arrow: load("arrow"),
            hooks: load("strong_weak"),
            hud,
            names: NamePictures::default(),
        }
    }

    /// Draws a part of a picture on the screen.
    pub fn draw_flat(
        &self,
        painter: &Painter,
        (sheet, part): (Sheet, [u8; 4]),
        at: Pos2,
        size: Vec2,
        angle: f32,
        tint: Color32,
    ) {
        let (picture, squares, part) = self.part(sheet, part);
        sprite(painter, picture, squares, part, at, size, angle, tint);
    }

    /// Draws a part of game.png, given in its 32 x 16 squares.
    pub fn game_sprite(&self, painter: &Painter, part: [u8; 4], at: Pos2, size: Vec2, angle: f32) {
        self.draw_flat(
            painter,
            (Sheet::Game, part),
            at,
            size,
            angle,
            Color32::WHITE,
        );
    }

    /// Draws a part of a picture in the world.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        painter: &Painter,
        t: &Transform,
        (sheet, part): (Sheet, [u8; 4]),
        at: Vec2,
        size: Vec2,
        angle: f32,
        tint: Color32,
    ) {
        let at = t.screen(at.into());
        self.draw_flat(painter, (sheet, part), at, size / t.scale(), angle, tint);
    }

    /// Where a part is: a picture, how many squares that has, and which of them
    fn part(&self, sheet: Sheet, part: [u8; 4]) -> (&Picture, [f32; 2], [u8; 4]) {
        let is_it = |(p, _): &&([u8; 4], Picture)| sheet == Sheet::Game && *p == part;
        if let Some((_, picture)) = self.cut.iter().find(is_it) {
            return (picture, [1.0; 2], [0, 0, 1, 1]);
        }
        let (picture, squares) = self.sheet(sheet);
        (picture, squares, part)
    }

    /// A picture and how many squares it has
    fn sheet(&self, sheet: Sheet) -> (&Picture, [f32; 2]) {
        match sheet {
            Sheet::Game => (&self.game, GAME_SQUARES.map(|n| n as f32)),
            Sheet::Particles => (&self.particles, [8.0; 2]),
            Sheet::Extras => (&self.extras, [16.0; 2]),
            Sheet::Emoticons => (&self.emoticons, [4.0; 2]),
            Sheet::Hud => (&self.hud, [16.0; 2]),
        }
    }

    pub fn draw_arrow(&self, painter: &Painter, t: &Transform, at: Vec2, size: f32, angle: f32) {
        let (at, size) = (t.screen(at.into()), Vec2::splat(size / t.scale()));
        let all = [0, 0, 1, 1];
        sprite(
            painter,
            &self.arrow,
            [1.0; 2],
            all,
            at,
            size,
            angle,
            Color32::WHITE,
        );
    }

    /// Draws one of the signs for a strong hook, a weak one, or neither.
    pub fn draw_hook_sign(&self, painter: &Painter, sign: u8, at: Pos2, size: f32, tint: Color32) {
        let (part, size) = ([sign, 0, 1, 1], Vec2::splat(size));
        sprite(painter, &self.hooks, [3.0, 1.0], part, at, size, 0.0, tint);
    }

    /// Draws many particles at once, which is a lot faster than one by one.
    pub fn draw_particles(
        &self,
        painter: &Painter,
        t: &Transform,
        sheet: Sheet,
        particles: impl Iterator<Item = ([u8; 4], Vec2, f32, f32, Color32)>,
    ) {
        let (picture, squares) = self.sheet(sheet);
        let mut mesh = Mesh::with_texture(picture.id());
        for (part, at, size, angle, tint) in particles {
            let size = size / t.scale();
            let at = t.screen(at.into());
            if painter.clip_rect().expand(size).contains(at) {
                let size = Vec2::splat(size);
                add_sprite(&mut mesh, squares, part, at, size, angle, tint);
            }
        }
        if !mesh.is_empty() {
            painter.add(mesh);
        }
    }

    /// Draws one of the emotes on the screen.
    pub fn emoticon(
        &self,
        painter: &Painter,
        number: u8,
        at: Pos2,
        size: Vec2,
        angle: f32,
        tint: Color32,
    ) {
        let part = [number % 4, number / 4, 1, 1];
        sprite(
            painter,
            &self.emoticons,
            [4.0; 2],
            part,
            at,
            size,
            angle,
            tint,
        );
    }

    /// Draws a tee that stands there and looks to the left, with its middle at a position.
    pub fn draw_portrait(
        &self,
        painter: &Painter,
        at: Pos2,
        size: f32,
        eyes: Eyes,
        direction: Vec2,
    ) {
        let look = Look {
            position: Vec2::ZERO,
            speed: 0.0,
            moved: Vec2::ZERO,
            direction,
            frozen: false,
            spectates: false,
            sits: false,
            weapon: Weapon::Hammer,
            since_shot: 1000.0,
            random: 0,
            eyes,
            in_air: false,
        };
        let half = SIZE / 2.0;
        let t = Transform {
            view: [-half, -half, SIZE, SIZE],
            window: Rect::from_center_size(at, Vec2::splat(size)),
        };
        self.draw_body(painter, &t, &Core::new(physics::vec2(0.0, 0.0)), &look);
    }

    /// Belongs behind the tee that holds it.
    fn draw_weapon(&self, painter: &Painter, t: &Transform, core: &Core, look: &Look) {
        let weapon = &WEAPONS[look.weapon as usize];
        let direction = look.direction;
        let mirrored = direction.x < 0.0;
        let mut size = fit(weapon.part, weapon.size);
        if mirrored {
            size.y = -size.y;
        }
        let draw = |part, at, size, angle| {
            let part = (Sheet::Game, part);
            self.draw(painter, t, part, at, size, angle, Color32::WHITE);
        };
        let lower = if look.sits && stands(core, look) {
            3.0
        } else {
            0.0
        };
        let seconds = look.since_shot / physics::TICKS_PER_SECOND as f32;
        let swing = match look.weapon {
            Weapon::Hammer => Some(evaluate(HAMMER_SWING, (seconds * 5.0).clamp(0.0, 1.0))),
            Weapon::Ninja => Some(evaluate(NINJA_SWING, (seconds * 2.0).clamp(0.0, 1.0))),
            _ => None,
        };
        if let Some([_, _, turn]) = swing {
            let turn = if mirrored { -turn } else { turn } * TAU;
            let x = if mirrored { -weapon.offset.x } else { 0.0 };
            let at = look.position + vec2(x, weapon.offset.y + lower);
            let angle = match look.weapon == Weapon::Hammer && look.sits && seconds * 5.0 >= 1.0 {
                // DDNet lays it down with these angles.
                true if mirrored => 100.0,
                true => 500.0,
                false => turn - FRAC_PI_2,
            };
            draw(weapon.part, at, size, angle);
            if look.weapon == Weapon::Ninja && seconds <= 1.0 / 6.0 {
                let part = [25, look.random as u8 % 3 * 4, 7, 4];
                let way = match look.moved == Vec2::ZERO {
                    true => vec2(1.0, 0.0),
                    false => look.moved.normalized(),
                };
                let at = look.position - way * 40.0;
                draw(part, at, fit(part, 160.0), way.angle());
            }
            return;
        }
        let recoil = match look.since_shot / 5.0 {
            time @ ..1.0 => (time * PI).sin() * 10.0,
            _ => 0.0,
        };
        let mut at = look.position + direction * (weapon.offset.x - recoil);
        at.y += weapon.offset.y + lower;
        draw(weapon.part, at, size, direction.angle());
        if let Some((mut part, offset)) = weapon.muzzle.filter(|_| look.since_shot < 5.0) {
            part[0] += look.random as u8 % 3 * 4;
            let y = if mirrored { offset.y } else { -offset.y };
            let at = at + direction * offset.x + vec2(-direction.y, direction.x) * y;
            // The flash is wider than its picture used to be.
            let mut size = vec2(96.0, 64.0).normalized() * weapon.size;
            size.x *= 4.0 / 3.0;
            if mirrored {
                size.y = -size.y;
            }
            draw(part, at, size, direction.angle());
        }
        if let Some((turn, offset)) = weapon.hand {
            self.draw_hand(painter, t, look, at, direction, turn, offset);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_hand(
        &self,
        painter: &Painter,
        t: &Transform,
        look: &Look,
        at: Vec2,
        direction: Vec2,
        turn: f32,
        offset: Vec2,
    ) {
        let mirrored = direction.x < 0.0;
        let turn = if mirrored { -turn } else { turn };
        let y = if mirrored { -offset.y } else { offset.y };
        let across = vec2(-direction.y, direction.x);
        // The hand is one unit in front of that, as in DDNet.
        let at = at + direction * (1.0 + offset.x) + across * y;
        let size = Vec2::splat(20.0) / t.scale();
        let angle = direction.angle() + turn;
        for part in HAND {
            let at = t.screen(at.into());
            self.skin_sprite(painter, look, part, at, size, angle, Color32::WHITE);
        }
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
        self.game_sprite(painter, HOOK, at(0.0), size, angle);
        let links = (way.length() / 24.0).ceil() as i32;
        for i in 1..links {
            self.game_sprite(painter, CHAIN, at(i as f32 * 24.0), size, angle);
        }

        let turn = -FRAC_PI_2;
        let at = look.position;
        self.draw_hand(painter, t, look, at, -direction, turn, vec2(20.0, 0.0));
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
        let skin = if look.spectates {
            &self.spectator
        } else if look.frozen || look.weapon == Weapon::Ninja {
            &self.frozen
        } else {
            &self.skin
        };
        sprite(painter, skin, [8.0, 4.0], part, at, size, angle, tint);
    }

    pub fn draw_tee(&self, painter: &Painter, t: &Transform, core: &Core, look: &Look) {
        if !look.frozen && !look.spectates {
            self.draw_weapon(painter, t, core, look);
        }
        self.draw_body(painter, t, core, look);
    }

    /// What shows where somebody spectates whose tee has left the game
    pub fn draw_spectator(&self, painter: &Painter, t: &Transform, at: Vec2) {
        let look = Look {
            position: at,
            speed: 0.0,
            moved: Vec2::ZERO,
            direction: vec2(1.0, 0.0),
            frozen: false,
            spectates: true,
            sits: false,
            weapon: Weapon::Gun,
            since_shot: 1000.0,
            random: 0,
            eyes: Eyes::Blink,
            in_air: false,
        };
        let core = Core::new(physics::vec2(at.x, at.y));
        self.draw_body(painter, t, &core, &look);
    }

    fn draw_body(&self, painter: &Painter, t: &Transform, core: &Core, look: &Look) {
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
            let is_flipped = look.sits && look.direction.x < 0.0 && stands(core, look);
            let width = if is_flipped { -SIZE } else { SIZE };
            let foot = vec2(width, SIZE / 2.0);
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
                    Eyes::Normal | Eyes::Blink => NORMAL_EYE,
                    Eyes::Angry => [3, 3, 1, 1],
                    Eyes::Pain => [4, 3, 1, 1],
                    Eyes::Happy => [5, 3, 1, 1],
                    Eyes::Surprise => [7, 3, 1, 1],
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
        let choose = |speed: f32, direction, in_air, sits, looks: f32| {
            let mut core = Core::new(physics::vec2(0.0, 0.0));
            (core.velocity.x, core.direction) = (speed, direction);
            let look = Look {
                position: vec2(-25.0, 0.0),
                speed,
                direction: vec2(looks, 0.0),
                frozen: false,
                spectates: false,
                sits,
                weapon: Weapon::Gun,
                since_shot: 100.0,
                random: 0,
                moved: Vec2::ZERO,
                eyes: Eyes::Normal,
                in_air,
            };
            animation(&core, &look)
        };
        let chosen = |speed, direction, in_air| choose(speed, direction, in_air, false, 1.0);
        assert!(choose(0.0, 0, false, true, 1.0) == (SIT_RIGHT, 0.0));
        assert!(choose(0.0, 0, false, true, -1.0) == (SIT_LEFT, 0.0));
        assert!(choose(0.0, 0, true, true, 1.0) == (IN_AIR, 0.0));
        assert!(choose(10.0, 1, false, true, 1.0) == (WALK, 0.75));
        assert!(chosen(0.0, 0, false) == (IDLE, 0.0));
        assert!(chosen(10.0, 1, false) == (WALK, 0.75));
        assert!(chosen(-20.0, -1, false) == (RUN_LEFT, 0.875));
        assert!(chosen(20.0, 1, false) == (RUN_RIGHT, 0.875));
        assert!(chosen(10.0, -1, false) == (NONE, 0.0));
        assert!(chosen(10.0, 1, true) == (IN_AIR, 0.0));
    }
}

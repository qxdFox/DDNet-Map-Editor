//! The particles of DDNet, for what would be hard to notice without them

use crate::canvas::Transform;
use crate::tee::{Pictures, Sheet, WEAPONS};
use eframe::egui::*;
use physics::{Collision, Event, Game, PickupKind, Prng, Weapon};
use std::f32::consts::TAU;

const SLICE: Part = [0, 0, 1, 1];
const BALL: Part = [1, 0, 1, 1];
const SMOKE: Part = [0, 1, 1, 1];
const SHELL: Part = [0, 2, 2, 2];
const EXPLOSION: Part = [0, 4, 4, 4];
const AIR_JUMP: Part = [2, 2, 2, 2];
const HIT: Part = [4, 1, 2, 2];
/// In the picture with the extras
const SNOWFLAKE: Part = [0, 0, 2, 2];
const SPARKLE: Part = [2, 0, 2, 2];
/// In the picture of the game
const STAR: Part = [15, 0, 2, 2];
/// How long a star is there, how long it flies at first, and how long it disappears
const STAR_TIMES: [f32; 3] = [0.75, 0.15, 0.1];
const CONFETTI: [Color32; 6] = [
    Color32::from_rgb(255, 102, 102),
    Color32::from_rgb(102, 255, 102),
    Color32::from_rgb(102, 102, 255),
    Color32::from_rgb(255, 255, 102),
    Color32::from_rgb(102, 255, 255),
    Color32::from_rgb(255, 102, 255),
];
pub const SPLATS: [Sprite; 3] = [
    (Sheet::Particles, [2, 0, 1, 1]),
    (Sheet::Particles, [3, 0, 1, 1]),
    (Sheet::Particles, [4, 0, 1, 1]),
];
/// Particles slow down in steps of this many seconds.
const FRICTION: f32 = 0.05;
const MAX: usize = 4096;

pub type Sprite = (Sheet, [u8; 4]);
/// Its place in the picture of the particles
type Part = [u8; 4];

struct Particle {
    part: Part,
    at: Vec2,
    speed: Vec2,
    age: f32,
    life: f32,
    /// At the start and at the end
    size: [f32; 2],
    /// How much of it can still be seen at the end
    fades_to: f32,
    /// Whether walls stop it
    collides: bool,
    angle: f32,
    rotation: f32,
    gravity: f32,
    friction: f32,
    tint: Color32,
}

/// Many of them show that something was hit.
struct Star {
    from: Vec2,
    way: Vec2,
    age: f32,
    angle: f32,
}

/// When particles are drawn
#[derive(Clone, Copy, PartialEq)]
pub enum Order {
    /// Behind bullets and tees
    Trails,
    /// Also behind them, from the picture with the extras
    Sparkles,
    Explosions,
    /// Those that are in the picture with the extras
    Extra,
    General,
    Stars,
}

impl Order {
    pub const BEHIND: [Self; 2] = [Self::Trails, Self::Sparkles];
    /// Everything that is in front of tees
    pub const FRONT: [Self; 4] = [Self::Explosions, Self::Extra, Self::General, Self::Stars];
}

/// What a tee does that makes particles
pub struct Doing {
    pub at: Vec2,
    /// Pixels in a tick
    pub speed: Vec2,
    /// Where it wants to go
    pub direction: i32,
    /// Whether it looks to the left
    pub mirrored: bool,
    pub is_frozen: bool,
    pub is_live_frozen: bool,
    pub is_invincible: bool,
    pub is_ninja: bool,
    pub in_air: bool,
    /// How well it can be seen, up to 1
    pub strength: f32,
}

/// How often in a second there are new particles of a kind
const RATES: [f32; 4] = [100.0, 50.0, 50.0, 5.0];
const BULLETS: usize = 0;
const GRENADES: usize = 1;
/// Dust uses the same as bullets.
const DUST: usize = BULLETS;
const SHINE: usize = 2;
const FLAKES: usize = 3;

pub struct Effects {
    particles: [Vec<Particle>; 6],
    stars: Vec<Star>,
    /// Whether tees that stay frozen have stars, as `cl_freeze_stars`
    pub shows_freezing: bool,
    /// Of new particles, up to 1
    strength: f32,
    random: Prng,
    /// How much of a step of the friction is over
    rest: f32,
    /// What is near the view. There are no effects elsewhere, as huge maps have many bullets.
    area: Rect,
    /// Seconds until there are new particles of each kind
    next: [f32; RATES.len()],
    is_due: [bool; RATES.len()],
}

impl Effects {
    pub fn new() -> Self {
        Self {
            particles: Default::default(),
            stars: vec![],
            shows_freezing: false,
            strength: 1.0,
            random: Prng::new([1, 2]),
            rest: 0.0,
            area: Rect::EVERYTHING,
            next: [0.0; RATES.len()],
            is_due: [false; RATES.len()],
        }
    }

    fn between(&mut self, min: f32, max: f32) -> f32 {
        min + self.random.bits() as f32 / u32::MAX as f32 * (max - min)
    }

    fn somewhere(&mut self) -> Vec2 {
        Vec2::angled(self.between(0.0, TAU))
    }

    fn add(&mut self, order: Order, mut particle: Particle) {
        particle.tint = particle.tint.gamma_multiply(self.strength);
        let list = &mut self.particles[order as usize];
        if list.len() < MAX {
            list.push(particle);
        }
    }

    /// A particle that stays where it is
    fn still(&mut self, part: Part, at: Vec2, life: f32, size: f32) -> Particle {
        Particle {
            part,
            at,
            speed: Vec2::ZERO,
            age: 0.0,
            life,
            size: [size, 0.0],
            fades_to: 1.0,
            collides: true,
            angle: self.between(0.0, TAU),
            rotation: 0.0,
            gravity: 0.0,
            friction: 0.0,
            tint: Color32::WHITE,
        }
    }

    pub fn happen(&mut self, event: Event, collision: Option<&Collision>) {
        let at = event.position();
        if !self.area.contains(pos2(at.x, at.y)) {
            return;
        }
        match event {
            Event::Sound(..) => {}
            Event::AirJump(at) => {
                for side in [-6.0, 6.0] {
                    let puff = Particle {
                        speed: vec2(0.0, -200.0),
                        rotation: TAU,
                        gravity: 500.0,
                        friction: 0.7,
                        ..self.still(AIR_JUMP, vec2(at.x + side, at.y + 16.0), 0.5, 48.0)
                    };
                    self.add(Order::General, puff);
                }
            }
            Event::BulletHit(at, way) => {
                self.add_stars(vec2(at.x, at.y), way.y.atan2(way.x), 10, 11);
            }
            Event::Freezing(at, seconds) => {
                if self.shows_freezing {
                    let count = seconds.clamp(0, 60) as usize;
                    self.add_stars(vec2(at.x, at.y), TAU / 4.0, count, count + 1);
                }
            }
            Event::Finish(at) => {
                for i in 0..64 {
                    // Half of them go up, the others also to the sides.
                    let (wide, speed, life) = match i % 2 {
                        0 => (0.2, 2000.0, 1.0),
                        _ => (0.8, 1500.0, 0.8),
                    };
                    let way = Vec2::angled(-TAU / 4.0 + self.between(-wide, wide));
                    let color = self.random.bits() as usize % CONFETTI.len();
                    let piece = Particle {
                        speed: way * self.between(0.01, 1.0) * speed,
                        rotation: self.between(-0.25, 0.25) * TAU,
                        gravity: -700.0,
                        friction: 0.6,
                        life: self.between(life, life + 0.2),
                        size: [self.between(12.0, 24.0), 0.0],
                        tint: CONFETTI[color],
                        ..self.still(SPLATS[i / 2 % 3].1, vec2(at.x, at.y), 0.0, 0.0)
                    };
                    self.add(Order::General, piece);
                }
            }
            Event::Explosion(at) => {
                let at = vec2(at.x, at.y);
                let flash = self.still(EXPLOSION, at, 0.4, 150.0);
                self.add(Order::Explosions, flash);
                let at = collision.map_or(at, |c| outside(at, c));
                for _ in 0..24 {
                    let gray = self.between(0.5, 0.75);
                    let smoke = Particle {
                        speed: self.somewhere() * self.between(1000.0, 1200.0),
                        gravity: self.between(-800.0, 0.0),
                        friction: 0.4,
                        angle: 0.0,
                        tint: Rgba::from_gray(1.0).into(),
                        life: self.between(0.5, 0.9),
                        size: [self.between(32.0, 40.0), 0.0],
                        ..self.still(SMOKE, at, 0.0, 0.0)
                    };
                    let tint = Color32::from_gray((gray * 255.0) as u8);
                    self.add(Order::General, Particle { tint, ..smoke });
                }
            }
            Event::HammerHit(at) => {
                let hit = self.still(HIT, vec2(at.x, at.y), 0.3, 120.0);
                self.add(Order::Explosions, hit);
            }
            Event::Spawn(at) => {
                for _ in 0..32 {
                    let shell = Particle {
                        speed: self.somewhere() * self.between(0.0, 1.0).powi(3) * 600.0,
                        rotation: self.between(0.0, 1.0),
                        gravity: self.between(-400.0, 0.0),
                        friction: 0.7,
                        life: self.between(0.3, 0.6),
                        size: [self.between(64.0, 96.0), 0.0],
                        tint: Color32::from_rgb(0xb5, 0x50, 0xcb),
                        ..self.still(SHELL, vec2(at.x, at.y), 0.0, 0.0)
                    };
                    self.add(Order::General, shell);
                }
            }
            Event::Gone(_, at) => {
                for i in 0..64 {
                    // The color of the skin
                    let light = self.between(0.75, 1.0);
                    let [r, g, b] = [186.0, 131.0, 60.0].map(|v| (v * light) as u8);
                    let splat = Particle {
                        speed: self.somewhere() * self.between(90.0, 990.0),
                        rotation: self.between(-0.25, 0.25) * TAU,
                        gravity: 800.0,
                        friction: 0.8,
                        life: self.between(0.3, 0.6),
                        size: [self.between(24.0, 40.0), 0.0],
                        tint: Color32::from_rgb(r, g, b),
                        ..self.still(SPLATS[i % 3].1, vec2(at.x, at.y), 0.0, 0.0)
                    };
                    self.add(Order::General, splat);
                }
            }
        }
    }

    /// They fly apart by up to 60 degrees to both sides of the way.
    fn add_stars(&mut self, from: Vec2, way: f32, count: usize, steps: usize) {
        for i in 1..=count {
            let side = i as f32 / steps as f32 * 2.0 - 1.0;
            let star = Star {
                from,
                way: Vec2::angled(way + side * TAU / 6.0),
                age: 0.0,
                angle: self.between(0.0, TAU),
            };
            if self.stars.len() < MAX {
                self.stars.push(star);
            }
        }
    }

    fn shine(&mut self, at: Vec2, size: Vec2) {
        let place = vec2(self.between(-0.5, 0.5), self.between(-0.5, 0.5));
        let slice = Particle {
            rotation: TAU,
            gravity: 500.0,
            friction: 0.9,
            ..self.still(SLICE, at + place * size, 0.5, 16.0)
        };
        self.add(Order::General, slice);
    }

    /// Dust, snowflakes and so on of a tee. Returns whether it skids.
    pub fn tee(&mut self, tee: &Doing) -> bool {
        if !self.area.contains(tee.at.to_pos2()) {
            return false;
        }
        self.strength = tee.strength;
        let turns = tee.speed.x * (tee.direction as f32) < 0.0;
        let speed = tee.speed.length();
        let skids = turns && !tee.in_air && speed > 10.0;
        if self.is_due[DUST] && skids {
            let back = -tee.direction as f32;
            let gray = Color32::from_gray(191);
            let dust = Particle {
                speed: vec2(back * 100.0 * speed, -50.0) + self.somewhere() * 50.0,
                gravity: self.between(-500.0, 0.0),
                friction: 0.7,
                life: self.between(0.5, 1.0),
                size: [self.between(24.0, 36.0), 0.0],
                angle: 0.0,
                tint: gray,
                ..self.still(SMOKE, tee.at + vec2(back * 6.0, 12.0), 0.0, 0.0)
            };
            self.add(Order::General, dust);
        }
        if self.is_due[SHINE] && tee.is_ninja && !tee.is_frozen {
            let offset = WEAPONS[Weapon::Ninja as usize].offset;
            let x = if tee.mirrored { 32.0 - offset.x } else { -32.0 };
            self.shine(tee.at + vec2(x, offset.y), vec2(32.0, 12.0));
        }
        let body = tee.at - vec2(0.0, 4.0);
        if self.is_due[SHINE] && tee.is_invincible {
            let place = self.somewhere() * self.between(0.0, 40.0);
            let sparkle = Particle {
                size: [0.0, self.between(20.0, 30.0)],
                fades_to: (0.2 / self.strength).min(1.0),
                collides: false,
                angle: 0.0,
                ..self.still(SPARKLE, body + place, 0.5, 0.0)
            };
            self.add(Order::Sparkles, sparkle);
        }
        if self.is_due[FLAKES] && (tee.is_frozen || tee.is_live_frozen) {
            let place = vec2(self.between(-16.0, 16.0), self.between(-16.0, 16.0));
            let size = self.between(8.0, 24.0);
            let flake = Particle {
                size: [size, size / 2.0],
                fades_to: 0.0,
                collides: false,
                rotation: TAU / 2.0,
                gravity: self.between(0.0, 250.0),
                friction: 0.9,
                ..self.still(SNOWFLAKE, body + place, 1.5, 0.0)
            };
            self.add(Order::Extra, flake);
        }
        self.strength = 1.0;
        skids
    }

    /// What ninja pickups, and bullets and grenades that fly leave behind. `strength` says how well
    /// the shots of a player can be seen.
    pub fn trails(&mut self, game: &Game, progress: f32, strength: impl Fn(usize) -> f32) {
        if self.is_due[SHINE] {
            for pickup in &game.entities.pickups {
                let at = vec2(pickup.position.x, pickup.position.y);
                let is_ninja = pickup.kind == PickupKind::Give(Weapon::Ninja);
                if is_ninja && self.area.contains(at.to_pos2()) {
                    let is_turned = pickup.flags & ddmap::TILEFLAG_ROTATE != 0;
                    let size = vec2(96.0, 18.0);
                    self.shine(at, if is_turned { size.yx() } else { size });
                }
            }
        }
        let leaves = [self.is_due[BULLETS], self.is_due[GRENADES]];
        for p in &game.entities.projectiles {
            let grenade = p.weapon == Weapon::Grenade;
            if !leaves[grenade as usize] {
                continue;
            }
            let time = crate::items::flight_time(game, p, progress);
            let at = p.position(&game.settings, time);
            if !self.area.contains(pos2(at.x, at.y)) {
                continue;
            }
            let old = p.position(&game.settings, time - 0.001);
            let way = vec2(old.x - at.x, old.y - at.y);
            let at = vec2(at.x, at.y);
            let trail = if grenade {
                Particle {
                    speed: way + self.somewhere() * 50.0,
                    gravity: self.between(-500.0, 0.0),
                    life: self.between(0.5, 1.0),
                    size: [self.between(12.0, 20.0), 0.0],
                    angle: 0.0,
                    friction: 0.7,
                    ..self.still(SMOKE, at, 0.0, 0.0)
                }
            } else {
                let life = self.between(0.25, 0.5);
                self.still(BALL, at, life, 8.0)
            };
            self.strength = p.owner.map_or(1.0, &strength);
            self.add(Order::Trails, trail);
        }
        self.strength = 1.0;
    }

    /// The view is the part of the world that is in the window.
    pub fn update(&mut self, seconds: f32, collision: Option<&Collision>, view: Rect) {
        // What comes into view should have its trail already.
        self.area = view.expand2(view.size());
        let seconds = seconds.min(0.1);
        for (i, rate) in RATES.into_iter().enumerate() {
            self.next[i] -= seconds;
            self.is_due[i] = self.next[i] <= 0.0;
            if self.is_due[i] {
                self.next[i] = (self.next[i] + 1.0 / rate).max(0.0);
            }
        }
        if seconds <= 0.0 {
            return;
        }
        for star in &mut self.stars {
            star.age += seconds;
        }
        self.stars.retain(|s| s.age < STAR_TIMES[0]);
        self.rest += seconds;
        let steps = (self.rest / FRICTION).floor();
        self.rest -= steps * FRICTION;
        for list in &mut self.particles {
            for p in list.iter_mut() {
                p.speed.y += p.gravity * seconds;
                p.speed *= p.friction.powf(steps);
                let mut at = physics::vec2(p.at.x, p.at.y);
                let mut way = physics::vec2(p.speed.x * seconds, p.speed.y * seconds);
                match collision.filter(|_| p.collides) {
                    Some(_) if p.speed == Vec2::ZERO => {}
                    Some(collision) => {
                        collision.move_point(&mut at, &mut way);
                    }
                    None => at = physics::vec2(at.x + way.x, at.y + way.y),
                }
                p.at = vec2(at.x, at.y);
                p.speed = vec2(way.x, way.y) / seconds;
                p.age += seconds;
                p.angle += p.rotation * seconds;
            }
            list.retain(|p| p.age < p.life);
        }
    }

    pub fn draw(&self, painter: &Painter, t: &Transform, pictures: &Pictures, order: Order) {
        if order == Order::Stars {
            let [all, flight, end] = STAR_TIMES;
            let stars = self.stars.iter().map(|star| {
                let left = all - star.age;
                let at = star.from + star.way * 75.0 * (star.age / flight).min(1.0);
                let tint = Color32::WHITE.gamma_multiply((left / end).clamp(0.0, 1.0));
                (STAR, at, 48.0 / 2f32.sqrt(), star.angle + left * 2.0, tint)
            });
            return pictures.draw_particles(painter, t, Sheet::Game, stars);
        }
        let particles = self.particles[order as usize].iter().rev();
        let particles = particles.map(|p| {
            let time = p.age / p.life;
            let size = p.size[0] + (p.size[1] - p.size[0]) * time;
            let tint = p.tint.gamma_multiply(1.0 + (p.fades_to - 1.0) * time);
            (p.part, p.at, size, p.angle, tint)
        });
        let sheet = match order {
            Order::Extra | Order::Sparkles => Sheet::Extras,
            _ => Sheet::Particles,
        };
        pictures.draw_particles(painter, t, sheet, particles);
    }
}

/// Smoke starts next to a wall, as it would not get out of it.
fn outside(at: Vec2, collision: &Collision) -> Vec2 {
    let is_free = |v: Vec2| !collision.is_solid(physics::vec2(v.x, v.y));
    if is_free(at) {
        return at;
    }
    let inside = vec2(at.x.rem_euclid(32.0), at.y.rem_euclid(32.0));
    let way = |v: f32| if v > 16.0 { 32.0 - v } else { -1.0 - v };
    let way = vec2(way(inside.x), way(inside.y));
    let places = [vec2(way.x, 0.0), vec2(0.0, way.y), way].map(|w| at + w);
    places.into_iter().find(|p| is_free(*p)).unwrap_or(at)
}

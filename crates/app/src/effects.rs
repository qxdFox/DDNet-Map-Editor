//! The particles of DDNet, for what would be hard to notice without them

use crate::canvas::Transform;
use crate::tee::{Pictures, Sheet};
use eframe::egui::*;
use physics::{Collision, Event, Game, Prng, Weapon};
use std::f32::consts::TAU;

const BALL: Part = [1, 0, 1, 1];
const SMOKE: Part = [0, 1, 1, 1];
const SHELL: Part = [0, 2, 2, 2];
const EXPLOSION: Part = [0, 4, 4, 4];
const HIT: Part = [4, 1, 2, 2];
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
    /// It shrinks until it is gone.
    size: f32,
    angle: f32,
    rotation: f32,
    gravity: f32,
    friction: f32,
    tint: Color32,
}

/// When particles are drawn
#[derive(Clone, Copy, PartialEq)]
pub enum Order {
    /// Behind bullets and tees
    Trails,
    Explosions,
    General,
}

pub struct Effects {
    particles: [Vec<Particle>; 3],
    random: Prng,
    /// How much of a step of the friction is over
    rest: f32,
    /// What is near the view. There are no effects elsewhere, as huge maps have many bullets.
    area: Rect,
    /// Seconds until bullets and grenades leave something behind again
    next_trail: [f32; 2],
}

impl Effects {
    pub fn new() -> Self {
        Self {
            particles: Default::default(),
            random: Prng::new([1, 2]),
            rest: 0.0,
            area: Rect::EVERYTHING,
            next_trail: [0.0; 2],
        }
    }

    fn between(&mut self, min: f32, max: f32) -> f32 {
        min + self.random.bits() as f32 / u32::MAX as f32 * (max - min)
    }

    fn somewhere(&mut self) -> Vec2 {
        Vec2::angled(self.between(0.0, TAU))
    }

    fn add(&mut self, order: Order, particle: Particle) {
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
            size,
            angle: self.between(0.0, TAU),
            rotation: 0.0,
            gravity: 0.0,
            friction: 0.0,
            tint: Color32::WHITE,
        }
    }

    pub fn happen(&mut self, event: Event, collision: &Collision) {
        let (Event::Explosion(at) | Event::HammerHit(at) | Event::Spawn(at) | Event::Gone(_, at)) =
            event;
        if !self.area.contains(pos2(at.x, at.y)) {
            return;
        }
        match event {
            Event::Explosion(at) => {
                let at = vec2(at.x, at.y);
                let flash = self.still(EXPLOSION, at, 0.4, 150.0);
                self.add(Order::Explosions, flash);
                let at = outside(at, collision);
                for _ in 0..24 {
                    let gray = self.between(0.5, 0.75);
                    let smoke = Particle {
                        speed: self.somewhere() * self.between(1000.0, 1200.0),
                        gravity: self.between(-800.0, 0.0),
                        friction: 0.4,
                        angle: 0.0,
                        tint: Rgba::from_gray(1.0).into(),
                        life: self.between(0.5, 0.9),
                        size: self.between(32.0, 40.0),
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
                        size: self.between(64.0, 96.0),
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
                        size: self.between(24.0, 40.0),
                        tint: Color32::from_rgb(r, g, b),
                        ..self.still(SPLATS[i % 3].1, vec2(at.x, at.y), 0.0, 0.0)
                    };
                    self.add(Order::General, splat);
                }
            }
        }
    }

    /// What bullets and grenades leave behind while they fly. `seconds` is how long a frame took.
    pub fn trails(&mut self, game: &Game, progress: f32, seconds: f32) {
        let due = [0.01, 0.02].map(|every| every);
        let mut leaves = [false; 2];
        for (i, every) in due.into_iter().enumerate() {
            self.next_trail[i] -= seconds;
            if self.next_trail[i] <= 0.0 {
                leaves[i] = true;
                self.next_trail[i] = (self.next_trail[i] + every).max(0.0);
            }
        }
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
                    size: self.between(12.0, 20.0),
                    angle: 0.0,
                    friction: 0.7,
                    ..self.still(SMOKE, at, 0.0, 0.0)
                }
            } else {
                let life = self.between(0.25, 0.5);
                self.still(BALL, at, life, 8.0)
            };
            self.add(Order::Trails, trail);
        }
    }

    /// The view is the part of the world that is in the window.
    pub fn update(&mut self, seconds: f32, collision: &Collision, view: Rect) {
        // What comes into view should have its trail already.
        self.area = view.expand2(view.size());
        let seconds = seconds.min(0.1);
        if seconds <= 0.0 {
            return;
        }
        self.rest += seconds;
        let steps = (self.rest / FRICTION).floor();
        self.rest -= steps * FRICTION;
        for list in &mut self.particles {
            for p in list.iter_mut() {
                p.speed.y += p.gravity * seconds;
                p.speed *= p.friction.powf(steps);
                let mut at = physics::vec2(p.at.x, p.at.y);
                let mut way = physics::vec2(p.speed.x * seconds, p.speed.y * seconds);
                if p.speed != Vec2::ZERO {
                    collision.move_point(&mut at, &mut way);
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
        let particles = self.particles[order as usize].iter().rev();
        let particles = particles.map(|p| {
            let size = p.size * (1.0 - p.age / p.life);
            (p.part, p.at, size, p.angle, p.tint)
        });
        pictures.draw_particles(painter, t, particles);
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

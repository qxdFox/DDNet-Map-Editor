//! Draws the bullets, lasers, doors and pickups of the running game like DDNet.

use crate::canvas::Transform;
use crate::effects::SPLATS;
use crate::tee::{Pictures, Sheet, WEAPONS, fit};
use client::{Client, unpack};
use eframe::egui::*;
use physics::{Game, Kind, PickupKind, Projectile, TEAM_SUPER, TICKS_PER_SECOND, Weapon};
use std::f32::consts::{FRAC_PI_2, TAU};

const PULLEY: (Sheet, [u8; 4]) = (Sheet::Extras, [4, 0, 1, 1]);
const HEXAGON: (Sheet, [u8; 4]) = (Sheet::Extras, [6, 0, 2, 2]);
const SNOWFLAKE: (Sheet, [u8; 4]) = (Sheet::Extras, [0, 0, 2, 2]);
/// Milliseconds after which a laser is as thin as nothing, if tunings do not change it
pub const LASER_TIME: f32 = 150.0;
const RANGE_COLOR: Color32 = Color32::from_rgb(255, 215, 70);
/// The size of what is drawn at the end of a laser
const HEAD: f32 = 20.0 * std::f32::consts::FRAC_1_SQRT_2;

/// The outline and the inside of each kind of laser
pub struct Colors {
    rifle: [Color32; 2],
    shotgun: [Color32; 2],
    door: [Color32; 2],
    freeze: [Color32; 2],
    dragger: [Color32; 2],
}

impl Colors {
    pub fn new(client: &Client) -> Self {
        let pair = |name: &str| {
            ["outline", "inner"].map(|part| {
                let name = format!("cl_laser_{name}_{part}_color");
                let [r, g, b] = unpack(client.variables.number(&name) as u32);
                Color32::from_rgb(r, g, b)
            })
        };
        Self {
            rifle: pair("rifle"),
            shotgun: pair("sg"),
            door: pair("door"),
            freeze: pair("freeze"),
            dragger: pair("dragger"),
        }
    }

    /// Of what somebody has shot
    pub fn shot(&self, weapon: Weapon) -> [Color32; 2] {
        match weapon {
            Weapon::Shotgun => self.shotgun,
            _ => self.rifle,
        }
    }
}

/// Seconds since a bullet or grenade started
pub fn flight_time(game: &Game, projectile: &Projectile, progress: f32) -> f32 {
    let ticks = (game.tick - 1 - projectile.start_tick) as f32 + progress;
    ticks.max(0.0) / TICKS_PER_SECOND as f32
}

/// Everything that is needed to draw something of the game
pub struct Canvas<'a> {
    pub painter: &'a Painter,
    pub t: &'a Transform,
    pub pictures: &'a Pictures,
    pub game: &'a Game,
    /// Between the last two ticks
    pub progress: f32,
    /// Of the player that watches
    pub team: usize,
    pub colors: &'a Colors,
}

fn egui(v: physics::Vec2) -> Vec2 {
    vec2(v.x, v.y)
}

/// The two bars of a laser. `ticks` is how long it is there already, which makes it thinner.
pub fn draw_beam(
    painter: &Painter,
    t: &Transform,
    from: Vec2,
    to: Vec2,
    colors: [Color32; 2],
    ticks: f32,
    time: f32,
) {
    let way = (to - from).normalized();
    let left = 1.0 - (ticks * 1000.0 / TICKS_PER_SECOND as f32 / time).clamp(0.0, 1.0);
    let side = way.rot90() * left;
    if way == Vec2::ZERO || left == 0.0 {
        return;
    }
    for (tint, half, inset) in [(colors[0], 7.0, 0.0), (colors[1], 5.0, 1.0)] {
        let (from, to) = (from + way * inset, to - way * inset);
        let corners = [from - side * half, from + side * half, to + side * half];
        let corners = corners.into_iter().chain([to - side * half]);
        let points = corners.map(|v| t.screen(v.into())).collect();
        painter.add(Shape::convex_polygon(points, tint, Stroke::NONE));
    }
}

/// What is at the end of a laser
pub fn draw_splat(
    painter: &Painter,
    t: &Transform,
    pictures: &Pictures,
    at: Vec2,
    colors: [Color32; 2],
    tick: i32,
) {
    let part = SPLATS[tick as usize % 3];
    for (tint, size) in colors.into_iter().zip([24.0, 20.0]) {
        let size = Vec2::splat(size);
        pictures.draw(painter, t, part, at, size, tick as f32, tint);
    }
}

/// A bullet or grenade that moves along `way` and has started `seconds` ago
pub fn draw_bullet(
    painter: &Painter,
    t: &Transform,
    pictures: &Pictures,
    weapon: Weapon,
    at: Vec2,
    way: Vec2,
    seconds: f32,
) {
    let (y, angle) = match weapon {
        // Two turns each second
        Weapon::Grenade => (8, seconds * 2.0 * TAU),
        Weapon::Shotgun => (6, way.angle()),
        _ => (4, way.angle()),
    };
    let x = if weapon == Weapon::Gun { 6 } else { 10 };
    let part = (Sheet::Game, [x, y, 2, 2]);
    let size = Vec2::splat(32.0);
    pictures.draw(painter, t, part, at, size, angle, Color32::WHITE);
}

impl Canvas<'_> {
    /// Whether something that blinks for some ticks of a cycle is hidden now, as its switch is off
    fn is_hidden(&self, switch: Option<u8>, [cycle, ticks]: [i32; 2]) -> bool {
        self.is_off(switch) && self.game.tick % TICKS_PER_SECOND % cycle < ticks
    }

    fn is_off(&self, switch: Option<u8>) -> bool {
        let off = |n: &u8| *n > 0 && !self.game.is_switch_active(*n, self.team);
        self.team != TEAM_SUPER && switch.as_ref().is_some_and(off)
    }

    /// Whether any of a line can be in the window
    fn is_visible(&self, a: Vec2, b: Vec2) -> bool {
        let [a, b] = [a, b].map(|v| self.t.screen(v.into()));
        let line = Rect::from_two_pos(a, b).expand(64.0 / self.t.scale());
        self.painter.clip_rect().intersects(line)
    }

    fn sprite(&self, what: (Sheet, [u8; 4]), at: Vec2, size: Vec2, angle: f32, tint: Color32) {
        let (painter, t) = (self.painter, self.t);
        self.pictures.draw(painter, t, what, at, size, angle, tint);
    }

    /// What stays where it is
    pub fn draw_placed(&self) {
        for pickup in &self.game.entities.pickups {
            self.draw_pickup(pickup);
        }
        for door in &self.game.entities.doors {
            let (from, to) = (egui(door.from), egui(door.to));
            if self.is_visible(from, to) {
                self.draw_door(from, to, self.is_off(Some(door.number)));
            }
        }
    }

    /// Lasers, bullets and grenades for which `is_shown`, given who has shot them with what
    pub fn draw_shots(&self, is_shown: impl Fn(Option<usize>, Weapon) -> bool) {
        for laser in &self.game.entities.lasers {
            let (owner, weapon) = match &laser.kind {
                Kind::Shot(shot) => (Some(shot.owner), shot.weapon),
                _ => (None, Weapon::Laser),
            };
            if is_shown(owner, weapon) {
                self.draw_laser(laser);
            }
        }
        for projectile in &self.game.entities.projectiles {
            if is_shown(projectile.owner, projectile.weapon) {
                self.draw_projectile(projectile);
            }
        }
    }

    /// Around each pickup, how close the middle of a tee has to be to get it
    pub fn draw_pickup_ranges(&self) {
        for pickup in &self.game.entities.pickups {
            let (at, range) = (egui(pickup.position), physics::Pickup::RANGE);
            let radius = range / self.t.scale();
            let place = self.t.screen(at.into());
            let is_near = self.painter.clip_rect().expand(radius).contains(place);
            if is_near && !self.is_off(pickup.switch) {
                let width = (2.0 / self.t.scale()).max(1.0).min(radius);
                let line = Stroke::new(width, RANGE_COLOR.gamma_multiply(0.8));
                // egui draws the line around the circle, but it ends where the range does.
                let fill = RANGE_COLOR.gamma_multiply(0.1);
                self.painter.circle(place, radius - width, fill, line);
            }
        }
    }

    fn draw_projectile(&self, p: &Projectile) {
        let blinks = if p.explodes { [6, 2] } else { [20, 2] };
        if self.is_hidden(p.switch, blinks) {
            return;
        }
        let time = flight_time(self.game, p, self.progress);
        let at = egui(p.position(&self.game.settings, time));
        if !self.is_visible(at, at) {
            return;
        }
        let way = at - egui(p.position(&self.game.settings, time - 0.001));
        draw_bullet(self.painter, self.t, self.pictures, p.weapon, at, way, time);
    }

    fn draw_pickup(&self, p: &physics::Pickup) {
        let mut at = egui(p.position);
        if self.is_hidden(p.switch, [22, 4]) || !self.is_visible(at, at) {
            return;
        }
        let (part, size) = pickup_sprite(p.kind);
        let flag = |flag| p.flags & flag != 0;
        let (flipped, turned) = (flag(ddmap::TILEFLAG_XFLIP), flag(ddmap::TILEFLAG_ROTATE));
        if p.kind == PickupKind::Give(Weapon::Ninja) {
            let moved = if flipped { 10.0 } else { -10.0 };
            at[turned as usize] += moved;
        }
        // They all move in small circles.
        let time = self.game.tick as f32 + self.progress;
        let turn = time / TICKS_PER_SECOND as f32 * 2.0 + (at.x + at.y) / 32.0;
        at += Vec2::angled(turn) * 2.5;
        let mut size = fit(part, size);
        // DDNet swaps the two when an item is turned.
        let mut mirrored = [flipped, flag(ddmap::TILEFLAG_YFLIP)];
        if turned {
            mirrored.reverse();
        }
        for (i, mirrored) in mirrored.into_iter().enumerate() {
            if mirrored {
                size[i] = -size[i];
            }
        }
        let angle = if turned { FRAC_PI_2 } else { 0.0 };
        self.sprite((Sheet::Game, part), at, size, angle, Color32::WHITE);
    }

    fn draw_door(&self, from: Vec2, to: Vec2, is_open: bool) {
        let colors = self.colors.door;
        if !is_open {
            draw_beam(self.painter, self.t, to, from, colors, 1.0, LASER_TIME);
        }
        for (tint, half) in [(colors[0], 8.0), (colors[1], 6.0)] {
            let corner = from - Vec2::splat(half);
            let rect = self.t.rect([corner.x, corner.y, half * 2.0, half * 2.0]);
            self.painter.rect_filled(rect, 0.0, tint);
        }
    }

    fn draw_laser(&self, laser: &physics::Entity) {
        let at = egui(laser.position);
        let other = match &laser.kind {
            Kind::Shot(shot) => egui(shot.from),
            Kind::Light(light) => egui(light.to),
            Kind::Beam(beam) => match self.game.core(beam.target) {
                Some(core) => egui(core.position),
                None => return,
            },
            _ => at,
        };
        let blinks = match laser.kind {
            Kind::Light(_) => [6, 2],
            _ => [22, 4],
        };
        let is_shot = matches!(laser.kind, Kind::Shot(_));
        if !is_shot && self.is_hidden(laser.switch, blinks) || !self.is_visible(at, other) {
            return;
        }
        let tick = self.game.tick;
        let now = tick as f32 + self.progress;
        // Entities do something every 7 ticks.
        let step = tick / 7 * 7;
        let guns = |freezes| match freezes {
            true => self.colors.freeze,
            false => self.colors.rifle,
        };
        match &laser.kind {
            Kind::Shot(shot) => {
                let colors = self.colors.shot(shot.weapon);
                let zone = self.game.collision.tune_zone(shot.from);
                let time = self.game.settings.tunings[zone as usize].laser_bounce_delay;
                draw_beam(
                    self.painter,
                    self.t,
                    other,
                    at,
                    colors,
                    now - shot.tick as f32,
                    time,
                );
                draw_splat(self.painter, self.t, self.pictures, at, colors, tick);
            }
            Kind::Light(_) => {
                let start = step.max(tick - 4);
                let colors = self.colors.freeze;
                draw_beam(
                    self.painter,
                    self.t,
                    other,
                    at,
                    colors,
                    now - start as f32,
                    LASER_TIME,
                );
                let pulse = HEAD * (1.2 + 0.1 * (now / 2.0).sin());
                let angle = (at - other).angle();
                let size = Vec2::splat(pulse);
                self.sprite(HEXAGON, at, size * 1.2, angle, colors[0]);
                self.sprite(SNOWFLAKE, at, size, angle, Color32::WHITE);
            }
            Kind::Dragger(dragger) => {
                self.draw_pulley(at, dragger.strength, dragger.ignores_walls, false);
            }
            Kind::Beam(beam) => {
                // Like rubber, it gets thinner when it is long.
                let thickness = (at - other).length().sqrt() / 5.0;
                let ticks = thickness.clamp(1.0, 5.0);
                draw_beam(
                    self.painter,
                    self.t,
                    at,
                    other,
                    self.colors.dragger,
                    ticks,
                    LASER_TIME,
                );
                self.draw_pulley(at, beam.strength, beam.ignores_walls, true);
            }
            Kind::Turret(turret) => draw_splat(
                self.painter,
                self.t,
                self.pictures,
                at,
                guns(turret.freezes),
                tick,
            ),
            Kind::Plasma(plasma) => draw_splat(
                self.painter,
                self.t,
                self.pictures,
                at,
                guns(plasma.freezes),
                tick,
            ),
        }
    }

    /// Three circles that turn, faster for a stronger dragger, and the other way through walls
    fn draw_pulley(&self, at: Vec2, strength: f32, ignores_walls: bool, drags: bool) {
        let speed = (strength - 1.0).round().clamp(0.0, 2.0) * 4.0 + 1.0;
        let speed = if ignores_walls { -speed } else { speed };
        let turn = ((self.game.tick as f32 + self.progress) * speed).to_radians();
        for (tint, small) in self.colors.dragger.into_iter().zip([0.0, 0.2]) {
            if drags {
                self.sprite(PULLEY, at, Vec2::splat(HEAD * (1.0 - small)), 0.0, tint);
            }
            for i in 0..3 {
                let at = at + Vec2::angled(turn + i as f32 * TAU / 3.0) * 10.0;
                self.sprite(PULLEY, at, Vec2::splat(HEAD * (0.75 - small)), 0.0, tint);
            }
        }
    }
}

/// The part of game.png for something to pick up, and its size
fn pickup_sprite(kind: PickupKind) -> ([u8; 4], f32) {
    match kind {
        PickupKind::Freeze => ([6, 2, 2, 2], 64.0),
        PickupKind::TakeAll => ([12, 2, 2, 2], 64.0),
        PickupKind::Take(Weapon::Shotgun) => ([15, 2, 2, 2], 64.0),
        PickupKind::Take(Weapon::Grenade) => ([17, 2, 2, 2], 64.0),
        PickupKind::Take(Weapon::Laser) => ([19, 2, 2, 2], 64.0),
        PickupKind::Take(_) => ([10, 10, 2, 2], 64.0),
        PickupKind::Give(Weapon::Ninja) => ([2, 10, 8, 2], 128.0),
        PickupKind::Give(weapon) => {
            let look = &WEAPONS[weapon as usize];
            (look.part, look.size)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pickups_look_the_same_in_the_editor_and_in_the_game() {
        use PickupKind::*;
        let kinds = [
            (6, TakeAll),
            (7, Freeze),
            (8, Give(Weapon::Shotgun)),
            (9, Give(Weapon::Grenade)),
            (10, Give(Weapon::Ninja)),
            (11, Give(Weapon::Laser)),
            (35, Take(Weapon::Shotgun)),
            (36, Take(Weapon::Grenade)),
            (37, Take(Weapon::Ninja)),
            (38, Take(Weapon::Laser)),
        ];
        for (entity, kind) in kinds {
            let (part, size) = pickup_sprite(kind);
            let editor = crate::ingame::sprite(crate::ingame::ENTITIES + entity, true);
            assert_eq!(editor, Some((part.map(i32::from), size)), "{entity}");
        }
    }
}

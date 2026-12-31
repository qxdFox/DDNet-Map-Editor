use crate::math::{round, saturated_add};
use crate::{
    Collision, MAX_PLAYERS, Prng, Restrictions, TICKS_PER_SECOND, Tuning, Vec2, tile, vec2,
};
use serde::{Deserialize, Serialize};

/// Width and height of a tee
pub const SIZE: f32 = 28.0;
pub(crate) const BOX: Vec2 = vec2(SIZE, SIZE);
/// The team of tees that are in every team at once
pub const TEAM_SUPER: usize = MAX_PLAYERS;
pub const TEAMS: usize = TEAM_SUPER + 1;

/// What a player holds down
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Input {
    /// -1, 0 or 1
    pub direction: i32,
    /// Position of the mouse, seen from the tee. Never both zero.
    pub target: [i32; 2],
    pub jump: bool,
    pub hook: bool,
    /// Goes up when the button is pressed and when it is released, so it is odd while it is held.
    pub fire: u8,
    /// Counted in the same way
    pub next_weapon: u8,
    pub previous_weapon: u8,
    /// The number of the weapon to take, or 0
    pub wanted_weapon: u8,
}

impl Default for Input {
    fn default() -> Self {
        Self {
            direction: 0,
            target: [0, -1],
            jump: false,
            hook: false,
            fire: 0,
            next_weapon: 0,
            previous_weapon: 0,
            wanted_weapon: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum HookState {
    /// Gone, until the button is released
    Retracted,
    #[default]
    Idle,
    /// On its way back, for three ticks
    Retracting(u8),
    Flying,
    Grabbed,
}

/// What happened in the last tick, for sounds and effects
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Triggered {
    pub ground_jump: bool,
    pub air_jump: bool,
    pub hook_launch: bool,
    pub hook_attach_player: bool,
    pub hook_attach_ground: bool,
    pub hook_hit_nohook: bool,
    pub hook_retract: bool,
}

/// The part of a tee that moves
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Core {
    pub position: Vec2,
    pub velocity: Vec2,
    pub hook_position: Vec2,
    pub hook_direction: Vec2,
    /// Where the hook came out of a teleporter
    pub hook_tele_base: Vec2,
    pub hook_tick: i32,
    /// Counts how often it was suddenly somewhere else, which must not look like moving there
    pub teleports: u8,
    pub hook_state: HookState,
    pub hooked_player: Option<usize>,
    /// The moving quad that the hook is on, and where on it
    pub(crate) hooked_quad: Option<(u32, Vec2)>,
    /// The hook went through a teleporter.
    pub new_hook: bool,
    /// Bit 0: has jumped and still holds the button, bit 1: all jumps are used up
    pub jumped: u8,
    /// Jumps in the air
    pub jumped_total: i32,
    /// How many jumps the tee has, or -1 for only one from the ground
    pub jumps: i32,
    pub direction: i32,
    /// 256 steps for each radian
    pub angle: i32,
    pub input: Input,
    pub triggered: Triggered,
    /// The side of a wall that the tee ran into: 1 for right, 2 for left
    pub colliding: u8,
    pub left_wall: bool,
    pub team: usize,
    pub solo: bool,
    pub collision_disabled: bool,
    pub hook_hit_disabled: bool,
    /// Affects everybody, also in solo parts and other teams.
    pub is_super: bool,
    pub tuning: Tuning,
    restrictions: Restrictions,
}

impl Core {
    pub fn new(position: Vec2) -> Self {
        Self {
            position,
            velocity: Vec2::ZERO,
            hook_position: Vec2::ZERO,
            hook_direction: Vec2::ZERO,
            hook_tele_base: Vec2::ZERO,
            hook_tick: 0,
            teleports: 0,
            hook_state: HookState::Idle,
            hooked_player: None,
            hooked_quad: None,
            new_hook: false,
            jumped: 0,
            jumped_total: 0,
            jumps: 2,
            direction: 0,
            angle: 0,
            input: Input::default(),
            triggered: Triggered::default(),
            colliding: 0,
            left_wall: false,
            team: 0,
            solo: false,
            collision_disabled: false,
            hook_hit_disabled: false,
            is_super: false,
            tuning: Tuning::default(),
            restrictions: Restrictions::NONE,
        }
    }

    fn same_team(&self, other: &Self) -> bool {
        self.team == TEAM_SUPER || other.team == TEAM_SUPER || self.team == other.team
    }

    pub fn can_collide(&self, other: &Self) -> bool {
        self.team == TEAM_SUPER
            || other.team == TEAM_SUPER
            || !self.solo && !other.solo && self.team == other.team
    }

    /// One of them being super is enough to affect each other.
    fn any_super(&self, other: &Self) -> bool {
        self.is_super || other.is_super
    }

    fn jump(&mut self, grounded: bool) {
        if !self.input.jump {
            self.jumped &= !1;
        } else if self.jumped & 1 == 0 {
            if grounded && (self.jumped & 2 == 0 || self.jumps != 0) {
                self.triggered.ground_jump = true;
                self.velocity.y = -self.tuning.ground_jump_impulse;
                self.jumped |= if self.jumps > 1 { 1 } else { 3 };
                self.jumped_total = 0;
            } else if self.jumped & 2 == 0 {
                self.triggered.air_jump = true;
                self.velocity.y = -self.tuning.air_jump_impulse;
                self.jumped |= 3;
                self.jumped_total += 1;
            }
        }
    }

    fn release_hook(&mut self, state: HookState) {
        self.hooked_player = None;
        self.hooked_quad = None;
        self.hook_state = state;
        self.hook_position = self.position;
    }

    /// Everything a player does in a tick, up to the hook pulling on the ground. The own core must not
    /// be in the world at this time.
    fn tick(&mut self, world: &mut World, collision: &Collision, use_input: bool) {
        let is_active = |number: u8| {
            let switcher = world.switchers.get(number as usize);
            switcher.is_some_and(|s| self.team != TEAM_SUPER && s.active[self.team])
        };
        let is_active = use_input.then_some(&is_active as &dyn Fn(u8) -> bool);
        self.restrictions = collision.restrictions(is_active, self.position, 18.0, None);
        self.triggered = Triggered::default();

        let grounded = collision.is_on_ground(self.position, SIZE);
        let [x, y] = self.input.target;
        let aim = vec2(x as f32, y as f32).normalize();
        self.velocity.y += self.tuning.gravity;

        let t = &self.tuning;
        let (max_speed, accel, friction) = match grounded {
            true => (
                t.ground_control_speed,
                t.ground_control_accel,
                t.ground_friction,
            ),
            false => (t.air_control_speed, t.air_control_accel, t.air_friction),
        };

        if use_input {
            self.direction = self.input.direction;
            let angle = (y as f64).atan2(x as f64) as f32;
            self.angle = if angle < -(std::f32::consts::PI / 2.0) {
                ((angle + 2.0 * std::f32::consts::PI) * 256.0) as i32
            } else {
                (angle * 256.0) as i32
            };
            self.jump(grounded);
            if !self.input.hook {
                self.release_hook(HookState::Idle);
            } else if self.hook_state == HookState::Idle {
                self.hook_state = HookState::Flying;
                self.hook_position = self.position + aim * SIZE * 1.5;
                self.hook_direction = aim;
                self.hooked_player = None;
                let ticks = TICKS_PER_SECOND as f32 * (1.25 - self.tuning.hook_duration);
                self.hook_tick = ticks as i32;
                self.triggered.hook_launch = true;
            }
        }

        if grounded {
            self.jumped &= !2;
            self.jumped_total = 0;
        }

        let x = &mut self.velocity.x;
        match self.direction {
            ..0 => *x = saturated_add(-max_speed, max_speed, *x, -accel),
            0 => *x *= friction,
            1.. => *x = saturated_add(-max_speed, max_speed, *x, accel),
        }

        match self.hook_state {
            HookState::Idle => self.release_hook(HookState::Idle),
            HookState::Retracting(step @ ..2) => {
                self.hook_state = HookState::Retracting(step + 1);
            }
            HookState::Retracting(_) => {
                self.triggered.hook_retract = true;
                self.hook_state = HookState::Retracted;
            }
            HookState::Flying => self.move_hook(world, collision, aim),
            _ => {}
        }
        if self.hook_state == HookState::Grabbed {
            self.hold_hook(world, collision);
        }
    }

    fn move_hook(&mut self, world: &mut World, collision: &Collision, aim: Vec2) {
        let base = match self.new_hook {
            true => self.hook_tele_base,
            false => self.position,
        };
        let mut new = self.hook_position + self.hook_direction * self.tuning.hook_fire_speed;
        if base.distance(new) > self.tuning.hook_length {
            self.hook_state = HookState::Retracting(0);
            new = base + (new - base).normalize() * self.tuning.hook_length;
        }

        // The hook must not go through the ground.
        let hit = collision.intersect_hook(self.hook_position, new);
        new = hit.position;

        // Players come first.
        let can_hook = !self.hook_hit_disabled && self.tuning.player_hooking != 0.0;
        if can_hook && (self.hook_state == HookState::Flying || !self.new_hook) {
            let mut closest = 0.0;
            for (i, other) in world.others() {
                if !self.any_super(other) && !self.can_collide(other) {
                    continue;
                }
                let Some(point) = other.position.closest_on_line(self.hook_position, new) else {
                    continue;
                };
                if other.position.distance(point) < SIZE + 2.0 {
                    let distance = self.hook_position.distance(other.position);
                    if self.hooked_player.is_none() || distance < closest {
                        self.triggered.hook_attach_player = true;
                        self.hook_state = HookState::Grabbed;
                        self.hooked_player = Some(i);
                        closest = distance;
                    }
                }
            }
        }
        if self.hook_state != HookState::Flying {
            return;
        }

        let mut outs: &[Vec2] = &[];
        match hit.index {
            0 => {}
            tile::NOHOOK => {
                self.triggered.hook_hit_nohook = true;
                self.hook_state = HookState::Retracting(0);
            }
            tile::TELE_IN_HOOK => outs = collision.tele_outs(hit.tele),
            _ => {
                self.triggered.hook_attach_ground = true;
                self.hook_state = HookState::Grabbed;
                self.hooked_quad = hit.quad.and_then(|i| {
                    let quad = collision.quads.solid(i)?;
                    Some((i, quad.local(new)))
                });
            }
        }
        if outs.is_empty() {
            self.hook_position = new;
        } else {
            self.triggered = Triggered::default();
            self.hooked_player = None;
            self.new_hook = true;
            self.hook_position = outs[world.prng.below(outs.len())] + aim * SIZE * 1.5;
            self.hook_direction = aim;
            self.hook_tele_base = self.hook_position;
        }
    }

    /// Gets pulled by the hook, unless it holds a player.
    fn hold_hook(&mut self, world: &World, collision: &Collision) {
        if let Some(hooked) = self.hooked_player {
            self.hooked_quad = None;
            match world.cores[hooked].as_ref() {
                Some(other) if self.same_team(other) => self.hook_position = other.position,
                _ => self.release_hook(HookState::Retracted),
            }
        }
        if let Some((i, local)) = self.hooked_quad {
            match collision.quads.solid(i) {
                Some(quad) => self.hook_position = quad.global(local),
                None => self.hooked_quad = None,
            }
        }
        if self.hooked_player.is_none() && self.hook_position.distance(self.position) > 46.0 {
            let way = self.hook_position - self.position;
            let mut pull = way.normalize() * self.tuning.hook_drag_accel;
            // It is stronger upwards, which makes it easier to get onto platforms.
            if pull.y > 0.0 {
                pull.y *= 0.3;
            }
            // Walking in the same direction helps.
            let helps = pull.x < 0.0 && self.direction < 0 || pull.x > 0.0 && self.direction > 0;
            pull.x *= if helps { 0.95 } else { 0.75 };
            let new = self.velocity + pull;
            let speed = new.length();
            if speed < self.tuning.hook_drag_speed || speed < self.velocity.length() {
                self.velocity = new;
            }
        }
        self.hook_tick += 1;
        if let Some(hooked) = self.hooked_player {
            let max = TICKS_PER_SECOND + TICKS_PER_SECOND / 5;
            if self.hook_tick > max || world.cores[hooked].is_none() {
                self.release_hook(HookState::Retracted);
            }
        }
    }

    /// Pushes others away and pulls the hooked one. The own core must not be in the world.
    fn tick_deferred(&mut self, world: &mut World) {
        for i in 0..world.cores.len() {
            let Some(other) = &mut world.cores[i] else {
                continue;
            };
            if !self.can_collide(other) || !self.any_super(other) && (self.solo || other.solo) {
                continue;
            }
            let distance = self.position.distance(other.position);
            if distance <= 0.0 || distance.is_nan() {
                continue;
            }
            let direction = (self.position - other.position).normalize();
            let can_push = self.any_super(other)
                || !self.collision_disabled
                    && !other.collision_disabled
                    && self.tuning.player_collision != 0.0;
            if can_push && distance < SIZE * 1.25 {
                let strength = SIZE * 1.45 - distance;
                // Less force for who already moves away
                let factor = match self.velocity.length() > 0.0001 {
                    true => 1.0 - (self.velocity.normalize().dot(direction) + 1.0) / 2.0,
                    false => 0.5,
                };
                self.velocity += direction * strength * (factor * 0.75);
                self.velocity *= 0.85;
            }

            let pulls = !self.hook_hit_disabled
                && self.hooked_player == Some(i)
                && self.tuning.player_hooking != 0.0;
            if pulls && distance > SIZE * 1.50 {
                let accel = self.tuning.hook_drag_accel * (distance / self.tuning.hook_length);
                let max = self.tuning.hook_drag_speed;
                let add = |v: Vec2, x, y| {
                    vec2(
                        saturated_add(-max, max, v.x, x),
                        saturated_add(-max, max, v.y, y),
                    )
                };
                let [x, y] = [accel * direction.x * 1.5, accel * direction.y * 1.5];
                other.velocity = other.restrictions.clamp(add(other.velocity, x, y));
                let [x, y] = [-accel * direction.x * 0.25, -accel * direction.y * 0.25];
                self.velocity = self.restrictions.clamp(add(self.velocity, x, y));
            }
        }
        if self.hook_state != HookState::Flying {
            self.new_hook = false;
        }
        if self.velocity.length() > 6000.0 {
            self.velocity = self.velocity.normalize() * 6000.0;
        }
    }

    /// Moves until something is in the way. The own core must not be in the world.
    fn advance(&mut self, world: &World, collision: &Collision) {
        let t = &self.tuning;
        let speed = self.velocity.length() * 50.0;
        let ramp = t.velocity_ramp(speed);
        self.velocity.x *= ramp;
        let old_velocity = self.velocity;
        let mut new = self.position;
        let elasticity = vec2(t.ground_elasticity_x, t.ground_elasticity_y);
        if collision.move_box(&mut new, &mut self.velocity, BOX, elasticity) {
            self.jumped &= !2;
            self.jumped_total = 0;
        }

        self.colliding = 0;
        if self.velocity.x < 0.001 && self.velocity.x > -0.001 {
            if old_velocity.x > 0.0 {
                self.colliding = 1;
            } else if old_velocity.x < 0.0 {
                self.colliding = 2;
            }
        } else {
            self.left_wall = true;
        }
        self.velocity.x *= 1.0 / ramp;

        let collides =
            self.tuning.player_collision != 0.0 && !self.collision_disabled && !self.solo;
        if self.is_super || collides {
            new = self.stop_at_players(world, new);
        }
        self.position = new;
    }

    /// How far the tee gets on its way until it touches somebody
    fn stop_at_players(&self, world: &World, new: Vec2) -> Vec2 {
        let distance = self.position.distance(new);
        if distance <= 0.0 || distance.is_nan() {
            return new;
        }
        let blocks = |other: &&Self| {
            self.any_super(other)
                || !self.solo && !other.collision_disabled && self.can_collide(other)
        };
        // Who is too far away cannot be in the way.
        let others: Vec<_> = world
            .others()
            .map(|(_, o)| o)
            .filter(blocks)
            .filter(|o| o.position.distance(self.position) < distance + SIZE + 1.0)
            .map(|o| o.position)
            .collect();
        if others.is_empty() {
            return new;
        }
        let mut last = self.position;
        for i in 0..(distance + 1.0) as i32 {
            let amount = i as f32 / distance;
            let position = self.position.mix(new, amount);
            for other in &others {
                let from_other = position.distance(*other);
                if from_other < SIZE {
                    // Whoever is already inside of somebody can still get out.
                    return if amount > 0.0 {
                        last
                    } else if new.distance(*other) > from_other {
                        new
                    } else {
                        self.position
                    };
                }
            }
            last = position;
        }
        new
    }

    /// Rounds everything to what fits into a message of the game, which also affects the physics.
    pub(crate) fn quantize(&mut self) {
        let whole = |v: Vec2| vec2(round(v.x) as f32, round(v.y) as f32);
        let fraction = |v: Vec2| {
            vec2(
                round(v.x * 256.0) as f32 / 256.0,
                round(v.y * 256.0) as f32 / 256.0,
            )
        };
        self.position = whole(self.position);
        self.velocity = fraction(self.velocity);
        self.hook_position = whole(self.hook_position);
        self.hook_direction = fraction(self.hook_direction);
    }
}

/// Whether the doors and entities with one number are active, for each team
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Switcher {
    #[serde(with = "crate::shared::teams")]
    pub active: [bool; TEAMS],
}

/// Everything the movement of tees depends on, except for the map
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct World {
    /// By the id of the player
    pub cores: Vec<Option<Core>>,
    /// By number
    pub switchers: Vec<Switcher>,
    pub prng: Prng,
}

impl World {
    pub fn new(collision: &Collision, seed: [u64; 2]) -> Self {
        let switcher = Switcher {
            active: [true; TEAMS],
        };
        let count = match collision.highest_switch() {
            0 => 0,
            highest => highest as usize + 1,
        };
        Self {
            cores: Vec::new(),
            switchers: vec![switcher; count],
            prng: Prng::new(seed),
        }
    }

    fn others(&self) -> impl Iterator<Item = (usize, &Core)> {
        let cores = self.cores.iter().enumerate();
        cores.filter_map(|(i, c)| Some((i, c.as_ref()?)))
    }

    /// Lets one tee act on the world, which does not contain it in the meantime.
    fn with(&mut self, id: usize, act: impl FnOnce(&mut Core, &mut Self)) {
        if let Some(mut core) = self.cores.get_mut(id).and_then(Option::take) {
            act(&mut core, self);
            self.cores[id] = Some(core);
        }
    }

    /// The first part of a tick. It has to be done for all tees before [`Self::advance`].
    pub fn tick(&mut self, id: usize, collision: &Collision) {
        self.tick_core(id, collision);
        self.tick_deferred(id);
    }

    pub(crate) fn tick_core(&mut self, id: usize, collision: &Collision) {
        self.with(id, |core, world| core.tick(world, collision, true));
    }

    pub(crate) fn tick_deferred(&mut self, id: usize) {
        self.with(id, |core, world| core.tick_deferred(world));
    }

    /// The second part of a tick, in which the tee moves
    pub fn advance(&mut self, id: usize, collision: &Collision) {
        self.with(id, |core, world| {
            core.advance(world, collision);
            core.quantize();
        });
    }
}

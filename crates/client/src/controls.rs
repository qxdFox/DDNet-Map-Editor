//! The input of the player and the dummy. This follows `controls.cpp` and `gameclient.cpp`.

use crate::{TEES, Variables};
use physics::{Input, Vec2, Weapon};

const MASK: u8 = 63;
/// Ticks between two hits of a dummy that hammers
const HAMMER_TICKS: i32 = 25;

#[derive(Clone)]
pub struct Controls {
    pub input: [Input; TEES],
    /// What was used for the last tick
    last: [Input; TEES],
    left: [bool; TEES],
    right: [bool; TEES],
    pub shows_hook_line: [bool; TEES],
    /// From the tee to its cursor
    pub aim: [[f32; 2]; TEES],
    /// Where it was when the tee started to shoot or hook since the last tick
    aim_of_action: Option<[f32; 2]>,
    /// What the tee does that is not played, except while it hammers
    dummy: Input,
    hammer: Input,
    hammer_ticks: i32,
    /// What the other tee did last. It goes on with that while it waits for the next hit.
    sent: Input,
    pub(crate) active: usize,
    /// Tees that go on with what they did last, as their player looks around
    pub(crate) held: [bool; TEES],
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            input: Default::default(),
            last: Default::default(),
            left: Default::default(),
            right: Default::default(),
            shows_hook_line: Default::default(),
            aim: [[100.0, 0.0]; TEES],
            aim_of_action: None,
            dummy: Input::default(),
            hammer: Input::default(),
            hammer_ticks: 0,
            sent: Input::default(),
            active: 0,
            held: Default::default(),
        }
    }
}

fn target(aim: [f32; 2]) -> [i32; 2] {
    match aim.map(|v| v as i32) {
        [0, 0] => [1, 0],
        target => target,
    }
}

fn add(counter: u8, new: u8, old: u8) -> u8 {
    counter.wrapping_add(new).wrapping_sub(old) & MASK
}

/// Lets go of a button that is counted.
fn release(counter: &mut u8) {
    *counter = (*counter + (*counter & 1)) & MASK;
}

impl Controls {
    /// Whether a command was one that controls the tee
    pub fn stroke(&mut self, tee: usize, command: &str, down: bool, instant: bool) -> bool {
        if self.held[tee] {
            // Like in DDNet, letting go of a key does not count either.
            let input = &mut self.input[tee];
            let weapon = command.strip_prefix("+weapon").and_then(|n| n.parse().ok());
            match (command, weapon) {
                ("+nextweapon" | "+prevweapon", _) => input.wanted_weapon = 0,
                ("+left" | "+right" | "+jump" | "+hook" | "+fire" | "+showhookcoll", _) => {}
                (_, Some(number)) if down => input.wanted_weapon = number,
                (_, weapon) => return weapon.is_some(),
            }
            return true;
        }
        if instant && down && ["+fire", "+hook"].contains(&command) {
            self.aim_of_action = Some(self.aim[tee]);
        }
        let input = &mut self.input[tee];
        let count = |counter: &mut u8| {
            if (*counter & 1 != 0) != down {
                *counter = (*counter + 1) & MASK;
            }
        };
        match command {
            "+left" => self.left[tee] = down,
            "+right" => self.right[tee] = down,
            "+jump" => input.jump = down,
            "+hook" => input.hook = down,
            "+fire" => count(&mut input.fire),
            "+showhookcoll" => self.shows_hook_line[tee] = down,
            "+nextweapon" => {
                count(&mut input.next_weapon);
                input.wanted_weapon = 0;
            }
            "+prevweapon" => {
                count(&mut input.previous_weapon);
                input.wanted_weapon = 0;
            }
            _ => {
                let number = command.strip_prefix("+weapon").and_then(|n| n.parse().ok());
                match number {
                    Some(number) if down => input.wanted_weapon = number,
                    Some(_) => {}
                    None => return false,
                }
            }
        }
        true
    }

    pub fn buttons(&self, tee: usize) -> impl PartialEq + use<> {
        // The mouse alone does not count, as DDNet also only looks at it when it is sent.
        let mut input = self.input[tee];
        input.target = [0; 2];
        (tee, input, self.left[tee], self.right[tee])
    }

    pub fn reset(&mut self, tee: usize) {
        let last = &mut self.last[tee];
        last.direction = 0;
        last.jump = false;
        release(&mut last.fire);
        self.input[tee] = *last;
        self.left[tee] = false;
        self.right[tee] = false;
    }

    /// Lets go of everything, while the weapons and where the tees look stay as they are.
    pub(crate) fn pause(&mut self) {
        let (active, other) = (self.active, 1 - self.active);
        if std::mem::take(&mut self.hammer_ticks) != 0 {
            // The game knows the shots of the hammer.
            self.dummy.fire = self.hammer.fire;
        }
        release(&mut self.dummy.fire);
        self.dummy.direction = 0;
        self.dummy.jump = false;
        self.dummy.hook = false;
        self.sent = self.dummy;
        self.reset(active);
        self.input[active].hook = false;
        self.input[active].target = target(self.aim[active]);
        self.last[active] = self.input[active];
        self.input[other] = self.dummy;
        self.last[other] = self.dummy;
        (self.left, self.right) = Default::default();
        self.shows_hook_line = Default::default();
        self.aim_of_action = None;
        // Nobody looks around any more, so the keys have to count again.
        self.held = Default::default();
    }

    /// Nothing is pressed, and the tees look there.
    pub fn looking(aim: [[f32; 2]; TEES]) -> Self {
        let mut new = Self {
            aim,
            ..Self::default()
        };
        new.pause();
        new
    }

    /// The input while nobody presses anything
    pub fn still(&self) -> [Input; TEES] {
        let mut inputs = [self.sent; TEES];
        inputs[self.active] = self.input[self.active];
        inputs
    }

    pub fn reset_dummy(&mut self, active: usize) {
        let other = 1 - active;
        release(&mut self.dummy.fire);
        self.reset(other);
        self.input[other].hook = false;
        self.input[other].fire = self.dummy.fire;
        self.dummy = self.input[other];
    }

    pub fn new_dummy(&mut self) {
        let old = std::mem::take(self);
        self.active = old.active;
        self.input[0] = old.input[0];
        self.last[0] = old.last[0];
        (self.left[0], self.right[0]) = (old.left[0], old.right[0]);
        self.shows_hook_line[0] = old.shows_hook_line[0];
        self.aim[0] = old.aim[0];
        self.held[0] = old.held[0];
    }

    fn swap(&mut self, active: usize, reset: i64) {
        let other = 1 - active;
        if reset != 0 {
            let tee = if reset == 2 { active } else { other };
            self.reset(tee);
            self.input[tee].hook = false;
        }
        let fire = self.dummy.fire;
        self.dummy = self.input[other];
        self.input[active].fire = fire;
        self.active = active;
    }

    pub fn tick(
        &mut self,
        variables: &Variables,
        positions: [Option<Vec2>; TEES],
        has_dummy: bool,
    ) -> [Input; TEES] {
        let active = (has_dummy && variables.is_on("cl_dummy")) as usize;
        let other = 1 - active;
        if active != self.active {
            self.swap(active, variables.number("cl_dummy_resetonswitch"));
        }
        let input = &mut self.input[active];
        let aim = self.aim_of_action.take();
        if !self.held[active] {
            input.target = target(aim.unwrap_or(self.aim[active]));
            input.direction = self.right[active] as i32 - self.left[active] as i32;
        }
        if has_dummy {
            let (new, last) = (*input, self.last[active]);
            let controls = variables.is_on("cl_dummy_control");
            if variables.is_on("cl_dummy_copy_moves") {
                let dummy = self.dummy;
                let fire = match controls {
                    true => dummy.fire,
                    false => add(dummy.fire, new.fire, last.fire),
                };
                let (next, previous) = (new.next_weapon, new.previous_weapon);
                self.dummy = Input {
                    fire,
                    next_weapon: add(dummy.next_weapon, next, last.next_weapon),
                    previous_weapon: add(dummy.previous_weapon, previous, last.previous_weapon),
                    ..new
                };
                self.input[other] = self.dummy;
            }
            if controls {
                self.dummy.jump = variables.is_on("cl_dummy_jump");
                self.dummy.hook = variables.is_on("cl_dummy_hook");
                match variables.is_on("cl_dummy_fire") {
                    true => self.dummy.fire = 1,
                    false => release(&mut self.dummy.fire),
                }
                self.input[other] = self.dummy;
            }
            self.tick_other(variables, positions[active], positions[other]);
        }
        if !self.held[active] {
            self.last[active] = self.input[active];
        }
        let mut inputs = [self.sent; TEES];
        inputs[active] = self.last[active];
        inputs
    }

    /// Hammers towards the active tee, or goes on with what the tee did before.
    fn tick_other(&mut self, variables: &Variables, active: Option<Vec2>, other: Option<Vec2>) {
        if !variables.is_on("cl_dummy_hammer") {
            if self.hammer_ticks != 0 {
                self.dummy.fire = (self.hammer.fire + 1) & !1 & MASK;
                self.hammer_ticks = 0;
            }
            self.sent = self.dummy;
            return;
        }
        if self.hammer_ticks % HAMMER_TICKS == 0 {
            self.hammer.fire = ((self.hammer.fire + 1) | 1) & MASK;
            self.hammer.wanted_weapon = Weapon::Hammer as u8 + 1;
            if !variables.is_on("cl_dummy_restore_weapon") {
                self.dummy.wanted_weapon = Weapon::Hammer as u8 + 1;
            }
            if let (Some(active), Some(other)) = (active, other) {
                self.hammer.target = [active.x - other.x, active.y - other.y].map(|v| v as i32);
            }
            self.sent = self.hammer;
        }
        self.hammer_ticks += 1;
    }
}

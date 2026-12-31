//! The commands that DDNet's server has for practice mode, and emotes. Here they are always allowed.

use crate::game::Race;
use crate::{
    Core, Game, HookState, Pause, PickupKind, SIZE, TICKS_PER_SECOND, Tee, Vec2, Weapon, tile, vec2,
};
use serde::{Deserialize, Serialize};

/// How long the eyes and the picture above a tee stay
const EMOTE_TICKS: i32 = 2 * TICKS_PER_SECOND;
/// How far a tee can be from the map, in tiles
const MARGIN: i32 = 200;
/// The fastest that a tee can be thrown, in units per tick
const MAX_THROW: f32 = 100.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Eyes {
    Normal,
    Pain,
    Happy,
    Surprise,
    Angry,
    Blink,
}

impl Eyes {
    pub const ALL: [Self; 6] = [
        Self::Normal,
        Self::Pain,
        Self::Happy,
        Self::Surprise,
        Self::Angry,
        Self::Blink,
    ];
    const NAMES: [&str; 6] = ["normal", "pain", "happy", "surprise", "angry", "blink"];

    pub fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }
}

/// What a player shows to the others
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct Emotes {
    /// The number of the picture above the tee, and the tick in which it appeared
    pub picture: Option<(u8, i32)>,
    /// The eyes, and until when they stay
    pub eyes: Option<(Eyes, i32)>,
}

/// The eyes that a server gives to somebody with one of the pictures
const PICTURE_EYES: [Eyes; 16] = [
    Eyes::Pain,
    Eyes::Surprise,
    Eyes::Happy,
    Eyes::Blink,
    Eyes::Blink,
    Eyes::Happy,
    Eyes::Pain,
    Eyes::Surprise,
    Eyes::Pain,
    Eyes::Angry,
    Eyes::Angry,
    Eyes::Angry,
    Eyes::Blink,
    Eyes::Surprise,
    Eyes::Happy,
    Eyes::Surprise,
];

/// A tee at an earlier time
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Saved {
    core: Core,
    tee: Tee,
    tick: i32,
}

/// Where a player can go back to
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct Rescue {
    /// The last safe place
    safe: Option<Box<Saved>>,
    /// The place that the player chose
    chosen: Option<Box<Saved>>,
    /// Whether the player chooses the place
    is_manual: bool,
    /// The last safe place before dying
    before_death: Option<Box<Saved>>,
    teleported: Option<Box<Saved>>,
}

impl Rescue {
    pub(crate) fn die(&mut self) {
        self.before_death = self.safe.take();
        self.chosen = None;
    }
}

impl Tee {
    fn set_position(&mut self, core: &mut Core, at: Vec2) {
        core.position = at;
        core.teleports = core.teleports.wrapping_add(1);
        self.position = at;
        self.previous = at;
        // There is no time for who cheats.
        self.race = Race::Waiting;
    }
}

impl Game {
    pub fn emotes(&self, id: usize) -> Emotes {
        let player = self.players.get(id).and_then(Option::as_ref);
        player.map_or(Emotes::default(), |p| p.emotes)
    }

    fn save_tee(&self, id: usize) -> Option<Box<Saved>> {
        Some(Box::new(Saved {
            core: self.core(id)?.clone(),
            tee: self.tee(id)?.clone(),
            tick: self.tick,
        }))
    }

    fn restore(&mut self, id: usize, saved: &Saved) {
        let now = self.tick;
        let Some((tee, core)) = self.both(id) else {
            return;
        };
        let (old, input, race) = (tee.weapons.clone(), core.input, tee.race);
        let invincible = tee.invincible;
        *tee = saved.tee.clone();
        *core = saved.core.clone();
        tee.race = race;
        // This is not saved, unlike the endless jumps that come with it.
        tee.invincible = invincible;
        tee.weapons.continue_from(&old, now - saved.tick);
        core.input = input;
        core.velocity = Vec2::ZERO;
        core.hook_state = HookState::Idle;
        core.hooked_player = None;
        core.hook_position = core.position;
        tee.unfreeze();
    }

    /// Whether a tee stands somewhere without any kind of freeze
    fn is_safe(&self, id: usize) -> bool {
        let Some(tee) = self.tee(id) else {
            return false;
        };
        let at = tee.position;
        if tee.deep_frozen || !self.collision.is_on_tiles(at, SIZE) || self.is_deadly(at) {
            return false;
        }
        let i = self.collision.tile_at(at);
        let here = [
            self.collision.game_tile(i).index,
            self.collision.front_tile(i).index,
            self.collision.switch_tile(i).kind,
        ];
        let freezes = [tile::FREEZE, tile::DEEP_FREEZE, tile::LIVE_FREEZE];
        if tee.quads.in_freeze {
            return false;
        }
        let is_close = |p: Vec2| p.distance(at) < SIZE + 6.0;
        let mut pickups = self.entities.pickups.iter();
        !here.iter().any(|t| freezes.contains(t))
            && !pickups.any(|p| p.kind == PickupKind::Freeze && is_close(p.position))
    }

    /// Remembers the last safe place of a tee. Belongs to every tick.
    pub(crate) fn save_safe_place(&mut self, id: usize) {
        if self.is_safe(id) {
            let saved = self.save_tee(id);
            if let Some(player) = &mut self.players[id] {
                player.rescue.safe = saved;
            }
        }
    }

    fn rescue(&mut self, id: usize) -> Option<&'static str> {
        let is_safe = self.is_safe(id);
        let saved = self.save_tee(id);
        let rescue = &mut self.players[id].as_mut()?.rescue;
        if rescue.is_manual && is_safe {
            rescue.chosen = saved;
            return Some("Rescue position set.");
        }
        let place = match rescue.is_manual {
            true => rescue.chosen.clone(),
            false => rescue.safe.clone(),
        };
        self.go_back(id, &*place?);
        None
    }

    /// Invincible tees stay where they are.
    fn go_back(&mut self, id: usize, saved: &Saved) {
        if self.tee(id).is_some_and(|t| !t.invincible) {
            self.restore(id, saved);
        }
    }

    /// Somebody carries a tee with the mouse, or lets go of it with this speed.
    pub fn carry_tee(&mut self, id: usize, at: Vec2, velocity: Vec2) {
        let Some(count) = self.core(id).map(|c| c.teleports) else {
            return;
        };
        self.teleport_tee(id, at);
        if let Some(core) = self.world.cores[id].as_mut() {
            let speed = velocity.length();
            let fast = speed > MAX_THROW;
            let factor = if fast { MAX_THROW / speed } else { 1.0 };
            core.velocity = velocity * factor;
            // It moves there.
            core.teleports = count;
        }
    }

    /// Takes a tee to another place, where it is not frozen.
    pub fn teleport_tee(&mut self, id: usize, at: Vec2) {
        let limit = |v: f32, size: i32| {
            v.clamp(-MARGIN as f32 * 32.0, (size + MARGIN) as f32 * 32.0)
                .round()
        };
        let at = vec2(
            limit(at.x, self.collision.width()),
            limit(at.y, self.collision.height()),
        );
        let Some((tee, core)) = self.both(id) else {
            return;
        };
        tee.set_position(core, at);
        tee.unfreeze();
        core.velocity = Vec2::ZERO;
        (core.jumped, core.jumped_total) = (0, 0);
        let saved = self.save_tee(id);
        if let Some(player) = &mut self.players[id] {
            player.rescue.teleported = saved;
        }
    }

    /// Runs what a player writes after the slash in the chat. Some commands have an answer. Those of
    /// the free camera come with a number: 0 to play again, 1 to sit down and 2 to leave the game.
    pub fn command(&mut self, id: usize, text: &str) -> Option<String> {
        let mut words = text.split_whitespace();
        let name = words.next()?.to_ascii_lowercase();
        if name == "pause" {
            let pause = match words.next() {
                Some("1") => Pause::Sits,
                Some("2") => Pause::Leaves,
                _ => Pause::Plays,
            };
            self.set_pause(id, pause);
            return None;
        }
        if name == "kill" && self.pause(id) != Pause::Plays {
            return None;
        }
        // Who spectates can still be moved.
        let left = self.bring_back(id);
        let answer = self.run_command(id, text);
        if let Some(tick) = left {
            self.send_away(id, tick);
        }
        answer
    }

    fn run_command(&mut self, id: usize, text: &str) -> Option<String> {
        let mut words = text.split_whitespace();
        let name = words.next()?.to_ascii_lowercase();
        let words: Vec<_> = words.collect();
        let first = words.first().copied();
        let number = |i: usize| words.get(i).and_then(|w: &&str| w.parse::<i32>().ok());
        let answer = |text: &str| Some(text.to_owned());
        if !self.has_player(id) {
            return None;
        }
        match name.as_str() {
            "practice" => return answer("Practice mode is always on here."),
            "emote" => {
                let index = Eyes::NAMES.iter().position(|n| Some(*n) == first);
                let Some(index) = index else {
                    return Some(format!("Emotes: {}", Eyes::NAMES.join(", ")));
                };
                let seconds = number(1).unwrap_or(1).clamp(0, 1_000_000);
                let until = self.tick.saturating_add(seconds * TICKS_PER_SECOND);
                let player = self.players[id].as_mut()?;
                player.emotes.eyes = Some((Eyes::ALL[index], until));
                return None;
            }
            "emoticon" => {
                let picture = number(0).filter(|n| (0..16).contains(n))? as u8;
                let now = self.tick;
                let player = self.players[id].as_mut()?;
                player.tee.as_ref()?;
                player.emotes.picture = Some((picture, now));
                let kept = player
                    .emotes
                    .eyes
                    .filter(|(_, until)| *until > now + EMOTE_TICKS);
                let eyes = (PICTURE_EYES[picture as usize], now + EMOTE_TICKS);
                player.emotes.eyes = kept.or(Some(eyes));
                return None;
            }
            _ => {}
        }
        if self.tee(id).is_none() {
            return answer("You are not alive.");
        }
        let gives = |name: &str| !name.starts_with("un");
        let all_guns = [Weapon::Shotgun, Weapon::Grenade, Weapon::Laser];
        let gun = |name: &str| match name {
            "shotgun" => Some(Weapon::Shotgun),
            "grenade" => Some(Weapon::Grenade),
            "laser" | "rifle" => Some(Weapon::Laser),
            "ninja" => Some(Weapon::Ninja),
            _ => None,
        };
        let tick = self.tick;
        match name.as_str() {
            "kill" => self.kill(id),
            "r" | "rescue" => return self.rescue(id).map(str::to_owned),
            "rescuemode" => {
                let rescue = &mut self.players[id].as_mut()?.rescue;
                match first {
                    Some("auto") => rescue.is_manual = false,
                    Some("manual") => rescue.is_manual = true,
                    _ => {}
                }
                return Some(format!(
                    "Rescue mode: {}",
                    if rescue.is_manual { "manual" } else { "auto" }
                ));
            }
            "back" => match self.players[id].as_ref()?.rescue.before_death.clone() {
                Some(saved) => self.go_back(id, &saved),
                None => return answer("There is nowhere to go back to."),
            },
            // The position is in pixels, as only the client knows its camera.
            "tc" | "telecursor" | "tp" | "teleport" => {
                let number = |i: usize| words.get(i)?.parse::<f32>().ok();
                let to = match first.and_then(|f| f.strip_prefix('#')) {
                    Some(other) => self.tee(other.parse().ok()?).map(|t| t.position),
                    None => number(0).zip(number(1)).map(|(x, y)| vec2(x, y)),
                };
                match to.filter(|t| t.x.is_finite() && t.y.is_finite()) {
                    Some(to) => self.teleport_tee(id, to),
                    None => return answer("No player with this name found."),
                }
            }
            "tpxy" => {
                let here = self.tee(id)?.position;
                let read = |i: usize, here: f32| {
                    let word = words.get(i)?;
                    let tiles = |word: &str| word.parse::<f32>().ok().filter(|t| t.is_finite());
                    match word.strip_prefix('~') {
                        Some("") => Some(here),
                        Some(rest) => Some(here + tiles(rest)? * 32.0),
                        None => Some(tiles(word)? * 32.0 + 16.0),
                    }
                };
                let (Some(x), Some(y)) = (read(0, here.x), read(1, here.y)) else {
                    return answer("Usage: /tpxy x y");
                };
                self.teleport_tee(id, vec2(x, y));
            }
            "lasttp" => match self.players[id].as_ref()?.rescue.teleported.clone() {
                Some(saved) => self.teleport_tee(id, saved.tee.position),
                None => return answer("You haven't previously teleported."),
            },
            "totele" | "tele" | "totelecp" | "telecp" => {
                let wanted = number(0).and_then(|n| u8::try_from(n).ok()).unwrap_or(0);
                let outs = match name.ends_with("cp") {
                    true => self.collision.tele_check_outs(wanted),
                    false => self.collision.tele_outs(wanted),
                };
                let Some(to) = outs.first().copied() else {
                    return answer("There is no teleporter with that index on the map.");
                };
                self.teleport_tee(id, to);
                if name.ends_with("cp") {
                    self.tee_mut(id)?.tele_checkpoint = wanted;
                }
            }
            "left" | "right" | "up" | "down" => {
                let tiles = number(0).unwrap_or(1).clamp(-10_000, 10_000) as f32 * 32.0;
                let way = match name.as_str() {
                    "left" => vec2(-tiles, 0.0),
                    "right" => vec2(tiles, 0.0),
                    "up" => vec2(0.0, -tiles),
                    _ => vec2(0.0, tiles),
                };
                let to = self.tee(id)?.position + way;
                let (tee, core) = self.both(id)?;
                tee.set_position(core, to);
                core.velocity = Vec2::ZERO;
            }
            "setswitch" => {
                let team = self.team(id);
                let count = self.world.switchers.len() as i32;
                let Some(switch) = number(0).filter(|n| (1..count).contains(n)) else {
                    return answer("Invalid switch ID");
                };
                let is_active = self.is_switch_active(switch as u8, team);
                let active = number(1).map_or(!is_active, |n| n != 0);
                let seconds = number(2).filter(|s| *s > 0);
                self.set_switch(switch as u8, team, active, seconds);
            }
            "weapons" | "unweapons" => {
                let weapons = &mut self.tee_mut(id)?.weapons;
                for gun in all_guns {
                    match gives(&name) {
                        true => weapons.give(gun, tick),
                        false => weapons.take(gun),
                    }
                }
                weapons.jetpack = gives(&name);
            }
            "addweapon" | "removeweapon" => {
                let weapons = &mut self.tee_mut(id)?.weapons;
                let wanted = number(0).unwrap_or(-2);
                for weapon in Weapon::ALL {
                    if wanted != weapon as i32 && !(wanted == -1 && weapon != Weapon::Ninja) {
                        continue;
                    }
                    match name == "addweapon" {
                        true => weapons.give(weapon, tick),
                        false => weapons.take(weapon),
                    }
                }
            }
            "unfreeze" => self.tee_mut(id)?.unfreeze(),
            "invincible" => {
                let (tee, _) = self.both(id)?;
                tee.invincible = number(0).map_or(!tee.invincible, |n| n != 0);
                tee.endless_jump = tee.invincible;
                if tee.invincible {
                    tee.unfreeze();
                }
            }
            _ => {
                let (tee, core) = self.both(id)?;
                let gives = gives(&name);
                let weapons = &mut tee.weapons;
                match name.strip_prefix("un").unwrap_or(&name) {
                    "solo" => core.solo = gives,
                    "deep" => {
                        tee.deep_frozen = gives;
                        tee.unfreeze();
                    }
                    "livefreeze" => tee.live_frozen = gives,
                    "jetpack" => weapons.jetpack = gives,
                    "infjump" | "endlessjump" => tee.endless_jump = gives,
                    "endless" | "endlesshook" => tee.endless_hook = gives,
                    "setjumps" => core.jumps = number(0).unwrap_or(2).clamp(-1, 255),
                    "collision" => core.collision_disabled ^= true,
                    "hookcollision" => core.hook_hit_disabled ^= true,
                    "telegun" => weapons.tele_guns[Weapon::Gun as usize] ^= true,
                    "telegrenade" => weapons.tele_guns[Weapon::Grenade as usize] ^= true,
                    "telelaser" => weapons.tele_guns[Weapon::Laser as usize] ^= true,
                    "hitothers" => {
                        let all = weapons.harmless.iter().all(|h| *h);
                        for weapon in Weapon::ALL {
                            let named = format!("{weapon:?}").to_ascii_lowercase();
                            let harmless = &mut weapons.harmless[weapon as usize];
                            match first {
                                None | Some("all") => *harmless = !all,
                                Some(name) if name == named => *harmless ^= true,
                                _ => {}
                            }
                        }
                    }
                    other => match gun(other) {
                        Some(weapon) if gives => weapons.give(weapon, tick),
                        Some(weapon) => weapons.take(weapon),
                        None => return Some(format!("No such command: {name}.")),
                    },
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Event;
    use crate::Input;

    /// A long floor with a spawn above it
    fn game() -> Game {
        let floor = (0..50).map(|x| (x, 9, tile::SOLID));
        let map = crate::test_map::map(floor.chain([(10, 8, tile::ENTITY_OFFSET + 1)]));
        let mut game = Game::new(&map, [1, 2]).expect("a game layer");
        game.join(0);
        (0..5).for_each(|_| game.tick());
        game
    }

    /// The events of the next ticks that are not sounds
    fn events(game: &mut Game, ticks: i32) -> Vec<Event> {
        let next = |_| {
            game.tick();
            game.events.clone()
        };
        let events = (0..ticks).flat_map(next);
        events.filter(|e| !matches!(e, Event::Sound(..))).collect()
    }

    #[test]
    fn being_invincible_gives_endless_jumps() {
        let mut game = game();
        for on in [true, false] {
            game.command(0, "invincible");
            let tee = game.tee(0).unwrap();
            assert_eq!((tee.invincible, tee.endless_jump), (on, on));
        }
    }

    /// Like `CCharacter::SetInvincible` and everything that asks for `m_Invincible`
    #[test]
    fn freeze_and_teleporters_do_nothing_to_the_invincible() {
        let run = |tile: u8, invincible: bool, before: &str| {
            let floor = (0..50).map(|x| (x, 9, tile::SOLID));
            let spawn = (10, 8, tile::ENTITY_OFFSET + 1);
            let map = crate::test_map::map(floor.chain([spawn, (20, 8, tile)]));
            let mut game = Game::new(&map, [1, 2]).unwrap();
            game.join(0);
            (0..5).for_each(|_| game.tick());
            game.command(0, before);
            if invincible {
                game.command(0, "invincible");
            }
            game.command(0, "tpxy 20 8");
            (0..3).for_each(|_| game.tick());
            game
        };
        let state = |game: &Game| {
            let tee = game.tee(0).unwrap();
            (tee.freeze_ticks > 0, tee.deep_frozen, tee.live_frozen)
        };
        let nothing = (false, false, false);
        for (tile, frozen) in [
            (tile::FREEZE, (true, false, false)),
            (tile::DEEP_FREEZE, (true, true, false)),
            (tile::LIVE_FREEZE, (false, false, true)),
        ] {
            assert_eq!(state(&run(tile, false, "")), frozen);
            assert_eq!(state(&run(tile, true, "")), nothing);
        }
        // What was there before only pauses, and the tiles that end it do nothing.
        let mut game = run(tile::DEEP_UNFREEZE, true, "deep");
        assert_eq!(state(&game), (false, true, false));
        game.command(0, "invincible");
        assert!(!state(&run(tile::DEEP_UNFREEZE, false, "deep")).1);
        game.command(0, "tpxy 30 8");
        game.tick();
        assert_eq!(state(&game), (true, true, false));

        let mut game = run(tile::LIVE_UNFREEZE, true, "livefreeze");
        assert_eq!(state(&game), (false, false, true));
        let right = Input {
            direction: 1,
            ..Input::default()
        };
        game.set_input(0, right);
        (0..10).for_each(|_| game.tick());
        assert!(game.core(0).unwrap().velocity.x > 0.0);
    }

    #[test]
    fn the_invincible_go_through_teleporters() {
        use ddmap::{Cell, Id, Layer, LayerContent, Tiles, TilesKind};
        let floor = (0..50).map(|x| (x, 9, tile::SOLID));
        let spawn = (10, 8, tile::ENTITY_OFFSET + 1);
        let map = crate::test_map::map(floor.chain([spawn]));
        // Where the tee is after touching one of them
        let run = |index: u8, invincible: bool| {
            let mut map = map.clone();
            let layers = map.groups.iter_mut().flat_map(|g| &mut g.layers);
            let is_game = |l: &&mut Layer| l.tiles().is_some_and(|t| t.kind == TilesKind::Game);
            let game = layers.into_iter().find(is_game).unwrap().clone();
            let mut tele = Tiles::new(TilesKind::Tele, 50, 50);
            for (x, index) in [(20, index), (40, tile::TELE_OUT)] {
                let cell = Cell {
                    index,
                    number: 1,
                    ..Cell::default()
                };
                tele.set(x, 8, cell);
            }
            let layer = Layer {
                id: Id(9999),
                content: LayerContent::Tiles(tele),
                ..game
            };
            let group = map
                .groups
                .iter_mut()
                .find(|g| g.layers.iter().any(|l| l.id == game.id));
            group.unwrap().layers.push(layer);
            let mut game = Game::new(&map, [1, 2]).unwrap();
            game.join(0);
            (0..5).for_each(|_| game.tick());
            if invincible {
                game.command(0, "invincible");
            }
            game.command(0, "tpxy 20 8");
            (0..3).for_each(|_| game.tick());
            game.core(0).unwrap().position.x as i32 / 32
        };
        for (index, to) in [
            (tile::TELE_IN, 40),
            (tile::TELE_IN_EVIL, 40),
            // Without a checkpoint, they lead to the start.
            (tile::TELE_CHECK_IN, 10),
            (tile::TELE_CHECK_IN_EVIL, 10),
        ] {
            assert_eq!((run(index, false), run(index, true)), (to, 20));
        }
    }

    #[test]
    fn the_invincible_cannot_be_rescued() {
        let mut game = game();
        (0..5).for_each(|_| game.tick());
        let safe = game.tee(0).unwrap().position;
        game.command(0, "up 5");
        game.command(0, "invincible");
        let up = game.tee(0).unwrap().position;
        game.command(0, "r");
        assert_eq!(game.tee(0).unwrap().position, up);
        game.command(0, "invincible");
        game.command(0, "r");
        assert_eq!(game.tee(0).unwrap().position, safe);
    }

    #[test]
    fn a_carried_tee_is_thrown_and_not_teleported() {
        let mut game = game();
        let count = game.core(0).unwrap().teleports;
        let at = game.core(0).unwrap().position + vec2(0.0, -20.0);
        game.carry_tee(0, at, vec2(6.0, -8.0));
        assert_eq!(game.core(0).unwrap().velocity, vec2(6.0, -8.0));
        game.tick();
        assert!(game.core(0).unwrap().position.x > at.x + 4.0);
        assert_eq!(game.core(0).unwrap().teleports, count);
        game.carry_tee(0, at, vec2(3000.0, 4000.0));
        assert_eq!(game.core(0).unwrap().velocity.length(), MAX_THROW);
        game.command(0, "tc 100 100");
        assert_ne!(game.core(0).unwrap().teleports, count);
    }

    #[test]
    fn it_can_be_seen_what_a_bullet_hits() {
        let mut game = game();
        let down = Input {
            target: [0, 100],
            fire: 1,
            ..Input::default()
        };
        game.set_input(0, down);
        let at = match events(&mut game, 20)[..] {
            [Event::BulletHit(at, way)] if way.y > 0.99 => at,
            ref events => panic!("{events:?}"),
        };
        // It is where the tick ends, which can be behind the surface of the floor.
        assert!((288.0..288.0 + 60.0).contains(&at.y), "{at:?}");
    }

    #[test]
    fn the_seconds_in_freeze_are_counted() {
        let mut game = game();
        game.freeze(0);
        let events = events(&mut game, 200).into_iter();
        let seconds = events.map(|e| match e {
            Event::Freezing(_, seconds) => seconds,
            _ => 0,
        });
        assert_eq!(seconds.collect::<Vec<_>>(), [3, 2, 1]);
    }

    #[test]
    fn it_is_known_how_long_a_tee_stays_frozen() {
        let mut game = game();
        assert_eq!(game.frozen_for(0), None);
        let right = Input {
            direction: 1,
            ..Input::default()
        };
        game.set_input(0, right);
        game.freeze(0);
        let all = game.tee(0).unwrap().freeze_ticks;
        let left = |game: &Game| game.frozen_for(0).map(|f| (f.left, f.is_inside));
        assert_eq!(left(&game), Some((255, false)));
        (0..all / 2).for_each(|_| game.tick());
        assert!((120..135).contains(&left(&game).unwrap().0));
        // It stands still, but the keys are still known.
        assert_eq!(game.core(0).unwrap().direction, 0);
        assert_eq!(game.keys(0), (1, false));
        (0..all / 2).for_each(|_| game.tick());
        assert_eq!(left(&game), None);
        // Deep freeze does not end.
        game.command(0, "deep");
        game.tick();
        assert!(game.tee(0).unwrap().deep_frozen);
        assert_eq!(left(&game), None);
    }

    #[test]
    fn a_rescue_goes_to_the_last_safe_place() {
        let mut game = game();
        let start = game.tee(0).unwrap().position;
        assert_eq!(game.command(0, "r"), None);
        let jump = Input {
            jump: true,
            direction: 1,
            ..Input::default()
        };
        game.set_input(0, jump);
        game.tick();
        game.tick();
        game.freeze(0);
        (0..5).for_each(|_| game.tick());
        assert!(game.tee(0).unwrap().position.y < start.y);
        game.command(0, "rescue");
        let tee = game.tee(0).unwrap();
        assert_eq!((tee.freeze_ticks, tee.position.y), (0, start.y));
        assert_eq!(game.core(0).unwrap().velocity, Vec2::ZERO);

        game.set_input(0, Input::default());
        game.kill(0);
        (0..5).for_each(|_| game.tick());
        game.command(0, "left 3");
        assert_eq!(game.tee(0).unwrap().position.x, start.x - 96.0);
        game.command(0, "rescuemode manual");
        assert!(game.command(0, "r").is_some());
        game.command(0, "tc 100 -100000");
        assert_eq!(game.tee(0).unwrap().position, vec2(100.0, -6400.0));
        assert_eq!(game.command(0, "r"), None);
        assert_eq!(game.tee(0).unwrap().position.x, start.x - 96.0);
    }

    #[test]
    fn commands_give_and_take() {
        let mut game = game();
        game.command(0, "weapons");
        let weapons = |game: &Game| Weapon::ALL.map(|w| game.tee(0).unwrap().weapons.has(w));
        assert_eq!(weapons(&game), [true, true, true, true, true, false]);
        game.command(0, "unshotgun");
        game.command(0, "ninja");
        assert_eq!(weapons(&game), [true, true, false, true, true, true]);
        game.command(0, "unweapons");
        assert_eq!(weapons(&game)[2..5], [false; 3]);
        for (on, off) in [
            ("solo", "unsolo"),
            ("deep", "undeep"),
            ("infjump", "uninfjump"),
        ] {
            let state = |game: &Game| {
                let tee = game.tee(0).unwrap();
                [
                    game.core(0).unwrap().solo,
                    tee.deep_frozen,
                    tee.endless_jump,
                ]
            };
            let before = state(&game);
            game.command(0, on);
            assert_ne!(state(&game), before, "{on}");
            game.command(0, off);
            assert_eq!(state(&game), before, "{off}");
        }
        assert!(game.command(0, "nonsense").is_some());
        assert_eq!(game.command(0, ""), None);
        game.tee_mut(0).unwrap().freeze_ticks = 100;
        game.command(0, "unfreeze");
        assert_eq!(game.tee(0).unwrap().freeze_ticks, 0);
        assert_eq!(game.command(7, "weapons"), None);
    }

    #[test]
    fn emotes_end() {
        let mut game = game();
        game.command(0, "emoticon 2");
        let now = game.tick;
        assert_eq!(game.emotes(0).picture, Some((2, now)));
        assert_eq!(game.emotes(0).eyes, Some((Eyes::Happy, now + 100)));
        game.command(0, "emote angry 10");
        assert_eq!(game.emotes(0).eyes, Some((Eyes::Angry, now + 500)));
        // The chosen eyes stay longer.
        game.command(0, "emoticon 2");
        assert_eq!(game.emotes(0).eyes, Some((Eyes::Angry, now + 500)));
        game.command(0, "emoticon 16");
        assert_eq!(game.emotes(0).picture, Some((2, now)));
    }
}

//! Players who only look around, as `CPlayer::Pause` in DDNet. Their tee sits down, or it leaves the
//! game and something else shows where it was.

use crate::{Core, Event, Game, HookState, SIZE, Sound, Tee, Vec2};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pause {
    #[default]
    Plays,
    /// The tee stays in the game and does what it did last.
    Sits,
    /// The tee leaves the game as soon as it stands still.
    Leaves,
}

/// A tee that has left the game for now
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Away {
    tee: Tee,
    core: Core,
    /// When it left
    tick: i32,
}

impl Game {
    pub fn pause(&self, id: usize) -> Pause {
        let player = self.players.get(id).and_then(Option::as_ref);
        player.map_or(Pause::Plays, |p| p.pause)
    }

    /// Where a tee was when it left the game to spectate
    pub fn spectator(&self, id: usize) -> Option<Vec2> {
        let player = self.players.get(id)?.as_ref()?;
        Some(player.away.as_ref()?.core.position)
    }

    pub(crate) fn set_pause(&mut self, id: usize, pause: Pause) {
        let Some(Some(player)) = self.players.get_mut(id) else {
            return;
        };
        player.pause = pause;
        if pause != Pause::Leaves {
            if let Some(tick) = self.bring_back(id) {
                let now = self.tick;
                if let Some((tee, core)) = self.both(id) {
                    core.velocity = Vec2::ZERO;
                    if tee.freeze_start > 0 {
                        tee.freeze_start += now - tick;
                    }
                    let at = core.position;
                    self.events.push(Event::Spawn(at));
                }
            }
        }
    }

    /// Returns when it left.
    pub(crate) fn bring_back(&mut self, id: usize) -> Option<i32> {
        let player = self.players.get_mut(id)?.as_mut()?;
        let away = *player.away.take()?;
        player.tee = Some(away.tee);
        self.world.cores[id] = Some(away.core);
        self.order.insert(0, id);
        Some(away.tick)
    }

    pub(crate) fn send_away(&mut self, id: usize, tick: i32) {
        let core = self.world.cores.get_mut(id).and_then(Option::take);
        let Some(player) = self.players.get_mut(id).and_then(Option::as_mut) else {
            return;
        };
        if let Some((tee, mut core)) = player.tee.take().zip(core) {
            if core.hooked_player.take().is_some() {
                core.hook_state = HookState::Retracted;
                core.hook_position = core.position;
            }
            player.away = Some(Box::new(Away { tee, core, tick }));
        }
        self.order.retain(|i| *i != id);
    }

    /// Lets those leave who want to. Belongs to every tick.
    pub(crate) fn send_spectators_away(&mut self) {
        for id in 0..self.players.len() {
            let Some(tee) = self.tee(id) else { continue };
            let at = tee.position;
            let stands = at == tee.previous && self.collision.is_on_ground(at, SIZE);
            if stands && self.pause(id) == Pause::Leaves {
                self.send_away(id, self.tick);
                self.events.push(Event::Gone(id, at));
                self.events.push(Event::Sound(Sound::Die, at));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Eyes, Input, tile};

    fn game() -> Game {
        let floor = (0..50).map(|x| (x, 9, tile::SOLID));
        let map = crate::test_map::map(floor.chain([(10, 8, tile::ENTITY_OFFSET + 1)]));
        let mut game = Game::new(&map, [1, 2]).unwrap();
        game.join(0);
        (0..20).for_each(|_| game.tick());
        game
    }

    #[test]
    fn a_sitting_tee_goes_on_with_its_keys() {
        let mut game = game();
        let from = game.tee(0).unwrap().position;
        let right = Input {
            direction: 1,
            ..Input::default()
        };
        game.set_input(0, right);
        game.command(0, "pause 1");
        (0..10).for_each(|_| game.tick());
        assert!(game.tee(0).unwrap().position.x > from.x + 16.0);
        assert_eq!((game.spectator(0), game.eyes(0)), (None, Eyes::Blink));
        game.command(0, "kill");
        assert!(game.tee(0).is_some());
        game.command(0, "pause 0");
        assert_eq!(game.pause(0), Pause::Plays);
    }

    #[test]
    fn a_tee_leaves_on_the_ground_and_comes_back() {
        let mut game = game();
        let at = game.tee(0).unwrap().position;
        game.command(0, "up 3");
        game.command(0, "pause 2");
        game.tick();
        assert!(game.tee(0).is_some());
        (0..60).for_each(|_| game.tick());
        assert!(game.tee(0).is_none() && game.core(0).is_none());
        assert_eq!(game.spectator(0), Some(at));
        // It can be moved, and does not spawn again.
        game.command(0, "right 2");
        (0..200).for_each(|_| game.tick());
        let moved = at + crate::vec2(64.0, 0.0);
        assert_eq!(
            (game.spectator(0), game.tee(0).is_none()),
            (Some(moved), true)
        );
        game.command(0, "pause 0");
        game.tick();
        assert_eq!(game.spectator(0), None);
        assert_eq!(game.tee(0).unwrap().position, moved);
        assert_eq!(game.hook_rank(0), Some(0));
    }
}

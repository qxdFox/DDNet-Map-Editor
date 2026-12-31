//! Changing the map of a running game in a certain tick, so that everybody who plays together does it
//! at the same time. Reading a huge map takes a while, which happens in the background before.

use crate::quads::QuadZone;
use crate::{Game, Settings};
use ddmap::{LayerContent, Map, TilesKind};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

const FREED_AFTER: Duration = Duration::from_secs(1);

/// A changed version of the map that is read in the background
#[derive(Debug, Clone)]
pub struct NextMap {
    /// What the map gives without any players, and how long it took to read it. Nothing for a map
    /// that cannot be played.
    game: Arc<OnceLock<(Option<Game>, Duration)>>,
}

impl NextMap {
    pub fn read(map: Map) -> Self {
        let game = Arc::new(OnceLock::new());
        let result = game.clone();
        std::thread::spawn(move || {
            let start = Instant::now();
            // The game waits for this, so it always has to end with a result.
            let new = catch_unwind(AssertUnwindSafe(|| Game::new(&map, [0; 2])));
            let _ = result.set((new.ok().flatten(), start.elapsed()));
        });
        Self { game }
    }

    /// The game without any players, for which this waits. The seeds are for its random numbers.
    pub fn game(&self, seed: [u64; 2]) -> Option<Game> {
        let mut game = self.game.wait().0.clone()?;
        game.world.prng = crate::Prng::new(seed);
        Some(game)
    }

    /// How long it took, once it is done
    pub fn duration(&self) -> Option<Duration> {
        self.game.get().map(|(_, duration)| *duration)
    }
}

/// The part of a map that matters for the game. It is cheap to copy and to compare.
pub fn playable(map: &Map) -> Map {
    let mut groups = map.groups.clone();
    let has_quads = Settings::new(map).has_moving_tiles();
    for (group, old) in groups.iter_mut().zip(&map.groups) {
        group.layers.retain(|l| match &l.content {
            LayerContent::Tiles(t) => t.kind != TilesKind::Tiles,
            LayerContent::Quads(_) => has_quads && QuadZone::of_layer(old, l).is_some(),
            _ => false,
        });
    }
    groups.retain(|g| !g.layers.is_empty());
    let has_quads = crate::quads::layers_exist(&groups);
    Map {
        settings: map.settings.clone(),
        groups,
        envelopes: match has_quads {
            true => map.envelopes.clone(),
            false => vec![],
        },
        ..Map::default()
    }
}

impl Game {
    /// Continues in a changed map from this tick on.
    pub fn change_map_at(&mut self, tick: i32, map: NextMap) {
        self.next_map = Some((tick, map));
    }

    pub(crate) fn change_map_until(&mut self, tick: i32) {
        if self.next_map.as_ref().is_none_or(|(at, _)| *at > tick) {
            return;
        }
        if let Some((_, map)) = self.next_map.take() {
            if let (Some(new), _) = map.game.wait() {
                let old = self.collision.clone();
                self.continue_in(new.clone());
                // Freeing a huge map takes longer than a frame. Copies of the game that were
                // tried out still use it for a moment.
                std::thread::spawn(move || {
                    std::thread::sleep(FREED_AFTER);
                    drop(old);
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Act, Step, test_map, vec2};

    #[test]
    fn everybody_changes_the_map_in_the_same_tick() {
        let map = test_map::map([]);
        let mut changed = map.clone();
        changed.settings.push(ddmap::Setting {
            id: ddmap::Id(1000),
            command: b"tune gravity 0".to_vec(),
        });
        assert!(playable(&map) != playable(&changed));
        assert!(playable(&map) == playable(&playable(&map)));
        let mut a = Game::new(&map, [1, 2]).unwrap();
        a.add_spawn(vec2(200.0, 200.0));
        let step = |tick| Step {
            tick,
            acts: if tick == 1 {
                vec![(0, Act::Join)]
            } else {
                vec![]
            },
            inputs: vec![],
            check: None,
        };
        a.step(&step(1));
        let mut b = a.clone();
        a.change_map_at(10, NextMap::read(playable(&changed)));
        // The other one learns it later, but before the tick.
        for tick in 2..9 {
            a.step(&step(tick));
            b.step(&step(tick));
        }
        // What is tried out in between changes the map as well.
        let mut tried = a.clone();
        b.change_map_at(10, NextMap::read(changed));
        for tick in 9..30 {
            for game in [&mut a, &mut b, &mut tried] {
                game.step(&step(tick));
                let gravity = game.settings.tunings[0].gravity;
                assert_eq!(gravity == 0.0, tick >= 10);
            }
            assert_eq!(a.check(), b.check());
            assert_eq!(a.check(), tried.check());
        }
        // A game from after the change is only right in the new map.
        let mut late = Game::new(&map, [1, 2]).unwrap();
        late.change_map_at(10, NextMap::read(playable(&a_map())));
        assert!(late.load(&a.save()));
        assert_eq!(late.settings.tunings[0].gravity, 0.0);

        fn a_map() -> Map {
            let mut map = test_map::map([]);
            map.settings.push(ddmap::Setting {
                id: ddmap::Id(1000),
                command: b"tune gravity 0".to_vec(),
            });
            map
        }
    }
}

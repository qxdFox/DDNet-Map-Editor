//! Compares whole games with DDNet's own server: the same map and the same input have to lead to the
//! same result. `reference/tiles.cpp` runs the original on what this writes with `DDNET_WRITE`.

use std::fmt::Write;

use ddmap::{
    Cell, Group, GroupProps, Id, Layer, LayerContent, LayerProps, Map, Setting, Tiles, TilesKind,
};
use physics::*;

const SIZE: i32 = 50;
const TEES: usize = 4;
const TICKS: usize = 3000;
const ROTATIONS: [u8; 8] = [0, 8, 3, 11, 1, 2, 9, 10];

struct Random(u64);

impl Random {
    fn below(&mut self, count: i32) -> i32 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        ((self.0.wrapping_mul(0x2545F4914F6CDD1D) >> 32) % count as u64) as i32
    }

    fn one_in(&mut self, count: i32) -> bool {
        self.below(count) == 0
    }

    fn pick<const N: usize>(&mut self, from: [u8; N]) -> u8 {
        from[self.below(N as i32) as usize]
    }
}

struct Hash(u64);

impl Hash {
    fn add(&mut self, value: i32) {
        for byte in value.to_le_bytes() {
            self.0 = (self.0 ^ byte as u64).wrapping_mul(0x100000001b3);
        }
    }

    fn add_vec(&mut self, value: Vec2) {
        self.add(value.x.to_bits() as i32);
        self.add(value.y.to_bits() as i32);
    }
}

fn random_map(random: &mut Random) -> Map {
    let new = |kind| Tiles::new(kind, SIZE as u32, SIZE as u32);
    let mut game = new(TilesKind::Game);
    let mut front = new(TilesKind::Front);
    let mut tele = new(TilesKind::Tele);
    let mut speedup = new(TilesKind::Speedup);
    let mut switch = new(TilesKind::Switch);
    let mut tune = new(TilesKind::Tune);
    let cell = |index, flags, number| Cell {
        index,
        flags,
        number,
        ..Cell::default()
    };
    // Some maps are full of tiles, others have space to move.
    let density = [2, 5, 12][random.below(3) as usize];
    let special = |random: &mut Random| match random.below(12) {
        0..=1 => random.pick([9, 9, 11]),
        2 => random.pick([12, 13, 13]),
        3 => random.pick([16, 32]),
        4 => random.pick([17, 18, 105, 89]),
        5 => random.pick([21, 22, 22]),
        6 => random.pick([33, 34]),
        7 => random.pick([60, 61, 62]),
        8 => random.pick([88, 104, 91, 107]),
        9 => random.pick([144, 145, 145]),
        10 => random.pick([2, 35, 64, 65, 9]),
        _ => match random.below(3) {
            0 => random.pick([66, 67, 11, 4]),
            1 => random.pick([90, 106, 106, 4]),
            _ => random.pick([96, 97, 112, 113, 128, 129, 98, 99, 98]),
        },
    };
    for y in 0..SIZE {
        for x in 0..SIZE {
            if (x < 2 || y < 2 || x >= SIZE - 2 || y >= SIZE - 2) && !random.one_in(40) {
                game.set(x, y, cell(1, 0, 0));
                continue;
            }
            let chance = random.below(100);
            if chance < 6 {
                game.set(x, y, cell(random.pick([1, 1, 3]), 0, 0));
            } else if chance < 6 + density {
                let index = special(random);
                game.set(x, y, cell(index, random.pick(ROTATIONS), 0));
            }
            if random.below(100) < density {
                let index = special(random);
                front.set(x, y, cell(index, random.pick(ROTATIONS), 0));
            }
            if random.below(100) < density / 2 {
                let index = random.pick([26, 26, 10, 27, 27, 29, 29, 30, 31, 63, 15, 14, 14]);
                tele.set(x, y, cell(index, 0, random.below(5) as u8));
            }
            if random.below(100) < density {
                let max_speed = match random.below(3) {
                    0 => 0,
                    1 => random.below(6) as u8,
                    _ => random.below(256) as u8,
                };
                let angle = [90 * random.below(4), random.below(360)][random.below(2) as usize];
                let new = Cell {
                    index: random.pick([28, 29]),
                    number: random.pick([1, 3, 6, 10, 30, 255, 0]),
                    extra: max_speed,
                    angle: angle as i16,
                    ..Cell::default()
                };
                speedup.set(x, y, new);
            }
            if random.below(100) < density {
                let index = random.pick([
                    7, 9, 12, 13, 144, 145, 22, 22, 23, 23, 24, 25, 79, 95, 98, 99, 19, 20, 20,
                ]);
                let delay = match index {
                    7 => random.pick([255, 0, 1, 2, 5]),
                    19 | 20 => random.below(6) as u8,
                    _ => random.below(4) as u8,
                };
                let new = Cell {
                    extra: delay,
                    ..cell(index, 0, random.below(6) as u8)
                };
                switch.set(x, y, new);
            }
            if random.below(100) < density {
                tune.set(x, y, cell(68, 0, random.below(4) as u8));
            }
        }
    }
    for spawn in 0..random.below(5) {
        let [x, y] = [3 + random.below(SIZE - 6), 3 + random.below(SIZE - 6)];
        let index = 192 + random.below(3) as u8;
        // Several next to each other
        for i in 0..=random.below(3) * (spawn % 2) {
            game.set(x + i, y, cell(index, 0, 0));
        }
    }
    let at = 3 + random.below(SIZE - 6);
    front.set(at, at, cell(192, 0, 0));
    for _ in 0..12 {
        let [x, y] = [5 + random.below(SIZE - 10), 5 + random.below(SIZE - 10)];
        let side = [random.below(3) - 1, random.below(3) - 1];
        let number = random.below(6) as u8;
        let layer = match random.below(4) {
            0 => &mut game,
            1 => &mut front,
            _ => &mut switch,
        };
        let number = number * (layer.kind == TilesKind::Switch) as u8;
        layer.set(x, y, cell(191 + 49, 0, number));
        if side != [0, 0] {
            let index = 191 + 19 + random.below(3) as u8;
            layer.set(x + side[0], y + side[1], cell(index, 0, number));
        }
    }
    if random.one_in(12) {
        let index = random.pick([72, 73, 75, 71, 74]);
        front.set(3, 3, cell(index, 0, 0));
    }
    // Lasers, draggers, turrets, weapons and so on
    for _ in 0..[8, 25, 60][random.below(3) as usize] {
        let [x, y] = [6 + random.below(SIZE - 12), 6 + random.below(SIZE - 12)];
        let number = random.below(6) as u8;
        let layer = match random.below(3) {
            0 => &mut game,
            1 => &mut front,
            _ => &mut switch,
        };
        let number = number * (layer.kind == TilesKind::Switch) as u8;
        let index = match random.below(6) {
            0 => random.pick([6, 7, 35, 36, 37, 38]),
            1..=2 => random.pick([8, 8, 9, 9, 10, 11, 11]),
            3 => random.pick([42, 43, 44, 45, 46, 47]),
            4 => random.pick([29, 30, 31, 32, 33, 34]),
            _ => {
                for _ in 0..=random.below(3) {
                    let side = [random.below(3) - 1, random.below(3) - 1];
                    if side == [0, 0] {
                        continue;
                    }
                    let new = |index| cell(191 + index, 0, number);
                    layer.set(x + side[0], y + side[1], new(19 + random.below(3) as u8));
                    if random.one_in(2) {
                        let index = 22 + random.below(6) as u8;
                        layer.set(x + 2 * side[0], y + 2 * side[1], new(index));
                    }
                }
                12 + random.below(7) as u8
            }
        };
        layer.set(x, y, cell(191 + index, random.pick(ROTATIONS), number));
        // Some of them move.
        if random.one_in(4) && layer.kind != TilesKind::Game {
            let mover = cell(random.pick([64, 65]), random.pick([0, 8, 3, 11, 1]), 0);
            game.set(x, y, mover);
        }
    }

    let mut commands = vec![
        "tune_zone 1 gravity -0.3".to_owned(),
        "tune_zone 2 velramp_curvature 1; tune_zone 2 velramp_range 300".to_owned(),
        "tune_zone 3 ground_elasticity_y 0.8 # bouncy".to_owned(),
        "TUNE \"hook_length\" 500.555".to_owned(),
        "tune gravity 2x".to_owned(),
    ];
    for name in [
        "sv_old_teleport_hook",
        "sv_old_teleport_weapons",
        "sv_teleport_hold_hook",
        "sv_endless_drag",
        "sv_no_weak_hook",
        "sv_solo_server",
        "sv_old_laser",
        "sv_destroy_lasers_on_death",
        "sv_reset_pickups",
        "sv_teleport_lose_weapons",
    ] {
        if random.one_in(6) {
            commands.push(format!("{name} 1"));
        }
    }
    if random.one_in(3) {
        commands.push(format!("sv_freeze_delay {}", random.below(5)));
        commands.push(format!("switch_open {}", random.below(8)));
    }
    if random.one_in(8) {
        commands.push(format!("sv_team {}", random.pick([1, 3])));
    }
    for name in ["sv_hit", "sv_deepfly", "sv_destroy_bullets_on_death"] {
        if random.one_in(8) {
            commands.push(format!("{name} 0"));
        }
    }
    if random.one_in(4) {
        commands.push(format!("sv_plasma_per_sec {}", random.pick([0, 1, 10, 50])));
        commands.push(format!("sv_plasma_range {}", 100 + random.below(900)));
        commands.push(format!("sv_dragger_range {}", 100 + random.below(900)));
        commands.push(format!("tune laser_bounce_num {}", random.below(5)));
        commands.push(format!("tune gun_curvature {}", random.below(8)));
        commands.push("tune_zone 1 explosion_strength 15".to_owned());
        commands.push("tune_zone 2 jetpack_strength 900; tune_zone 2 gun_lifetime 0.3".to_owned());
        commands.push("tune_zone 3 laser_reach 2000; tune_zone 3 laser_fire_delay 0".to_owned());
        commands.push("tune_zone 1 shotgun_strength -20; tune_zone 1 hammer_strength 3".to_owned());
        commands
            .push("tune_zone 3 grenade_lifetime 0.4; tune_zone 3 laser_bounce_cost 90".to_owned());
        commands.push("tune_zone 2 laser_bounce_delay 0".to_owned());
    }

    let layers = [game, front, tele, speedup, switch, tune];
    let layers = layers.into_iter().enumerate().map(|(i, tiles)| Layer {
        id: Id(i as u64 + 2),
        props: LayerProps::default(),
        content: LayerContent::Tiles(tiles),
    });
    let group = Group {
        id: Id(1),
        props: GroupProps::default(),
        layers: layers.collect(),
    };
    let settings = commands.into_iter().enumerate();
    let settings = settings.map(|(i, command)| Setting {
        id: Id(100 + i as u64),
        command: command.into_bytes(),
    });
    Map {
        groups: vec![group],
        settings: settings.collect(),
        ..Map::default()
    }
}

/// Changes what a player does and writes it down.
fn act(random: &mut Random, game: &mut Game, id: usize, input: &mut Input, script: &mut String) {
    let old = *input;
    if random.one_in(12) {
        input.direction = random.below(3) - 1;
    }
    if random.one_in(6) {
        input.jump = random.below(2) != 0;
    }
    if random.one_in(12) {
        input.hook = random.below(3) != 0;
    }
    if random.one_in(6) {
        input.target = [random.below(801) - 400, random.below(801) - 400];
        let other = random.below(TEES as i32) as usize;
        if let (true, Some(from), Some(to)) = (random.one_in(2), game.tee(id), game.tee(other)) {
            let to = to.position - from.position;
            input.target = [to.x as i32, to.y as i32];
        }
    }
    if random.one_in(5) {
        input.fire = (input.fire + 1 + random.one_in(8) as u8) & 63;
    }
    if random.one_in(60) {
        input.next_weapon = (input.next_weapon + 1) & 63;
    }
    if random.one_in(60) {
        input.previous_weapon = (input.previous_weapon + 1 + random.below(3) as u8) & 63;
    }
    if random.one_in(40) {
        input.wanted_weapon = [0, 1 + random.below(6)][random.below(2) as usize] as u8;
    }
    if *input != old {
        game.set_input(id, *input);
        let [x, y] = input.target;
        let (direction, jump, hook) = (input.direction, input.jump as i32, input.hook as i32);
        writeln!(script, "input {id} {direction} {jump} {hook} {x} {y}").unwrap();
        let (fire, next, previous) = (input.fire, input.next_weapon, input.previous_weapon);
        let wanted = input.wanted_weapon;
        writeln!(script, "weapon {id} {fire} {next} {previous} {wanted} 0").unwrap();
    }
    if random.one_in(1000) {
        game.kill(id);
        writeln!(script, "kill {id} 0 0 0 0 0").unwrap();
    }
    if let Some(core) = &mut game.world.cores[id] {
        if random.one_in(250) {
            let mut part = || (random.below(SIZE * 32 - 200) + 100) as f32;
            core.position = vec2(part(), part());
            let Vec2 { x, y } = core.position;
            writeln!(script, "position {id} {x} {y} 0 0 0").unwrap();
        }
        if random.one_in(200) {
            let mut part = || (random.below(20001) - 10000) as f32 / 100.0;
            core.velocity = vec2(part(), part());
            let Vec2 { x, y } = core.velocity;
            writeln!(script, "velocity {id} {x} {y} 0 0 0").unwrap();
        }
    }
}

fn add_tee(hash: &mut Hash, tee: &Tee, core: &Core) {
    for v in [
        tee.position,
        core.position,
        core.velocity,
        core.hook_position,
        core.hook_direction,
    ] {
        hash.add_vec(v);
    }
    let (race, start) = match tee.race {
        Race::Waiting => (0, 0),
        Race::Started { tick } => (1, tick),
        Race::Finished { .. } => (3, 0),
    };
    for number in [
        match core.hook_state {
            HookState::Retracted => -1,
            HookState::Idle => 0,
            HookState::Retracting(step) => 1 + step as i32,
            HookState::Flying => 4,
            HookState::Grabbed => 5,
        },
        core.hook_tick,
        core.hooked_player.map_or(-1, |p| p as i32),
        core.jumped as i32,
        core.jumped_total,
        core.jumps,
        core.angle,
        core.colliding as i32,
        core.left_wall as i32,
        core.solo as i32,
        core.collision_disabled as i32,
        core.hook_hit_disabled as i32,
        tee.endless_jump as i32,
        tee.endless_hook as i32,
        tee.freeze_ticks,
        tee.deep_frozen as i32,
        tee.live_frozen as i32,
        tee.tele_checkpoint as i32,
        race,
        start,
    ] {
        hash.add(number);
    }
}

fn add_weapons(hash: &mut Hash, weapons: &Weapons) {
    let bits = |flags: [bool; 6]| (0..6).map(|i| (flags[i] as i32) << i).sum();
    let mut harmless = weapons.harmless;
    // The original has no such thing for guns and ninjas.
    (harmless[1], harmless[5]) = (false, false);
    for number in [
        weapons.active as i32,
        bits(weapons.got),
        weapons.reload,
        weapons.jetpack as i32,
        bits(weapons.tele_guns),
        bits(harmless),
        weapons.ninja.move_ticks,
        weapons.ninja.since,
    ] {
        hash.add(number);
    }
}

fn add_entities(hash: &mut Hash, entities: &Entities) {
    for p in entities.projectiles.iter().rev() {
        hash.add_vec(p.start);
        hash.add_vec(p.direction);
        hash.add(p.start_tick);
    }
    let lasers = entities.lasers.iter().map(|l| l.position);
    let pickups = entities.pickups.iter().map(|p| p.position);
    lasers
        .rev()
        .chain(pickups.rev())
        .for_each(|p| hash.add_vec(p));
}

fn run(seed: u64) -> String {
    let mut random = Random(0x9E3779B97F4A7C15u64.wrapping_mul(seed + 1));
    let map = random_map(&mut random);
    let mut game = Game::new(&map, [seed, 7]).unwrap();
    for id in 0..TEES {
        game.join(id);
    }
    let mut inputs = [Input::default(); TEES];
    let mut script = String::new();
    let mut hash = Hash(0xcbf29ce484222325);
    let watched = std::env::var("DDNET_WATCH").is_ok_and(|v| v == seed.to_string());
    for tick in 1..=TICKS {
        for (id, input) in inputs.iter_mut().enumerate() {
            act(&mut random, &mut game, id, input, &mut script);
        }
        script += "tick 0 0 0 0 0 0\n";
        game.tick();
        for id in 0..TEES {
            let (Some(tee), Some(core)) = (game.tee(id), game.core(id)) else {
                hash.add(-1);
                continue;
            };
            add_tee(&mut hash, tee, core);
            add_weapons(&mut hash, &tee.weapons);
            if watched {
                let (p, v) = (core.position, core.velocity);
                println!(
                    "{tick}.{id} pos {:.0} {:.0} vel {:.4} {:.4} freeze {} deep {} live {} jumped {} {} of {} checkpoint {} weapon {} reload {} ninja {} hash {:016x}",
                    p.x,
                    p.y,
                    v.x,
                    v.y,
                    tee.freeze_ticks,
                    tee.deep_frozen as i32,
                    tee.live_frozen as i32,
                    core.jumped,
                    core.jumped_total,
                    core.jumps,
                    tee.tele_checkpoint,
                    tee.weapons.active as i32,
                    tee.weapons.reload,
                    tee.weapons.ninja.move_ticks,
                    hash.0
                );
            }
        }
        add_entities(&mut hash, &game.entities);
        if watched {
            let e = &game.entities;
            println!(
                "{tick}.0 pos entities {} {} {}",
                e.projectiles.len(),
                e.lasers.len(),
                e.pickups.len()
            );
            for p in e.projectiles.iter().rev() {
                println!("{tick}.0 pos bullet {:.2} {:.2}", p.start.x, p.start.y);
            }
            for l in e.lasers.iter().rev() {
                println!("{tick}.0 pos laser {:.2} {:.2}", l.position.x, l.position.y);
            }
        }
        for switcher in &game.world.switchers {
            hash.add(switcher.active[0] as i32);
        }
    }
    if let Some(folder) = std::env::var_os("DDNET_WRITE") {
        let folder = std::path::PathBuf::from(folder);
        let write = |name: String, bytes: &[u8]| std::fs::write(folder.join(name), bytes).unwrap();
        write(format!("maps/{seed}.map"), &map.write().unwrap());
        write(format!("{seed}.txt"), script.as_bytes());
    }
    format!("{:016x}", hash.0)
}

#[test]
fn reloading_the_map_changes_nothing() {
    let mut random = Random(5);
    let map = random_map(&mut random);
    let mut game = Game::new(&map, [1, 2]).unwrap();
    (0..TEES).for_each(|id| game.join(id));
    let mut reloaded = game.clone();
    let mut inputs = [Input::default(); TEES];
    for tick in 0..1000 {
        for (id, input) in inputs.iter_mut().enumerate() {
            act(&mut random, &mut game, id, input, &mut String::new());
            if let (Some(to), Some(from)) = (&mut reloaded.world.cores[id], game.core(id)) {
                (to.position, to.velocity) = (from.position, from.velocity);
            }
            // Dead tees are the only difference that acting can make besides that.
            if game.tee(id).is_none() {
                reloaded.kill(id);
            }
            reloaded.set_input(id, *input);
        }
        if tick % 100 == 50 {
            reloaded.change_map(&map);
        }
        game.tick();
        reloaded.tick();
        for id in 0..TEES {
            let state = |g: &Game| {
                let mut hash = Hash(0);
                if let (Some(tee), Some(core)) = (g.tee(id), g.core(id)) {
                    add_tee(&mut hash, tee, core);
                    add_weapons(&mut hash, &tee.weapons);
                }
                add_entities(&mut hash, &g.entities);
                hash.0
            };
            assert_eq!(state(&game), state(&reloaded), "tee {id} in tick {tick}");
        }
    }
}

#[test]
fn changes_of_the_map_get_into_a_running_game() {
    let map = |floor: u8| {
        let mut game = Tiles::new(TilesKind::Game, 20, 20);
        let cell = |index| Cell {
            index,
            ..Cell::default()
        };
        game.set(5, 5, cell(tile::ENTITY_OFFSET + tile::SPAWNS[0]));
        for x in 0..20 {
            game.set(x, 8, cell(floor));
        }
        let layer = Layer {
            id: Id(2),
            props: LayerProps::default(),
            content: LayerContent::Tiles(game),
        };
        let group = Group {
            id: Id(1),
            props: GroupProps::default(),
            layers: vec![layer],
        };
        Map {
            groups: vec![group],
            ..Map::default()
        }
    };
    let mut game = Game::new(&map(tile::SOLID), [1, 2]).unwrap();
    game.join(0);
    let mut height_after = |map: Option<Map>| {
        if let Some(map) = &map {
            game.change_map(map);
        }
        (0..50).for_each(|_| game.tick());
        game.tee(0).unwrap().position.y
    };
    let ground = height_after(None);
    assert_eq!(height_after(Some(map(tile::SOLID))), ground);
    assert!(height_after(Some(map(0))) > ground + 100.0);
}

/// `DDNET_WATCH` prints every tick of the map with this number.
#[test]
fn tiles_are_the_same_as_in_ddnet() {
    let mut expected: Vec<_> = include_str!("tiles.txt").lines().enumerate().collect();
    if let Ok(watched) = std::env::var("DDNET_WATCH") {
        expected.retain(|(seed, _)| watched == seed.to_string());
    }
    let threads = std::thread::available_parallelism().map_or(4, usize::from);
    let part = expected.len().div_ceil(threads);
    let check = |part: &[(usize, &str)]| -> Vec<usize> {
        let wrong = part
            .iter()
            .filter(|(seed, hash)| run(*seed as u64) != *hash);
        wrong.map(|(seed, _)| *seed).collect()
    };
    let wrong: Vec<_> = std::thread::scope(|scope| {
        let parts = expected.chunks(part).map(|p| scope.spawn(move || check(p)));
        let parts: Vec<_> = parts.collect();
        parts.into_iter().flat_map(|p| p.join().unwrap()).collect()
    });
    assert!(wrong.is_empty(), "maps {wrong:?} are different");
}

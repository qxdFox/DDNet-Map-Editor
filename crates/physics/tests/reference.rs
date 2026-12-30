//! Compares the port with DDNet's own code. `reference/movement.cpp` does the same as this with the
//! original and printed `movement.txt`. Both have to ask for the same random numbers in the same
//! order.

use ddmap::{Cell, Group, GroupProps, Id, Layer, LayerContent, LayerProps, Map, Tiles, TilesKind};
use physics::*;

const WIDTH: i32 = 60;
const HEIGHT: i32 = 40;
const TEES: usize = 4;
const TICKS: usize = 2000;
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

    fn position(&mut self) -> Vec2 {
        let x = 80 + self.below((WIDTH - 5) * 32);
        let y = 80 + self.below((HEIGHT - 5) * 32);
        vec2(x as f32, y as f32)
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
    let new = |kind| Tiles::new(kind, WIDTH as u32, HEIGHT as u32);
    let mut game = new(TilesKind::Game);
    let mut front = new(TilesKind::Front);
    let mut tele = new(TilesKind::Tele);
    let mut switch = new(TilesKind::Switch);
    let cell = |index, flags, number| Cell {
        index,
        flags,
        number,
        ..Cell::default()
    };
    let wall = |random: &mut Random| match random.one_in(4) {
        true => tile::NOHOOK,
        false => tile::SOLID,
    };
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            if x < 2 || y < 2 || x >= WIDTH - 2 || y >= HEIGHT - 2 {
                game.set(x, y, cell(wall(random), 0, 0));
                continue;
            }
            if random.below(100) < 14 {
                let index = random.pick([1, 1, 1, 3, 3, 6, 60, 60, 61, 62, 66, 67]);
                game.set(x, y, cell(index, random.pick(ROTATIONS), 0));
            }
            if random.below(100) < 7 {
                let index = random.pick([5, 5, 6, 60, 61, 62, 66, 67, 67]);
                front.set(x, y, cell(index, random.pick(ROTATIONS), 0));
            }
            if random.below(100) < 2 {
                let index = random.pick([15, 15, 27, 26]);
                tele.set(x, y, cell(index, 0, 1 + random.below(3) as u8));
            }
            if random.below(100) < 3 {
                switch.set(x, y, cell(24, 0, 1 + random.below(5) as u8));
            }
        }
    }
    for _ in 0..25 {
        let length = 3 + random.below(12);
        let down = random.below(2);
        let index = wall(random);
        let x = random.below(WIDTH - 16);
        let y = random.below(HEIGHT - 16);
        for i in 0..length {
            let [x, y] = [x + i * (1 - down), y + i * down];
            let flags = game.get(x, y).unwrap().flags;
            game.set(x, y, cell(index, flags, 0));
        }
    }

    let layers = [game, front, tele, switch].into_iter().enumerate();
    let layers = layers.map(|(i, tiles)| Layer {
        id: Id(i as u64 + 2),
        props: LayerProps::default(),
        content: LayerContent::Tiles(tiles),
    });
    let group = Group {
        id: Id(1),
        props: GroupProps::default(),
        layers: layers.collect(),
    };
    Map {
        groups: vec![group],
        ..Map::default()
    }
}

fn change_input(random: &mut Random, world: &mut World, id: usize) {
    let mut positions: Vec<_> = world.cores.iter().flatten().map(|c| c.position).collect();
    let core = world.cores[id].as_mut().unwrap();
    if random.one_in(8) {
        core.input.direction = random.below(3) - 1;
    }
    if random.one_in(6) {
        core.input.jump = random.below(2) != 0;
    }
    if random.one_in(12) {
        core.input.hook = random.below(3) != 0;
    }
    if random.one_in(5) {
        core.input.target = [random.below(801) - 400, random.below(801) - 400];
        if random.one_in(2) {
            let to = positions[random.below(TEES as i32) as usize] - core.position;
            core.input.target = [to.x as i32, to.y as i32];
        }
        if core.input.target == [0, 0] {
            core.input.target[1] = -1;
        }
    }
    if random.one_in(300) {
        core.position = random.position();
        positions[id] = core.position;
    }
    if random.one_in(150) {
        let close = positions[random.below(TEES as i32) as usize];
        let mut part = || (random.below(121) - 60) as f32;
        core.position = close + vec2(part(), part());
    }
    if random.one_in(150) {
        let mut part = || (random.below(20001) - 10000) as f32 / 100.0;
        core.velocity = vec2(part(), part());
    }
    if random.one_in(1500) {
        core.velocity *= 1000.0;
    }
    if random.one_in(400) {
        core.solo = random.one_in(4);
        core.collision_disabled = random.one_in(4);
        core.hook_hit_disabled = random.one_in(4);
        core.is_super = random.one_in(8);
        core.team = match core.is_super {
            true => TEAM_SUPER,
            false => random.below(6) as usize / 5,
        };
        core.jumps = random.below(5) - 1;
    }
}

fn add_core(hash: &mut Hash, core: &Core) {
    hash.add_vec(core.position);
    hash.add_vec(core.velocity);
    hash.add_vec(core.hook_position);
    hash.add_vec(core.hook_direction);
    hash.add(match core.hook_state {
        HookState::Retracted => -1,
        HookState::Idle => 0,
        HookState::Retracting(step) => 1 + step as i32,
        HookState::Flying => 4,
        HookState::Grabbed => 5,
    });
    hash.add(core.hook_tick);
    hash.add(core.hooked_player.map_or(-1, |p| p as i32));
    hash.add(core.jumped as i32);
    hash.add(core.jumped_total);
    hash.add(core.angle);
    hash.add(core.colliding as i32);
    hash.add(core.left_wall as i32);
    let t = core.triggered;
    let events = [
        t.ground_jump,
        t.air_jump,
        t.hook_launch,
        t.hook_attach_player,
        t.hook_attach_ground,
        t.hook_hit_nohook,
        t.hook_retract,
    ];
    let bits = events.iter().enumerate().map(|(i, on)| (*on as i32) << i);
    hash.add(bits.sum());
}

fn run(seed: u64) -> String {
    let mut random = Random(0x9E3779B97F4A7C15u64.wrapping_mul(seed + 1));
    let map = random_map(&mut random);
    let mut collision = Collision::new(&map).unwrap();
    collision.rules.old_teleport_hook = random.one_in(4);
    for _ in 0..60 {
        let mut part = |size| (random.below(size) * 32 + 16) as f32;
        let at = vec2(part(WIDTH), part(HEIGHT));
        let index = random.pick([60, 61, 62]);
        let flags = random.pick(ROTATIONS);
        collision.set_door(at, Tile { index, flags }, random.below(6) as u8);
    }

    let mut tuning = Tuning::default();
    if random.one_in(3) {
        let mut set = |name, value| assert!(tuning.set(name, value));
        set("ground_elasticity_x", random.below(120) as f32 / 100.0);
        set("ground_elasticity_y", random.below(120) as f32 / 100.0);
        set("gravity", random.below(100) as f32 / 100.0);
        set("hook_length", (200 + random.below(600)) as f32);
        set("hook_drag_speed", (10 + random.below(60)) as f32);
        set("hook_duration", random.below(200) as f32 / 100.0);
        set("player_collision", (random.below(4) != 0) as i32 as f32);
        set("player_hooking", (random.below(4) != 0) as i32 as f32);
    }

    let mut world = World::new(&collision, [seed, 7]);
    for _ in 0..TEES {
        let mut core = Core::new(random.position());
        core.tuning = tuning.clone();
        world.cores.push(Some(core));
    }

    let mut hash = Hash(0xcbf29ce484222325);
    let watched = std::env::var("DDNET_WATCH").is_ok_and(|v| v == seed.to_string());
    for tick in 1..=TICKS {
        for id in 0..TEES {
            change_input(&mut random, &mut world, id);
        }
        if random.one_in(50) && !world.switchers.is_empty() {
            let number = random.below(world.switchers.len() as i32) as usize;
            world.switchers[number].active[0] ^= true;
        }
        for id in 0..TEES {
            world.tick(id, &collision);
        }
        for id in 0..TEES {
            world.advance(id, &collision);
        }
        for (i, core) in world.cores.iter().flatten().enumerate() {
            add_core(&mut hash, core);
            if watched {
                let [p, v, h] = [core.position, core.velocity, core.hook_position];
                println!(
                    "{tick}.{i} pos {} {} vel {} {} hook {:?} at {} {}",
                    p.x, p.y, v.x, v.y, core.hook_state, h.x, h.y
                );
            }
        }
    }
    format!("{:016x}", hash.0)
}

/// With `DDNET_WATCH` set to the number of a map, every tick of it is printed.
#[test]
fn movement_is_the_same_as_in_ddnet() {
    let expected = include_str!("movement.txt").lines().enumerate();
    let wrong: Vec<_> = expected
        .filter(|(seed, hash)| run(*seed as u64) != *hash)
        .map(|(seed, _)| seed)
        .collect();
    assert!(wrong.is_empty(), "maps {wrong:?} are different");
}

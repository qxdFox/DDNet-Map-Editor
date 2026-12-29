//! What the tiles of the physics layers do, from DDNet. The explanations are by Lady Saavik.

use ddmap::TilesKind;

/// First and last tile, the layers it is on, and the text
type Row = (u8, u8, &'static str, &'static str);

/// Explains a tile for the game that an entities image belongs to.
pub fn explain(entities: &str, kind: TilesKind, index: u8) -> Option<&'static str> {
    let rows = match entities {
        "DDNet" => DDNET,
        "FNG" => FNG,
        "Vanilla" => VANILLA,
        _ => return None,
    };
    let layer = match kind {
        TilesKind::Game => 'g',
        TilesKind::Front => 'f',
        TilesKind::Switch => 's',
        TilesKind::Tele => 't',
        TilesKind::Speedup => 'p',
        TilesKind::Tune => 'u',
        TilesKind::Tiles => return None,
    };
    let row = |r: &&Row| (r.0..=r.1).contains(&index) && r.2.contains(layer);
    Some(rows.iter().find(row)?.3)
}

const DDNET: &[Row] = &[
    (0, 0, "gfstpu", "EMPTY: Can be used as an eraser."),
    (
        1,
        1,
        "g",
        "HOOKABLE: It's possible to hook and collide with it.",
    ),
    (2, 2, "gf", "KILL: Kills the tee."),
    (
        3,
        3,
        "g",
        "UNHOOKABLE: It's not possible to hook it, but can collide with it.",
    ),
    (
        4,
        4,
        "gf",
        "LASER BLOCKER: Doesn't let DRAGGING & SPINNING LASER and PLASMA TURRET reach tees through it.",
    ),
    (5, 5, "gf", "HOOKTHROUGH: Shortcut for new hookthrough."),
    (
        66,
        66,
        "gf",
        "HOOKTHROUGH: Combined with a collision tile is new hookthrough, otherwise stops hooks, from all directions.",
    ),
    (
        67,
        67,
        "gf",
        "HOOKTHROUGH: Combined with a collision tile is new hookthrough, otherwise stops hook, from one direction.",
    ),
    (
        6,
        6,
        "gf",
        "HOOKTHROUGH: Combined with (UN)HOOKABLE tiles, allows to hook through the walls.",
    ),
    (
        7,
        7,
        "s",
        "JUMP: Sets defined amount of jumps (default is 2).",
    ),
    (9, 9, "gf", "FREEZE: Freezes tees for 3 seconds."),
    (
        9,
        9,
        "s",
        "FREEZE: Freezes tees for defined amount of seconds.",
    ),
    (11, 11, "gf", "UNFREEZE: Unfreezes tees immediately."),
    (
        10,
        10,
        "t",
        "RED TELEPORT: After falling into this tile, tees appear on TO with the same number. Speed and hooks are reset.",
    ),
    (
        12,
        12,
        "gfs",
        "DEEP FREEZE: Permanent freeze. Only UNDEEP tile can cancel this effect.",
    ),
    (13, 13, "gfs", "UNDEEP: Removes DEEP FREEZE effect."),
    (
        144,
        144,
        "gfs",
        "LIVE FREEZE: Live frozen tees cannot move or jump, while hook and weapons can still be used.",
    ),
    (
        145,
        145,
        "gfs",
        "LIVE UNFREEZE: Removes LIVE FREEZE effect.",
    ),
    (
        14,
        14,
        "t",
        "WEAPON TELEPORT: Teleports bullets shot into it to TELEPORT TO, where it comes out. Direction, angle and length are kept.",
    ),
    (
        15,
        15,
        "t",
        "HOOK TELEPORT: Teleports hooks entering into it to TELEPORT TO, where it comes out. Direction, angle and length are kept.",
    ),
    (
        16,
        16,
        "gf",
        "WALLJUMP: Placed next to a wall. Enables climbing up the wall.",
    ),
    (17, 17, "gf", "ENDLESS HOOK: Activates endless hook."),
    (18, 18, "gf", "ENDLESS HOOK OFF: Deactivates endless hook."),
    (19, 19, "gf", "HIT OTHERS: You can hit others."),
    (
        19,
        19,
        "s",
        "HIT OTHERS: You can activate hitting others for single weapons, using delay number to select which.",
    ),
    (20, 20, "gf", "HIT OTHERS: You can't hit others."),
    (
        20,
        20,
        "s",
        "HIT OTHERS: You can deactivate hitting others for single weapons, using delay number to select which.",
    ),
    (21, 21, "gf", "SOLO: You are now in a solo part."),
    (22, 22, "gf", "SOLO: You are now out of the solo part."),
    (
        22,
        22,
        "s",
        "TIME SWITCH: Activates switch (e.g. closes door) with the same number for a set amount of seconds.",
    ),
    (
        23,
        23,
        "s",
        "TIME SWITCH: Deactivates switch (e.g. opens door) with the same number for a set amount of seconds.",
    ),
    (
        24,
        24,
        "s",
        "SWITCH: Activates switch (e.g. closes door) with the same number.",
    ),
    (
        25,
        25,
        "s",
        "SWITCH: Deactivates switch (e.g. opens door) with the same number.",
    ),
    (
        26,
        26,
        "t",
        "BLUE TELEPORT: After falling into this tile, tees appear on TO with the same number. Speed and hook are kept.",
    ),
    (
        27,
        27,
        "t",
        "TELEPORT TO: Destination tile for FROMs, WEAPON & HOOK TELEPORTs with the same numbers.",
    ),
    (
        28,
        28,
        "p",
        "OLD SPEEDUP: Gives tee defined speed. Arrow shows direction and angle. Deprecated.",
    ),
    (
        29,
        29,
        "t",
        "CHECKPOINT TELEPORT: After having touched this tile, any CFRM will teleport you to CTO with the same number.",
    ),
    (
        29,
        29,
        "p",
        "SPEEDUP: Gives tee defined speed. Arrow shows direction and angle.",
    ),
    (
        30,
        30,
        "t",
        "CHECKPOINT TELEPORT TO: Tees will appear here after touching TELEPORT CHECKPOINT with the same number and falling into CFROM TELEPORT.",
    ),
    (
        31,
        31,
        "t",
        "BLUE CHECKPOINT TELEPORT: Sends tees to CTO with the same number as the last touched TELEPORT CHECKPOINT. Speed and hook are kept.",
    ),
    (32, 32, "gf", "REFILL JUMPS: Restores all jumps."),
    (33, 33, "gf", "START: Starts counting your race time."),
    (34, 34, "gf", "FINISH: End of race."),
    (
        60,
        60,
        "gf",
        "STOPPER: You can hook and shoot through it. You can't go through it against the arrow.",
    ),
    (
        61,
        61,
        "gf",
        "STOPPER: You can hook and shoot through it. You can't go through it against the arrows.",
    ),
    (
        62,
        62,
        "gf",
        "STOPPER: You can hook and shoot through it. You can't go through it.",
    ),
    (
        63,
        63,
        "t",
        "RED CHECKPOINT TELEPORT: Sends tees to CTO with the same number as the last touched TELEPORT CHECKPOINT. Speed and hook are reset.",
    ),
    (
        64,
        64,
        "gf",
        "SPEEDER: Causes weapons, SHIELD, SNOWFLAKE and SPINNING LASER to move slowly.",
    ),
    (
        65,
        65,
        "gf",
        "SPEEDER: Causes weapons, SHIELD, SNOWFLAKE and SPINNING LASER to move quickly.",
    ),
    (68, 68, "u", "TUNE ZONE: Area where defined tunes work."),
    (
        71,
        71,
        "gf",
        "GLOBAL OLD SHOTGUN: Shotgun drags others always towards the shooter, even after having bounced. Shooter can't hit themselves. Place only one tile somewhere on the map.",
    ),
    (
        72,
        72,
        "gf",
        "GLOBAL COLLISION OFF: Nobody can collide with others. Place only one tile somewhere on the map.",
    ),
    (
        73,
        73,
        "gf",
        "GLOBAL ENDLESS HOOK ON: Everyone has endless hook. Place only one tile somewhere on the map.",
    ),
    (
        74,
        74,
        "gf",
        "GLOBAL HIT OTHERS OFF: Nobody can hit others. Place only one tile somewhere on the map.",
    ),
    (
        75,
        75,
        "gf",
        "GLOBAL HOOK OTHERS OFF: Nobody can hook others. Place only one tile somewhere on the map.",
    ),
    (
        76,
        76,
        "gf",
        "UNLOCK TEAM: Forces team to be unlocked so that team doesn't get killed when one dies.",
    ),
    (
        79,
        79,
        "s",
        "PENALTY: Adds time to your current race time. Opposite of BONUS.",
    ),
    (
        88,
        88,
        "gf",
        "COLLISION OFF: You can't collide with others.",
    ),
    (
        89,
        89,
        "gf",
        "SUPER JUMP OFF: You don't have unlimited air jumps.",
    ),
    (90, 90, "gf", "JETPACK OFF: You lose your jetpack gun."),
    (91, 91, "gf", "HOOK OTHERS OFF: You can't hook others."),
    (
        95,
        95,
        "s",
        "BONUS: Subtracts time from your current race time. Opposite of PENALTY.",
    ),
    (104, 104, "gf", "COLLISION: You can collide with others."),
    (105, 105, "gf", "SUPER JUMP: You have unlimited air jumps."),
    (106, 106, "gf", "JETPACK: You have a jetpack gun."),
    (107, 107, "gf", "HOOK OTHERS: You can hook others."),
    (140, 143, "gfstpu", "CREDITS: Who designed the entities."),
    (156, 159, "gfstpu", "CREDITS: Who designed the entities."),
    (
        190,
        191,
        "gfstpu",
        "ENTITIES OFF SIGN: Informs people playing with entities about important marks, tips, information or text on the map.",
    ),
    (
        192,
        192,
        "gf",
        "SPAWN: Here tees will appear after joining the game or dying somewhere on the map.",
    ),
    (
        193,
        193,
        "gf",
        "SPAWN: Red team members spawn here, same as normal spawn in DDRace.",
    ),
    (
        194,
        194,
        "gf",
        "SPAWN: Blue team members spawn here, same as normal spawn in DDRace.",
    ),
    (
        195,
        195,
        "gf",
        "FLAG: Not used in DDRace. Place where red team flag is.",
    ),
    (
        196,
        196,
        "gf",
        "FLAG: Not used in DDRace. Place where blue team flag is.",
    ),
    (
        197,
        197,
        "gfs",
        "SHIELD: Takes all weapons (except hammer and pistol) away.",
    ),
    (
        198,
        198,
        "gfs",
        "SNOWFLAKE: Works like a FREEZE tile. Freezes tees for 3 seconds by default.",
    ),
    (
        199,
        199,
        "gfs",
        "SHOTGUN: Drags the tees towards it. Bounces off the walls.",
    ),
    (
        200,
        200,
        "gfs",
        "GRENADE LAUNCHER: Throws exploding bullets. Also known as rocket.",
    ),
    (
        201,
        201,
        "gfs",
        "NINJA: Makes you invisible in the darkest nights.",
    ),
    (
        202,
        202,
        "gfs",
        "LASER: Unfreezes hit tee. Bounces off the walls. Also known as laser.",
    ),
    (
        203,
        203,
        "gfs",
        "SPINNING LASER: Tile where freezing laser (made with LASER LENGTH) begins. Counter-Clockwise, fast.",
    ),
    (
        204,
        204,
        "gfs",
        "SPINNING LASER: Tile where freezing laser (made with LASER LENGTH) begins. Counter-Clockwise, medium speed.",
    ),
    (
        205,
        205,
        "gfs",
        "SPINNING LASER: Tile where freezing laser (made with LASER LENGTH) begins. Counter-Clockwise, slow.",
    ),
    (
        206,
        206,
        "gfs",
        "NON-SPINNING LASER: Tile where freezing laser (made with LASER LENGTH) begins.",
    ),
    (
        207,
        207,
        "gfs",
        "SPINNING LASER: Tile where freezing laser (made with LASER LENGTH) begins. Clockwise, slow.",
    ),
    (
        208,
        208,
        "gfs",
        "SPINNING LASER: Tile where freezing laser (made with LASER LENGTH) begins. Clockwise, medium speed.",
    ),
    (
        209,
        209,
        "gfs",
        "SPINNING LASER: Tile where freezing laser (made with LASER LENGTH) begins. Clockwise, fast.",
    ),
    (
        210,
        210,
        "gfs",
        "LASER LENGTH: Put next to DOOR or SPINNING LASER, makes it 3 tiles long.",
    ),
    (
        211,
        211,
        "gfs",
        "LASER LENGTH: Put next to DOOR or SPINNING LASER, makes it 6 tiles long.",
    ),
    (
        212,
        212,
        "gfs",
        "LASER LENGTH: Put next to DOOR or SPINNING LASER, makes it 9 tiles long.",
    ),
    (
        213,
        213,
        "gfs",
        "LASER LENGTH CHANGE: Put next to LASER LENGTH, causes it to lengthen and shorten constantly. Works only on (NON-)SPINNING LASER, not on DOOR. Lengthen, slow.",
    ),
    (
        214,
        214,
        "gfs",
        "LASER LENGTH CHANGE: Put next to LASER LENGTH, causes it to lengthen and shorten constantly. Works only on (NON-)SPINNING LASER, not on DOOR. Lengthen, medium speed.",
    ),
    (
        215,
        215,
        "gfs",
        "LASER LENGTH CHANGE: Put next to LASER LENGTH, causes it to lengthen and shorten constantly. Works only on (NON-)SPINNING LASER, not on DOOR. Lengthen, fast.",
    ),
    (
        216,
        216,
        "gfs",
        "LASER LENGTH CHANGE: Put next to LASER LENGTH, causes it to lengthen and shorten constantly. Works only on (NON-)SPINNING LASER, not on DOOR. Shorten, slow.",
    ),
    (
        217,
        217,
        "gfs",
        "LASER LENGTH CHANGE: Put next to LASER LENGTH, causes it to lengthen and shorten constantly. Works only on (NON-)SPINNING LASER, not on DOOR. Shorten, medium speed.",
    ),
    (
        218,
        218,
        "gfs",
        "LASER LENGTH CHANGE: Put next to LASER LENGTH, causes it to lengthen and shorten constantly. Works only on (NON-)SPINNING LASER, not on DOOR. Shorten, fast.",
    ),
    (
        220,
        220,
        "gfs",
        "PLASMA TURRET: Shoots plasma bullets at the closest tee. They explode on an obstacle they hit (wall or tee).",
    ),
    (
        221,
        221,
        "gfs",
        "PLASMA TURRET: Shoots plasma bullets that work like FREEZE at the closest tee.",
    ),
    (
        222,
        222,
        "gfs",
        "PLASMA TURRET: Shoots plasma bullets that work like FREEZE at the closest tee. They also explode on an obstacle they hit (wall or tee).",
    ),
    (
        223,
        223,
        "gfs",
        "PLASMA TURRET: Shoots plasma bullets that work like UNFREEZE at the closest tee.",
    ),
    (
        224,
        224,
        "gfs",
        "EXPLODING BULLET: Bounces off the walls with explosion. Touching the bullet works like FREEZE tile (freezes for 3 seconds by default).",
    ),
    (
        225,
        225,
        "gfs",
        "BULLET: Bounces off the walls without explosion. Touching the bullet works like FREEZE tile (freezes for 3 seconds by default).",
    ),
    (226, 226, "gfs", "SHOTGUN SHIELD: Takes shotgun away."),
    (227, 227, "gfs", "GRENADE SHIELD: Takes grenade away."),
    (228, 228, "gfs", "NINJA SHIELD: Takes ninja away."),
    (229, 229, "gfs", "LASER SHIELD: Takes laser away."),
    (
        233,
        233,
        "gfs",
        "DRAGGING LASER: Grabs and attracts the closest tee to it. Can't reach tees through walls and LASER BLOCKER. Weak.",
    ),
    (
        234,
        234,
        "gfs",
        "DRAGGING LASER: Grabs and attracts the closest tee to it. Can't reach tees through walls and LASER BLOCKER. Medium strength.",
    ),
    (
        235,
        235,
        "gfs",
        "DRAGGING LASER: Grabs and attracts the closest tee to it. Can't reach tees through walls and LASER BLOCKER. Strong.",
    ),
    (
        236,
        236,
        "gfs",
        "DRAGGING LASER: Grabs and attracts the closest tee to it. Can reach tees through walls but not through LASER BLOCKER. Weak.",
    ),
    (
        237,
        237,
        "gfs",
        "DRAGGING LASER: Grabs and attracts the closest tee to it. Can reach tees through walls but not through LASER BLOCKER. Medium strength.",
    ),
    (
        238,
        238,
        "gfs",
        "DRAGGING LASER: Grabs and attracts the closest tee to it. Can reach tees through walls but not through LASER BLOCKER. Strong.",
    ),
    (
        240,
        240,
        "gfs",
        "DOOR: Combined with LASER LENGTH creates doors. Doesn't allow to go through it (only with NINJA).",
    ),
    (96, 96, "gf", "TELEGUN: Turn gun on as telegun weapon."),
    (97, 97, "gf", "TELEGUN OFF: Turn gun off as telegun weapon."),
    (
        98,
        98,
        "f",
        "TELEGUN: Place on top of a collision tile, activates a spot to teleport to, cancels movement.",
    ),
    (
        98,
        98,
        "s",
        "TELEGUN: Place on top of a collision tile, activates a spot to teleport to, cancels movement, for single weapons, using delay number to select which.",
    ),
    (
        99,
        99,
        "f",
        "TELEGUN: Place on top of a collision tile, activates a spot to teleport to, preserves movement.",
    ),
    (
        99,
        99,
        "s",
        "TELEGUN: Place on top of a collision tile, activates a spot to teleport to, preserves movement, for single weapons, using delay number to select which.",
    ),
    (
        112,
        112,
        "gf",
        "TELEGRENADE: Turn grenade on as telegun weapon.",
    ),
    (
        113,
        113,
        "gf",
        "TELEGRENADE OFF: Turn grenade off as telegun weapon.",
    ),
    (
        128,
        128,
        "gf",
        "TELELASER: Turn laser on as telegun weapon.",
    ),
    (
        129,
        129,
        "gf",
        "TELELASER OFF: Turn laser off as telegun weapon.",
    ),
    (
        35,
        59,
        "gf",
        "TIME CHECKPOINT: Compares your current race time with your record to show you whether you are running faster or slower.",
    ),
];

const FNG: &[Row] = &[
    (0, 0, "gfstpu", "EMPTY: Can be used as an eraser."),
    (
        1,
        1,
        "g",
        "HOOKABLE: It's possible to hook and collide with it.",
    ),
    (2, 2, "g", "DEATH: Kills the tee."),
    (
        3,
        3,
        "g",
        "UNHOOKABLE: It's not possible to hook it, but can collide with it.",
    ),
    (
        7,
        7,
        "g",
        "GOLDEN SPIKE: Kills the tee and gives points to the killer. Amount of points given is set inside the server.",
    ),
    (
        8,
        8,
        "g",
        "NORMAL SPIKE: Kills the tee and gives points to the killer. Amount of points given is set inside the server.",
    ),
    (
        9,
        9,
        "g",
        "RED SPIKE: Red team spikes. Gives negative points when killer is in blue team. Amount of points given is set inside the server.",
    ),
    (
        10,
        10,
        "g",
        "BLUE SPIKE: Blue team spikes. Gives negative points when killer is in red team. Amount of points given is set inside the server.",
    ),
    (
        11,
        11,
        "g",
        "SCORE: Old tile used for showing red team score using laser text. No longer usable in FNG2.",
    ),
    (
        12,
        12,
        "g",
        "SCORE: Old tile used for showing blue team score using laser text. No longer usable in FNG2.",
    ),
    (
        14,
        14,
        "g",
        "GREEN SPIKE: Kills the tee and gives points to the killer. Amount of points given is set inside the server.",
    ),
    (
        15,
        15,
        "g",
        "PURPLE SPIKE: Kills the tee and gives points to the killer. Amount of points given is set inside the server.",
    ),
    (
        192,
        192,
        "g",
        "SPAWN: Here tees will appear after joining the game or dying.",
    ),
    (193, 193, "g", "SPAWN: Red team members spawn here."),
    (194, 194, "g", "SPAWN: Blue team members spawn here."),
    (
        195,
        195,
        "g",
        "FLAG: Not used in FNG. Place where red team flag is.",
    ),
    (
        196,
        196,
        "g",
        "FLAG: Not used in FNG. Place where blue team flag is.",
    ),
    (197, 197, "g", "SHIELD: Does nothing in FNG."),
    (198, 198, "g", "HEART: Does nothing in FNG."),
    (
        199,
        199,
        "g",
        "SHOTGUN: Not used in FNG. Gives you shotgun with 10 charges.",
    ),
    (
        200,
        200,
        "g",
        "GRENADE: Gives you grenade weapon with 10 charges. Not really useful in FNG.",
    ),
    (201, 201, "g", "NINJA: Does nothing in FNG."),
    (
        202,
        202,
        "g",
        "LASER: Gives you laser weapon with 10 charges. Not really useful in FNG.",
    ),
    (208, 210, "g", "SPIKE: Old FNG spikes. Deprecated."),
    (140, 159, "g", "CREDITS: Who designed the entities."),
    (
        190,
        191,
        "g",
        "ENTITIES OFF SIGN: Informs people playing with entities about important marks, tips, information or text on the map.",
    ),
];

const VANILLA: &[Row] = &[
    (0, 0, "gfstpu", "EMPTY: Can be used as an eraser."),
    (
        1,
        1,
        "g",
        "HOOKABLE: It's possible to hook and collide with it.",
    ),
    (2, 2, "g", "DEATH: Kills the tee."),
    (
        3,
        3,
        "g",
        "UNHOOKABLE: It's not possible to hook it, but can collide with it.",
    ),
    (
        192,
        192,
        "g",
        "SPAWN: Here tees will appear after joining the game or dying.",
    ),
    (193, 193, "g", "SPAWN: Red team members spawn here."),
    (194, 194, "g", "SPAWN: Blue team members spawn here."),
    (195, 195, "g", "FLAG: Place where red team flag is."),
    (196, 196, "g", "FLAG: Place where blue team flag is."),
    (197, 197, "g", "SHIELD: Gives player +1 shield."),
    (198, 198, "g", "HEART: Gives player +1 health"),
    (
        199,
        199,
        "g",
        "SHOTGUN: Gives you shotgun weapon with 10 charges.",
    ),
    (
        200,
        200,
        "g",
        "GRENADE: Gives you grenade weapon with 10 charges.",
    ),
    (
        201,
        201,
        "g",
        "NINJA: Gives you ninja for a period of time.",
    ),
    (
        202,
        202,
        "g",
        "LASER: Gives you laser weapon with 10 charges.",
    ),
    (140, 159, "g", "CREDITS: Who designed the entities."),
    (
        190,
        191,
        "g",
        "ENTITIES OFF SIGN: Informs people playing with entities about important marks, tips, information or text on the map.",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explanations_depend_on_layer_and_game() {
        let starts = |entities, kind, index, text| {
            explain(entities, kind, index).is_some_and(|e| e.starts_with(text))
        };
        assert!(starts(
            "DDNet",
            TilesKind::Game,
            9,
            "FREEZE: Freezes tees for 3"
        ));
        assert!(starts(
            "DDNet",
            TilesKind::Switch,
            9,
            "FREEZE: Freezes tees for d"
        ));
        assert!(starts("DDNet", TilesKind::Tele, 29, "CHECKPOINT TELEPORT:"));
        assert!(starts("DDNet", TilesKind::Speedup, 29, "SPEEDUP:"));
        assert!(starts("DDNet", TilesKind::Game, 192, "SPAWN:"));
        assert!(starts("DDNet", TilesKind::Front, 40, "TIME CHECKPOINT:"));
        assert!(starts("FNG", TilesKind::Game, 9, "RED SPIKE:"));
        assert_eq!(explain("DDNet", TilesKind::Tiles, 1), None);
        assert_eq!(explain("blockworlds", TilesKind::Game, 1), None);
    }

    #[test]
    fn every_ddnet_tile_is_explained() {
        use TilesKind::*;
        for kind in [Game, Front, Switch, Tele, Speedup, Tune] {
            for index in (0..=255).filter(|i| session::tiles::is_valid(kind, *i)) {
                assert!(explain("DDNet", kind, index).is_some(), "{kind:?} {index}");
            }
        }
    }
}

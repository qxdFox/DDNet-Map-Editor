//! The commands for the chat while testing a map, to suggest them

/// The name, what comes after it, and what it does
pub struct ChatCommand {
    pub name: &'static str,
    pub usage: &'static str,
    pub help: &'static str,
}

const fn command(name: &'static str, usage: &'static str, help: &'static str) -> ChatCommand {
    ChatCommand { name, usage, help }
}

pub const CHAT_COMMANDS: &[ChatCommand] = &[
    command("addweapon", "[number]", "Get a weapon"),
    command("back", "", "Go to where you died"),
    command("collision", "", "Toggle collision with others"),
    command("deep", "", "Deep freeze yourself"),
    command("down", "[tiles]", "Move down"),
    command("emote", "[name] [seconds]", "Change your eyes"),
    command("endless", "", "Get endless hook"),
    command("grenade", "", "Get a grenade launcher"),
    command("hitothers", "[weapon]", "Toggle hitting others"),
    command("hookcollision", "", "Toggle hooking others"),
    command("infjump", "", "Get endless jumps"),
    command("invincible", "[0|1]", "Toggle being invincible"),
    command("jetpack", "", "Get a jetpack"),
    command("kill", "", "Start again"),
    command("laser", "", "Get a laser"),
    command("lasttp", "", "Go to where you last teleported"),
    command("left", "[tiles]", "Move to the left"),
    command("livefreeze", "", "Live freeze yourself"),
    command("ninja", "", "Become a ninja"),
    command("pause", "", "Toggle the free camera"),
    command("r", "", "Go back to the last safe place"),
    command("removeweapon", "[number]", "Lose a weapon"),
    command("rescue", "", "Go back to the last safe place"),
    command("rescuemode", "[auto|manual]", "Set safe places"),
    command("right", "[tiles]", "Move to the right"),
    command("setjumps", "[number]", "Set the number of jumps"),
    command("setswitch", "[number] [0|1]", "Toggle a switch"),
    command("shotgun", "", "Get a shotgun"),
    command("solo", "", "Go into solo"),
    command("spec", "", "Toggle the free camera"),
    command("tc", "[name]", "Go to the cursor or a player"),
    command("telecp", "[number]", "Teleport to a checkpoint"),
    command("telegrenade", "", "Toggle the teleport grenade"),
    command("telegun", "", "Toggle the teleport gun"),
    command("telelaser", "", "Toggle the teleport laser"),
    command("teleport", "[name]", "Go to the cursor or a player"),
    command("totele", "[number]", "Teleport to a teleporter"),
    command("tp", "[name]", "Go to the cursor or a player"),
    command("tpxy", "[x] [y]", "Teleport to a tile"),
    command("undeep", "", "End deep freeze"),
    command("unendless", "", "Lose endless hook"),
    command("unfreeze", "", "Unfreeze your tee"),
    command("ungrenade", "", "Lose the grenade launcher"),
    command("uninfjump", "", "Lose endless jumps"),
    command("unjetpack", "", "Lose the jetpack"),
    command("unlaser", "", "Lose the laser"),
    command("unlivefreeze", "", "End live freeze"),
    command("unninja", "", "Stop being a ninja"),
    command("unshotgun", "", "Lose the shotgun"),
    command("unsolo", "", "Leave solo"),
    command("unweapons", "", "Lose all weapons"),
    command("up", "[tiles]", "Move up"),
    command("weapons", "", "Get all weapons"),
];

/// How badly a name fits to what was typed, or nothing if it does not at all
fn distance(name: &str, typed: &str) -> Option<(usize, usize)> {
    if let Some(place) = name.find(typed) {
        return Some((place.min(1), place));
    }
    // Some letters may be missing in between.
    let mut letters = name.char_indices();
    let mut last = 0;
    for wanted in typed.chars() {
        last = letters.find(|(_, letter)| *letter == wanted)?.0;
    }
    name.starts_with(typed.chars().next()?).then_some((2, last))
}

/// The commands that fit best to the start of one, best first
pub fn suggest(typed: &str) -> Vec<&'static ChatCommand> {
    let typed = typed.to_ascii_lowercase();
    let fits = |c: &'static ChatCommand| Some((distance(c.name, &typed)?, c));
    let mut found: Vec<_> = CHAT_COMMANDS.iter().filter_map(fits).collect();
    if !typed.is_empty() {
        found.sort_by_key(|(distance, c)| (*distance, c.name.len()));
    }
    found.into_iter().map(|f| f.1).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Act, Game, vec2};

    fn best(typed: &str) -> Vec<&str> {
        suggest(typed).iter().take(3).map(|c| c.name).collect()
    }

    #[test]
    fn the_best_command_is_first() {
        assert_eq!(best("re"), ["rescue", "rescuemode", "removeweapon"]);
        assert_eq!(best("jet"), ["jetpack", "unjetpack"]);
        assert_eq!(best("r")[0], "r");
        assert_eq!(best("endls"), ["endless"]);
        assert!(best("xyz").is_empty());
        assert_eq!(best("").len(), 3);
    }

    #[test]
    fn suggestions_fit_into_the_chat() {
        for c in CHAT_COMMANDS {
            let length = c.name.len() + c.usage.len() + c.help.len() + 4;
            assert!(length <= 46, "{} is too long: {length}", c.name);
        }
    }

    #[test]
    fn all_suggested_commands_exist() {
        let mut game = Game::new(&ddmap::Map::default_map(), [1, 2]).unwrap();
        game.add_spawn(vec2(300.0, 300.0));
        for command in CHAT_COMMANDS {
            // The free camera belongs to the client.
            if ["spec", "pause"].contains(&command.name) {
                continue;
            }
            game.act(0, &Act::Leave);
            game.act(0, &Act::Join);
            for _ in 0..100 {
                game.tick();
            }
            assert!(game.tee(0).is_some());
            let answer = game.command(0, command.name).unwrap_or_default();
            assert!(!answer.starts_with("No such command"), "{}", command.name);
        }
    }
}

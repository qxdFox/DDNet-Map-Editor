# Roadmap

Everything a map contains is loaded, shown and saved again. These parts are still missing.

## Testing maps inside of the editor

Playing the map that is being edited, without starting DDNet: editor, local server and client in one,
with DDNet's physics but without its network protocol.

Done:

- `crates/physics`: everything a map can do to tees, with all weapons and entities. It is a port of
  DDNet's own code with exactly the same results. Teero's fast physics cannot be used as they have
  no license.
- `crates/client`: the player's own DDNet settings and binds, which are only read, the commands, the
  dummy and fast input
- `crates/app/src/play.rs`: tees, the hook line, emotes, a free camera and keys for testing. The
  console is in `console.rs` and also works while editing.
- `crates/session/src/arena.rs` and `crates/app/src/play/together.rs`: testing together in coop

Still missing:

- Showing hitboxes, which can be turned on and off: an outlined, mostly transparent circle around tees,
  pickups, projectiles and other entities, with the sizes that the physics use
- Perhaps a UDP channel for testing in coop. One lost packet of the TCP connection holds up all others,
  which only matters for bad connections. The host would have to forward the port for UDP as well.

Not needed: skins, scoreboard, kill messages and other things that only make the game look nicer.

The physics only need `ddmap` and know nothing about windows or the network. Map data and coop must
stay independent of the interface.

## New tools

Ideas, to be decided with people who map:

- Reference layers that stay visible while editing

## Technical

- Testing on Linux and macOS

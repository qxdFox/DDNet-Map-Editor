# Roadmap

Everything a map contains is loaded, shown and saved again. These parts are still missing.

## Testing maps inside of the editor

Playing the map that is being edited, without starting DDNet: editor, local server and client in one,
with DDNet's physics but without its network protocol.

Done, for playing alone:

- `crates/physics`: everything a map can do to tees, with all weapons and entities. It is a port of
  DDNet's own code with exactly the same results. Teero's fast physics cannot be used as they have
  no license.
- `crates/client`: the player's own DDNet settings and binds, which are only read, the commands, the
  dummy and fast input
- `crates/app/src/play.rs`: tees, the hook line, emotes, a free camera and keys for testing. The
  console is in `console.rs` and also works while editing.

Still missing:

- Playing together in coop is required: everybody in a session can join a test and plays on the
  current map. The host's editor runs the physics for all of them.
- Showing hitboxes, which can be turned on and off: an outlined, mostly transparent circle around tees,
  pickups, projectiles and other entities, with the sizes that the physics use
- Alone, inputs go straight into the physics without any network. In coop they need a small UDP
  channel next to the TCP connection for editing, where one lost packet would hold up all others.
  Only the host has to forward it, with the same port number as for TCP.
  It should also work through the relay.

Not needed: skins, scoreboard, kill messages and other things that only make the game look nicer.

The physics only need `ddmap` and know nothing about windows or the network. Map data and coop must
stay independent of the interface.

## New tools

Ideas, to be decided with people who map:

- Reference layers that stay visible while editing

## Technical

- Testing on Linux and macOS

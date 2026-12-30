# Roadmap

Everything a map contains is loaded, shown and saved again. These parts are still missing.

## Testing maps inside of the editor

Playing the map that is being edited, without starting DDNet: editor, local server and client in one,
with DDNet's physics but without its network protocol.

Done: a tee to play with, in `crates/app/src/play.rs`. And in `crates/physics`: movement, the hook, tees touching each other, and all tiles that work without weapons.
It is a port of DDNet's own code with exactly the same results. Teero's fast physics cannot be used
as they have no license.

- The rest of the physics: weapons, and entities like lasers and draggers
- The binds from the player's own DDNet settings, which are only read. So far the keys are fixed, and
  only the speed of the mouse comes from there.
- Client commands: `bind`, `exec`, `toggle`, `+toggle` and whatever else common binds need
- All dummy features: switching, copying moves, hammerfly, deepfly and so on
- A console like in DDNet, which also works while editing
- Hookline, and switching between the entities and the default view
- Playing together in coop is required: everybody in a session can join a test and plays on the
  current map. The host's editor runs the physics for all of them.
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

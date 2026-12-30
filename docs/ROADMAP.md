# Roadmap

Everything a map contains is loaded, shown and saved again. These parts are still missing.

## Testing maps inside of the editor

For later, after the editor itself is complete. Playing the map that is being edited, without
starting DDNet: editor, local server and client in one, with DDNet's physics but without its
network protocol.

- DDNet's physics for all tiles, with fixed ticks and the same results as the game. Open question:
  whether the fast physics by Teero can be used (license, language, how complete it is).
- Input like in the client, with the binds from the player's own DDNet settings, which are only read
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
- A simple chat in coop, at the bottom left of the map or opened

Not needed: skins, scoreboard, kill messages and other things that only make the game look nicer.

What this means for the code until then: the physics become a crate of their own next to `session`,
which only needs `ddmap` and knows nothing about windows or the network. Map data and coop must
stay independent of the interface.

## New tools

Ideas, to be decided with people who map:

- Reference layers that stay visible while editing
- Checks before release: missing start or finish, unused images, teleporters without exit
- Restoring autosaves from within the editor

## Technical

- Testing on Linux and macOS

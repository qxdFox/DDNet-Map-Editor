# Roadmap

Everything a map contains is loaded, shown (except sounds) and saved again. These parts cannot be
edited yet.

## Missing compared to DDNet's editor

In the suggested order:

1. Envelopes: the editor at the bottom and new points
2. Automapper, with DDNet's rule files
3. Server settings and map details (author, version, credits, license)
4. Removing, replacing and embedding images
5. Sounds: list, sources and playback
6. Moving layers to other groups by dragging, selecting several layers
7. Game tiles from the tiles of a layer ("Construct"), next free number (Ctrl+F)
8. Appending maps, tile explanations, other entity tilesets

## Coop

- Encryption
- Read-only guests, and removing somebody
- Reconnecting after the connection was lost
- Following somebody's view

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
- Playing together in coop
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
- Uploading big layers in parts, so that opening them does not block the window
- Less memory for layers that are mostly empty

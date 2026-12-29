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
- Chat, and following somebody's view

## New tools

Ideas, to be decided with people who map:

- Reference layers that stay visible while editing
- Checks before release: missing start or finish, unused images, teleporters without exit
- Restoring autosaves from within the editor

## Technical

- Testing on Linux and macOS
- Uploading big layers in parts, so that opening them does not block the window
- Less memory for layers that are mostly empty

# DDNet Map Editor

A standalone map editor for [DDNet](https://ddnet.org) that looks and works like the one in the
client, but stays fast on big maps and lets several people edit one map together.

It is an early version: see [what is missing](docs/ROADMAP.md) before using it for real work, and
keep a copy of your maps.

## Running it

With [Rust](https://rustup.rs) 1.87 or newer:

    cargo run --release -p ddnet-map-editor

Maps can be passed as arguments, dropped into the window, or opened with Ctrl+O. Each one gets its
own tab. The brush stays the same in all tabs, to copy tiles and quads between maps.
Only Windows has been tested so far.

## Controls

These are the default keys. They can be changed under **Settings > More settings > Keybinds**.

| Input | Action |
|---|---|
| Left mouse button | Pick up tiles as a brush, then paint with it |
| Right mouse button | Clear the brush |
| Shift + drag | Fill an area with the brush, or clear it without one |
| B, L, U, O, F, G | Brush, line, rectangle, ellipse, freehand and bucket. With a brush they draw their shape, without one they select it. U or O again: only the outline. Alt (hold): straight line, square or circle |
| Space (hold) | Pick tiles from the tileset. On a layer with quads: show its whole image |
| Ctrl + left or middle mouse button | Move the view (with Shift: the editor offset) |
| Wheel, `+`, `-`, Home, WASD | Zoom and move |
| Ctrl + right click | Select the layer under the mouse, and with every further click the one below |
| N, M, R, T | Flip and rotate the brush |
| Ctrl + 1–0, 1–0 | Store and recall a brush |
| Shift + wheel | Change the number of tele, switch and tune tiles, or the angle of speedups |
| Ctrl + A | Add everything of another map |
| Ctrl + U | Allow tiles that DDNet does not use in the physics layers |
| Alt (hold) | Move the brush in a straight line |
| F5 or Ctrl + Shift + E | Test the map |
| F11 | Fullscreen |
| F1 | Open the DDNet Wiki page about mapping |
| Ctrl + T | Show the values of new tele, switch, tune and speedup tiles |
| Shift + Ctrl + I | Tile numbers in hexadecimal |
| Shift + Ctrl + C | Pick a color from the screen; Shift + left click on a color button inserts it, Shift + right click copies its color |
| Ctrl + P | Find an action by typing a part of its name |
| Ctrl + Space | Keep the tile picker open |
| Ctrl + F | Search in the list of layers, images or sounds. With a brush of tele, switch or tune tiles: give them numbers that are not used yet |
| Ctrl + click, Shift + click, Shift + Up or Down | In the list of images or sounds: select several, for example to export or remove them together |
| Ctrl + Z, Ctrl + Y | Undo, redo |
| Ctrl + S, Shift + Ctrl + S, Ctrl + O, Ctrl + N | Save, save as, open, new |
| Shift + Ctrl + Alt + S | Save a copy, and keep working on the old file |
| Ctrl + H, M, G, I, D | High detail, animation, grid, tile numbers, destructive brush |
| Shift + G | Show or hide the physics layers, like **Design** at the top right. **Game** shows only them, and the note next to it hides the sound layers. |
| Up, Down | Select another layer |
| Ctrl + Tab, Shift + Ctrl + Tab | Go to the next or previous map |
| Ctrl + F4, or middle click on a tab | Close the map |
| Tab | Hide the interface |
| Shift + Ctrl + D | Show FPS, frame times and other debug information |

Right click groups and layers for their options. Right click an eye to show only that one.

Ctrl + T on a tile layer with the image of a font starts text mode, where the keyboard writes with its tiles
until Escape is pressed. A click moves the cursor, and Ctrl + V inserts copied text.

**Settings > Preview quad envelopes** shows the ways of moving quads when their layer is selected. Their points
can be dragged on the map, and with Ctrl they are rotated. The white dots have the same time between them, so they are far apart where it is fast.
**Show ingame entities** draws weapons, shields, flags
and doors as they look in the game.

The round button next to play (Ctrl + R) is for **recording** movements: choose a time in the envelope editor, and
drag a quad of the selected layer to where it should be then. Its envelope gets a point for that, or a new one if there
is none yet. Dragging a corner or pressing R rotates it, and a right click has the exact values and the color at that time.

On quads layers:

| Input | Action |
|---|---|
| Ctrl + Q | Add a quad at the mouse |
| Drag a pivot (green) | Move the quad; with Shift only the pivot |
| Drag a corner (red) | Move the corner; with Shift the texture |
| Shift during a drag | Move along one axis |
| Alt during a drag or while scaling | Ignore the grid |
| Click, Shift + click, Shift + drag | Select one or several quads or corners |
| Drag on a free spot | Pick up quads as a brush, to place copies |
| R, E | Rotate or scale the selected quads until the next click; right click cancels. With the grid on, scaling snaps an edge to it |
| Right click | Options of the quad or corner |
| Shift + right click a pivot | Delete the selected quads |

In the envelope editor (**Envelopes** at the bottom), **Motion** inserts ready-made motions like circles, swings and
fades, which are normal points that can be changed afterwards. They only replace what they are about, so a circle can
also spin. **Timing** has the length, constant speed, reversing and mirroring. With **Seamless loop** there, an envelope
gets a way back to its start, and its first and last point stay the same.

The mouse and keys there:

| Input | Action |
|---|---|
| Double click | Add a point |
| Drag a point | Change its value and time; with Shift in one direction, with Ctrl slower |
| Alt during a drag | Do not snap to the grid, to other points and to the current time |
| Click or drag at the times at the bottom | Go to that time |
| Ctrl + C, Ctrl + V | Copy the selected points, and insert them where the mouse is, also in other envelopes and maps |
| Delete | Delete the selected points |
| Click, Shift + click, drag on a free spot | Select one or several points |
| S | Scale the selected points until the next click; with Shift their times, with Alt from their middle |
| Right click | Options of the point, or of the curve between two points |
| Shift + right click | Delete the point |
| Wheel, Shift + wheel | Zoom horizontally or vertically |
| Middle mouse button, or Ctrl + left | Move the view |

With **Drag points freely** turned off in the settings, points move as in DDNet: only their value changes, or
their time with Shift.

Automapper rules are chosen in the options of a tile layer. Rule files in `editor/automap` of DDNet's
own folder are used as well, and changes to them are noticed while the editor is open. **Create rules**
in the list of rules opens the [DDNet Automap Creator](https://imilchshake.github.io/ddnet-automap-creator/),
a separate project by iMilchshake that helps with writing such files.

**Server settings** at the bottom lists the commands of the map. While typing one, Tab completes it
(Ctrl+Space shows everything that fits), Enter adds it or replaces the one about the same thing,
Alt+Enter changes the selected one, and Alt+Up and Alt+Down move it. Author, version, credits and
license are under **File > Map details**.

The options of an image open with a right click in the list of images: embedding, importing again,
replacing, removing and exporting it. Unused images are blue, and red ones should be embedded.

A click on a color opens its popup, with numbers as RGB, HSV or HSL and the color as text (RRGGBBAA). The
field with two colors shows the one from before and the new one, and a click on it goes back.

The search above the lists finds images and sounds by name, and layers also by their group, type, image or
sound. Up and Down select a result, and Escape or the X shows everything again. Layers and groups cannot be
moved while searching.

Layers and groups are moved by dragging them in the list. Shift selects several layers or groups, which are then
painted, moved and edited together. They can be in different groups if these have the same parallax, as
others would only be at the same place until the view moves.

While picking tiles of a physics layer, the bar at the bottom explains the one under the mouse. The tiles for
other games, such as FNG, are under **Settings > Entities**.

**Tools > Check map** lists what is probably forgotten or wrong before a map is released: a missing spawn, start
or finish, teleporters without an exit, images that are not embedded, and things that are unused. A click goes
to the place.

**Game tiles** in the options of a tile layer makes game tiles out of its tiles, and can keep both the same
while painting. This needs a group that moves together with the game.

Sounds work the same way as images in their own list, where the selected one can be played (Space). In a sound
layer, Ctrl+Q adds a source. Sources are dragged with the left mouse button, and a right click opens
their options.

Unsaved changes are written to `auto` in the editor's data folder every five minutes
(`%APPDATA%\DDNet Map Editor` on Windows), with the last ten kept for each map.
**File > Autosaves** lists them. They open in a new tab and have to be saved as a file of their own.

**Settings > More settings** has dark mode, the size of the interface, how fast the view zooms and moves,
whether it zooms to the cursor or into the middle of the screen (as in DDNet),
autosaves, opening the last maps at the start, the name and port for coop, and all keybinds. Each action can
have two keys, and those that are used twice are red. Everything is remembered in `settings.cfg` in the data
folder. At the first start, the name is taken from DDNet's own settings, which are only read.

**Show FPS and frame times** there shows how fast the editor draws. "1% low" are the frames per second during
the slowest hundredth of the last second. In the graph, each bar is a frame: blue is the time the editor needed
for it, and the rest is waiting for the next one.

## Testing the map

**Test** in the toolbar, F5 or Ctrl + Shift + E puts a tee on the map at one of its spawn points. Without any, it starts
in the middle of the view. The test shows either the design of the map or its entities, and the slider in the menu
blends between them. Layers of the design that are hidden in the editor stay hidden.
The entities have the numbers of teleporters, switches and speedups, unless your DDNet has them turned off.

The keys are those of your DDNet, with all binds from your settings and the files that they run with `exec`. The
editor only reads these files. The dummy, `toggle` and `+toggle`, the hook line, the emote wheel, the zoom and most other
commands and settings that change how you play are there. Fast input works as in Entity Client, both classic and flux
(`ec_fast_input`, `ec_fast_input_mode`, `ec_fast_input_amount`, `ec_flux_input_amount`).

| Input | Action |
|---|---|
| Escape | Menu with Continue, Respawn, Connect dummy, Settings and Back to editor |
| F5 or Ctrl + Shift + E | Back to editing |
| Page Up | Map design or entities, if the key does nothing in your DDNet |
| Your key for the console, or Shift + F1 while editing | DDNet's console, where Tab and Shift + Tab go through the names that fit. `echo` and `message` have the color of `cl_message_client_color` and codes like `&35` |
| Your keys for the chat | Chat, where practice commands like `/tc`, `/r`, `/weapons` or `/solo` always work |
| `/spec` or `/pause` | Free camera, moved with the mouse. `/tc` teleports the tee there. |
| Middle mouse button or right Shift (hold) in the free camera | Choose whom to spectate, as your DDNet binds for `+spectate` |
| Left click in the free camera | Follow the closest tee, or stop following |

Under Settings, **More settings**, there are keys for testing without any command, like teleporting yourself or the dummy
to the cursor, invincibility, and endless hook. You choose the keys, as none are set at first. They come before your DDNet binds.
They also work while Ctrl, Shift or Alt is held for something else.

While you edit, the game goes on without keys. Hold the right mouse button on the map, with nothing in the brush, to
carry your tee, and let go to drop it, or throw it while the mouse moves. It falls, freezes and reacts to what you change.
**Test** continues exactly there, with the same weapon and aim. In coop it is the tee that everybody plays with, so the
others can hook and hammer it while you edit.

What can be known before the host answers is shown at once: your movement, ninja, weapons, freeze, sounds and effects.

The test looks like your game: weapons, particles, HUD, emoticons and entities are those that you have chosen as assets
in DDNet, which are only read. The sounds are those of DDNet, or your own from its `audio` folder, as loud as in your DDNet settings (`snd_enable`,
`snd_volume`, `snd_game_volume`).

Movement, weapons, and entities like lasers and draggers work exactly like in DDNet.

### Moving tiles

Quads can act like tiles, as on FoxNet. This needs `sv_moving_tiles 1` (or `sv_kog_qquads_enable 1`) in the server
settings, and quad layers with exactly these names:

| Layer | Its quads |
|---|---|
| `QFr`, `QUnFr` | Freeze and unfreeze |
| `QHook`, `QUnHook` | Are solid and carry tees, hookable or not |
| `QStopa` | Push tees out |
| `QCfrm` | Teleport to the last tele checkpoint |
| `QDeath` | Kill |

`sv_quad_solid_smooth 1` gives `QHook` and `QUnHook` better physics: tees move with them in every direction, walk on
slopes, stand on thin ones, and are never pushed through tiles. It is off by default, as older maps were made without it.

`sv_moving_tiles_stop_time`, `sv_qstopa_gives_dj`, `sv_quad_freeze_path` and `sv_quad_solid_box` work as well. The
animations follow the time of the game then, so what you see is where the quads are. The entities show these quads too,
even those that are invisible in the design. **Tools > Check map** finds wrong names and a missing setting.

In coop, everybody who tests the map plays together: you see, hook and hammer each other, with names, emotes and the
chat. Others can go on mapping meanwhile: you see their cursors, with names when you
stand still, and what they change gets into the test. Those who go on mapping see the
tees of those who test, with their hooks and shots. Changes of the ground count a moment later, at the same time for
all testers, so that no tee jumps because of ping. It uses the same connection as mapping, and also UDP on
the same port if that is possible. If the connection is lost, your test goes on alone.

**Settings** in that menu, or **More settings > Testing** and **Prediction**, can show the hitboxes of pickups: a tee gets
them when its middle is inside the circle. They can also show who has the strong hook (`cl_nameplates_strong`), and the
ping of others next to their names. There you also choose what the HUD shows, the sounds, antiping with its
smoothing, and fast input. They start with the values from your DDNet settings. What you change there is only used in the
editor, and your DDNet files are never written. Ctrl + F in that window searches the keybinds.

## Mapping together

One person opens the map, clicks **Coop** and hosts it. The others enter that person's address and
join. For connections over the internet, the host has to forward the port (TCP, 8404 unless
changed, and for smoother tests also UDP). The others receive the map from the host. Everyone has their own undo history, which never reverts what
somebody else has painted since.

- Only the map that was shown when you started hosting is shared. Its tab has a green line. You can
  work on your other maps meanwhile, which nobody else sees. Joining opens the map in a new tab.
- You see the cursors of the others, their brush, what they select, and the tiles they have just
  changed. Dots in the layer list show who works on which layer.
- The host can go to the tab of another map and click **Share this map** in the Coop window. Everybody stays and gets
  it in a new tab, and the map from before stays open.
- Three dots next to a tee mean that its player writes something, and a dashed circle that they look around with `/spec`.
- Bars at the edge of the map show in the colors of the others where they are: their tee while they test, or their cursor.
- Click a name in the Coop window to go there. The eye next to it follows somebody, so you see the same
  until you move or zoom the view yourself.
- Enter opens the chat at the bottom left of the map, and sends what you wrote. New messages stay there for 16
  seconds, and the open chat also has older ones.
- What only changes your view is not shared, such as hidden layers, collapsed groups, the grid and high detail.
- Set a password when hosting: whoever can connect can edit everything, unless you turn off **Guests
  can edit**. The pencil next to a name changes this for one person. Those who only watch can still
  save the map for themselves.
- The host can lock the session with **Locked**. Whoever is new has to wait then until the host lets them in, and gets
  nothing of the map before. **[!2]** in the Coop button means that two people are waiting. Unlocking lets
  in everybody who waits. Those who only lost the connection do not have to ask again.
- The host can remove somebody with the X next to the name. Nobody can join from that address then, until the host allows it again
  or stops hosting. The same happens to those who are declined.
- Connections are encrypted, and the password is never sent. Without a password, nobody can listen in
  either, but anyone can join, and somebody who controls the network in between could pretend to be the
  host.
- If nobody can forward a port, or you do not want to share your IP address, choose **Relay** when
  hosting. This needs the address and password (**Relay key**) of a [relay](docs/RELAY.md) that somebody runs. **Copy
  invite** then copies what the others enter to join. They need the password of your session, but not the
  one of the relay. Hosting through a relay always needs a password, so that the relay cannot read the map.
  With **Remember**, the relay key is kept in the password store of your system: the Credential Manager of
  Windows, the keychain of macOS, or GNOME Keyring, KWallet and the like on Linux.
- **Test over UDP** keeps testing together smooth when the connection loses packets. The host and the guest both
  need it on, and a host without a relay has to forward the port for UDP as well. If UDP does not work, everything
  goes over TCP as before. Guests see **UDP** next to their ping when it works.
- Everybody needs the same version of the editor.
- The map is saved wherever somebody saves it. The session ends when the host leaves.
- When the connection breaks, the editor joins again by itself. You can go on editing meanwhile, and the
  others get those changes afterwards. Where both have changed the same tiles, yours replace theirs.
- The host's editor records every change. **History** in the Coop window lists who has changed what
  and when. Click a line to see the map as it was then, in a tab of its own. The host can restore the whole
  map from there, or revert only what one person has done since. Both can be undone. To bring back just one
  area, copy it from that tab with the brush.
- The history is also written to a file while you host, so it is still there after a crash. The newest 20 are
  kept in the folder `history` next to the autosaves. **Open older** shows them, but only in the
  version of the editor that made them, or one that still works together with it.

## Development

[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) explains how the code is organised.

    cargo test --workspace
    cargo run --release -p ddmap --example check_maps -- path/to/maps

The second command loads and saves all maps of a folder in memory and compares the results. It
never writes to them.

Every push to `main` and every pull request is built and tested on Windows, macOS and Linux
([build.yml](.github/workflows/build.yml)). The built editors can be downloaded from the run on GitHub.

## Credits

The physics in `crates/physics` are a port of DDNet's code, under the same license as the files in
`assets`. These are from DDNet, see [LICENSE-ddnet.txt](assets/LICENSE-ddnet.txt); its fonts
have licenses of their own. The skin `default` is by Magnus Auvinen (zlib license), and `x_ninja` and `x_spec` are
from DDNet's skins ([CC-BY-SA 3.0](https://creativecommons.org/licenses/by-sa/3.0/)). The sounds in `assets/audio`
are from DDNet as well, unchanged and under the same CC-BY-SA 3.0. The behaviour of the editor and the map format follow DDNet's source
code.

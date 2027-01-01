# Architecture

| Crate | Purpose |
|---|---|
| `crates/ddmap` | The map model and reading and writing `.map` files. Knows nothing about editing. |
| `crates/session` | Editing: operations, undo, brushes, and the coop server and client. Has no user interface, so all of it can be tested. |
| `crates/client` | What DDNet's client does with keys and commands: settings, binds, the console, the dummy and fast input. Knows nothing about windows, so all of it can be tested. |
| `crates/physics` | DDNet's physics, to test maps in the editor ([play.rs](../crates/app/src/play.rs)). A port of its code that gives the same results to the last bit, which [a test](../crates/physics/reference/README.md) checks. |
| `crates/relay` | A small program that runs the relay for coop on a server. |
| `crates/app` | The window: renderer, panels, mouse and keyboard. |

For C++ programmers: a crate is roughly a library with its own build target, and `Cargo.toml` takes
the place of CMake.

## Every change is an `Op`

Nothing changes the map directly. All edits are values of the enum `Op`
([op.rs](../crates/session/src/op.rs)), and applying one returns the `Op` that reverts it. Three
features follow from that:

- **Undo** stores the reverting operations.
- **Coop** sends operations over the network.
- **Rendering** knows what changed and uploads only that.

A new editing feature should therefore start with a new `Op`, or an existing one, and gets undo and
coop with it. Groups, layers, images and quads are referred to by an `Id` that never changes, as indices
would shift when somebody else inserts a layer.

Each open map is a `Document` ([documents.rs](../crates/app/src/documents.rs)) with its own session,
view and graphics card data, so switching tabs uploads nothing. Coop belongs to one document, which
keeps receiving edits while another one is shown.

Dragging quads ([quads.rs](../crates/app/src/quads.rs)) makes an edit per frame. `Session` joins
them into one step for undo, and sends the newest position about 33 times per second.

## Coop

The host's editor runs a server thread and is itself a client of it. The server puts operations in
one order and sends them to everybody. Clients show their own edits at once; when an operation of
somebody else arrives first, they revert their unconfirmed edits, apply the other one, and redo
theirs. So everybody ends up with the same map, which
[editing.rs](../crates/session/tests/editing.rs) checks with random edits.

The others also get the position of the mouse about 33 times per second, what it is doing, and the
brush. [smooth.rs](../crates/app/src/smooth.rs) plays the positions back with the timing of the
sender, a little in the past, depending on how uneven the connection is. Edits are
sent at once, but those of others wait in a queue for as long as their cursor is behind, so that both are
seen at the same place. All of them keep their order, which is no different from a slower connection.

When the connection is lost, local edits stay pending and the client connects again. The server knows
the number of the last edit it got from everybody who left, and sends it together with the map. Only
the pending edits after it are applied again and sent, so none is lost or done twice. A server that is
stopped says so, and then nobody tries to come back.

Connections are encrypted ([secure.rs](../crates/session/src/secure.rs)). SPAKE2 turns the password into
a new key for each connection without sending it, and ChaCha20-Poly1305 encrypts everything after that.
Only the version number and the exchange of keys are readable.

While the session is locked, the server keeps those who are new apart from the others and only answers
`Waiting`, until the host decides. The server decides who can edit. It answers edits of those who can only watch with a refusal, and their
editor takes them back. Only the hosting editor can change this or remove somebody, as it calls the
server directly. There are no messages for it that others could send.

A map can also be hosted through a relay ([relay.rs](../crates/session/src/relay.rs)). The host keeps one
connection to it, which is encrypted with the relay's password, and gets a code. For each guest who
connects with this code, the relay asks the host for another connection and copies bytes between the two.
All of the above then happens inside of that, so the relay is no part of it and can stay the same when
the messages change. As the host does not see addresses then, the relay sends a number for each that is only
the same within a session, which is enough to keep out those who were removed
([relay_host.rs](../crates/session/src/relay_host.rs)).

The server also records all operations in their order, with who made them and when
([history.rs](../crates/session/src/history.rs)). An earlier state is made by applying them again, starting
from one of the snapshots in between, which share all unchanged tiles. To restore one,
[diff.rs](../crates/session/src/diff.rs) compares it to the current map and makes operations out of the
differences. These are done like any other edit, so the others and undo need nothing special. New things in
`Map` have to be added to `diff` as well. The files contain operations as they are sent, so they depend on
their own version number, `HISTORY_FORMAT`.

Tests can make a connection slower with the feature `fake-ping` of the `session` crate, which delays both
directions unevenly. Only the tests of that crate turn it on, so it is not in the editor.

While testing together, steps and inputs also go over UDP ([udp.rs](../crates/session/src/udp.rs)). There is no
switching between the two: TCP still has everything, each datagram repeats the last few steps or inputs, and
whatever arrives first counts. So lost packets hold up nothing, and blocked UDP changes nothing. Datagrams
have keys of their own from the same exchange. The relay passes them on like the rest and only replaces the
number in front, which tells it whose they are.

Messages are compressed `postcard` structures over TCP
([net.rs](../crates/session/src/net.rs)). Equal tiles in a row are sent
once with their number ([runs.rs](../crates/ddmap/src/runs.rs)), as big maps have over 250 million. There is no compatibility between versions yet.

## Performance

- A tile layer is one rectangle on the GPU. Its tiles are in a texture, and the shader looks up
  which one belongs to a pixel ([shader.wgsl](../crates/app/src/shader.wgsl)). The cost of drawing
  depends on the visible pixels, not on the size of the layer.
- Painting updates only the affected part of that texture.
- The tiles of a layer are shared between copies of a map (`Arc`) until one of them is edited. This
  makes saving in the background cheap.
- Files are read, compressed and decompressed on several threads, away from the interface.
- The window is drawn all the time and without vsync, like DDNet, instead of only after changes:
  irregular frames make G-Sync and FreeSync monitors flicker, and waiting for vsync blocks Windows
  while the window is moved ([pace.rs](../crates/app/src/pace.rs)). It aims for 480 frames per
  second, 120 without focus and 10 when minimized.

Measured on one Windows computer at 1280x720 without vsync, average time per frame:

| Map | Tiles | Default zoom | Zoomed out |
|---|---|---|---|
| PaulaBoss | 75 thousand | 2.9 ms | 2.5 ms |
| Celeste | 117 million | 2.6 ms | 2.4 ms |
| Abyss | 177 million | 1.6 ms | 1.4 ms |

DDNet's editor has not been measured the same way, so these are not a comparison. Opening Abyss
still blocks the window for about 1.6 seconds, while its tiles are copied to the GPU.

## Testing a map together

The server plays the game itself, 50 ticks per second ([arena.rs](../crates/session/src/arena.rs)). It sends what
decides about each tick, which are the changed inputs and the commands, and everybody computes the same game from
that. Those who join get the whole game once. Every second, a checksum tells whether a copy is still the same, and
otherwise it is sent again.

Edits get into the game in the same tick for everybody ([next_map.rs](../crates/physics/src/next_map.rs)). The server
chooses a tick that is far enough ahead for the slowest tester to learn about it in time, and says that the map as it
is at this point of the messages counts from then on. So what is tried out ahead is right as well, and nobody's tee
jumps when the ground changes. The map is read in the background, and only if something changed that matters for tees.

Inputs are sent for a tick in the future, early enough to arrive in time. Until then, each editor tries out what will
happen with them, so the own tee reacts at once ([together.rs](../crates/app/src/play/together.rs)). Fast input
does the same for a few ticks more.

The moving tiles of FoxNet are not from DDNet: [quads.rs](../crates/physics/src/quads.rs) knows where the quads are in a
tick, and [zones.rs](../crates/physics/src/zones.rs) what they do to tees. Their places only depend on the tick, so
they are not sent. [solids.rs](../crates/physics/src/solids.rs) has the better physics for solid quads. It is
the same code as `quad_solids.cpp` in FoxNet, so a change always has to be made in both. Maps without moving tiles take
the same path through the code as before.

Everybody else in the session only gets what can be seen of the game ([seen.rs](../crates/physics/src/seen.rs)), 25
times per second, so that mapping stays fast. [watched.rs](../crates/app/src/watched.rs) draws the tees from that, a
moment later to move evenly, at the place of the game layer in the map.

With antiping, others are shown in the tick of the own tee as well, although their keys are not known yet
([together.rs](../crates/app/src/play/together.rs) decides who). The smoothing
([smoothing.rs](../crates/app/src/play/smoothing.rs)) is the one of Entity Client: the last prediction is continued with
the own keys and compared to the new one. The more they differ, the closer to its last known place a tee is shown, until
it gets certain again. Unlike there, tees also glide to the new place, and never through walls. The settings are DDNet's,
and what was changed in the editor is in `settings.cfg` in lines that start with `ddnet`.

## Testing the window

With the feature `script`, the editor plays back mouse and keyboard input from a file and saves
screenshots. The commands are listed in [script.rs](../crates/app/src/script.rs).

    DDMAP_SCRIPT=test.txt cargo run --release -p ddnet-map-editor --features script -- some.map

Such builds host coop only on the own computer.

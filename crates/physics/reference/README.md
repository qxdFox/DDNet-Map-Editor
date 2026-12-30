# Comparing the physics with DDNet

## Movement

`movement.cpp` moves tees through random maps with DDNet's own code. It prints one hash per map, which
are stored in `../tests/movement.txt`. The test `reference.rs` does the same with the port in Rust and
has to get the same hashes. The test needs neither DDNet nor a C++ compiler.

The hashes only have to be made again when `movement.cpp` or DDNet's physics change. This needs
DDNet's source code, which has been built once (for `generated/protocol.h`), and Clang on Windows. In
Git Bash, in the folder `crates/physics`, with `D` as DDNet's folder and `B` as its build folder:

    clang++ -std=c++20 -O2 -w -DCONF_FAMILY_WINDOWS -Ireference/shim -I$D/src -I$B/src \
        reference/movement.cpp $D/src/game/{gamecore,collision,teamscore,prng}.cpp -o movement.exe
    ./movement.exe | tr -d '\r' > tests/movement.txt

If a map is different, `movement.exe 12` prints every tick of map 12, and so does the test with
`DDNET_WATCH=12 cargo test -p physics -- --nocapture`.

## Whole games

`tiles.cpp` does the same for everything that `tests/tiles.rs` checks: freeze, teleporters, switches,
weapons, lasers, draggers and so on. It runs DDNet's complete server without a network. The test itself makes up the
maps and the input, so nothing has to be written twice:

    mkdir -p cases/maps
    DDNET_WRITE=cases cargo test -p physics --test tiles
    for i in $(seq 0 99); do ./tiles.exe cases $i | tail -1; done | tr -d '\r' > tests/tiles.txt

Add `watch` behind the number to see every tick. `tiles.exe` is DDNet's target `game-server` with
`tiles.cpp` in place of `src/engine/server/main.cpp`. So build that target outside of DDNet's folder
(with `-DCLIENT=OFF`), and then compile and link once more with the commands that
`ninja -t commands game-server` prints, changed that way.

The hashes are from DDNet's commit `c3e2af0f4c56`.

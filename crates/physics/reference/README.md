# Comparing the physics with DDNet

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

The hashes are from DDNet's commit `c3e2af0f4c56`.

#!/bin/sh
# Download public BBC Micro test discs into testdata/ext/ (git-ignored). Nothing here is committed:
# the discs come from jsbeeb (GPL-3.0) and Tom Seddon's test repositories, so they stay out of this
# MIT/Apache repository. Files are pinned to a jsbeeb commit and checked against SHA-256.
set -eu
SHA=8444206c5a716baa65f8908a3c6d11b8f8b98e09
BASE="https://raw.githubusercontent.com/mattgodbolt/jsbeeb/$SHA"
DIR="$(cd "$(dirname "$0")/.." && pwd)/testdata/ext"
mkdir -p "$DIR"

fetch() { # path-in-jsbeeb-repo  filename  sha256
    fetch_url "$BASE/$1" "$2" "$3"
}

fetch_url() { # url  filename  sha256
    out="$DIR/$2"
    if [ -f "$out" ] && [ "$(shasum -a 256 "$out" | cut -d' ' -f1)" = "$3" ]; then
        echo "ok      $2"; return
    fi
    curl -fsSL "$1" -o "$out.part"
    got="$(shasum -a 256 "$out.part" | cut -d' ' -f1)"
    if [ "$got" != "$3" ]; then rm -f "$out.part"; echo "BAD SHA $2 ($got)" >&2; exit 1; fi
    mv "$out.part" "$out"; echo "fetched $2"
}

fetch public/discs/beeb_6502_timing_tests.ssd beeb_6502_timing_tests.ssd 09f05c8ab1cf08cc974fa4129be963f23224bfb746f2ca0d911466b69b6960c0
fetch public/discs/Irq-Timing.ssd Irq-Timing.ssd dd7304d8b298a4296c2088d93c288e286f7e4c4a74df45baa39cedcdeca65135
fetch public/discs/TestTimings.ssd TestTimings.ssd 69e8c8614c70a4fce0268919146e9dee852b285a12338961183e224a43d81f5e
fetch public/discs/RmwX.ssd RmwX.ssd bcae56f8d41454923a7f9a474953a7ecbca7226e3cbba9e47dfe2c209331b5d3
fetch public/discs/rdaddr-race.ssd rdaddr-race.ssd 8b3d6a79a427f09d7b50bd6c40c156bdc70bdd803685c01e8a6617529223280b
fetch public/discs/bcdtest.ssd bcdtest.ssd a0c078210aedd3763fc67995f14a8cd03edc037cdb2d78ce99cfc9857f12d3c7
fetch tests/hardware/crtc-interlace/interlace-restarts.ssd interlace-restarts.ssd 443db399d4f06f5a30d17e871af2755302c8b7a199cdff61662bf646b4c1e3c3
fetch tests/hardware/teletext/teletext-tests.ssd teletext-tests.ssd 28c83fbaeaa0b8a0891659ca15155483b1c1ed1551b56767c9ebf64de465244d
# What jsbeeb expects TestTimings to print (its own regression data; origin not stated).
fetch tests/integration/TestTimingsResults TestTimingsResults bf422160f4034d4fd08f7ebcb2c8b7dac1d032094d36ca04f59be6daf2409e99
# The scarybeasts VIA tests (BASIC programs with real-BBC results inside), parsed by tests/timing.rs.
fetch tests/integration/via.js via.js 75531504a7bef76708bab5a81c55e51df63e1aa45bb3ff2d8275a96e05d6bb51
# dp111's 6502 timing discs (the jsbeeb suite runs these too); GPL-3.0.
DP="https://raw.githubusercontent.com/dp111/6502Timing/2cb005d7c04eee011c43e0954d9243dcfc4f5ffb"
fetch_url "$DP/6502timing.ssd" 6502timing.ssd c69941c5e607b8d3954b6f5e2006dd6790a61d2fc5a4abc8f5eda66be12f887c
fetch_url "$DP/6502timing1M.ssd" 6502timing1M.ssd 2824451d75d8a84109204ee3b6ebdc1d40b3e827200aae75fb892f5cfcc9b48c

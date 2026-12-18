# third_party

`6845-tests/`: Tom Seddon's [6845-tests](https://github.com/tom-seddon/6845-tests) (GPL-3.0, see `COPYING`),
copied at commit `master` as of 2026-12-18 together with the three Python scripts its Makefile needs
(`tools/shellcmd.py` from tom-seddon/shellcmd.py, `tools/prg2bbc.py` and `tools/ssd_create.py` from tom-seddon/beeb),
which I ported from Python 2 to Python 3 (and `shellcmd.py rm-file` no longer fails on a missing file, which broke `make ssds` on a fresh checkout). Built with `make` and `make ssds` (needs `64tass`; `PYTHON=python3` by
default); 18 of the 19 discs come out byte-identical to the author's prebuilt ones (`cursor_reset_2` differs, probably
because the upstream disc was built from older source). The photographs, 64tass binary and manual are not copied.

This code is GPL-3.0 and sits in a repository whose own code is MIT OR Apache-2.0. It is kept here only for the owner's
convenience for now; decide whether it stays before this repository is made public or released.

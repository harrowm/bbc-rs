# bbc-rs: notes for Claude

Cycle-accurate BBC Micro Model B emulator, headless-first. Licence GPL-2.0-only. CPU is `m6502` (crates.io; local `~/m6502`),
never put CPU code here. Layering: `ui` -> `machine` -> `m6502`. Sister projects: `~/atom-rs` (VIA/8271 source), `~/electron-rs`.
Plan: `plan.md`. Decisions: `docs/decisions.md`; unverified facts tagged *(verify)* in `docs/verify.md`.

## Commands
cargo is not on PATH: `export PATH="$HOME/.rustup/toolchains/stable-aarch64-apple-darwin/bin:$PATH"`
```sh
cargo test
cargo fmt --all --check && cargo clippy --all-targets -- -D warnings
```
ROMs in `roms/`, discs in `disks/`, tapes in `tapes/` (all git-ignored). Tests needing them print SKIPPED; `REQUIRE_TEST_DATA=1` fails them.

## Working agreements
- Commit locally as you go; push/tag/publish only when asked. No `cargo publish` without an explicit go-ahead.
- End commits with `Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>`; write messages with `git commit -F file`.
- Module doc comment on every file saying what hardware it models. They/them for people with unstated pronouns.
- Scratch work in the session scratchpad; `examples/zz_*.rs` are throwaway and git-ignored.

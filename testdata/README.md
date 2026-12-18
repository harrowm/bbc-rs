# Downloaded or generated test data (git-ignored)

## ext/ - public timing test discs

`scripts/fetch_testdata.sh` downloads (and SHA-256 checks) jsbeeb's timing discs and Tom Seddon's 6502
timing tests, pinned to a jsbeeb commit. They are GPL-3.0, so they are never committed. `tests/timing.rs`
runs them and skips when absent (`REQUIRE_TEST_DATA=1` makes that a failure).

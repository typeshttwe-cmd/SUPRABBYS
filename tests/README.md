# Tests

Unit tests are colocated in `backend/src/lib.rs` for CLI parsing, Waydroid and
ADB status handling, CPU metric deltas, profile parsing/persistence, and child
command errors. Run `cargo test --workspace`. No runtime integration test
changes system state; integration tests need explicit host runtime prerequisites.

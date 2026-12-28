// SPDX-License-Identifier: AGPL-3.0-or-later
use std::fs;
use std::sync::LazyLock;

static TEXTS: LazyLock<String> = LazyLock::new(|| {
    fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/made-up.txt")).unwrap()
});

/// A password that only the tests use, from `tests/made-up.txt`. In the code, nothing would tell it apart
/// from a real one that someone left there.
pub fn made_up(name: &str) -> &'static str {
    TEXTS
        .lines()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix(" = "))
        .unwrap_or_else(|| panic!("{name} isn't in made-up.txt"))
}

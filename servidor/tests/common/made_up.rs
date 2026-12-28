// SPDX-License-Identifier: AGPL-3.0-or-later
use std::fs;
use std::path::Path;
use std::sync::LazyLock;

static TEXTS: LazyLock<String> = LazyLock::new(|| {
    // The tests of servidor/http also use this one, from a folder further in.
    let folders = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors();
    let mut files = folders.map(|folder| folder.join("tests/made-up.txt"));
    fs::read_to_string(files.find(|file| file.exists()).unwrap()).unwrap()
});

/// A password that only the tests use, from `tests/made-up.txt`. In the code, nothing would tell it apart
/// from a real one that someone left there.
pub fn made_up(name: &str) -> &'static str {
    TEXTS
        .lines()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix(" = "))
        .unwrap_or_else(|| panic!("{name} isn't in made-up.txt"))
}

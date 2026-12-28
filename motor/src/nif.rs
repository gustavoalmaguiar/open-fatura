// SPDX-License-Identifier: Apache-2.0

/// Whether this looks like a Portuguese NIF: nine digits, with the right check digit at the end.
///
/// The law says that the last digit of the NIF of a person is a check digit (Decreto-Lei n.º 14/2013,
/// article 4(1)). The AT refuses some of its forms when it's wrong, but we found no official text
/// with the sum, and we haven't read the rule of companies (docs/duvidas-at.md, 6.13). So this can
/// only warn someone about a typing mistake. It never says
/// whether the NIF exists, and it doesn't look at the first digit, because the AT adds new ones.
pub fn is_likely_nif(text: &str) -> bool {
    let digits: Option<Vec<u32>> = text.chars().map(|digit| digit.to_digit(10)).collect();
    let Some([first @ .., check]) = digits.as_deref() else {
        return false;
    };
    let sum: u32 = (2..=9)
        .rev()
        .zip(first)
        .map(|(weight, it)| weight * it)
        .sum();
    // 10 doesn't fit in a digit, so it's written as zero.
    first.len() == 8 && *check == (11 - sum % 11) % 11 % 10
}

// SPDX-License-Identifier: Apache-2.0
use super::SaftError;
use crate::Decimal;
use std::io::Write;

/// Writes XML in Windows-1252, the encoding the AT asks for (frequently asked question 2744).
pub(super) struct Xml<W> {
    out: W,
}

impl<W: Write> Xml<W> {
    pub fn new(mut out: W) -> Result<Self, SaftError> {
        out.write_all(b"<?xml version=\"1.0\" encoding=\"Windows-1252\"?>\n")?;
        Ok(Self { out })
    }

    /// Writes a tag as it is, such as `<Line>` or `</Line>`.
    pub fn tag(&mut self, tag: &str) -> Result<(), SaftError> {
        Ok(self.out.write_all(tag.as_bytes())?)
    }

    /// Writes an element with 1 to `longest` characters of text.
    pub fn text(
        &mut self,
        name: &'static str,
        value: &str,
        longest: usize,
    ) -> Result<(), SaftError> {
        let length = value.chars().count();
        if length == 0 || length > longest || value.contains(is_forbidden) {
            return Err(SaftError::InvalidField(name));
        }
        write!(self.out, "<{name}>")?;
        for character in value.chars() {
            match character {
                '&' => self.out.write_all(b"&amp;")?,
                '<' => self.out.write_all(b"&lt;")?,
                '>' => self.out.write_all(b"&gt;")?,
                _ => match windows_1252(character) {
                    Some(byte) => self.out.write_all(&[byte])?,
                    None => write!(self.out, "&#{};", u32::from(character))?,
                },
            }
        }
        Ok(writeln!(self.out, "</{name}>")?)
    }

    /// Writes the text if it's valid, or fails naming the field.
    pub fn checked(
        &mut self,
        name: &'static str,
        value: &str,
        valid: bool,
    ) -> Result<(), SaftError> {
        if !valid {
            return Err(SaftError::InvalidField(name));
        }
        self.text(name, value, usize::MAX)
    }

    /// Writes an amount with all its decimal places. SAF-T has no negative ones.
    pub fn exact(&mut self, name: &'static str, value: Decimal) -> Result<(), SaftError> {
        let value = value.normalize();
        self.checked(name, &value.to_string(), value >= Decimal::ZERO)
    }

    /// Writes an amount with all its decimal places, and at least two. Only `GrossTotal` can't have more (frequently
    /// asked question 2797).
    pub fn money(&mut self, name: &'static str, value: Decimal) -> Result<(), SaftError> {
        let mut value = value.normalize();
        if value.scale() < 2 {
            value.rescale(2);
        }
        self.checked(name, &value.to_string(), value >= Decimal::ZERO)
    }

    /// Writes an amount with two decimal places, and fails if it has more.
    pub fn cents(&mut self, name: &'static str, value: Decimal) -> Result<(), SaftError> {
        let mut cents = value.normalize();
        let valid = cents.scale() <= 2 && cents >= Decimal::ZERO;
        cents.rescale(2);
        self.checked(name, &cents.to_string(), valid)
    }

    pub fn flag(&mut self, name: &'static str, value: bool) -> Result<(), SaftError> {
        self.checked(name, if value { "1" } else { "0" }, true)
    }

    pub fn finish(mut self) -> Result<(), SaftError> {
        Ok(self.out.flush()?)
    }
}

/// Characters XML 1.0 can't have, even as a reference. Line breaks and tabs can, as references.
fn is_forbidden(character: char) -> bool {
    match character {
        '\t' | '\n' | '\r' => false,
        _ => character < ' ' || matches!(character, '\u{fffe}' | '\u{ffff}'),
    }
}

fn windows_1252(character: char) -> Option<u8> {
    /// What 0x80 to 0x9F stand for. The five spaces are the bytes without a character.
    const SPECIAL: &str = "€ ‚ƒ„…†‡ˆ‰Š‹Œ Ž  ‘’“”•–—˜™š›œ žŸ";
    match character {
        '\u{20}'..='\u{7e}' | '\u{a0}'..='\u{ff}' => u8::try_from(u32::from(character)).ok(),
        _ => {
            let position = SPECIAL.chars().position(|special| special == character)?;
            u8::try_from(position).ok().map(|position| 0x80 + position)
        }
    }
}

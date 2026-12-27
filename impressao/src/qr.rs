// SPDX-License-Identifier: AGPL-3.0-or-later
use qrcode::bits::Bits;
use qrcode::{Color, EcLevel, QrCode, Version};
use std::fmt::Write;

/// The smallest side the AT accepts, in tenths of a millimetre. The text doesn't say whether the
/// margin counts. Here it doesn't, which is safe either way (docs/duvidas-at.md, 6.10).
const SMALLEST_SIDE: usize = 300;
/// So that a phone can still read a long message. Also in tenths of a millimetre.
const SMALLEST_MODULE: usize = 5;

/// A QR code, as the "Especificações Técnicas - Código QR" of the AT ask for in section 2.
pub(crate) struct QrDrawing {
    /// Without the margin, which is the white space around it on the page.
    pub svg: String,
    pub millimetres: String,
}

impl QrDrawing {
    /// `None` if there is nothing to write, or if it doesn't fit in any code.
    pub fn new(content: &str) -> Option<Self> {
        if content.is_empty() {
            return None;
        }
        // Byte mode, error correction M and version 9 or more. `QrCode::new` would choose others.
        let code = (9..=40).find_map(|version| {
            let mut bits = Bits::new(Version::Normal(version));
            bits.push_byte_data(content.as_bytes()).ok()?;
            bits.push_terminator(EcLevel::M).ok()?;
            QrCode::with_bits(bits, EcLevel::M).ok()
        })?;
        let width = code.width();
        let mut path = String::new();
        for (place, color) in code.to_colors().into_iter().enumerate() {
            if color == Color::Dark {
                let _ = write!(path, "M{} {}h1v1h-1z", place % width, place / width);
            }
        }
        let side = SMALLEST_SIDE.max(width * SMALLEST_MODULE);
        Some(Self {
            svg: format!(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {width} {width}\" \
                 shape-rendering=\"crispEdges\"><path d=\"{path}\"/></svg>"
            ),
            millimetres: format!("{}.{}", side / 10, side % 10),
        })
    }
}

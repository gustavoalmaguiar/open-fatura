// SPDX-License-Identifier: Apache-2.0
use crate::{Decimal, TotalsError};
use std::fmt;

/// A sum that never loses digits. A [`Decimal`] has room for 28, and the amounts of a whole year
/// can need more, some with many digits before the point and others with many after it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct ExactSum {
    euros: u128,
    /// In units of 10^-28, the smallest a [`Decimal`] can have. Always less than one euro.
    fraction: u128,
}

const PLACES: u32 = 28;
const ONE_EURO: u128 = 10_u128.pow(PLACES);

impl ExactSum {
    /// `value` can't be negative. [`crate::totals::line_amounts`] has already refused those.
    pub fn add(&mut self, value: Decimal) -> Result<(), TotalsError> {
        let digits = value.mantissa().unsigned_abs();
        let one = 10_u128.pow(value.scale());
        let fraction = self.fraction + digits % one * 10_u128.pow(PLACES - value.scale());
        self.euros = self
            .euros
            .checked_add(digits / one + fraction / ONE_EURO)
            .ok_or(TotalsError::TooPrecise)?;
        self.fraction = fraction % ONE_EURO;
        Ok(())
    }
}

/// With at least two decimal places, and as many as it needs.
impl fmt::Display for ExactSum {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let places = format!("{:028}", self.fraction);
        write!(f, "{}.{:0<2}", self.euros, places.trim_end_matches('0'))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn sum(values: &[&str]) -> ExactSum {
        let mut sum = ExactSum::default();
        for value in values {
            sum.add(Decimal::from_str_exact(value).unwrap()).unwrap();
        }
        sum
    }

    #[test]
    fn keeps_every_digit() {
        let smallest = "0.0000000000000000000000000001";
        for (values, expected) in [
            (&[][..], "0.00"),
            (&["100"], "100.00"),
            (&["0.5", "0.5"], "1.00"),
            (&["2201.78", "0.0038"], "2201.7838"),
            (&["10000", smallest], "10000.0000000000000000000000000001"),
            (
                &["79228162514264337593543950335", "0.9", "0.1"],
                "79228162514264337593543950336.00",
            ),
        ] {
            assert_eq!(sum(values).to_string(), expected);
        }
    }

    #[test]
    fn does_not_depend_on_the_order() {
        let smallest = "0.0000000000000000000000000001";
        assert_eq!(sum(&["10000", smallest]), sum(&[smallest, "10000"]));
    }
}

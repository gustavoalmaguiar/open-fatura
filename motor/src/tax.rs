// SPDX-License-Identifier: Apache-2.0
use std::fmt;

/// The country codes the SAF-T schema accepts. They follow ISO 3166-1 alpha-2, plus `XK`.
#[rustfmt::skip]
const COUNTRIES: [&str; 250] = [
    "AD", "AE", "AF", "AG", "AI", "AL", "AM", "AO", "AQ", "AR", "AS", "AT", "AU", "AW", "AX",
    "AZ", "BA", "BB", "BD", "BE", "BF", "BG", "BH", "BI", "BJ", "BL", "BM", "BN", "BO", "BQ",
    "BR", "BS", "BT", "BV", "BW", "BY", "BZ", "CA", "CC", "CD", "CF", "CG", "CH", "CI", "CK",
    "CL", "CM", "CN", "CO", "CR", "CU", "CV", "CW", "CX", "CY", "CZ", "DE", "DJ", "DK", "DM",
    "DO", "DZ", "EC", "EE", "EG", "EH", "ER", "ES", "ET", "FI", "FJ", "FK", "FM", "FO", "FR",
    "GA", "GB", "GD", "GE", "GF", "GG", "GH", "GI", "GL", "GM", "GN", "GP", "GQ", "GR", "GS",
    "GT", "GU", "GW", "GY", "HK", "HM", "HN", "HR", "HT", "HU", "ID", "IE", "IL", "IM", "IN",
    "IO", "IQ", "IR", "IS", "IT", "JE", "JM", "JO", "JP", "KE", "KG", "KH", "KI", "KM", "KN",
    "KP", "KR", "KW", "KY", "KZ", "LA", "LB", "LC", "LI", "LK", "LR", "LS", "LT", "LU", "LV",
    "LY", "MA", "MC", "MD", "ME", "MF", "MG", "MH", "MK", "ML", "MM", "MN", "MO", "MP", "MQ",
    "MR", "MS", "MT", "MU", "MV", "MW", "MX", "MY", "MZ", "NA", "NC", "NE", "NF", "NG", "NI",
    "NL", "NO", "NP", "NR", "NU", "NZ", "OM", "PA", "PE", "PF", "PG", "PH", "PK", "PL", "PM",
    "PN", "PR", "PS", "PT", "PW", "PY", "QA", "RE", "RO", "RS", "RU", "RW", "SA", "SB", "SC",
    "SD", "SE", "SG", "SH", "SI", "SJ", "SK", "SL", "SM", "SN", "SO", "SR", "SS", "ST", "SV",
    "SX", "SY", "SZ", "TC", "TD", "TF", "TG", "TH", "TJ", "TK", "TL", "TM", "TN", "TO", "TR",
    "TT", "TV", "TW", "TZ", "UA", "UG", "UM", "US", "UY", "UZ", "VA", "VC", "VE", "VG", "VI",
    "VN", "VU", "WF", "WS", "XK", "YE", "YT", "ZA", "ZM", "ZW",
];

const AZORES: &str = "PT-AC";
const MADEIRA: &str = "PT-MA";

pub(crate) fn is_country(code: &str) -> bool {
    COUNTRIES.contains(&code)
}

/// Where a tax is due. `TaxCountryRegion` in SAF-T.
///
/// Law: Portaria n.º 302/2016, annex I, 4.1.4.19.15.2.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TaxRegion(&'static str);

impl TaxRegion {
    pub const MAINLAND: Self = Self("PT");
    pub const AZORES: Self = Self(AZORES);
    pub const MADEIRA: Self = Self(MADEIRA);

    /// `PT`, `PT-AC`, `PT-MA` or the code of another country.
    pub fn from_code(code: &str) -> Option<Self> {
        COUNTRIES
            .iter()
            .chain(&[AZORES, MADEIRA])
            .find(|known| **known == code)
            .map(|known| Self(known))
    }

    pub fn code(self) -> &'static str {
        self.0
    }
}

impl fmt::Display for TaxRegion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

/// The kind of VAT rate. `TaxCode` in SAF-T.
///
/// Law: Portaria n.º 302/2016, annex I, 4.1.4.19.15.3. The code `OUT`, for special schemes, isn't
/// supported yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum VatCategory {
    Exempt,
    Reduced,
    Intermediate,
    Normal,
    /// Outside the scope of VAT. It goes in SAF-T with the tax type `NS` instead of `IVA`.
    NotSubject,
}

impl VatCategory {
    const ALL: [Self; 5] = [
        Self::Exempt,
        Self::Reduced,
        Self::Intermediate,
        Self::Normal,
        Self::NotSubject,
    ];

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|known| known.code() == code)
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::Exempt => "ISE",
            Self::Reduced => "RED",
            Self::Intermediate => "INT",
            Self::Normal => "NOR",
            Self::NotSubject => "NS",
        }
    }

    /// Whether VAT is charged. If it isn't, the document has to say why.
    pub fn is_taxed(self) -> bool {
        !matches!(self, Self::Exempt | Self::NotSubject)
    }
}

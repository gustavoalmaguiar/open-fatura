// SPDX-License-Identifier: AGPL-3.0-or-later
//! What a company says of itself, in the words of the paper (Código das Sociedades Comerciais, article 171, and the laws of
//! each trade, in docs/contrato.md). For now, only the screen shows it: every document is for training, and has who makes
//! the program in the header (Despacho n.º 8632/2014, 1.5).

use crate::particulars::{Equity, LOCAL_LODGING, Particulars, Registration};
use crate::print::money;
use open_fatura_motor::{Decimal, parse_decimal};

/// Empty for whoever has nothing that the law wants there.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CompanyLines {
    /// Under the NIF.
    pub company: Option<String>,
    /// At the end: the producer numbers together, and then the others.
    pub registrations: Vec<String>,
}

const SEPARATOR: &str = " · ";

impl CompanyLines {
    /// What nobody answered yet isn't there.
    pub fn new(nif: &str, it: &Particulars) -> Self {
        Self {
            company: company(nif, it),
            registrations: registrations(it.registrations.as_deref().unwrap_or_default()),
        }
    }
}

fn company(nif: &str, it: &Particulars) -> Option<String> {
    let kind = match it.kind.as_deref()? {
        "limited_by_quotas" => Some("Sociedade por quotas"),
        "limited_by_shares" => Some("Sociedade anónima"),
        "general_partnership" => Some("Sociedade em nome coletivo"),
        "limited_partnership" => Some("Sociedade em comandita simples"),
        "partnership_by_shares" => Some("Sociedade em comandita por ações"),
        "cooperative" => Some("Cooperativa"),
        "foreign_branch" => Some("Sucursal"),
        // Its name already says it, and the law only asks for where it's registered (Decreto-Lei n.º 248/86, article 9).
        "individual_establishment" => None,
        // The law asks nothing of them.
        _ => return None,
    };
    let mut parts: Vec<String> = kind.map(Into::into).into_iter().collect();
    if let Some(registry) = &it.registry {
        parts.push(office(registry));
        // The number there is the NIF of the company (docs/contrato.md).
        parts.push(format!("Matrícula e NIPC: {nif}"));
    }
    if let Some(origin) = &it.origin {
        parts.push(format!(
            "Sociedade de origem: {}, {}, registada em {} com o n.º {}",
            origin.kind,
            origin.seat,
            origin.registry,
            only_number(&origin.number)
        ));
    }
    if let Some(capital) = it.capital.as_deref().and_then(amount) {
        let paid_in = it.paid_in.as_deref().and_then(amount);
        let paid_in = paid_in.map_or(String::new(), |it| format!(", realizado {it}"));
        parts.push(format!("Capital social {capital}{paid_in}"));
    }
    if let Some(Equity::HalfOrLess(equity)) = &it.equity
        && let Some(equity) = amount(equity)
    {
        parts.push(format!("Capital próprio {equity}"));
    }
    if it.in_liquidation {
        parts.push("Em liquidação".into());
    }
    (!parts.is_empty()).then(|| parts.join(SEPARATOR))
}

/// Some people write the whole name of the office. One in `Constância` still needs it.
fn office(registry: &str) -> String {
    let name = registry.to_lowercase();
    match name.starts_with("conserv") || name.starts_with("cons.") {
        true => registry.into(),
        false => format!("Conservatória do Registo Comercial: {registry}"),
    }
}

/// Some people also write `n.º` before the number, and the line already has it. What they wrote stays as it is in the
/// company. `no` needs a space, because a number can start with those letters.
fn only_number(written: &str) -> &str {
    let after = |start: &str| {
        let head = written.get(..start.len())?;
        let is_there = head.to_lowercase() == start;
        written.get(start.len()..).filter(|_| is_there)
    };
    let starts = ["n.º", "n.°", "n.o", "nº", "n°", "no ", "n."];
    let rest = starts.into_iter().find_map(after).map(str::trim_start);
    rest.filter(|it| it.starts_with(|it: char| it.is_ascii_digit()))
        .unwrap_or(written)
}

/// It never breaks in the middle.
fn amount(text: &str) -> Option<String> {
    let amount = parse_decimal(text)?;
    let sign = if amount < Decimal::ZERO { "-" } else { "" };
    Some(format!(
        "{sign}{}",
        money(amount.abs()).replace(' ', "\u{a0}")
    ))
}

fn registrations(all: &[Registration]) -> Vec<String> {
    let (mut producer, mut others) = (Vec::new(), Vec::new());
    for it in all {
        match (&*it.activity, it.of.as_deref()) {
            ("producer", Some(of)) if let Some(of) = waste(of) => {
                producer.push(format!("{of} {}", it.number));
            }
            (activity, of) => others.push(format!(
                "{} n.º {}",
                trade(activity, of),
                only_number(&it.number)
            )),
        }
    }
    let mut lines = Vec::new();
    if !producer.is_empty() {
        lines.push(format!(
            "Número de registo de produtor: {}",
            producer.join(", ")
        ));
    }
    if !others.is_empty() {
        lines.push(others.join(SEPARATOR));
    }
    lines
}

fn waste(of: &str) -> Option<&'static str> {
    Some(match of {
        "packaging" => "embalagens",
        "electrical_equipment" => "equipamentos elétricos e eletrónicos",
        "batteries" => "baterias",
        "tyres" => "pneus",
        "oils" => "óleos",
        "vehicles" => "veículos",
        "fishing_gear" => "artes de pesca",
        "tobacco" => "produtos do tabaco",
        "plastic_cups" => "copos de plástico",
        "wet_wipes" => "toalhetes",
        "balloons" => "balões",
        "furniture" => "mobílias e colchões",
        "self_care" => "autocuidados de saúde",
        _ => return None,
    })
}

/// Where the law takes one of two papers, the company only wrote the number, so the words are of both.
fn trade(activity: &str, of: Option<&str>) -> String {
    match (activity, of) {
        ("private_security", None) => "Alvará ou autorização de segurança privada".into(),
        ("construction", None) => "Alvará ou certificado de construção".into(),
        ("real_estate", None) => "Licença ou registo de mediação imobiliária".into(),
        ("travel_agency", None) => "Registo de agência de viagens".into(),
        ("freight_forwarder", None) => "Alvará de transitário".into(),
        ("tourist_activities", None) => "Registo de animação turística".into(),
        (LOCAL_LODGING, Some(name)) => format!("Alojamento local {name}, registo"),
        ("other", Some(name)) => name.into(),
        // From a newer version of the program. The law wants the number, and this one doesn't know the rest.
        _ => "Outro registo".into(),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::particulars::{ACTIVITIES, COMPANY_KINDS, Origin, PRODUCER_OF};

    fn line(it: &Particulars) -> String {
        let lines = CompanyLines::new("599999993", it);
        // A space inside of an amount never breaks the line.
        lines.company.unwrap_or_default().replace('\u{a0}', "~")
    }

    fn limited() -> Particulars {
        Particulars {
            kind: Some("limited_by_quotas".into()),
            registry: Some("Porto".into()),
            capital: Some("1250000.00".into()),
            ..Particulars::default()
        }
    }

    /// Código das Sociedades Comerciais, article 171(1) and (2).
    #[test]
    fn a_company_says_what_the_law_asks_of_it() {
        let start = "Sociedade por quotas · Conservatória do Registo Comercial: Porto · Matrícula e NIPC: 599999993 · \
                     Capital social 1~250~000,00~€";
        assert_eq!(line(&limited()), start);
        let above = Particulars {
            equity: Some(Equity::AboveHalf),
            ..limited()
        };
        // Only the one that is half of the capital or less goes there.
        assert_eq!(line(&above), start);
        let all = Particulars {
            paid_in: Some("2500".into()),
            equity: Some(Equity::HalfOrLess("-120.5".into())),
            in_liquidation: true,
            ..limited()
        };
        let end = ", realizado 2~500,00~€ · Capital próprio -120,50~€ · Em liquidação";
        assert_eq!(line(&all), format!("{start}{end}"));
        let zero = Particulars {
            equity: Some(Equity::HalfOrLess("0".into())),
            ..limited()
        };
        assert_eq!(line(&zero), format!("{start} · Capital próprio 0,00~€"));
    }

    #[test]
    fn what_nobody_answered_is_left_out() {
        assert_eq!(
            CompanyLines::new("599999993", &Particulars::default()),
            CompanyLines::default()
        );
        let only = Particulars {
            kind: Some("limited_by_shares".into()),
            ..Particulars::default()
        };
        assert_eq!(line(&only), "Sociedade anónima");
        for (written, shown) in [
            ("Porto", "Conservatória do Registo Comercial: Porto"),
            // A place, and not the name of the office.
            (
                "Constância",
                "Conservatória do Registo Comercial: Constância",
            ),
            ("Conservatória do Porto", "Conservatória do Porto"),
            ("CONSERVATORIA DO PORTO", "CONSERVATORIA DO PORTO"),
            ("Cons. Reg. Com. Lisboa", "Cons. Reg. Com. Lisboa"),
        ] {
            let it = Particulars {
                registry: Some(written.into()),
                ..only.clone()
            };
            let whole = format!("Sociedade anónima · {shown} · Matrícula e NIPC: 599999993");
            assert_eq!(line(&it), whole);
        }
    }

    #[test]
    fn each_kind_of_company_has_its_words() {
        let mut seen = Vec::new();
        for kind in COMPANY_KINDS {
            let it = Particulars {
                kind: Some(kind.into()),
                registry: Some("Lisboa".into()),
                ..Particulars::default()
            };
            let line = line(&it);
            let is_asked = !["sole_trader", "other_entity"].contains(&kind);
            assert_eq!(
                line.contains("Conservatória do Registo Comercial: Lisboa"),
                is_asked,
                "{kind}"
            );
            assert!(!is_asked || !seen.contains(&line), "{kind}");
            seen.push(line);
        }
        // Article 171(3).
        let branch = Particulars {
            kind: Some("foreign_branch".into()),
            registry: Some("Lisboa".into()),
            origin: Some(Origin {
                kind: "S.L.".into(),
                seat: "Calle Uno, 1, Madrid".into(),
                registry: "Madrid".into(),
                number: "M-1".into(),
            }),
            ..Particulars::default()
        };
        let expected = "Sucursal · Conservatória do Registo Comercial: Lisboa · Matrícula e NIPC: 599999993 · Sociedade de origem: S.L., \
                        Calle Uno, 1, Madrid, registada em Madrid com o n.º M-1";
        assert_eq!(line(&branch), expected);
    }

    fn registered(all: &[(&str, Option<&str>)]) -> Vec<String> {
        let one = |(number, (activity, of)): (u32, &(&str, Option<&str>))| Registration {
            activity: (*activity).into(),
            of: of.map(Into::into),
            number: number.to_string(),
        };
        let all = Particulars {
            registrations: Some((1..).zip(all).map(one).collect()),
            ..Particulars::default()
        };
        CompanyLines::new("599999993", &all).registrations
    }

    #[test]
    fn the_numbers_go_after_what_they_are_of() {
        let all = [
            ("construction", None),
            ("producer", Some("packaging")),
            ("local_lodging", Some("Casa de Exemplo")),
            ("producer", Some("tyres")),
            ("other", Some("Registo de Exemplo")),
        ];
        let expected = [
            "Número de registo de produtor: embalagens 2, pneus 4",
            "Alvará ou certificado de construção n.º 1 · Alojamento local Casa de Exemplo, registo n.º 3 · \
             Registo de Exemplo n.º 5",
        ];
        assert_eq!(registered(&all), expected);
        assert_eq!(registered(&[]), Vec::<String>::new());
    }

    #[test]
    fn a_number_never_says_twice_that_it_is_one() {
        for (written, shown) in [
            ("n.º 123", "123"),
            ("N.º123/AL", "123/AL"),
            ("nº 123", "123"),
            ("n.° 123", "123"),
            ("n. 123", "123"),
            ("n.o 123", "123"),
            ("No 123", "123"),
            // These are the number.
            ("NO123", "NO123"),
            ("n.º PT01", "n.º PT01"),
            ("PT01000000", "PT01000000"),
            ("n.º", "n.º"),
            ("ã1", "ã1"),
        ] {
            assert_eq!(only_number(written), shown);
            let all = Particulars {
                registrations: Some(vec![Registration {
                    activity: "construction".into(),
                    of: None,
                    number: written.into(),
                }]),
                ..Particulars::default()
            };
            let line = format!("Alvará ou certificado de construção n.º {shown}");
            assert_eq!(registrations(all.registrations.as_deref().unwrap()), [line]);
        }
    }

    /// The law wants the number, whatever it's of.
    #[test]
    fn no_number_is_left_out() {
        let newer = [
            ("space_travel", None),
            ("producer", Some("rockets")),
            ("construction", Some("moon")),
        ];
        let expected = "Outro registo n.º 1 · Outro registo n.º 2 · Outro registo n.º 3";
        assert_eq!(registered(&newer), [expected]);
        for of in PRODUCER_OF {
            let lines = registered(&[("producer", Some(of))]);
            assert!(
                lines[0].starts_with("Número de registo de produtor"),
                "{of}"
            );
        }
        for activity in ACTIVITIES {
            let lines = registered(&[(activity, None)]);
            assert!(!lines[0].contains("Outro registo"), "{activity}");
        }
    }
}

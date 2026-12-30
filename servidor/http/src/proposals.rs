// SPDX-License-Identifier: AGPL-3.0-or-later
//! What a new line with a product probably has.

use crate::answer::{Answer, Failure};
use crate::asked::Asked;
use crate::documents::{named, reference};
use crate::records::usual_terms;
use crate::refusals::{refused, refused_draft};
use open_fatura_servidor as server;
use open_fatura_servidor::{
    Issuer, LastSale, ProposalRequest, ProposalSource, ProposalsRequest, ProposedPrice, ProposedVat,
};
use open_fatura_servidor_contract as contract;
use open_fatura_servidor_contract::{Day, Decimal, ProposeLine};

pub(crate) async fn propose_line(issuer: &Issuer, asked: &Asked) -> Result<Answer, Failure> {
    let ProposeLine {
        customer_id,
        date,
        tax_point_date,
    } = asked.query()?;
    let company = asked.company()?;
    let day = |it: &Option<Day>| it.as_ref().map(|it| it.0.clone());
    let (date, tax_point_date) = (day(&date), day(&tax_point_date));
    let request = ProposalRequest {
        company,
        session: asked.session()?,
        product: asked.id()?,
        customer: customer_id,
        date: date.as_deref(),
        tax_point_date: tax_point_date.as_deref(),
    };
    let proposal = issuer.propose_line(request).await;
    let proposal = proposal.map_err(|error| refused(error, company))?;
    Answer::json(&shown(proposal)?)
}

pub(crate) async fn propose_lines(issuer: &Issuer, asked: &Asked) -> Result<Answer, Failure> {
    let contract::ProposeLines {
        customer_id,
        date,
        lines,
    } = asked.body()?;
    let company = asked.company()?;
    let lines = lines.into_iter().map(|it| server::LineToPropose {
        product: it.product_id,
        tax_point_date: it.tax_point_date.map(|Day(day)| day),
    });
    let lines: Vec<_> = lines.collect();
    let request = ProposalsRequest {
        company,
        session: asked.session()?,
        customer: customer_id,
        date: date.as_ref().map(|Day(day)| day.as_str()),
        lines: &lines,
    };
    let proposals = issuer.propose_lines(request).await;
    let proposals = proposals.map_err(|error| refused_draft(error, company))?;
    let lines = proposals.into_iter().map(shown);
    Answer::json(&contract::LineProposals {
        lines: lines.collect::<Result<_, _>>()?,
    })
}

fn shown(proposal: server::LineProposal) -> Result<contract::LineProposal, Failure> {
    let prices = proposal.prices.into_iter().map(price);
    let vat = proposal.vat.into_iter().map(vat);
    Ok(contract::LineProposal {
        date: Day(proposal.date),
        tax_point_date: Day(proposal.tax_point_date),
        price_options: prices.collect::<Result<_, _>>()?,
        vat_options: vat.collect::<Result<_, _>>()?,
        ended_exemption: proposal.ended_exemption,
        usual: usual_terms(proposal.usual)?,
    })
}

fn price(it: ProposedPrice) -> Result<contract::ProposedPrice, Failure> {
    Ok(contract::ProposedPrice {
        source: source(it.source),
        unit_price: Decimal(it.unit_price),
        sale: it.sale.map(last_sale).transpose()?,
        changed_on: it.changed_on.map(Day),
    })
}

fn source(it: ProposalSource) -> contract::ProposalSource {
    match it {
        ProposalSource::LastSale => contract::ProposalSource::LastSale,
        ProposalSource::Record => contract::ProposalSource::Record,
    }
}

fn vat(it: ProposedVat) -> Result<contract::ProposedVat, Failure> {
    Ok(contract::ProposedVat {
        source: source(it.source),
        tax_region: it.tax_region,
        vat_category: named(&it.vat_category)?,
        vat_percent: it.vat_percent.map(Decimal),
        exemption_code: it.exemption_code,
        exemption_mention: it.exemption_mention,
        sale: it.sale.map(last_sale).transpose()?,
        changed_on: it.changed_on.map(Day),
    })
}

fn last_sale(it: LastSale) -> Result<contract::LastSale, Failure> {
    Ok(contract::LastSale {
        document: reference(it.document),
        date: Day(it.date),
        quantity: Decimal(it.quantity),
        unit: it.unit,
        unit_price: Decimal(it.unit_price),
        discount_percent: Decimal(it.discount_percent),
        tax_region: it.tax_region,
        vat_category: named(&it.vat_category)?,
        vat_percent: Decimal(it.vat_percent),
        exemption_code: it.exemption_code,
    })
}

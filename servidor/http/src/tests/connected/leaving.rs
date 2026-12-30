// SPDX-License-Identifier: AGPL-3.0-or-later
//! Someone is taken out of the company while what they asked for is being issued. They hear what they issued, or
//! nothing was issued (docs/contrato.md).

use super::drafting::{alone, everything, note, sale, since};
use super::*;
use tokio::time::sleep;

/// Any number, that nothing else uses.
const HERE: i64 = 20_261_230;

/// An invoice in the place of another, with the credit note of the first one.
const REPLACEMENT: &str = "NC and FT";

/// What each kind of document needs before it's issued.
struct Ready {
    request: Request,
    id: Uuid,
    body: Value,
}

async fn series(server: &Connected, kind: &str) -> Uuid {
    let app = &mut server.place.postgres.connect(APP).await;
    server.company.add_series(app, kind, kind).await
}

/// Someone new each time, because nobody comes back with the same session.
async fn someone<'a>(server: &'a Connected, code: &str) -> (Browser<'a>, Asking) {
    let mut chefe = Browser::with(server, &server.company.chefe);
    let body = json!({"user_code": code, "name": "Pessoa", "role": "member"});
    let got = chefe.ask(Request::InvitePerson, body).await;
    let invitation = got.answers(Request::InvitePerson)["code"].clone();
    let login = name(code);
    let mut browser = Browser::new(server);
    let body = join(invitation.as_str().unwrap(), &login, made_up("right"));
    assert_eq!(browser.redeem(body).await.status, 200);
    let got = browser.sign_in(&login, made_up("right")).await;
    assert_eq!(got.status, 200);
    let people = chefe.gets(Request::ListPeople, Uuid::nil()).await;
    let mut people = people["items"].as_array().unwrap().iter();
    let person = people.find(|it| it["user_code"] == json!(code)).unwrap();
    let id = person["id"].as_str().unwrap().parse().unwrap();
    let remove = chefe.asking(Request::RemovePerson, id, &Value::Null);
    (browser, since(remove, Some(1)))
}

/// Up to the request that issues it, which nobody made yet.
async fn ready(person: &mut Browser<'_>, kind: &str, of: Uuid, invoice: Uuid) -> Ready {
    let id = Uuid::now_v7();
    if kind == "RG" {
        let today = "select (statement_timestamp() at time zone 'Europe/Lisbon')::date::text";
        let app = &mut person.server.place.postgres.connect(APP).await;
        let today: String = person.server.company.get(app, today).await;
        let mut body = json!({
            "series_id": of, "date": today, "lines": [{"document_id": invoice, "received": "1.00"}],
            "payments": [{"mechanism": "TB", "amount": "1.00", "date": today}],
            "withholdings": [], "waives_withholding": false, "seen": null,
            "confirmed": ["repeated_receipt"],
        });
        let got = person.ask_about(Request::CheckReceipt, id, body.clone());
        body["seen"] = got.await.answers(Request::CheckReceipt)["fingerprint"].clone();
        return Ready {
            request: Request::IssueReceipt,
            id,
            body,
        };
    }
    if kind == REPLACEMENT {
        let content = json!({
            "invoice_id": invoice, "series_id": person.server.company.series[0],
            "customer": {"record": person.server.company.customer},
            "note": {"new": {"id": Uuid::now_v7(), "series_id": of, "reason": "Faltava o NIF"}},
            "undone_notes": [],
        });
        let got = person.ask_about(Request::CheckReplacement, id, content.clone());
        let check = got.await.answers(Request::CheckReplacement);
        assert_eq!(check["problems"], json!([]));
        return Ready {
            request: Request::IssueReplacement,
            id,
            body: json!({
                "content": content, "fingerprint": check["fingerprint"],
                "confirmed": check["to_confirm"],
            }),
        };
    }
    let more = json!({"lines": [{
        "line_number": 1, "change": {"more": {"by": "1"}}, "units": "1", "description": null,
        "tax_point_date": null,
    }]});
    let (request, body) = match kind {
        "NC" => (Request::SaveNote, everything(of, invoice)),
        "ND" => (Request::SaveNote, note(of, invoice, &more)),
        _ => (Request::SaveDraft, sale(&person.server.company)),
    };
    let got = person.save_as(request, id, None, &body).await;
    assert_eq!(got.status, 201, "{kind}");
    Ready {
        request: Request::IssueDraft,
        id,
        body: person.seen(id).await,
    }
}

/// Takes the person out when the request got to one place, and gives what it answered and how many documents there are
/// more than before.
async fn leave_at(server: &Connected, place: &str, kind: &str, round: usize) -> (Got, i64) {
    let mut ana = Browser::with(server, &server.company.ana);
    let (invoice, mut body) = (Uuid::now_v7(), sale(&server.company));
    if kind == REPLACEMENT {
        body["customer"] = json!("final_consumer");
    }
    assert_eq!(ana.save(invoice, None, &body).await.status, 201);
    let seen = ana.seen(invoice).await;
    assert_eq!(ana.issue(invoice, &seen).await.status, 200);
    let of = match kind {
        "FT" => server.company.series[0],
        REPLACEMENT => series_of(server, "NC").await,
        _ => series_of(server, kind).await,
    };
    let (mut person, remove) = someone(server, &format!("p{round}")).await;
    let ready = ready(&mut person, kind, of, invoice).await;

    let table = if kind == "RG" {
        "receipts"
    } else {
        "documents"
    };
    let mut admin = server.place.postgres.connect(ADMIN).await;
    let count = format!("select count(*) from {table}");
    let before: i64 = server.company.get(&mut admin, &count).await;
    let stop = format!(
        "create function stop_here() returns trigger language plpgsql as $$
         begin perform pg_advisory_xact_lock({HERE}); return null; end $$;
         create constraint trigger zz_stops after insert on {table} deferrable {place}
             for each row execute function stop_here();
         select pg_advisory_lock({HERE})"
    );
    admin
        .execute(sqlx::raw_sql(AssertSqlSafe(stop)))
        .await
        .unwrap();
    let asking = person.asking(ready.request, ready.id, &ready.body);
    let both = async {
        let waiting = "select count(*) from pg_stat_activity
            where wait_event_type = 'Lock' and wait_event = 'advisory'";
        while server.company.get::<i64>(&mut admin, waiting).await == 0 {
            sleep(Duration::from_millis(10)).await;
        }
        let got = server.send(&remove).await;
        assert_eq!(got.status, 204, "{kind}");
        let go = format!("select pg_advisory_unlock({HERE})");
        admin.execute(AssertSqlSafe(go)).await.unwrap();
    };
    let (got, ()) = timeout(LONG, async { tokio::join!(server.send(&asking), both) })
        .await
        .unwrap();
    got.answers(ready.request);
    let undo = format!("drop trigger zz_stops on {table}; drop function stop_here()");
    admin
        .execute(sqlx::raw_sql(AssertSqlSafe(undo)))
        .await
        .unwrap();
    let after: i64 = server.company.get(&mut admin, &count).await;
    (got, after - before)
}

async fn series_of(server: &Connected, kind: &str) -> Uuid {
    let app = &mut server.place.postgres.connect(APP).await;
    let there = format!("select (select id from series where kind = '{kind}' limit 1)");
    match server.company.get::<Option<Uuid>>(app, &there).await {
        Some(id) => id,
        None => series(server, kind).await,
    }
}

#[tokio::test]
async fn whoever_leaves_while_issuing_hears_what_they_issued() {
    let server = alone().await;
    let mut round = 0;
    for (kind, request, places) in [
        ("FT", Request::IssueDraft, &["/document_number"][..]),
        ("NC", Request::IssueDraft, &["/document_number"]),
        ("ND", Request::IssueDraft, &["/document_number"]),
        ("RG", Request::IssueReceipt, &["/document_number"]),
        (
            REPLACEMENT,
            Request::IssueReplacement,
            &["/note/document_number", "/invoice/document_number"],
        ),
    ] {
        // All of it was done, and only the end of the transaction was missing.
        round += 1;
        let (got, more) = leave_at(&server, "initially deferred", kind, round).await;
        let expected = i64::try_from(places.len()).unwrap();
        assert_eq!((got.status, more), (200, expected), "{kind}");
        let answer = got.answers(request);
        let numbers = places.iter().map(|it| answer.pointer(it).unwrap());
        let kinds: Vec<_> = numbers.map(|it| &it.as_str().unwrap()[..2]).collect();
        assert_eq!(kinds.join(" and "), kind);

        // It was saved, but nobody had read it to answer.
        round += 1;
        let (got, more) = leave_at(&server, "initially immediate", kind, round).await;
        assert_eq!((got.status, more), (404, 0), "{kind}");
    }
}

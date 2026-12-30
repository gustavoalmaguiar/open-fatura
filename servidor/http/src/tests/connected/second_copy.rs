// SPDX-License-Identifier: AGPL-3.0-or-later
//! Postgres waits for another machine to also have what is saved, and that machine stops.

use super::companies::{add_company, cookie};
use super::drafting::sale;
use super::drafting::since;
use super::receiving::{self, Receiving};
use super::*;
use crate::companies::MOST_OPEN;
use crate::services::CONNECTIONS;
use common::made_up_nif;

/// With nothing there, or without waiting for anyone. When it ends, Postgres already does what this says.
pub(super) async fn wait_for(postgres: &common::Server, name: &str) {
    let mut admin = postgres.connect(ADMIN).await;
    let mut say = async |name: &str| {
        let change = format!("alter system set synchronous_standby_names = '{name}'");
        admin.execute(AssertSqlSafe(change)).await.unwrap();
        admin.execute("select pg_reload_conf()").await.unwrap();
    };
    let mut look = postgres.connect(ADMIN).await;
    if name.is_empty() {
        say(name).await;
        // With nobody waiting, only something that is saved can tell that it changed.
        let save = "select pg_logical_emit_message(true, 'probe', '')";
        let saved = timeout(3 * LONG, look.execute(save)).await;
        saved
            .expect("Postgres still waits for the other machine")
            .unwrap();
        until_nobody_waits_for_it(postgres).await;
        return;
    }
    // Postgres doesn't say when it starts to wait, and with the machine there nobody notices. So first it waits for one that
    // doesn't exist, until something that is saved has to wait.
    say("nobody").await;
    let limit = Instant::now() + 3 * LONG;
    let saving = 'found: loop {
        let mut probe = postgres.connect(ADMIN).await;
        let id: i32 = sqlx::query_scalar("select pg_backend_pid()")
            .fetch_one(&mut probe)
            .await
            .unwrap();
        let saving = tokio::spawn(async move {
            let save = "select pg_logical_emit_message(true, 'probe', '')";
            let _ = probe.execute(save).await;
        });
        while !saving.is_finished() {
            let waits = "select exists (select from pg_stat_activity where pid = $1 and wait_event = 'SyncRep')";
            let waits = sqlx::query_scalar(waits).bind(id);
            if waits.fetch_one(&mut look).await.unwrap() {
                break 'found (id, saving);
            }
        }
        assert!(Instant::now() < limit, "nothing that is saved waits");
        sleep(SHORT / 10).await;
    };
    say(name).await;
    // With the machine there, this ends by itself, and then it's the right one that Postgres waits for.
    let (id, saving) = saving;
    let is_there = "select exists (select from pg_stat_replication where application_name = $1)";
    let is_there = sqlx::query_scalar(is_there).bind(name);
    if is_there.fetch_one(&mut look).await.unwrap() {
        timeout(3 * LONG, saving)
            .await
            .expect("Postgres never knew that the machine is there")
            .unwrap();
    } else {
        let cut = sqlx::query("select pg_terminate_backend($1)").bind(id);
        cut.execute(&mut look).await.unwrap();
        saving.await.unwrap();
    }
}

async fn until_nobody_waits_for_it(postgres: &common::Server) {
    let mut admin = postgres.connect(ADMIN).await;
    let limit = Instant::now() + 3 * LONG;
    loop {
        let (_, stuck) = connections(&mut admin).await;
        if stuck == 0 {
            return;
        }
        assert!(
            Instant::now() < limit,
            "{stuck} still wait for the other machine"
        );
        sleep(SHORT / 10).await;
    }
}

/// The others can't share this Postgres, because it waits for another machine.
async fn alone() -> Connected {
    let place = Arc::new(Place::new().await);
    Connected::start_in(place, Limits::default(), Screens::default()).await
}

/// How many connections are ours, and how many of them wait for the other machine.
async fn connections(admin: &mut PgConnection) -> (i64, i64) {
    let count =
        "select count(*), count(*) filter (where wait_event = 'SyncRep') from pg_stat_activity
        where usename like 'open_fatura%'";
    sqlx::query_as(count).fetch_one(admin).await.unwrap()
}

/// How many of ours wait for what this connection has, or for one that does. Not the ones that only wait for each other, such
/// as many requests of one session: they still have to do everything else.
pub(in crate::tests) async fn at_the_lock(holding: &mut PgConnection) -> i64 {
    // Inside a transaction, Postgres always says what it said the first time.
    let again = sqlx::query("select pg_stat_clear_snapshot()");
    again.execute(&mut *holding).await.unwrap();
    let count = "with recursive ours as materialized (
            select pid, pg_blocking_pids(pid) as behind from pg_stat_activity
            where usename like 'open_fatura%'
        ), there as (
            select pid from ours where pg_backend_pid() = any(behind)
            union select o.pid from ours o join there t on t.pid = any(o.behind)
        ) select count(*) from there";
    sqlx::query_scalar(count).fetch_one(holding).await.unwrap()
}

/// Some were already saving when it stopped, and wait until it comes back. The others hear why at once, and whoever only
/// looks goes on. Nothing is lost, and no number is used twice.
#[tokio::test]
async fn looking_goes_on_when_the_other_machine_stops() {
    let server = alone().await;
    let postgres = &server.place.postgres;
    let mut ana = Browser::with(&server, &server.company.ana);
    let mut drafts = Vec::new();
    for _ in 0..6 {
        let draft = ana.draft().await;
        drafts.push((draft, ana.seen(draft).await));
    }
    let mut admin = postgres.connect(ADMIN).await;
    let long_ago = "update sessions set ends_at = ends_at - interval '2 minutes'";
    admin.execute(long_ago).await.unwrap();

    let receiver = common::Receiver::start(postgres).await;
    wait_for(postgres, "other").await;

    // They passed the first look, and save after the machine stopped.
    let mut holding = postgres.connect(ADMIN).await;
    let hold = "begin; lock table drafts, documents in exclusive mode";
    holding.execute(hold).await.unwrap();
    let mut saving = tokio::task::JoinSet::new();
    let new: Vec<Uuid> = (0..6).map(|_| Uuid::now_v7()).collect();
    for id in &new {
        let ask = ana.asking(Request::SaveDraft, *id, &sale(&server.company));
        let (address, bytes) = (server.address, since(ask, None).bytes());
        saving.spawn(async move {
            let mut connection = TcpStream::connect(address).await.unwrap();
            connection.write_all(&bytes).await.unwrap();
            read_all(&mut connection).await.remove(0).status
        });
    }
    // One connection is left for whoever looks, so the other three requests wait for their turn.
    until_they_wait(&mut holding, 3).await;
    drop(receiver);
    holding.execute("rollback").await.unwrap();
    let limit = Instant::now() + LONG;
    loop {
        let (_, stuck) = connections(&mut admin).await;
        if stuck >= 3 {
            break;
        }
        assert!(
            Instant::now() < limit,
            "only {stuck} of the 3 wait for the other machine"
        );
        sleep(SHORT).await;
    }

    let mut chefe = Browser::with(&server, &server.company.chefe);
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(4) {
        for (draft, seen) in &drafts {
            let got = ana.issue(*draft, seen).await;
            got.refuses(Request::IssueDraft, Code::SecondCopyStopped);
        }
        let looking = Instant::now();
        chefe.gets(Request::ListDocuments, Uuid::nil()).await;
        chefe.gets(Request::GetCompany, Uuid::nil()).await;
        assert!(looking.elapsed() < Duration::from_secs(2));
        assert_eq!(connections(&mut admin).await.1, 3);
        sleep(SHORT).await;
    }
    wait_for(postgres, "").await;
    let saved = saving.join_all().await;
    let done = saved.iter().filter(|it| **it == 201).count();
    let refused = saved.iter().filter(|it| **it == 503).count();
    assert!(done >= 3 && done + refused == 6, "{saved:?}");
    let there = "select count(*) from drafts where id = any($1)";
    let there: i64 = sqlx::query_scalar(there)
        .bind(&new)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert_eq!(there, done as i64);
    for (draft, seen) in &drafts {
        assert_eq!(ana.issue(*draft, seen).await.status, 200);
    }
    let numbers = "select array_agg(number order by number) from documents";
    let numbers: Vec<i64> = sqlx::query_scalar(numbers)
        .fetch_one(&mut admin)
        .await
        .unwrap();
    assert_eq!(numbers, [1, 2, 3, 4, 5, 6]);
}

/// More companies than the ones that can be open, and all of them were saving. Postgres keeps those connections, and the
/// program only gives up on them after a while. There is always room for whoever looks.
#[tokio::test]
async fn many_companies_leave_connections_for_the_others() {
    let place = Arc::new(Place::new().await);
    let mut all = Vec::new();
    for number in 1..12_u32 {
        let nif = made_up_nif(number);
        let name = format!("open_fatura_{number:032x}");
        let company = add_company(
            &place.postgres,
            number.into(),
            &nif,
            "rita",
            made_up("right"),
        );
        all.push((company.await, name));
    }
    let server =
        Connected::start_in(Arc::clone(&place), Limits::default(), Screens::default()).await;
    let mut cookies = Vec::new();
    for (company, _) in &all {
        let body = json!({"login": "rita", "password": made_up("right")});
        let ask = asking(*company, Request::SignIn, Uuid::nil(), &body);
        cookies.push(cookie(&server.send(&ask).await));
    }
    let mut admin = place.postgres.connect(ADMIN).await;
    let mut most = 0;
    let send = |ask: &Asking| {
        let (address, bytes) = (server.address, ask.bytes());
        async move {
            let mut connection = TcpStream::connect(address).await.unwrap();
            connection.write_all(&bytes).await.unwrap();
            read_all(&mut connection).await.remove(0).status
        }
    };
    let customer = json!({"code": null, "name": "Cliente", "nif": null, "address": null, "city": null,
        "postal_code": null, "country": "PT", "is_taxable_person": null});
    let mut saving = tokio::task::JoinSet::new();
    let receiver = common::Receiver::start(&place.postgres).await;
    wait_for(&place.postgres, "other").await;
    let mut holding = Vec::new();
    for (_, name) in &all {
        let mut inside = place.postgres.connect_to(name, ADMIN).await;
        let hold = "begin; lock table customers in exclusive mode";
        inside.execute(hold).await.unwrap();
        holding.push(inside);
    }
    for ((company, _), cookie) in all.iter().zip(&cookies) {
        for number in 0..4 {
            let mut customer = customer.clone();
            customer["name"] = json!(format!("Cliente {number}"));
            let ask = asking(*company, Request::SaveCustomer, Uuid::now_v7(), &customer);
            saving.spawn(send(&since(ask.cookie(cookie), None)));
        }
    }
    // `server` holds the services of its own company, and all the others that are open can be these. In each one, all but
    // one of the connections can save.
    let companies = MOST_OPEN as i64 - 1;
    let saving_there = companies * (i64::from(CONNECTIONS) - 1);
    let limit = Instant::now() + 3 * LONG;
    loop {
        let mut there = 0;
        for inside in &mut holding {
            there += at_the_lock(inside).await;
        }
        if there == saving_there {
            break;
        }
        assert!(
            Instant::now() < limit,
            "{there} of the {saving_there} are at the lock, and each one gives up after 10 seconds"
        );
        sleep(SHORT / 10).await;
    }
    drop(receiver);
    for inside in &mut holding {
        inside.execute("rollback").await.unwrap();
    }
    // One of each. The other two of its company wait for that one.
    let limit = Instant::now() + 3 * LONG;
    loop {
        let (_, stuck) = connections(&mut admin).await;
        if stuck >= companies {
            break;
        }
        assert!(
            Instant::now() < limit,
            "only {stuck} of the {companies} wait for the other machine"
        );
        sleep(SHORT / 10).await;
    }
    // Only some companies can be open, so the others wait until the program gives up on what was being saved.
    let start = Instant::now();
    loop {
        let mut looking = tokio::task::JoinSet::new();
        for ((company, _), cookie) in all.iter().zip(&cookies) {
            let ask = asking(*company, Request::GetCompany, Uuid::nil(), &Value::Null);
            looking.spawn(send(&ask.cookie(cookie)));
        }
        let said = looking.join_all().await;
        let (ours, stuck) = connections(&mut admin).await;
        assert!(stuck >= companies, "{stuck}");
        most = most.max(ours);
        if said.iter().all(|it| *it == 200) {
            break;
        }
        assert!(start.elapsed() < 2 * LONG, "{said:?}");
        sleep(5 * SHORT).await;
    }
    // The 52 that the guide says, and the ones that were given up.
    assert!(most <= 52 + 27, "{most}");
    for status in saving.join_all().await {
        assert!([500, 503].contains(&status), "{status}");
    }
    // It ends when nobody waits any longer.
    wait_for(&place.postgres, "").await;
}

/// Whoever installs the program hears it before any question, and nothing waits forever.
#[tokio::test]
async fn the_commands_say_that_the_other_machine_stopped() {
    let place = Place::new().await;
    let database = &place.outside.database;
    wait_for(&place.postgres, "other").await;
    let update = timeout(LONG, crate::services::update(database)).await;
    let why = update.unwrap().unwrap_err();
    assert!(why.starts_with("A cópia noutra máquina parou"), "{why}");
    wait_for(&place.postgres, "").await;
    crate::services::update(database).await.unwrap();
}

/// Almost nobody has another machine, and then nothing here gets in the way.
#[tokio::test]
async fn without_another_machine_everyone_can_save_at_once() {
    let server = alone().await;
    let mut inside = server.place.postgres.connect(ADMIN).await;
    let hold = "begin; lock table drafts in exclusive mode";
    inside.execute(hold).await.unwrap();
    let ana = Browser::with(&server, &server.company.ana);
    let mut sending = Vec::new();
    for _ in 0..4 {
        let ask = ana.asking(Request::SaveDraft, Uuid::now_v7(), &sale(&server.company));
        let mut connection = server.connect().await;
        connection
            .write_all(&since(ask, None).bytes())
            .await
            .unwrap();
        sending.push(connection);
    }
    let mut admin = server.place.postgres.connect(ADMIN).await;
    let waiting = "select count(*) from pg_stat_activity
        where usename = 'open_fatura_app' and wait_event_type = 'Lock'";
    let start = Instant::now();
    loop {
        let waiting: i64 = sqlx::query_scalar(waiting)
            .fetch_one(&mut admin)
            .await
            .unwrap();
        if waiting == 4 {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(4), "{waiting}");
        sleep(SHORT).await;
    }
    inside.execute("rollback").await.unwrap();
    for mut connection in sending {
        assert_eq!(read_all(&mut connection).await.remove(0).status, 201);
    }
}

/// A PDF can take seconds, and holds no connection until it's ready.
#[tokio::test]
async fn slow_printing_stops_nobody_with_another_machine() {
    let server = alone().await;
    let postgres = &server.place.postgres;
    let _receiver = common::Receiver::start(postgres).await;
    wait_for(postgres, "other").await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let invoice = super::drafting::issue_one(&server).await;
    let print = postgres.folder().join("print");
    fs::write(&print, "#!/bin/sh\ncat >/dev/null\nsleep 8\n").unwrap();
    let mut printing = Vec::new();
    for _ in 0..4 {
        let mut connection = server.connect().await;
        let ask = ana.asking(Request::PrintDocument, invoice, &Value::Null);
        connection.write_all(&ask.bytes()).await.unwrap();
        printing.push(connection);
    }
    sleep(10 * SHORT).await;
    let start = Instant::now();
    let draft = ana.draft().await;
    let seen = ana.seen(draft).await;
    assert_eq!(ana.issue(draft, &seen).await.status, 200);
    assert!(
        start.elapsed() < Duration::from_secs(3),
        "{:?}",
        start.elapsed()
    );
}

/// Such as a `psql` that someone left open. Whoever updates the tables would only see that nothing happens.
#[tokio::test]
async fn a_command_that_waits_for_another_connection_says_so() {
    let place = Place::new().await;
    let told = std::cell::RefCell::new(Vec::new());
    let tell = |what: &str| told.borrow_mut().push(what.to_string());
    let database = &place.outside.database;
    // Of another installation in the same server. Nobody here can do anything about it.
    place.postgres.another_database("open_fatura_teste").await;
    let looking = "begin; select count(*) from companies";
    let change = "alter table companies add column something integer";
    let mut other = place.postgres.connect_to("open_fatura_teste", ADMIN).await;
    other.execute(looking).await.unwrap();
    let mut theirs = place.postgres.connect_to("open_fatura_teste", OWNER).await;
    let doing = async {
        tokio::select! {
            _ = theirs.execute(change) => panic!("nobody let go of the table"),
            () = sleep(20 * SHORT) => {}
        }
    };
    crate::services::tell_if_stuck(database, SHORT, doing, tell).await;
    assert_eq!(*told.borrow(), Vec::<String>::new());
    let mut forgotten = place.postgres.connect(ADMIN).await;
    let process: i32 = sqlx::query_scalar("select pg_backend_pid()")
        .fetch_one(&mut forgotten)
        .await
        .unwrap();
    forgotten.execute(looking).await.unwrap();
    let mut owner = place.postgres.connect(OWNER).await;
    let doing = owner.execute(change);
    let waiting = crate::services::tell_if_stuck(database, SHORT, doing, tell);
    let (done, ()) = tokio::join!(waiting, async {
        sleep(20 * SHORT).await;
        // Once, however long it takes.
        assert_eq!(told.borrow().len(), 1);
        forgotten.execute("commit").await.unwrap();
    });
    done.unwrap();
    let told = told.borrow();
    for expected in [
        "open_fatura",
        &format!("pid = {process}"),
        "continua sozinho",
        "nunca acabe com a ligação",
    ] {
        assert!(told[0].contains(expected), "{}", told[0]);
    }
}

/// They were already drawn, and were saving that the original left when the other machine stopped. Postgres keeps those
/// connections until it comes back, and there is still one for whoever looks.
#[tokio::test]
async fn many_papers_leave_a_connection_for_whoever_looks() {
    for request in [Request::PrintDocument, Request::PrintReceipt] {
        many_papers(request).await;
    }
}

async fn many_papers(request: Request) {
    let server = alone().await;
    let postgres = &server.place.postgres;
    let receiver = common::Receiver::start(postgres).await;
    wait_for(postgres, "other").await;
    let mut ana = Browser::with(&server, &server.company.ana);
    let mut receiving = Receiving::new(&server).await;
    // As many as there are connections.
    let mut papers = Vec::new();
    for _ in 0..4 {
        let id = receiving.it.issue().await.id;
        if request == Request::PrintReceipt {
            // With the identifier of its invoice.
            let body = receiving.body(&[(id, "10.00")], "10.00");
            let issued = receiving::issue(&mut ana, id, body).await;
            issued.did(Request::IssueReceipt);
        }
        papers.push(id);
    }
    let folder = postgres.folder();
    let (drawing, go) = (folder.join("drawing"), folder.join("go"));
    fs::create_dir(&drawing).unwrap();
    fs::rename(folder.join("print"), folder.join("draws")).unwrap();
    let slow = format!(
        "#!/bin/sh\ntouch '{}'/$$\nwhile [ ! -e '{}' ]; do sleep 0.05; done\nexec '{}'\n",
        drawing.display(),
        go.display(),
        folder.join("draws").display()
    );
    fs::write(folder.join("print"), slow).unwrap();
    fs::set_permissions(folder.join("print"), fs::Permissions::from_mode(0o700)).unwrap();
    let mut printing = Vec::new();
    for id in papers {
        let mut connection = server.connect().await;
        let ask = ana.asking(request, id, &Value::Null);
        connection.write_all(&ask.bytes()).await.unwrap();
        printing.push(connection);
    }
    let limit = Instant::now() + 3 * LONG;
    loop {
        let there = fs::read_dir(&drawing).unwrap().count();
        if there == 4 {
            break;
        }
        assert!(Instant::now() < limit, "only {there} of the 4 are drawn");
        sleep(SHORT / 10).await;
    }
    // Someone still issues meanwhile.
    let draft = ana.draft().await;
    let seen = ana.seen(draft).await;
    assert_eq!(ana.issue(draft, &seen).await.status, 200);

    let mut holding = postgres.connect(ADMIN).await;
    let hold = "begin; lock table audit_log in exclusive mode";
    holding.execute(hold).await.unwrap();
    fs::write(&go, "").unwrap();
    let mut admin = postgres.connect(ADMIN).await;
    // Three of them get there, and the other one waits for its turn. If there are more, they have the time to get there.
    let until = async |admin: &mut PgConnection, event: &str| {
        let count = "select count(*) from pg_stat_activity
            where usename = 'open_fatura_app' and (wait_event = $1 or wait_event_type = $1)";
        let limit = Instant::now() + 3 * LONG;
        loop {
            let there: i64 = sqlx::query_scalar(count)
                .bind(event)
                .fetch_one(&mut *admin)
                .await
                .unwrap();
            if there >= 3 {
                return;
            }
            assert!(Instant::now() < limit, "only {there} of the 3: {event}");
            sleep(SHORT / 10).await;
        }
    };
    until(&mut admin, "Lock").await;
    sleep(5 * SHORT).await;
    drop(receiver);
    holding.execute("rollback").await.unwrap();
    until(&mut admin, "SyncRep").await;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(3) {
        let looking = Instant::now();
        ana.gets(Request::ListDocuments, Uuid::nil()).await;
        assert!(looking.elapsed() < Duration::from_secs(2));
    }
    // The original of each one left once, or it didn't leave.
    wait_for(postgres, "").await;
    for connection in &mut printing {
        let got = read_all(connection).await.remove(0);
        assert!([200, 500, 503].contains(&got.status), "{}", got.status);
    }
}

/// It stops after the command began, and whoever is looking at it knows what it waits for.
#[tokio::test]
async fn a_command_that_waits_for_the_other_machine_says_so() {
    let place = Place::new().await;
    let told = std::cell::RefCell::new(Vec::new());
    let tell = |what: &str| told.borrow_mut().push(what.to_string());
    let database = &place.outside.database;
    let quick = crate::services::tell_if_stuck(database, SHORT, sleep(10 * SHORT), tell);
    quick.await;
    assert_eq!(told.borrow().len(), 0);
    wait_for(&place.postgres, "other").await;
    let mut owner = place.postgres.connect(OWNER).await;
    let doing = owner.execute("create table something ()");
    let stuck = crate::services::tell_if_stuck(database, SHORT, doing, tell);
    let (done, ()) = tokio::join!(stuck, async {
        sleep(30 * SHORT).await;
        assert_eq!(told.borrow().len(), 1);
        wait_for(&place.postgres, "").await;
    });
    done.unwrap();
    assert!(told.borrow()[0].contains("Não o interrompa"));
}

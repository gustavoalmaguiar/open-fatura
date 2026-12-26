// SPDX-License-Identifier: AGPL-3.0-or-later
//! A Postgres server for each test, made on the spot. It needs the Postgres 18 programs in PATH.
// Each file of tests uses a different part of this.
#![allow(dead_code)]

use open_fatura_assinatura::{Limits, Signer, generate_key, listen, serve};
use open_fatura_motor::{IssuedDocument, PublicKey, SeriesVerifier, Warning, parse_decimal};
use open_fatura_servidor::{
    CancelRequest, Cancellation, Document, IssueError, IssueRequest, Issuer, Keys, Producer,
    SigningProgram,
};
use sha2::{Digest, Sha256};
use sqlx::postgres::{PgConnectOptions, PgConnection, PgPool, PgPoolOptions};
use sqlx::{AssertSqlSafe, Connection, Executor, Row};
use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};
use uuid::Uuid;

pub const ADMIN: &str = "postgres";
pub const OWNER: &str = "open_fatura_owner";
pub const APP: &str = "open_fatura_app";

/// Stops and goes away at the end of the test.
pub struct Server {
    folder: PathBuf,
    process: Child,
}

impl Server {
    /// A server with the accounts and an empty database.
    pub async fn empty() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        // Socket paths have to be short, about 100 characters.
        let folder = Path::new("/tmp").join(format!("ofs-{}-{number}", std::process::id()));
        // Whoever gets to the socket can run programs as whoever runs the tests.
        fs::DirBuilder::new().mode(0o700).create(&folder).unwrap();
        let made = Command::new("initdb")
            .args([
                "--no-sync",
                "--auth=trust",
                "--encoding=UTF8",
                "--no-locale",
            ])
            .arg(format!("--username={ADMIN}"))
            .arg("--pgdata")
            .arg(folder.join("data"))
            .stdout(Stdio::null())
            .status()
            .expect("the Postgres 18 programs must be in PATH");
        assert!(made.success());
        let server = Self {
            process: run(&folder),
            folder,
        };
        let mut admin = server.connect_to("postgres", ADMIN).await;
        let setup = sqlx::raw_sql(include_str!("../../setup.sql"));
        admin.execute(setup).await.unwrap();
        let database = format!("create database open_fatura owner {OWNER}");
        admin.execute(AssertSqlSafe(database)).await.unwrap();
        server
    }

    /// A server with the tables.
    pub async fn new() -> Self {
        let server = Self::empty().await;
        let mut owner = server.connect(OWNER).await;
        open_fatura_servidor::migrate(&mut owner).await.unwrap();
        server
    }

    pub async fn connect(&self, role: &str) -> PgConnection {
        self.connect_to("open_fatura", role).await
    }

    pub async fn pool(&self, role: &str) -> PgPool {
        self.pool_of(role, 10).await
    }

    pub async fn pool_of(&self, role: &str, connections: u32) -> PgPool {
        let options = self.options("open_fatura", role);
        let pool = PgPoolOptions::new().max_connections(connections);
        pool.connect_with(options).await.unwrap()
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Kills every process of the server at once. What was in memory is lost.
    pub fn crash(&mut self) {
        let id = self.process.id().to_string();
        let children = Command::new("pgrep").args(["-P", &id]).output().unwrap();
        let children = String::from_utf8(children.stdout).unwrap();
        let mut kill = Command::new("kill");
        kill.args(["-KILL", &id]).args(children.split_whitespace());
        // Some may have ended by themselves in the meantime.
        kill.stderr(Stdio::null()).status().unwrap();
        self.process.wait().unwrap();
    }

    /// Postgres refuses to start while a process of the old server is still dying, so this insists,
    /// like the programs that keep services running.
    pub fn restart(&mut self) {
        let start = Instant::now();
        self.process = run(&self.folder);
        loop {
            let ended = self.process.try_wait().unwrap().is_some();
            let log = fs::read_to_string(self.folder.join("log")).unwrap();
            // It only gets to say this after it takes the place of the old one.
            if !ended && log.contains("database system was") {
                return;
            }
            assert!(start.elapsed().as_secs() < 10, "{log}");
            if ended {
                self.process = run(&self.folder);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn options(&self, database: &str, role: &str) -> PgConnectOptions {
        PgConnectOptions::new_without_pgpass()
            .socket(&self.folder)
            .username(role)
            .database(database)
    }

    async fn connect_to(&self, database: &str, role: &str) -> PgConnection {
        let options = self.options(database, role);
        for _ in 0..500 {
            if let Ok(connection) = PgConnection::connect_with(&options).await {
                return connection;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("Postgres doesn't answer");
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // SIGQUIT: stop at once. What's in the folder doesn't matter any more.
        let _ = Command::new("kill")
            .args(["-QUIT", &self.process.id().to_string()])
            .status();
        let _ = self.process.wait();
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn run(folder: &Path) -> Child {
    Command::new("postgres")
        .arg("-D")
        .arg(folder.join("data"))
        .arg("-k")
        .arg(folder)
        .args(["-c", "listen_addresses=", "-c", "shared_buffers=16MB"])
        // `restart` reads the log.
        .args(["-c", "logging_collector=off"])
        .stdout(Stdio::null())
        .stderr(fs::File::create(folder.join("log")).unwrap())
        .spawn()
        .unwrap()
}

/// The signing program, in a process of its own, with a key made on the spot.
pub struct Signing {
    folder: PathBuf,
    process: Child,
}

impl Signing {
    pub fn start(server: &Server) -> Self {
        Self::with_version(server, 1)
    }

    pub fn with_version(server: &Server, key_version: u32) -> Self {
        let folder = server.folder.join(format!("signing{key_version}"));
        fs::create_dir(&folder).unwrap();
        generate_key(&folder).unwrap();
        fs::write(folder.join("version"), key_version.to_string()).unwrap();
        Self {
            process: sign_in(&folder),
            folder,
        }
    }

    pub fn program(&self) -> SigningProgram {
        SigningProgram::new(self.folder.join("s"))
    }

    pub fn key(&self) -> PublicKey {
        let key = fs::read_to_string(self.folder.join("public-key.txt")).unwrap();
        PublicKey::from_pem(&key).unwrap()
    }

    pub fn private_key(&self) -> PathBuf {
        self.folder.join("private-key.pem")
    }

    /// Without any warning, as when the machine runs out of memory.
    pub fn kill(&mut self) {
        self.process.kill().unwrap();
        self.process.wait().unwrap();
    }

    pub fn restart(&mut self) {
        self.process = sign_in(&self.folder);
    }
}

impl Drop for Signing {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

const SIGNING_FOLDER: &str = "OPEN_FATURA_TEST_SIGNING_FOLDER";

/// Runs [`signing_program`] in another process.
fn sign_in(folder: &Path) -> Child {
    let process = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "common::signing_program"])
        .env(SIGNING_FOLDER, folder)
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let mut stream = loop {
        match UnixStream::connect(folder.join("s")) {
            Ok(stream) => break stream,
            Err(_) => std::thread::sleep(Duration::from_millis(5)),
        }
    };
    // It refuses this. On a Mac, it complains if whoever connected is gone too soon.
    stream.write_all(b"\n").unwrap();
    stream.read_exact(&mut [0]).unwrap();
    process
}

/// Not a test. [`Signing`] runs it to have the signing program in a process that it can kill.
#[test]
#[ignore = "only runs inside other tests"]
fn signing_program() {
    let Some(folder) = std::env::var_os(SIGNING_FOLDER) else {
        return;
    };
    let folder = Path::new(&folder);
    let version = fs::read_to_string(folder.join("version")).unwrap();
    let key = folder.join("private-key.pem");
    let signer = Signer::load(&key, version.parse().unwrap()).unwrap();
    serve(
        listen(&folder.join("s")).unwrap(),
        signer,
        Limits::default(),
    );
}

/// A company with a customer, a product and some series, and what's needed to issue for it.
#[derive(Debug, Clone)]
pub struct Company {
    pub id: Uuid,
    pub user: Uuid,
    /// Whoever can cancel documents.
    pub admin: Uuid,
    pub customer: Uuid,
    pub product: Uuid,
    /// Invoices in series `A`, `B`, and so on.
    pub series: Vec<Uuid>,
}

impl Company {
    pub async fn new(app: &mut PgConnection, series: usize) -> Self {
        let company = Self {
            id: Uuid::now_v7(),
            user: Uuid::now_v7(),
            admin: Uuid::now_v7(),
            customer: Uuid::now_v7(),
            product: Uuid::now_v7(),
            series: (0..series).map(|_| Uuid::now_v7()).collect(),
        };
        let Self {
            id,
            user,
            admin,
            customer,
            product,
            ..
        } = &company;
        let mut sql = format!(
            "insert into companies (id, nif, name, address, city, postal_code)
                 values ('{id}', '599999993', 'Empresa de Exemplo', 'Rua', 'Lisboa', '1000-001');
             insert into users values ('{user}'), ('{admin}');
             insert into memberships values ('{id}', '{user}', 'ana', 'Ana', 'member'),
                 ('{id}', '{admin}', 'chefe', 'Chefe', 'admin');
             insert into customers (company_id, id, code, nif, name, address, city, postal_code,
                     country)
                 values ('{id}', '{customer}', 'C1', '599999993', 'Cliente de Exemplo', 'Rua Um',
                     'Porto', '4000-001', 'PT');
             insert into products (company_id, id, code, kind, description, unit)
                 values ('{id}', '{product}', 'P1', 'S', 'Consultoria', 'h');"
        );
        for (series, code) in company.series.iter().zip('A'..) {
            sql += &format!(
                "insert into series (company_id, id, kind, code, validation_code)
                     values ('{id}', '{series}', 'FT', '{code}', 'AAAA{code}{code}{code}{code}');"
            );
        }
        company.run(app, &sql).await.unwrap();
        company
    }

    /// A series of another type.
    pub async fn add_series(&self, app: &mut PgConnection, kind: &str, code: &str) -> Uuid {
        let (id, series) = (self.id, Uuid::now_v7());
        let sql = format!(
            "insert into series (company_id, id, kind, code, validation_code)
                 values ('{id}', '{series}', '{kind}', '{code}', '{kind}{code}000000')"
        );
        self.run(app, &sql).await.unwrap();
        series
    }

    /// A credit or debit note. Each line has the line of the invoice, a quantity and a price. In
    /// credit notes, the customer gave the units back.
    pub async fn note(
        &self,
        app: &mut PgConnection,
        series: Uuid,
        invoice: Uuid,
        lines: &[(u16, &str, &str)],
    ) -> Uuid {
        let (id, draft) = (self.id, Uuid::now_v7());
        let mut sql = format!(
            "insert into drafts (company_id, id, series_id, corrects_document_id, correction_reason)
                 values ('{id}', '{draft}', '{series}', '{invoice}', 'Devolução');"
        );
        for (number, (line, quantity, price)) in (1..).zip(lines) {
            sql += &format!(
                "insert into draft_lines (company_id, draft_id, line_number, corrects_line, quantity,
                         unit_price, units_returned)
                     select '{id}', '{draft}', {number}, {line}, {quantity}, {price},
                         case when kind = 'NC' then true end
                     from series where id = '{series}';"
            );
        }
        self.run(app, &sql).await.unwrap();
        draft
    }

    /// Issues a draft as it is now, or gives the document if it was already issued.
    pub async fn issue(&self, issuer: &Issuer, draft: Uuid) -> Result<Document, IssueError> {
        let seen = match issuer.draft(self.id, self.user, draft).await {
            Ok(draft) => draft.fingerprint(),
            Err(IssueError::NotFound) => String::new(),
            Err(error) => return Err(error),
        };
        let issued = issuer.issue(self.request(draft, &seen)).await?;
        Ok(issued.document)
    }

    /// Cancels a document as an administrator, who has the original.
    pub async fn cancel(
        &self,
        issuer: &Issuer,
        document: Uuid,
        reason: &str,
    ) -> Result<Cancellation, IssueError> {
        issuer.cancel(self.cancel_request(document, reason)).await
    }

    pub fn cancel_request<'a>(&self, document: Uuid, reason: &'a str) -> CancelRequest<'a> {
        CancelRequest {
            company: self.id,
            user: self.admin,
            document,
            reason,
            original_recovered: true,
            confirmed: &[],
        }
    }

    pub fn request<'a>(&self, draft: Uuid, seen: &'a str) -> IssueRequest<'a> {
        IssueRequest {
            company: self.id,
            user: self.user,
            draft,
            seen,
            confirmed: &[],
        }
    }

    /// Runs statements in one transaction of this company.
    pub async fn run(&self, connection: &mut PgConnection, sql: &str) -> Result<u64, sqlx::Error> {
        let set = format!("begin; set local open_fatura.company_id = '{}'", self.id);
        connection.execute(AssertSqlSafe(set)).await?;
        let result = connection.execute(AssertSqlSafe(sql.to_string())).await;
        let end = if result.is_ok() { "commit" } else { "rollback" };
        connection.execute(end).await?;
        Ok(result?.rows_affected())
    }

    /// The first column of the only row that comes out of a query.
    pub async fn get<T>(&self, connection: &mut PgConnection, sql: &str) -> T
    where
        T: for<'r> sqlx::Decode<'r, sqlx::Postgres> + sqlx::Type<sqlx::Postgres>,
    {
        let set = format!("begin; set local open_fatura.company_id = '{}'", self.id);
        connection.execute(AssertSqlSafe(set)).await.unwrap();
        let sql = AssertSqlSafe(sql.to_string());
        let row = sqlx::query(sql).fetch_one(&mut *connection).await.unwrap();
        connection.execute("commit").await.unwrap();
        row.get(0)
    }

    /// A draft with two lines, 1.5 h at 10.01 and 2 h at 50 with a discount of 10%, in the first
    /// series. The total is 105.02 without VAT and 129.17 with it.
    pub async fn draft(&self, app: &mut PgConnection) -> Uuid {
        self.draft_in(app, 0).await
    }

    pub async fn draft_in(&self, app: &mut PgConnection, series: usize) -> Uuid {
        let draft = Uuid::now_v7();
        let (id, product) = (self.id, self.product);
        let sql = format!(
            "insert into drafts (company_id, id, series_id, customer_id)
                 values ('{id}', '{draft}', '{}', '{}');
             insert into draft_lines (company_id, draft_id, line_number, product_id, description,
                     quantity, unit_price, discount_percent, vat_category, vat_percent)
                 values ('{id}', '{draft}', 1, '{product}', null, 1.50, 10.01, 0, 'NOR', 23),
                     ('{id}', '{draft}', 3, '{product}', 'Reuniões', 2, 50, 10, 'NOR', 23)",
            self.series[series], self.customer
        );
        self.run(app, &sql).await.unwrap();
        draft
    }
}

pub async fn issuer(server: &Server, key: PublicKey, signer: SigningProgram) -> Issuer {
    let keys = Keys::from([(1, key)]);
    let pool = server.pool(APP).await;
    Issuer::new(pool, keys, signer, producer()).await.unwrap()
}

pub fn producer() -> Producer {
    Producer {
        nif: "599999993".into(),
        name: "Produtor de Exemplo".into(),
        address: "Rua do Exemplo".into(),
        city: "Lisboa".into(),
        postal_code: "1000-001".into(),
    }
}

/// Every series of every company has all its numbers and an intact chain, there are this many
/// documents in total, and none is missing its lines.
pub async fn assert_intact(server: &Server, signing: &Signing, documents: i64) {
    let mut admin = server.connect(ADMIN).await;
    let rows = sqlx::query(
        "select s.kind, s.code, s.last_number, d.document_number, d.date::text,
             to_char(d.system_entry_date, 'YYYY-MM-DD\"T\"HH24:MI:SS') as system_entry_date,
             d.gross::text, d.signature,
             (select count(*) from document_lines l
              where l.company_id = d.company_id and l.document_id = d.id) as lines
         from documents d join series s on s.company_id = d.company_id and s.id = d.series_id
         order by d.company_id, d.series_id, d.number",
    )
    .fetch_all(&mut admin)
    .await
    .unwrap();
    assert_eq!(i64::try_from(rows.len()).unwrap(), documents);
    let key = signing.key();
    let mut verifier: Option<SeriesVerifier> = None;
    let mut last_number = 0;
    for row in &rows {
        let (kind, code): (&str, &str) = (row.get("kind"), row.get("code"));
        let number: &str = row.get("document_number");
        if number.ends_with("/1") {
            assert_eq!(
                verifier.and_then(|it| it.last_sequence()).unwrap_or(0),
                last_number
            );
            verifier = Some(SeriesVerifier::new(kind, code, 1));
        }
        let document = IssuedDocument {
            date: row.get("date"),
            system_entry_date: row.get("system_entry_date"),
            number,
            gross: parse_decimal(row.get("gross")).unwrap(),
            signature: row.get("signature"),
        };
        let result = verifier.as_mut().unwrap().check(&document, &key);
        assert!(result.is_ok_and(|notices| notices.is_empty()), "{number}");
        // The invoices of the tests have two, and the notes may have only one.
        let lines = row.get::<i64, _>("lines");
        assert!(lines == 2 || (kind != "FT" && lines == 1), "{number}");
        last_number = u64::try_from(row.get::<i64, _>("last_number")).unwrap();
    }
    assert_eq!(
        verifier.and_then(|it| it.last_sequence()).unwrap_or(0),
        last_number
    );
}

pub struct Setup {
    pub server: Server,
    pub signing: Signing,
    pub issuer: Arc<Issuer>,
    pub app: PgConnection,
    pub company: Company,
}

/// A company with two series and nothing issued.
pub async fn setup() -> Setup {
    let server = Server::new().await;
    let signing = Signing::start(&server);
    let issuer = Arc::new(issuer(&server, signing.key(), signing.program()).await);
    let mut app = server.connect(APP).await;
    let company = Company::new(&mut app, 2).await;
    Setup {
        server,
        signing,
        issuer,
        app,
        company,
    }
}

impl Setup {
    pub async fn issue(&mut self) -> Document {
        self.issue_in(0).await
    }

    pub async fn issue_in(&mut self, series: usize) -> Document {
        let draft = self.company.draft_in(&mut self.app, series).await;
        self.try_issue(draft).await.unwrap()
    }

    pub async fn try_issue(&self, draft: Uuid) -> Result<Document, IssueError> {
        self.try_issue_confirming(draft, &[]).await
    }

    pub async fn try_issue_confirming(
        &self,
        draft: Uuid,
        confirmed: &[Warning],
    ) -> Result<Document, IssueError> {
        let Company { id, user, .. } = self.company;
        let seen = match self.issuer.draft(id, user, draft).await {
            Ok(draft) => draft.fingerprint(),
            Err(IssueError::NotFound) => String::new(),
            Err(error) => return Err(error),
        };
        let request = IssueRequest {
            confirmed,
            ..self.company.request(draft, &seen)
        };
        Ok(self.issuer.issue(request).await?.document)
    }

    /// Changes rows as someone with full access to the server would, without the protections.
    pub async fn tamper(&self, sql: &str) {
        let mut admin = self.server.connect(ADMIN).await;
        let set = "set session_replication_role = replica; set role open_fatura_owner";
        admin.execute(set).await.unwrap();
        assert_eq!(self.company.run(&mut admin, sql).await.unwrap(), 1, "{sql}");
    }

    /// Changes a document and works out its new hash, as someone who knows this code would.
    pub async fn replace(&self, document: &mut Document) {
        document.content_hash = String::new();
        let hash = Sha256::digest(serde_json::to_vec(document).unwrap());
        document.content_hash = hash.iter().map(|byte| format!("{byte:02x}")).collect();
        let Document {
            id,
            net,
            gross,
            signature,
            key_version,
            content_hash,
            ..
        } = document;
        self.tamper(&format!(
            "update documents set net = {net}, gross = {gross}, signature = '{signature}',
                 key_version = {key_version},
                 content_hash = '\\x{content_hash}'
             where id = '{id}'"
        ))
        .await;
    }

    /// Calls the function of the database directly, some seconds away from now.
    pub async fn save(&mut self, document: &Document, seconds: i64) -> Result<u64, String> {
        let result = self
            .company
            .run(&mut self.app, &saving(document, seconds))
            .await;
        result.map_err(message)
    }

    /// How many rows were read since the server started.
    pub async fn rows_read(&self) -> i64 {
        tokio::time::sleep(Duration::from_millis(300)).await;
        let mut admin = self.server.connect(ADMIN).await;
        let read = "select sum(coalesce(seq_tup_read, 0) + coalesce(idx_tup_fetch, 0))::bigint
            from pg_stat_user_tables";
        self.company.get(&mut admin, read).await
    }

    pub async fn is_stopped(&self) -> bool {
        // In the second series, where nothing was changed.
        let mut app = self.server.connect(APP).await;
        let draft = self.company.draft_in(&mut app, 1).await;
        matches!(self.try_issue(draft).await, Err(IssueError::Stopped))
    }
}

/// Saves a document without the application, some seconds away from now.
pub fn saving(document: &Document, seconds: i64) -> String {
    let json = serde_json::to_string(document).unwrap();
    format!(
        "select issue_document(jsonb_set('{json}', '{{saved_at}}',
             to_jsonb(floor(extract(epoch from now()))::bigint + {seconds})))"
    )
}

/// Whether it makes sense to ask again after Postgres or the signing program died, or because someone
/// else was faster.
pub fn may_pass(error: &IssueError) -> bool {
    match error {
        IssueError::Busy | IssueError::DraftChanged | IssueError::Signer(_) => true,
        // Class 57 is a server that is stopping or starting.
        IssueError::Database(error) => error
            .as_database_error()
            .is_none_or(|error| error.code().is_some_and(|code| code.starts_with("57"))),
        _ => false,
    }
}

pub fn message(error: sqlx::Error) -> String {
    error.as_database_error().unwrap().message().to_string()
}

/// The hash of a cancellation, as someone who knows this code would work it out.
pub fn cancellation_hash(cancellation: &Cancellation) -> String {
    let content = Cancellation {
        content_hash: String::new(),
        ..cancellation.clone()
    };
    let hash = Sha256::digest(serde_json::to_vec(&content).unwrap());
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

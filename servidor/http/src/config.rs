// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::contact;
use axum::http::Uri;
use open_fatura_servidor_contract::Contact;
use sqlx::postgres::PgConnectOptions;
use std::env;
use std::ffi::OsString;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::str::FromStr;

const PREFIX: &str = "OPEN_FATURA_";

/// What whoever installs the program chooses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// What people open. It's never taken from a request, because a proxy can change `Host`.
    pub origin: Origin,
    pub listen: SocketAddr,
    /// The folder with the screens.
    pub screens: Option<PathBuf>,
    /// Whom people talk to when the program can't help them.
    pub contact: Option<Contact>,
    /// Emails are taken and don't go anywhere. Only the version with a made-up producer reads it.
    pub example_emails: bool,
    pub outside: Outside,
}

/// What the program needs and isn't in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outside {
    pub database: Database,
    /// The socket of the signing program.
    pub signing: PathBuf,
    /// The printing program.
    pub printing: PathBuf,
    /// The folder with the public keys.
    pub keys: PathBuf,
    /// The file that says which companies there should be (`listed.rs`).
    pub companies: Option<PathBuf>,
    /// Where a file waits until it leaves. It's the one of the system, or `TMPDIR`.
    pub temporary: PathBuf,
}

/// Where Postgres is. The accounts are always the ones of `servidor/setup.sql`, and their passwords are in
/// the password file of Postgres, so there are none here.
/// <https://www.postgresql.org/docs/18/libpq-pgpass.html>
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Database(String);

impl Database {
    /// Where its server is, for someone who has to find it.
    pub(crate) fn server(&self) -> String {
        match PgConnectOptions::from_str(&format!("postgres://{}", self.0)) {
            Ok(it) => match it.get_socket() {
                Some(socket) => format!("no socket {}, porta {}", socket.display(), it.get_port()),
                None => format!("no servidor {}, porta {}", it.get_host(), it.get_port()),
            },
            Err(_) => "no servidor de OPEN_FATURA_DATABASE".into(),
        }
    }

    pub(crate) const WRONG: &str = "OPEN_FATURA_DATABASE tem de ser como \
        postgres://localhost/open_fatura, sem conta nem palavra-passe. As palavras-passe ficam no ficheiro \
        do Postgres (PGPASSFILE).";

    fn parse(text: &str) -> Result<Self, String> {
        let rest = text.strip_prefix("postgres://");
        let rest = rest
            .filter(|rest| !rest.contains(['@', '?', '#']) && !rest.contains(char::is_whitespace));
        // Without the name, Postgres would choose the one of the account.
        let has_name = |rest: &&str| {
            rest.split_once('/')
                .is_some_and(|(_, name)| !name.is_empty())
        };
        let rest = rest.filter(has_name).ok_or(Self::WRONG)?;
        // Each company has a database, and its name starts with this one. It goes in the text of the commands
        // that create one.
        match rest.rsplit_once('/') {
            Some((_, name)) if Self::is_name(name) => Ok(Self(rest.into())),
            _ => Err("O nome da base de dados em OPEN_FATURA_DATABASE só pode ter letras minúsculas sem \
                      acentos, algarismos e _, e começa por uma letra, como open_fatura."
                .into()),
        }
    }

    /// Only these can go in the text of a command.
    pub(crate) fn is_name(name: &str) -> bool {
        name.len() <= 63
            && name.starts_with(|it: char| it.is_ascii_lowercase())
            && name
                .bytes()
                .all(|it| it.is_ascii_lowercase() || it.is_ascii_digit() || it == b'_')
    }

    pub(crate) fn name(&self) -> &str {
        self.0.rsplit_once('/').map_or("", |(_, name)| name)
    }

    /// Another database of the same server.
    pub(crate) fn named(&self, name: &str) -> Self {
        let server = self.0.rsplit_once('/').map_or("", |(server, _)| server);
        Self(format!("{server}/{name}"))
    }

    pub(crate) fn address_for(&self, account: &str) -> String {
        format!("postgres://{account}@{}", self.0)
    }
}

/// The variables that are there, before knowing which ones are needed.
#[derive(Debug, Default)]
struct Variables {
    origin: Option<Origin>,
    listen: Option<SocketAddr>,
    screens: Option<PathBuf>,
    database: Option<Database>,
    signing: Option<PathBuf>,
    printing: Option<PathBuf>,
    keys: Option<PathBuf>,
    companies: Option<PathBuf>,
    contact: Contact,
    example_emails: bool,
}

impl Config {
    /// Reads the variables of the environment. The reasons are in Portuguese and never repeat a value,
    /// because someone can paste a password in the wrong place.
    pub fn read(variables: impl IntoIterator<Item = (OsString, OsString)>) -> Result<Self, String> {
        let variables = Variables::read(variables)?;
        // All that is missing at once.
        let mut missing = Vec::new();
        for (is_there, what) in [
            (
                variables.origin.is_some(),
                "OPEN_FATURA_ORIGIN, o endereço que as pessoas abrem, como https://faturas.exemplo.pt",
            ),
            (
                variables.database.is_some(),
                "OPEN_FATURA_DATABASE, a base de dados, como postgres://localhost/open_fatura",
            ),
            (
                variables.signing.is_some(),
                "OPEN_FATURA_SIGNING, o socket do programa de assinatura",
            ),
            (
                variables.printing.is_some(),
                "OPEN_FATURA_PRINTING, o programa que faz os PDF",
            ),
            (
                variables.keys.is_some(),
                "OPEN_FATURA_KEYS, a pasta com as chaves públicas",
            ),
        ] {
            if !is_there {
                missing.push(what);
            }
        }
        let Variables {
            origin: Some(origin),
            listen,
            screens,
            database: Some(database),
            signing: Some(signing),
            printing: Some(printing),
            keys: Some(keys),
            companies,
            contact,
            example_emails,
        } = variables
        else {
            return Err(format!("Falta:\n  {}.", missing.join(";\n  ")));
        };
        Ok(Self {
            origin,
            listen: listen.unwrap_or(SocketAddr::from(([127, 0, 0, 1], 8080))),
            screens,
            contact: (contact != Contact::default()).then_some(contact),
            example_emails,
            outside: Outside {
                database,
                signing,
                printing,
                keys,
                companies,
                temporary: env::temp_dir(),
            },
        })
    }
}

impl Database {
    /// The only one that is needed to update the tables.
    pub fn read(variables: impl IntoIterator<Item = (OsString, OsString)>) -> Result<Self, String> {
        let database = Variables::read(variables)?.database;
        database.ok_or_else(|| {
            "Falta OPEN_FATURA_DATABASE, a base de dados, como postgres://localhost/open_fatura.".into()
        })
    }
}

/// What some of the commands use besides the database, if it's there.
#[derive(Debug, Clone, Default)]
pub struct Around {
    pub(crate) origin: Option<Origin>,
    /// The file that says which companies there should be.
    pub(crate) companies: Option<PathBuf>,
    pub(crate) keys: Option<PathBuf>,
}

impl Around {
    pub fn read(variables: impl IntoIterator<Item = (OsString, OsString)>) -> Result<Self, String> {
        let read = Variables::read(variables)?;
        Ok(Self {
            origin: read.origin,
            companies: read.companies,
            keys: read.keys,
        })
    }
}

/// What getting the public keys back from the database needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyPlace {
    pub(crate) database: Database,
    pub(crate) keys: PathBuf,
}

impl KeyPlace {
    pub fn read(variables: impl IntoIterator<Item = (OsString, OsString)>) -> Result<Self, String> {
        let Variables { database, keys, .. } = Variables::read(variables)?;
        match (database, keys) {
            (Some(database), Some(keys)) => Ok(Self { database, keys }),
            _ => Err("Faltam OPEN_FATURA_DATABASE, a base de dados, ou OPEN_FATURA_KEYS, a pasta com as \
                      chaves públicas."
                .into()),
        }
    }

    /// The same, for a command that only works in copies. The file with the companies is of the real ones, and whoever has it
    /// here may also have the name of theirs.
    pub fn read_for_copies(
        variables: impl IntoIterator<Item = (OsString, OsString)>,
    ) -> Result<Self, String> {
        let variables: Vec<_> = variables.into_iter().collect();
        if variables
            .iter()
            .any(|(name, _)| name == "OPEN_FATURA_COMPANIES")
        {
            return Err("OPEN_FATURA_COMPANIES é da instalação a sério, e este comando só trabalha em cópias. Tire-a, e veja \
                        se OPEN_FATURA_DATABASE tem o começo de nome das cópias."
                .into());
        }
        Self::read(variables)
    }
}

impl Variables {
    fn read(variables: impl IntoIterator<Item = (OsString, OsString)>) -> Result<Self, String> {
        let mut read = Self::default();
        let mut others = Vec::new();
        for (name, value) in variables {
            let Some(name) = name.to_str().filter(|name| name.starts_with(PREFIX)) else {
                continue;
            };
            let value = value
                .into_string()
                .map_err(|_| format!("{name} tem caracteres que não são UTF-8."))?;
            match &name[PREFIX.len()..] {
                "ORIGIN" => read.origin = Some(Origin::parse(&value)?),
                "LISTEN" => {
                    let address = value.parse().map_err(|_| {
                        "OPEN_FATURA_LISTEN tem de ser um endereço IP e uma porta, como 127.0.0.1:8080."
                    })?;
                    read.listen = Some(address);
                }
                "SCREENS" => read.screens = Some(value.into()),
                "DATABASE" => read.database = Some(Database::parse(&value)?),
                "SIGNING" => read.signing = Some(value.into()),
                "PRINTING" => read.printing = Some(value.into()),
                "KEYS" => read.keys = Some(value.into()),
                "COMPANIES" => read.companies = Some(value.into()),
                "CONTACT_NAME" => read.contact.name = Some(contact::name(value)?),
                "CONTACT_EMAIL" => read.contact.email = Some(contact::email(value)?),
                "CONTACT_PHONE" => read.contact.phone = Some(contact::phone(value)?),
                // The others don't know this name, and refuse to start with it.
                #[cfg(feature = "example-producer")]
                "EXAMPLE_EMAILS" => {
                    if value != "yes" {
                        return Err("OPEN_FATURA_EXAMPLE_EMAILS só pode ser yes.".into());
                    }
                    read.example_emails = true;
                }
                _ => others.push((name.to_string(), value)),
            }
        }
        let is_host = |(name, value): &(String, String)| {
            name[PREFIX.len()..] == *"SERVICE_HOST" && value.parse::<IpAddr>().is_ok()
        };
        let has_service = others.iter().any(is_host);
        others
            .retain(|(name, value)| !is_from_kubernetes(&name[PREFIX.len()..], value, has_service));
        // With the name of another one written wrong, the program would start without it. Of all the ones
        // of a service, this is the name that can be explained.
        let host = others
            .iter()
            .find(|(name, _)| name.ends_with("_SERVICE_HOST"));
        match host.or(others.first()) {
            Some((name, _)) => Err(unknown(name)),
            None => Ok(read),
        }
    }
}

/// Kubernetes puts these in every program, for each service. One called `open-fatura` gets our prefix.
/// Someone can write the same names by mistake, so the value also has to be like the ones it writes.
/// <https://kubernetes.io/docs/concepts/services-networking/service/#environment-variables>
fn is_from_kubernetes(name: &str, value: &str, has_service: bool) -> bool {
    let is_address = || value.parse::<IpAddr>().is_ok();
    let is_port = |text: &str| text.parse::<u16>().is_ok();
    let is_protocol = |text: &str| ["tcp", "udp", "sctp"].contains(&text);
    let is_link = || {
        let parts = value.split_once("://");
        parts.is_some_and(|(protocol, address)| {
            is_protocol(protocol) && address.parse::<SocketAddr>().is_ok()
        })
    };
    match name {
        "SERVICE_HOST" => return is_address(),
        "SERVICE_PORT" => return has_service && is_port(value),
        "PORT" => return is_link(),
        _ => {}
    }
    // A port of the service can have a name.
    if let Some(port) = name.strip_prefix("SERVICE_PORT_") {
        return !port.is_empty() && has_service && is_port(value);
    }
    // Such as `PORT_8080_TCP_ADDR`.
    let mut parts = name.split('_');
    parts.next() == Some("PORT")
        && parts.next().is_some_and(is_port)
        && matches!(parts.next(), Some("TCP" | "UDP" | "SCTP"))
        && match parts.next() {
            None => is_link(),
            Some("PROTO") => is_protocol(value),
            Some("PORT") => is_port(value),
            Some("ADDR") => is_address(),
            Some(_) => false,
        }
        && parts.next().is_none()
}

/// Why the program doesn't start with a name that it doesn't know.
fn unknown(name: &str) -> String {
    let mut reason = format!("{name} não existe. Confirme o nome da variável.");
    if name.ends_with("_SERVICE_HOST") {
        reason += " Se foi o Kubernetes que a criou, por haver um serviço com um nome parecido, ponha \
                   enableServiceLinks: false no pod.";
    }
    reason
}

/// The scheme, the name and the port, as a browser writes them in `Origin`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin(String);

impl Origin {
    pub fn parse(text: &str) -> Result<Self, String> {
        let wrong = || {
            "OPEN_FATURA_ORIGIN tem de ser só o endereço, como https://faturas.exemplo.pt, sem mais \
             nada a seguir. Um nome com acentos escreve-se na forma xn--."
                .to_string()
        };
        let address: Uri = text.parse().map_err(|_| wrong())?;
        let (Some(scheme), Some(authority)) = (address.scheme_str(), address.authority()) else {
            return Err(wrong());
        };
        let is_only_this = address.path() == "/" && address.query().is_none();
        if !is_only_this || authority.as_str().contains('@') {
            return Err(wrong());
        }
        let host = authority.host().to_ascii_lowercase();
        let usual_port = match (scheme, host.as_str()) {
            ("https", _) => 443,
            ("http", "localhost") => 80,
            // The browser doesn't keep the cookie of the session, and nobody would know why they can't
            // sign in.
            ("http", _) => {
                return Err(
                    "OPEN_FATURA_ORIGIN tem de começar por https://. Sem HTTPS, só funciona \
                            em http://localhost, porque o browser não guarda a sessão."
                        .into(),
                );
            }
            _ => return Err(wrong()),
        };
        let has_port = authority.as_str().len() > host.len();
        Ok(Self(match authority.port_u16() {
            Some(0) => return Err(wrong()),
            None if has_port => return Err(wrong()),
            Some(port) if port != usual_port => format!("{scheme}://{host}:{port}"),
            _ => format!("{scheme}://{host}"),
        }))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// The ones that are always needed, for the tests that are about others.
    const NEEDED: [(&str, &str); 4] = [
        ("OPEN_FATURA_DATABASE", "postgres://localhost/open_fatura"),
        ("OPEN_FATURA_SIGNING", "/run/open-fatura/signing"),
        ("OPEN_FATURA_PRINTING", "/usr/bin/open-fatura-impressao"),
        ("OPEN_FATURA_KEYS", "/etc/open-fatura/keys"),
    ];

    fn read(variables: &[(&str, &str)]) -> Result<Config, String> {
        read_only(&[&NEEDED, variables].concat())
    }

    fn read_only(variables: &[(&str, &str)]) -> Result<Config, String> {
        Config::read(
            variables
                .iter()
                .map(|(name, value)| (name.into(), value.into())),
        )
    }

    #[test]
    fn only_the_address_is_needed() {
        let config = read(&[
            ("OPEN_FATURA_ORIGIN", "https://faturas.exemplo.pt"),
            ("PATH", "/"),
        ]);
        let config = config.unwrap();
        assert_eq!(config.origin.as_str(), "https://faturas.exemplo.pt");
        // Only a proxy in the same machine gets to it, unless someone says otherwise.
        assert_eq!(config.listen, "127.0.0.1:8080".parse().unwrap());
        assert_eq!(config.screens, None);
        assert_eq!(config.contact, None);
        // All that is missing at once.
        let reason = read_only(&[]).unwrap_err();
        for (name, _) in [NEEDED.as_slice(), &[("OPEN_FATURA_ORIGIN", "")]].concat() {
            assert!(reason.contains(name), "{reason}");
        }
    }

    const HOST: (&str, &str) = ("OPEN_FATURA_SERVICE_HOST", "10.0.0.11");

    /// Kubernetes writes these for a service called `open-fatura`.
    #[test]
    fn the_variables_of_kubernetes_are_not_ours() {
        let origin = ("OPEN_FATURA_ORIGIN", "https://faturas.exemplo.pt");
        let expected = read(&[origin]).unwrap();
        for (name, value) in [
            HOST,
            ("OPEN_FATURA_SERVICE_HOST", "fd00::11"),
            ("OPEN_FATURA_SERVICE_PORT", "8080"),
            ("OPEN_FATURA_SERVICE_PORT_HTTP", "8080"),
            ("OPEN_FATURA_PORT", "tcp://10.0.0.11:8080"),
            ("OPEN_FATURA_PORT", "tcp://[fd00::11]:8080"),
            ("OPEN_FATURA_PORT_8080_TCP", "tcp://10.0.0.11:8080"),
            ("OPEN_FATURA_PORT_8080_TCP_PROTO", "tcp"),
            ("OPEN_FATURA_PORT_8080_TCP_PORT", "8080"),
            ("OPEN_FATURA_PORT_8080_TCP_ADDR", "10.0.0.11"),
            ("OPEN_FATURA_PORT_53_UDP", "udp://10.0.0.11:53"),
        ] {
            // In any order.
            let config = read(&[origin, (name, value), HOST]);
            assert_eq!(config.as_ref(), Ok(&expected), "{name}={value}");
        }
    }

    #[test]
    fn what_kubernetes_would_not_write_is_refused() {
        let origin = ("OPEN_FATURA_ORIGIN", "https://faturas.exemplo.pt");
        for (name, value) in [
            ("OPEN_FATURA_PORT", "9000"),
            ("OPEN_FATURA_PORT", "10.0.0.11:8080"),
            ("OPEN_FATURA_PORT", "http://10.0.0.11:8080"),
            ("OPEN_FATURA_PORT", "tcp://faturas.exemplo.pt:8080"),
            ("OPEN_FATURA_PORT_8080_TCP", "8080"),
            ("OPEN_FATURA_PORT_8080_TCP_PROTO", "http"),
            ("OPEN_FATURA_PORT_8080_TCP_PORT", "http"),
            ("OPEN_FATURA_PORT_8080_TCP_ADDR", "localhost"),
            ("OPEN_FATURA_SERVICE_PORT", "http"),
            ("OPEN_FATURA_SERVICE_PORT_HTTP", "http"),
            ("OPEN_FATURA_PORTS", "8080"),
            ("OPEN_FATURA_PORT_", "8080"),
            ("OPEN_FATURA_PORT_HTTP", "8080"),
            ("OPEN_FATURA_PORT_8080", "8080"),
            ("OPEN_FATURA_PORT_8080_HTTP", "tcp://10.0.0.11:8080"),
            ("OPEN_FATURA_PORT_8080_TCP_LISTEN", "10.0.0.11"),
            ("OPEN_FATURA_PORT__TCP", "tcp://10.0.0.11:8080"),
            ("OPEN_FATURA_SERVICE", "10.0.0.11"),
            ("OPEN_FATURA_SERVICE_PORT_", "8080"),
        ] {
            let reason = read(&[origin, HOST, (name, value)]).unwrap_err();
            assert!(reason.contains(name), "{name}={value}: {reason}");
        }
        let reason = read(&[origin, ("OPEN_FATURA_SERVICE_HOST", "localhost")]);
        assert!(reason.is_err());
        // A port without the address of a service is something that a person wrote.
        for name in ["OPEN_FATURA_SERVICE_PORT", "OPEN_FATURA_SERVICE_PORT_HTTP"] {
            assert!(read(&[origin, (name, "8080")]).unwrap_err().contains(name));
        }
    }

    /// Nobody can tell them from a wrong name, so the reason says how to do without them.
    #[test]
    fn the_variables_of_another_service_are_explained() {
        let origin = ("OPEN_FATURA_ORIGIN", "https://faturas.exemplo.pt");
        let reason = read(&[
            origin,
            ("OPEN_FATURA_BASE_PORT", "tcp://10.0.0.12:5432"),
            ("OPEN_FATURA_BASE_SERVICE_HOST", "10.0.0.12"),
        ]);
        let reason = reason.unwrap_err();
        assert!(reason.contains("OPEN_FATURA_BASE_SERVICE_HOST"), "{reason}");
        assert!(reason.contains("enableServiceLinks: false"), "{reason}");
        let reason = read(&[origin, ("OPEN_FATURA_LISTEM", "1")]).unwrap_err();
        assert!(!reason.contains("enableServiceLinks"), "{reason}");
    }

    /// The accounts are always the same, and their passwords have a file of their own.
    #[test]
    fn there_are_no_passwords_here() {
        let read = |address: &str| {
            let variables = [("OPEN_FATURA_DATABASE".into(), address.into())];
            Database::read(variables)
        };
        let database = read("postgres://%2Frun%2Fpostgresql/open_fatura").unwrap();
        assert_eq!(
            database.address_for("open_fatura_app"),
            "postgres://open_fatura_app@%2Frun%2Fpostgresql/open_fatura"
        );
        for wrong in [
            "",
            "localhost/open_fatura",
            "mysql://localhost/open_fatura",
            "postgres://localhost",
            "postgres://localhost/",
            "postgres://open_fatura_app@localhost/open_fatura",
            "postgres://open_fatura_app:segredo@localhost/open_fatura",
            "postgres://localhost/open_fatura?password=segredo",
            "postgres://localhost/open_fatura #",
        ] {
            let reason = read(wrong).unwrap_err();
            assert!(reason.contains("PGPASSFILE"), "{reason}");
            assert!(!reason.contains("segredo"), "{reason}");
        }
    }

    #[test]
    fn a_wrong_name_or_value_is_refused_without_repeating_it() {
        let origin = ("OPEN_FATURA_ORIGIN", "https://faturas.exemplo.pt");
        for wrong in [
            ("OPEN_FATURA_LISTEM", "segredo:1"),
            ("OPEN_FATURA_LISTEN", "segredo:1"),
            ("OPEN_FATURA_CONTACT_NAME", "segredo\n"),
            ("OPEN_FATURA_CONTACT_EMAIL", "segredo"),
            ("OPEN_FATURA_CONTACT_PHONE", "segredo"),
            (
                "OPEN_FATURA_ORIGIN",
                "https://ana:segredo@faturas.exemplo.pt",
            ),
        ] {
            let reason = read(&[origin, wrong]).unwrap_err();
            assert!(reason.contains(wrong.0), "{reason}");
            assert!(!reason.contains("segredo"), "{reason}");
        }
    }

    /// A version for others has no emails that only seem to go.
    #[test]
    fn only_a_version_to_try_the_program_pretends_to_send() {
        let origin = ("OPEN_FATURA_ORIGIN", "https://faturas.exemplo.pt");
        assert!(!read(&[origin]).unwrap().example_emails);
        let asked = read(&[origin, ("OPEN_FATURA_EXAMPLE_EMAILS", "yes")]);
        if cfg!(feature = "example-producer") {
            assert!(asked.unwrap().example_emails);
        } else {
            assert!(asked.unwrap_err().contains("não existe"));
        }
        let wrong = read(&[origin, ("OPEN_FATURA_EXAMPLE_EMAILS", "segredo")]);
        assert!(!wrong.unwrap_err().contains("segredo"));
    }

    /// Someone may only have a phone, and a name says who that is.
    #[test]
    fn any_of_the_three_is_a_contact() {
        let origin = ("OPEN_FATURA_ORIGIN", "https://faturas.exemplo.pt");
        let name = ("OPEN_FATURA_CONTACT_NAME", "Ana");
        let email = ("OPEN_FATURA_CONTACT_EMAIL", "apoio@exemplo.pt");
        let phone = ("OPEN_FATURA_CONTACT_PHONE", "+351 200 000 000");
        let some = |(_, value): (&str, &str)| Some(value.to_string());
        for (variables, expected) in [
            (vec![name], [some(name), None, None]),
            (vec![email], [None, some(email), None]),
            (vec![phone], [None, None, some(phone)]),
            (
                vec![name, email, phone],
                [some(name), some(email), some(phone)],
            ),
        ] {
            let [name, email, phone] = expected;
            let config = read(&[&[origin], &variables[..]].concat()).unwrap();
            assert_eq!(config.contact, Some(Contact { name, email, phone }));
        }
    }

    /// Anything else would never be the same as what a browser sends.
    #[test]
    fn the_address_is_written_as_browsers_do() {
        for (text, origin) in [
            ("https://Faturas.Exemplo.pt/", "https://faturas.exemplo.pt"),
            (
                "https://faturas.exemplo.pt:443",
                "https://faturas.exemplo.pt",
            ),
            (
                "https://faturas.exemplo.pt:8443",
                "https://faturas.exemplo.pt:8443",
            ),
            ("https://[::1]:8443", "https://[::1]:8443"),
            ("http://localhost:5173", "http://localhost:5173"),
            ("http://localhost:80", "http://localhost"),
        ] {
            assert_eq!(Origin::parse(text).unwrap().as_str(), origin);
        }
        for wrong in [
            "",
            "faturas.exemplo.pt",
            "https://",
            "https://faturas.exemplo.pt/app",
            "https://faturas.exemplo.pt/?a=1",
            "https://faturas.exemplo.pt:",
            "https://faturas.exemplo.pt:0",
            "https://faturas.exemplo.pt:99999",
            "https://ana@faturas.exemplo.pt",
            "https://faturação.pt",
            "ftp://faturas.exemplo.pt",
            "null",
        ] {
            assert!(Origin::parse(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn without_https_it_only_works_in_localhost() {
        for wrong in [
            "http://faturas.exemplo.pt",
            "http://192.168.1.10:8080",
            "http://localhost.exemplo.pt",
        ] {
            assert!(
                Origin::parse(wrong).unwrap_err().contains("HTTPS"),
                "{wrong}"
            );
        }
    }
}

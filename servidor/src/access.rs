// SPDX-License-Identifier: AGPL-3.0-or-later
//! Signing in, and the people of each company. The rules are in the database, in
//! `0007_access.sql`. This makes the random values and works out Argon2id.

use crate::emails::is_address;
use crate::installing::{check_administrator, check_details, check_name};
use crate::issue::is_surely_newer;
use crate::issue::{begin, refuse_privileges};
use crate::problem::{FieldProblem, ProblemCode};
use argon2::{Algorithm, Argon2, Params, Version};
use sha2::{Digest, Sha256};
use sqlx::postgres::{PgConnection, PgPool, PgRow};
use sqlx::{Connection, PgExecutor, Postgres, Row, Transaction};
use std::sync::Arc;
use std::time::Duration;
use std::{error, fmt};
use tokio::sync::Semaphore;
use tokio::task::spawn_blocking;
use tokio::time::timeout;
use unicode_normalization::UnicodeNormalization;
use uuid::Uuid;

/// NIST SP 800-63B-4, 3.1.1.2: at least 15 characters when there is no second factor, and no rules
/// about which ones.
const PASSWORD_LENGTH: std::ops::RangeInclusive<usize> = 15..=128;
/// Each one takes 19 MiB while it lasts.
const PASSWORDS_AT_A_TIME: usize = 4;
const WAIT_FOR_A_PLACE: Duration = Duration::from_secs(2);

/// Why someone didn't get in, or couldn't change who does. People read these, so they are in
/// Portuguese (Despacho n.º 8632/2014, 3.2.11), and say what to do. What only helps whoever fixes the
/// program is in `Debug`.
#[derive(Debug)]
pub enum AccessError {
    /// It never says which of the two is wrong.
    WrongCredentials,
    /// The current one, when changing it. Here there is only one that can be wrong.
    WrongPassword,
    TooManyAttempts {
        seconds: u32,
    },
    /// There is no session, or it ended.
    SignedOut,
    /// Someone asked for another password. The session only works for [`Access::change_password`].
    MustChangePassword,
    /// The person left the company, or was never there. The same for a company that doesn't exist.
    NotInCompany,
    /// Only administrators of the company can do this.
    NotAllowed,
    /// The code doesn't exist, was already used or is too old.
    InvalidCode,
    LoginTaken,
    /// Between 3 and 100 letters, digits and `._@+-`, without accents.
    InvalidLogin,
    /// At least 15 characters.
    PasswordTooShort,
    /// Up to 128 characters.
    PasswordTooLong,
    SamePassword,
    /// Whoever knows the name would know the password.
    PasswordIsLogin,
    /// Too many names that already exist were tried in this company today.
    TooManyNames {
        seconds: u32,
    },
    /// The code of a user is never used again (Despacho n.º 8632/2014, 3.3.6).
    UserCodeTaken,
    /// An invitation with this user code still works, and it has another name or another role.
    AlreadyInvited,
    /// Someone already came in with the invitation, so it can't be withdrawn.
    InvitationUsed,
    /// Someone else changed it after it was read, and this changed nothing.
    Changed,
    /// With the same identifier and another kind or another code, such as when an answer got lost and someone corrected it.
    SeriesAlreadyCreated,
    /// Everything to correct in a person or in a company.
    Fields(Vec<FieldProblem>),
    InvalidNif,
    AlreadyMember,
    UnknownMember,
    /// Only [`reset_access`] says this. Signing in never does.
    UnknownLogin,
    /// The person never chose a name to sign in with, so there is no password to recover.
    NeedsInvitation,
    /// A code would let whoever has the session choose a password without knowing the old one.
    CodeForOneself,
    /// The person also works in another company of the same database. Each database only takes one, so nobody gets
    /// this: it's a second protection, for the day when the first one fails.
    OnlyInstallation,
    /// Nobody comes in until [`use_restored_copy`](crate::use_restored_copy).
    RestoredCopy,
    /// A newer version of the program changed the tables, and this one could leave something out of what it writes.
    NewerDatabase,
    LastAdministrator,
    UnknownCompany,
    /// The database already has one, and each company has a database of its own (docs/duvidas-at.md, 4.4).
    AnotherCompany,
    /// Another rule of the database, by name, or a character that Postgres doesn't take.
    Invalid(String),
    /// Too many people are signing in at the same time. Try again.
    Busy,
    /// The system has no random numbers, or Argon2id refused what it got.
    Failed(String),
    Database(sqlx::Error),
}

impl fmt::Display for AccessError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::WrongCredentials => "o nome ou a palavra-passe não estão certos",
            Self::WrongPassword => "a palavra-passe atual não está certa",
            Self::TooManyAttempts { seconds } => {
                return match seconds.div_ceil(60) {
                    0 | 1 => f.write_str("demasiadas tentativas: aguarde 1 minuto"),
                    minutes => write!(f, "demasiadas tentativas: aguarde {minutes} minutos"),
                };
            }
            Self::SignedOut => "a sessão terminou: entre outra vez",
            Self::MustChangePassword => "antes de continuar, tem de mudar a palavra-passe",
            Self::NotInCompany => "já não faz parte desta empresa",
            Self::NotAllowed => "só um administrador da empresa pode fazer isto",
            Self::InvalidCode => {
                "o código não existe, já foi usado ou passou do prazo: peça outro a quem lho deu"
            }
            Self::LoginTaken => {
                "esse nome de entrada já existe: se for o seu, entre e aceite o convite; se não, \
                 escolha outro"
            }
            Self::InvalidLogin => {
                "o nome de entrada tem entre 3 e 100 letras sem acentos, algarismos ou ._@+-"
            }
            Self::PasswordTooShort => {
                "a palavra-passe tem de ter pelo menos 15 caracteres: por exemplo, quatro palavras"
            }
            Self::PasswordTooLong => "a palavra-passe não pode ter mais de 128 caracteres",
            Self::SamePassword => "escolha uma palavra-passe diferente da antiga",
            Self::PasswordIsLogin => "a palavra-passe não pode ser igual ao nome de entrada",
            Self::TooManyNames { seconds } => {
                f.write_str("nesta empresa já se tentaram demasiados nomes que existem: ")?;
                return match seconds.div_ceil(60 * 60) {
                    0 | 1 => f.write_str("aguarde 1 hora"),
                    hours => write!(f, "aguarde {hours} horas"),
                };
            }
            Self::UserCodeTaken => {
                "esse código de utilizador já foi usado nesta empresa: escolha outro"
            }
            Self::AlreadyInvited => {
                "já há um convite por aceitar com esse código de utilizador, com outro nome ou outro \
                 papel: retire-o primeiro ou escolha outro código"
            }
            Self::InvitationUsed => {
                "este convite já foi aceite: se a pessoa não devia ter entrado, retire-a da empresa"
            }
            Self::Changed => "foi alterado entretanto noutro sítio: veja como está agora",
            Self::SeriesAlreadyCreated => "a série já foi criada, com outro tipo ou outro código",
            Self::Fields(problems) => {
                let names: Vec<_> = problems.iter().map(|it| name_of(it.field)).collect();
                return write!(f, "há campos por corrigir: {}", names.join(", "));
            }
            Self::InvalidNif => "o NIF tem nove algarismos e não começa por zero",
            Self::AlreadyMember => "já faz parte desta empresa",
            Self::UnknownMember => "essa pessoa não está na empresa",
            Self::UnknownLogin => "ninguém entra com esse nome",
            Self::NeedsInvitation => "esta pessoa ainda não tem nome de entrada: envie-lhe um convite",
            Self::CodeForOneself => {
                "para mudar a sua palavra-passe, escreva também a atual: se a esqueceu, peça um código \
                 a quem gere esta instalação"
            }
            Self::RestoredCopy => "a base de dados foi reposta de uma cópia e ainda não está a uso",
            Self::NewerDatabase => "uma versão mais nova do programa já atualizou a base de dados",
            Self::OnlyInstallation => {
                "não é possível mudar o acesso desta pessoa: peça-o a quem gere esta instalação"
            }
            Self::LastAdministrator => {
                "a empresa tem de ficar com um administrador: escolha outro primeiro"
            }
            Self::UnknownCompany => "essa empresa não existe",
            Self::AnotherCompany => {
                "esta base de dados já é de uma empresa, e cada empresa tem a sua"
            }
            Self::Invalid(_) => "há um campo mal preenchido",
            Self::Busy => "há muitos pedidos ao mesmo tempo: tente outra vez",
            Self::Failed(_) | Self::Database(_) => "ocorreu uma falha no programa: tente outra vez",
        })
    }
}

/// A field, for whoever has to correct it.
fn name_of(field: Option<&str>) -> &str {
    match field {
        Some("name") => "nome",
        Some("user_code") => {
            "código de utilizador (entre 1 e 30 letras sem acentos, algarismos ou ._@-)"
        }
        Some("address") => "morada",
        Some("city") => "localidade",
        Some("postal_code") => "código postal",
        Some("kind") => "tipo de empresa",
        Some("registry") => "conservatória",
        Some("capital") => "capital social",
        Some("time_zone") => "fuso horário (o do continente, da Madeira ou dos Açores)",
        field => field.unwrap_or("?"),
    }
}

impl error::Error for AccessError {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        match self {
            Self::Database(error) => Some(error),
            _ => None,
        }
    }
}

impl From<sqlx::Error> for AccessError {
    fn from(error: sqlx::Error) -> Self {
        let Some(database) = error.as_database_error() else {
            return Self::Database(error);
        };
        let rule = database.constraint().unwrap_or_default();
        match (rule, database.code().as_deref()) {
            ("needs_a_session", _) => Self::SignedOut,
            ("restored_copy", _) => Self::RestoredCopy,
            ("needs_a_new_password", _) => Self::MustChangePassword,
            ("needs_a_membership", _) => Self::NotInCompany,
            ("needs_an_administrator", _) => Self::NotAllowed,
            ("access_code_works", _) => Self::InvalidCode,
            ("sign_ins_login_key", _) => Self::LoginTaken,
            ("sign_ins_login_check", _) => Self::InvalidLogin,
            ("memberships_code", _) => Self::UserCodeTaken,
            ("access_not_invited_yet", _) => Self::AlreadyInvited,
            ("access_of_a_pending_invitation", _) => Self::InvitationUsed,
            ("access_of_the_last_revision", _) => Self::Changed,
            ("series_created_once", _) => Self::SeriesAlreadyCreated,
            ("companies_nif_check", _) => Self::InvalidNif,
            ("access_not_a_member_yet", _) => Self::AlreadyMember,
            ("access_of_a_member", _) => Self::UnknownMember,
            ("access_of_a_login", _) => Self::UnknownLogin,
            ("access_of_who_signs_in", _) => Self::NeedsInvitation,
            ("access_of_someone_else", _) => Self::CodeForOneself,
            ("access_only_here", _) => Self::OnlyInstallation,
            ("equity_of_this_capital", _) => Self::Fields(vec![FieldProblem::new(
                ProblemCode::CapitalChanged,
                "equity",
            )]),
            ("access_keeps_an_admin", _) => Self::LastAdministrator,
            ("access_of_a_company", _) => Self::UnknownCompany,
            ("only_one_company", _) => Self::AnotherCompany,
            // A check, and a character that Postgres doesn't take.
            (rule, Some("23514" | "22021")) => Self::Invalid(rule.to_string()),
            // Serialization failure, deadlock and lock timeout.
            (_, Some("40001" | "40P01" | "55P03")) => Self::Busy,
            _ => Self::Database(error),
        }
    }
}

fn random<const N: usize>() -> Result<[u8; N], AccessError> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|error| AccessError::Failed(error.to_string()))?;
    Ok(bytes)
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn from_hex<const N: usize>(text: &str) -> Option<[u8; N]> {
    if text.len() != 2 * N || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let mut bytes = [0; N];
    for (byte, digits) in bytes.iter_mut().zip(text.as_bytes().chunks(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()?;
    }
    Some(bytes)
}

/// Someone who signed in. Whoever has the value takes their place, so it only goes in their cookie:
/// never in a log, in an address or in the database, which only knows its SHA-256.
#[derive(Clone, PartialEq, Eq)]
pub struct Session {
    value: [u8; 32],
    hash: [u8; 32],
}

impl Session {
    fn new() -> Result<Self, AccessError> {
        random().map(Self::with)
    }

    fn with(value: [u8; 32]) -> Self {
        let hash = Sha256::digest(value).into();
        Self { value, hash }
    }

    /// Reads the value of a cookie. One that looks right may still have ended.
    pub fn parse(cookie: &str) -> Option<Self> {
        from_hex(cookie).map(Self::with)
    }

    /// Which session it is, for whoever may know it but not use it, such as the screens. Nobody can sign in with
    /// it or find the value from it, and it isn't what the database has.
    pub fn entry(&self) -> String {
        let mut hash = Sha256::new_with_prefix(b"open-fatura entry");
        hash.update(self.value);
        to_hex(&hash.finalize()[..16])
    }

    /// The value of the cookie.
    pub fn expose(&self) -> String {
        to_hex(&self.value)
    }

    fn hash(&self) -> [u8; 32] {
        self.hash
    }
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Session(..)")
    }
}

/// A code that works once, to come in for the first time or to choose another password. It's shown
/// only when it's made, for someone to hand it over.
#[derive(Clone, PartialEq, Eq)]
pub struct Code([u8; 16]);

impl Code {
    pub(crate) fn new() -> Result<Self, AccessError> {
        random().map(Self)
    }

    /// Reads what someone wrote, with or without the hyphens.
    pub fn parse(text: &str) -> Option<Self> {
        let digits: String = text
            .chars()
            .filter(|it| *it != '-' && !it.is_whitespace())
            .collect();
        from_hex(&digits).map(Self)
    }

    /// In groups of four, which are easier to copy.
    pub fn expose(&self) -> String {
        self.0.chunks(2).map(to_hex).collect::<Vec<_>>().join("-")
    }

    pub(crate) fn hash(&self) -> [u8; 32] {
        Sha256::digest(self.0).into()
    }
}

impl fmt::Debug for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Code(..)")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Also cancels documents, exports them, and says who is in the company.
    Admin,
    /// Issues documents.
    Member,
    /// Only sees and exports, such as an accountant. Issues and changes nothing.
    Reader,
}

impl Role {
    fn name(self) -> &'static str {
        match self {
            Self::Admin => "admin",
            Self::Member => "member",
            Self::Reader => "reader",
        }
    }

    pub(crate) fn from_name(name: &str) -> Result<Self, sqlx::Error> {
        [Self::Admin, Self::Member, Self::Reader]
            .into_iter()
            .find(|role| role.name() == name)
            .ok_or_else(|| sqlx::Error::Decode(format!("the role {name}").into()))
    }
}

/// How long sessions last. An installation can make them shorter, but not longer.
#[derive(Debug, Clone, Copy)]
pub struct SessionLimits {
    /// Since the person signed in. Up to 12 hours.
    pub lasts: Duration,
    /// Without being used. Up to 60 minutes.
    pub idle: Duration,
}

impl Default for SessionLimits {
    fn default() -> Self {
        Self {
            lasts: Duration::from_secs(12 * 60 * 60),
            idle: Duration::from_secs(60 * 60),
        }
    }
}

/// Who is signed in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedIn {
    pub login: String,
    /// The only thing left to do is [`Access::change_password`].
    pub must_change_password: bool,
}

/// What a screen shows about a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AboutSession {
    pub login: String,
    /// Then there is no membership.
    pub must_change_password: bool,
    pub company_name: String,
    pub company_nif: String,
    /// The user code and the role. `None` for someone who left the company.
    pub membership: Option<(String, Role)>,
}

/// One of the companies of a person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Membership {
    pub company: Uuid,
    pub company_name: String,
    /// `SourceID` in SAF-T.
    pub user_code: String,
    pub role: Role,
}

/// What a code is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodeUse {
    /// Someone new uses [`Access::join`], and someone who already signs in uses [`Access::accept`].
    Invitation { company_name: String, name: String },
    /// For [`Access::recover`].
    Recovery { login: String },
}

/// Someone to invite.
#[derive(Debug, Clone, Copy)]
pub struct Invitation<'a> {
    /// `SourceID` in SAF-T. It never changes, and nobody else can have it afterwards.
    pub user_code: &'a str,
    pub name: &'a str,
    pub role: Role,
}

/// A code that was just made, and until when it works.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewCode {
    pub code: Code,
    /// Seconds since 1970 (UTC).
    pub ends_at: i64,
}

/// Everyone who works or worked in a company, and the invitations that nobody accepted. Each list is by user code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Staff {
    pub people: Vec<Colleague>,
    pub invitations: Vec<PendingInvitation>,
}

/// Someone of a company, for its administrators. Their name to sign in with isn't here, because it's half of what
/// someone needs to come in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Colleague {
    pub user: Uuid,
    /// To say when changing them, in [`Access::change_member`].
    pub revision: i64,
    pub user_code: String,
    pub name: String,
    pub role: Role,
    pub has_left: bool,
    /// Only these count for the administrator that a company always has.
    pub can_sign_in: bool,
    /// When they came into the company, in seconds since 1970 (UTC). It's the last time, for whoever left and came
    /// back. `None` for whoever comes from before anyone could sign in.
    pub joined_at: Option<i64>,
    /// The user code of whoever made the invitation. `None` if it was whoever runs the installation, and if the log
    /// doesn't say: whoever comes back is invited with another user code, and keeps the first one.
    pub invited_by: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingInvitation {
    pub id: Uuid,
    pub user_code: String,
    pub name: String,
    pub role: Role,
    /// Seconds since 1970 (UTC). It can already have passed.
    pub ends_at: i64,
}

pub(crate) fn all_right(problems: Vec<FieldProblem>) -> Result<(), AccessError> {
    match problems.is_empty() {
        true => Ok(()),
        false => Err(AccessError::Fields(problems)),
    }
}

/// What an administrator can change in a company. The NIF never changes.
#[derive(Debug, Clone, Copy)]
pub struct CompanyDetails<'a> {
    pub name: &'a str,
    pub address: &'a str,
    pub city: &'a str,
    pub postal_code: &'a str,
    /// Such as `Europe/Lisbon`.
    pub time_zone: &'a str,
}

/// How much work Argon2id takes. It's saved with each password, so that it can go up later.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Cost {
    memory_kib: i32,
    passes: i32,
    lanes: i32,
}

impl Cost {
    /// OWASP, Password Storage Cheat Sheet. `sign_in_parameters` has the same numbers, for the names
    /// that don't exist.
    const CURRENT: Self = Self {
        memory_kib: 19 * 1024,
        passes: 2,
        lanes: 1,
    };

    fn result(self, password: &str, salt: &[u8]) -> Result<[u8; 32], argon2::Error> {
        let number = |value: i32| u32::try_from(value).unwrap_or_default();
        let params = Params::new(
            number(self.memory_kib),
            number(self.passes),
            number(self.lanes),
            Some(32),
        )?;
        let mut result = [0; 32];
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params).hash_password_into(
            password.as_bytes(),
            salt,
            &mut result,
        )?;
        Ok(result)
    }
}

/// The same password can have its accents written in more than one way, depending on the device (NIST
/// SP 800-63B-4, 3.1.1.2). One that is too long stays too long, but no longer than that.
fn normalize(password: &str) -> String {
    password
        .nfkc()
        .take(PASSWORD_LENGTH.end() + 1)
        .collect::<String>()
}

/// The name to sign in with, as the database keeps it. Most passwords in the wrong place stop here. One
/// that could be a name doesn't, and `setup.sql` keeps it out of the log.
fn check_login(login: &str) -> Result<String, AccessError> {
    let login = login.trim().to_ascii_lowercase();
    let right = |byte: u8| byte.is_ascii_alphanumeric() || b"._@+-".contains(&byte);
    if (3..=100).contains(&login.len()) && login.bytes().all(right) {
        Ok(login)
    } else {
        Err(AccessError::InvalidLogin)
    }
}

/// What the database gets to look for a name.
fn login_hash(login: &str) -> [u8; 32] {
    Sha256::digest(login.trim().to_ascii_lowercase()).into()
}

fn check_new(password: &str, login: &str) -> Result<String, AccessError> {
    let password = normalize(password);
    let length = password.chars().count();
    if length < *PASSWORD_LENGTH.start() {
        return Err(AccessError::PasswordTooShort);
    }
    if length > *PASSWORD_LENGTH.end() {
        return Err(AccessError::PasswordTooLong);
    }
    if password.trim().eq_ignore_ascii_case(login.trim()) {
        return Err(AccessError::PasswordIsLogin);
    }
    Ok(password)
}

/// Everything that is wrong with the name and the password that someone new chose. [`Access::join`] only
/// says the first thing, and this lets a screen show both.
pub fn check_choices(login: &str, password: &str) -> Vec<AccessError> {
    let login_problem = check_login(login).err();
    login_problem
        .into_iter()
        .chain(check_new(password, login).err())
        .collect()
}

/// A new password, as the database gets it.
struct NewPassword {
    salt: [u8; 16],
    result: [u8; 32],
}

/// The passwords being worked out at the same time, in all the companies of the program. Each one takes memory and
/// a processor, so this can't grow with how many companies there are.
#[derive(Debug, Clone)]
pub struct Passwords(Arc<Semaphore>);

impl Default for Passwords {
    fn default() -> Self {
        Self(Arc::new(Semaphore::new(PASSWORDS_AT_A_TIME)))
    }
}

impl PartialEq for Passwords {
    /// Whether they are the same places.
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Passwords {
    /// For a company that doesn't exist. It takes as much work as a wrong password, so that nobody finds out by the
    /// time, and never lets anyone in.
    pub async fn pretend(&self, login: &str, password: &str) -> AccessError {
        let salt = login_hash(login)[..16].to_vec();
        match self
            .work_out(normalize(password), Cost::CURRENT, salt)
            .await
        {
            Ok(_) => AccessError::WrongCredentials,
            Err(error) => error,
        }
    }

    /// Argon2id, in another thread, so that everything else goes on in the meantime.
    async fn work_out(
        &self,
        password: String,
        cost: Cost,
        salt: Vec<u8>,
    ) -> Result<[u8; 32], AccessError> {
        let place = timeout(WAIT_FOR_A_PLACE, Arc::clone(&self.0).acquire_owned()).await;
        let Ok(Ok(place)) = place else {
            return Err(AccessError::Busy);
        };
        let work = spawn_blocking(move || {
            // Until the end, even if whoever asked has given up.
            let _place = place;
            cost.result(&password, &salt)
        });
        match work.await {
            // Postgres can write what it's asked in its log. This way, not even that goes there.
            Ok(Ok(result)) => Ok(Sha256::digest(result).into()),
            Ok(Err(error)) => Err(AccessError::Failed(error.to_string())),
            Err(error) => Err(AccessError::Failed(error.to_string())),
        }
    }
}

/// Signs people in, and changes who can.
#[derive(Debug)]
pub struct Access {
    pub(crate) pool: PgPool,
    limits: SessionLimits,
    passwords: Passwords,
}

impl Access {
    /// The pool has to use the account `open_fatura_app`, or another one with as few privileges.
    pub async fn new(pool: PgPool, limits: SessionLimits) -> Result<Self, sqlx::Error> {
        let longest = SessionLimits::default();
        let minute = Duration::from_secs(60);
        if !(minute..=longest.lasts).contains(&limits.lasts)
            || !(minute..=longest.idle).contains(&limits.idle)
        {
            let reason = "sessions last up to 12 hours, and up to 60 minutes without being used";
            return Err(sqlx::Error::Configuration(reason.into()));
        }
        refuse_privileges(&pool).await?;
        Ok(Self {
            pool,
            limits,
            passwords: Passwords::default(),
        })
    }

    pub fn passwords(&self) -> &Passwords {
        &self.passwords
    }

    /// With the same places for passwords as other companies.
    pub fn sharing(self, passwords: &Passwords) -> Self {
        Self {
            passwords: passwords.clone(),
            ..self
        }
    }

    /// The result for the password that someone says is the one of this name.
    async fn try_password(
        &self,
        login_hash: &[u8; 32],
        password: &str,
    ) -> Result<[u8; 32], AccessError> {
        let row = sqlx::query("select * from sign_in_parameters($1)")
            .bind(&login_hash[..])
            .fetch_one(&self.pool)
            .await?;
        let cost = Cost {
            memory_kib: row.try_get("memory_kib")?,
            passes: row.try_get("passes")?,
            lanes: row.try_get("lanes")?,
        };
        self.passwords
            .work_out(normalize(password), cost, row.try_get("salt")?)
            .await
    }

    async fn new_password(&self, password: String) -> Result<NewPassword, AccessError> {
        let salt = random::<16>()?;
        let result = self
            .passwords
            .work_out(password, Cost::CURRENT, salt.to_vec())
            .await?;
        Ok(NewPassword { salt, result })
    }

    /// Signs in. A wrong password and a name that doesn't exist look the same and count the same.
    pub async fn sign_in(&self, login: &str, password: &str) -> Result<Session, AccessError> {
        let login = login_hash(login);
        let result = self.try_password(&login, password).await?;
        let session = Session::new()?;
        let mut tx = begin_alone(&self.pool).await?;
        // Without waiting for the other machine, like the next two.
        let row = sqlx::query(
            "select s.*, set_config('synchronous_commit', 'local', true)
             from sign_in($1, $2, $3, $4 * interval '1 second', $5 * interval '1 second') s",
        )
        .bind(&login[..])
        .bind(&result[..])
        .bind(&session.hash()[..])
        .bind(seconds(self.limits.lasts))
        .bind(seconds(self.limits.idle))
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        check_outcome(&row)?;
        Ok(session)
    }

    /// Who has this session. Call it in every request, because it also keeps the session from ending.
    pub async fn session(&self, session: &Session) -> Result<SignedIn, AccessError> {
        // Alone in its transaction, because nothing in it waits for the other machine, and a document has to.
        let row = sqlx::query(
            "select login, must_change, set_config('synchronous_commit', 'local', true)
             from use_session($1)",
        )
        .bind(&session.hash()[..])
        .fetch_optional(&self.pool)
        .await?
        .ok_or(AccessError::SignedOut)?;
        Ok(SignedIn {
            login: row.try_get("login")?,
            must_change_password: row.try_get("must_change")?,
        })
    }

    /// The same, and whose company it is. The session doesn't last longer for this.
    pub async fn about_session(
        &self,
        session: &Session,
        company: Uuid,
    ) -> Result<AboutSession, AccessError> {
        let row = sqlx::query("select * from about_session($1, $2)")
            .bind(&session.hash()[..])
            .bind(company)
            .fetch_optional(&self.pool)
            .await?
            .ok_or(AccessError::SignedOut)?;
        let role: Option<&str> = row.try_get("role")?;
        Ok(AboutSession {
            login: row.try_get("login")?,
            must_change_password: row.try_get("must_change")?,
            company_name: row.try_get("company_name")?,
            company_nif: row.try_get("nif")?,
            membership: match role {
                Some(role) => Some((row.try_get("code")?, Role::from_name(role)?)),
                None => None,
            },
        })
    }

    /// See [`second_copy`].
    pub async fn second_copy(&self) -> Result<SecondCopy, AccessError> {
        Ok(second_copy(&self.pool).await?)
    }

    /// Ends the session. It can already have ended.
    pub async fn sign_out(&self, session: &Session) -> Result<(), AccessError> {
        sqlx::query("select end_session($1), set_config('synchronous_commit', 'local', true)")
            .bind(&session.hash()[..])
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Changes the password of whoever has this session. It ends all of their sessions, and gives a
    /// new one.
    pub async fn change_password(
        &self,
        session: &Session,
        old: &str,
        new: &str,
    ) -> Result<Session, AccessError> {
        let login = self.session(session).await?.login;
        let new = check_new(new, &login)?;
        if new == normalize(old) {
            return Err(AccessError::SamePassword);
        }
        let old = self.try_password(&login_hash(&login), old).await?;
        let new = self.new_password(new).await?;
        let next = Session::new()?;
        let mut tx = begin_alone(&self.pool).await?;
        let row = sqlx::query("select * from change_password($1, $2, $3, $4, $5, $6, $7, $8)")
            .bind(&session.hash()[..])
            .bind(&old[..])
            .bind(&new.salt[..])
            .bind(Cost::CURRENT.memory_kib)
            .bind(Cost::CURRENT.passes)
            .bind(Cost::CURRENT.lanes)
            .bind(&new.result[..])
            .bind(&next.hash()[..])
            .fetch_one(&mut *tx)
            .await?;
        tx.commit().await?;
        check_outcome(&row).map_err(|error| match error {
            AccessError::WrongCredentials => AccessError::WrongPassword,
            error => error,
        })?;
        Ok(next)
    }

    /// The companies of whoever has this session, by name. None if they have to change the password
    /// first.
    pub async fn companies(&self, session: &Session) -> Result<Vec<Membership>, AccessError> {
        let rows = sqlx::query("select * from my_companies($1)")
            .bind(&session.hash()[..])
            .fetch_all(&self.pool)
            .await?;
        rows.iter()
            .map(|row| {
                Ok(Membership {
                    company: row.try_get("company_id")?,
                    company_name: row.try_get("name")?,
                    user_code: row.try_get("code")?,
                    role: Role::from_name(row.try_get("role")?)?,
                })
            })
            .collect()
    }

    /// What a code is for, without using it.
    pub async fn about(&self, code: &Code) -> Result<CodeUse, AccessError> {
        let row = sqlx::query("select * from about_code($1)")
            .bind(&code.hash()[..])
            .fetch_optional(&self.pool)
            .await?
            .ok_or(AccessError::InvalidCode)?;
        Ok(if row.try_get("invites")? {
            CodeUse::Invitation {
                company_name: row.try_get("company")?,
                name: row.try_get("name")?,
            }
        } else {
            CodeUse::Recovery {
                login: row.try_get("login")?,
            }
        })
    }

    /// Whether the database still answers, with a connection that is open or another one.
    pub async fn answers(&self) -> bool {
        sqlx::query("select 1").execute(&self.pool).await.is_ok()
    }

    /// Whether someone in this company already has this name. Only for whoever has an invitation that works.
    pub async fn is_taken(&self, code: &Code, login: &str) -> Result<bool, AccessError> {
        let taken = sqlx::query_scalar("select is_name_taken($1, $2)")
            .bind(&code.hash()[..])
            .bind(&login_hash(login)[..])
            .fetch_one(&self.pool)
            .await?;
        Ok(taken)
    }

    /// Uses an invitation to come in for the first time. The person chooses the name and the password,
    /// and then signs in with them. Gives the name as it was saved. After five names that other people have, the code stops working,
    /// and after 20 in a day nobody else joins the company until the next one.
    pub async fn join(
        &self,
        code: &Code,
        login: &str,
        password: &str,
    ) -> Result<String, AccessError> {
        let login = check_login(login)?;
        let password = check_new(password, &login)?;
        // Before the work, or anyone could keep the machine busy.
        self.about(code).await?;
        let new = self.new_password(password).await?;
        let mut tx = begin_alone(&self.pool).await?;
        refuse_newer(&mut tx).await?;
        let row = sqlx::query("select * from join_company($1, $2, $3, $4, $5, $6, $7)")
            .bind(&code.hash()[..])
            .bind(&login)
            .bind(&new.salt[..])
            .bind(Cost::CURRENT.memory_kib)
            .bind(Cost::CURRENT.passes)
            .bind(Cost::CURRENT.lanes)
            .bind(&new.result[..])
            .fetch_one(&mut *tx)
            .await?;
        // Only after saving it, or the names that exist wouldn't count.
        tx.commit().await?;
        match row.try_get("outcome")? {
            "ok" => Ok(login),
            "taken" => Err(AccessError::LoginTaken),
            _ => Err(AccessError::TooManyNames {
                seconds: wait_seconds(&row)?,
            }),
        }
    }

    /// Uses an invitation to add a company to someone who already signs in, and gives their name.
    /// Whoever comes back to a company keeps the user code they had there.
    pub async fn accept(&self, session: &Session, code: &Code) -> Result<String, AccessError> {
        let mut tx = begin_alone(&self.pool).await?;
        refuse_newer(&mut tx).await?;
        let login = sqlx::query_scalar("select accept_invite($1, $2)")
            .bind(&session.hash()[..])
            .bind(&code.hash()[..])
            .fetch_one(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(login)
    }

    /// Uses a code to choose another password. It ends every session, and gives the name to sign in
    /// with.
    pub async fn recover(&self, code: &Code, password: &str) -> Result<String, AccessError> {
        let login = match self.about(code).await? {
            CodeUse::Recovery { login } => login,
            CodeUse::Invitation { .. } => return Err(AccessError::InvalidCode),
        };
        let password = check_new(password, &login)?;
        let new = self.new_password(password).await?;
        let mut tx = begin_alone(&self.pool).await?;
        let login = sqlx::query_scalar("select recover_access($1, $2, $3, $4, $5, $6)")
            .bind(&code.hash()[..])
            .bind(&new.salt[..])
            .bind(Cost::CURRENT.memory_kib)
            .bind(Cost::CURRENT.passes)
            .bind(Cost::CURRENT.lanes)
            .bind(&new.result[..])
            .fetch_one(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(login)
    }

    /// Ends the connections, after the ones that are being used. Nothing works afterwards.
    pub async fn close(&self) {
        self.pool.close().await;
    }

    /// Deletes the failed attempts of more than a day ago, and the sessions and codes that ended more
    /// than 90 days ago. Call it once a day.
    pub async fn forget_old(&self) -> Result<(), AccessError> {
        let mut tx = begin_alone(&self.pool).await?;
        refuse_newer(&mut tx).await?;
        sqlx::query("select forget_old_access()")
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Who is in the company, for its administrators.
    pub async fn people(&self, company: Uuid, session: &Session) -> Result<Staff, AccessError> {
        let mut tx = begin_for(&self.pool, company, session).await?;
        let rows = sqlx::query(
            "with entries as materialized (
                 select action, at, user_code, lower(case action
                     when 'joined the company' then user_code else details ->> 'user_code'
                 end) as about
                 from audit_log
                 where company_id = current_company()
                     and action in ('joined the company', 'invited a person')
             )
             select p.is_invitation, p.id, p.user_code, p.name, p.role, p.revision, p.has_left,
                 p.can_sign_in, floor(extract(epoch from p.ends_at))::bigint as ends_at,
                 floor(extract(epoch from j.at))::bigint as joined_at, (
                     -- Each invitation takes the place of the one before, and nobody is invited with a code that
                     -- someone already has. One from before the last time that they were in was for that time.
                     select i.user_code from entries i
                     where i.action = 'invited a person' and i.about = lower(p.user_code)
                         and (j.before is null or i.at > j.before)
                     order by i.at desc limit 1
                 ) as invited_by
             from company_people() p left join lateral (
                 select max(e.at) as at, (array_agg(e.at order by e.at desc))[2] as before
                 from entries e
                 where e.action = 'joined the company' and e.about = lower(p.user_code)
                     and not p.is_invitation
             ) j on true
             order by p.is_invitation, lower(p.user_code), p.id",
        )
        .fetch_all(&mut *tx)
        .await?;
        let mut staff = Staff {
            people: Vec::new(),
            invitations: Vec::new(),
        };
        for row in &rows {
            let (id, user_code) = (row.try_get("id")?, row.try_get("user_code")?);
            let name = row.try_get("name")?;
            let role = Role::from_name(row.try_get("role")?)?;
            if row.try_get("is_invitation")? {
                staff.invitations.push(PendingInvitation {
                    id,
                    user_code,
                    name,
                    role,
                    ends_at: row.try_get("ends_at")?,
                });
            } else {
                staff.people.push(Colleague {
                    user: id,
                    revision: row.try_get("revision")?,
                    user_code,
                    name,
                    role,
                    has_left: row.try_get("has_left")?,
                    can_sign_in: row.try_get("can_sign_in")?,
                    joined_at: row.try_get("joined_at")?,
                    invited_by: row.try_get("invited_by")?,
                });
            }
        }
        Ok(staff)
    }

    /// Invites someone to a company. The code works for 72 hours. If the same person was already invited with this
    /// user code, it's the same invitation with another code, and the first one stops working. With another name or
    /// another role it's refused, and someone has to withdraw the first one.
    pub async fn invite(
        &self,
        company: Uuid,
        session: &Session,
        person: Invitation<'_>,
    ) -> Result<NewCode, AccessError> {
        let code = Code::new()?;
        let mut tx = begin_to_change(&self.pool, company, session).await?;
        all_right(check_administrator(person.user_code, person.name))?;
        sqlx::query("select invite($1, $2, $3, $4)")
            .bind(&code.hash()[..])
            .bind(person.user_code)
            .bind(person.name)
            .bind(person.role.name())
            .execute(&mut *tx)
            .await?;
        commit_code(tx, code).await
    }

    /// The code of this invitation stops working. It's right if there is no such invitation any more, unless
    /// someone came in with it.
    pub async fn withdraw_invitation(
        &self,
        company: Uuid,
        session: &Session,
        invitation: Uuid,
    ) -> Result<(), AccessError> {
        let mut tx = begin_to_change(&self.pool, company, session).await?;
        sqlx::query("select withdraw_invitation($1)")
            .bind(invitation)
            .execute(&mut *tx)
            .await?;
        Ok(tx.commit().await?)
    }

    /// Changes the name and the role of someone, and gives the new revision. `revision` is the one that whoever
    /// asks had read. Asking again for what is already there is right, with any revision. A company always has an
    /// administrator.
    pub async fn change_member(
        &self,
        company: Uuid,
        session: &Session,
        user: Uuid,
        revision: i64,
        name: &str,
        role: Role,
    ) -> Result<i64, AccessError> {
        let mut tx = begin_to_change(&self.pool, company, session).await?;
        all_right(check_name(name).into_iter().collect())?;
        let revision = sqlx::query_scalar("select change_member($1, $2, $3, $4)")
            .bind(user)
            .bind(revision)
            .bind(name)
            .bind(role.name())
            .fetch_one(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(revision)
    }

    /// Takes someone out of a company at once, even with a session open. Asking again for someone who already left
    /// is right. If they came back in the meantime, the revision is another one and nothing changes.
    pub async fn remove_member(
        &self,
        company: Uuid,
        session: &Session,
        user: Uuid,
        revision: i64,
    ) -> Result<(), AccessError> {
        let mut tx = begin_to_change(&self.pool, company, session).await?;
        sqlx::query("select remove_member($1, $2)")
            .bind(user)
            .bind(revision)
            .execute(&mut *tx)
            .await?;
        Ok(tx.commit().await?)
    }

    /// A code for someone of the company who forgot the password. It works for 24 hours, and takes the
    /// place of another one from this company. It ends nothing: the old password and the sessions go on
    /// until the code is used. If someone else may know the password, use [`reset_access`].
    pub async fn offer_recovery(
        &self,
        company: Uuid,
        session: &Session,
        user: Uuid,
    ) -> Result<NewCode, AccessError> {
        let code = Code::new()?;
        let mut tx = begin_to_change(&self.pool, company, session).await?;
        sqlx::query("select offer_recovery($1, $2)")
            .bind(user)
            .bind(&code.hash()[..])
            .execute(&mut *tx)
            .await?;
        commit_code(tx, code).await
    }

    /// Ends every session of this person, who can then only change the password (Despacho n.º 8632/2014,
    /// 3.1.1). The codes that they made end too: invitations, and the ones to recover the access of
    /// others. Whoever knows the old password can still change it, so if someone else may know it use
    /// [`reset_access`].
    pub async fn require_new_password(
        &self,
        company: Uuid,
        session: &Session,
        user: Uuid,
    ) -> Result<(), AccessError> {
        let mut tx = begin_to_change(&self.pool, company, session).await?;
        sqlx::query("select require_new_password($1)")
            .bind(user)
            .execute(&mut *tx)
            .await?;
        Ok(tx.commit().await?)
    }

    /// Changes the data of the company, and gives the new revision. As in [`Self::change_member`], `revision` is
    /// the one that was read. The documents that were already issued stay as they are.
    pub async fn change_company(
        &self,
        company: Uuid,
        session: &Session,
        revision: i64,
        details: CompanyDetails<'_>,
    ) -> Result<i64, AccessError> {
        let mut tx = begin_to_change(&self.pool, company, session).await?;
        all_right(check_details(details))?;
        let revision = sqlx::query_scalar("select change_company($1, $2, $3, $4, $5, $6)")
            .bind(revision)
            .bind(details.name)
            .bind(details.address)
            .bind(details.city)
            .bind(details.postal_code)
            .bind(details.time_zone)
            .fetch_one(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(revision)
    }

    /// Changes where the customers answer, or takes it away. The revision is the one of the company, as in
    /// [`Self::change_company`].
    pub async fn change_company_email(
        &self,
        company: Uuid,
        session: &Session,
        revision: i64,
        email: Option<&str>,
    ) -> Result<i64, AccessError> {
        let mut tx = begin_to_change(&self.pool, company, session).await?;
        if email.is_some_and(|it| !is_address(it)) {
            let problem = FieldProblem::new(ProblemCode::InvalidEmail, "email");
            return Err(AccessError::Fields(vec![problem]));
        }
        let revision = sqlx::query_scalar("select change_company_email($1, $2)")
            .bind(revision)
            .bind(email)
            .fetch_one(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(revision)
    }

    /// Someone looked at the rates of the records for this year, which is the one that they saw. Only an administrator, who
    /// can correct them. Saying it again changes nothing. The year of a page that has been open since December is the
    /// one that is saved, and then there is still this one to review.
    pub async fn review_rates(
        &self,
        company: Uuid,
        session: &Session,
        year: u16,
    ) -> Result<(), AccessError> {
        let mut tx = begin_to_change(&self.pool, company, session).await?;
        let (is_admin, this_year): (bool, i32) = sqlx::query_as(
            "select (current_session()).role = 'admin',
                 extract(year from statement_timestamp() at time zone time_zone)::integer
             from companies where id = current_company()",
        )
        .fetch_one(&mut *tx)
        .await?;
        if !is_admin {
            return Err(AccessError::NotAllowed);
        }
        if !(2000..=this_year).contains(&i32::from(year)) {
            let invalid = FieldProblem::new(ProblemCode::Invalid, "year");
            return Err(AccessError::Fields(vec![invalid]));
        }
        sqlx::query(
            "insert into audit_log (company_id, user_code, action, details)
             values (current_company(), session_code(), 'reviewed the VAT rates', jsonb_build_object('year', $1))
             on conflict do nothing",
        )
        .bind(i32::from(year))
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }
}

/// Reads how long a code works before saving it, because nothing can fail afterwards.
async fn commit_code(
    mut tx: Transaction<'static, Postgres>,
    code: Code,
) -> Result<NewCode, AccessError> {
    let ends_at = sqlx::query_scalar("select floor(extract(epoch from code_deadline($1)))::bigint")
        .bind(&code.hash()[..])
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(NewCode { code, ends_at })
}

fn seconds(duration: Duration) -> i64 {
    i64::try_from(duration.as_secs()).unwrap_or(i64::MAX)
}

fn wait_seconds(row: &PgRow) -> Result<u32, sqlx::Error> {
    Ok(row.try_get::<i32, _>("wait_seconds")?.unsigned_abs())
}

/// What `check_password` said. Only after saving it, or the wrong ones wouldn't count.
fn check_outcome(row: &PgRow) -> Result<(), AccessError> {
    match row.try_get("outcome")? {
        "ok" => Ok(()),
        "blocked" => Err(AccessError::TooManyAttempts {
            seconds: wait_seconds(row)?,
        }),
        _ => Err(AccessError::WrongCredentials),
    }
}

/// Postgres can wait until other machines also have what is saved (`synchronous_standby_names`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecondCopy {
    /// It waits for nobody.
    NotNeeded,
    /// They are there, but can stop right after this.
    There,
    /// What is saved now waits until they come back.
    Stopped,
}

/// `FIRST 2 (a, b)` and `ANY 2 (a, b)` need two of them, and `a, b` needs one.
pub async fn second_copy(database: impl PgExecutor<'_>) -> Result<SecondCopy, sqlx::Error> {
    // Each name is as Postgres reads it: whatever is between quotes, or a word. The others there, such as `any`, are
    // the name of no machine that anyone would choose.
    let there = r#"select case when names <> '' and current_setting('synchronous_commit') not in ('off', 'local') then (
             select count(*) >= coalesce(substring(names from '^\s*(?:any\s|first\s)?\s*([0-9]+)\s*\(')::integer, 1)
             from pg_stat_replication
             where array['*', lower(application_name)] && array(
                 select coalesce(name[1], name[2]) from regexp_matches(names, '"([^"]+)"|([^\s,()"]+)', 'g') name
             )
         ) end
         from lower(current_setting('synchronous_standby_names')) names"#;
    let there: Option<bool> = sqlx::query_scalar(there).fetch_one(database).await?;
    Ok(match there {
        None => SecondCopy::NotNeeded,
        Some(true) => SecondCopy::There,
        Some(false) => SecondCopy::Stopped,
    })
}

/// Starts a transaction before there is a company, with the same limits as [`begin`]. The functions that
/// it can call only answer to a password, a session or a code.
async fn begin_alone(pool: &PgPool) -> Result<Transaction<'static, Postgres>, sqlx::Error> {
    pool.begin_with(
        "begin isolation level read committed;
         set local lock_timeout = '10s';
         set local idle_in_transaction_session_timeout = '30s'",
    )
    .await
}

/// Starts a transaction for one company, for whoever has this session. The database confirms both in
/// each query.
pub(crate) async fn begin_for(
    pool: &PgPool,
    company: Uuid,
    session: &Session,
) -> Result<Transaction<'static, Postgres>, sqlx::Error> {
    let mut tx = begin(pool, company).await?;
    set_session(&mut tx, session).await?;
    Ok(tx)
}

/// [`begin_for`], for whoever changes something: every change asks first if the tables are of a newer version, as the documents
/// and the drafts do.
pub(crate) async fn begin_to_change(
    pool: &PgPool,
    company: Uuid,
    session: &Session,
) -> Result<Transaction<'static, Postgres>, AccessError> {
    let mut tx = begin_for(pool, company, session).await?;
    refuse_newer(&mut tx).await?;
    Ok(tx)
}

/// Someone who comes in with an invitation changes the company too. Whoever only changes a password or signs out doesn't ask.
pub(crate) async fn refuse_newer(tx: &mut PgConnection) -> Result<(), AccessError> {
    match is_surely_newer(tx).await? {
        true => Err(AccessError::NewerDatabase),
        false => Ok(()),
    }
}

/// Until the end of the transaction, and confirms it at once: the tables only ask for a session when there
/// is something to show. The parameters can also end up in the log of Postgres, so this is the SHA-256 of
/// the session and never the session.
pub(crate) async fn set_session(
    tx: &mut PgConnection,
    session: &Session,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "with chosen as materialized (
                 select set_config('open_fatura.session', $1, true) as session
             )
             select session_code() from chosen where session is not null",
    )
    .bind(to_hex(&session.hash()))
    .execute(tx)
    .await?;
    Ok(())
}

/// Creates a company, and gives a code for its first administrator. Only for whoever runs the
/// installation: connect with the account `open_fatura_owner`. The application can't do it.
pub async fn create_company(
    owner: &mut PgConnection,
    nif: &str,
    details: CompanyDetails<'_>,
    user_code: &str,
    name: &str,
) -> Result<(Uuid, Code), AccessError> {
    create_company_of(owner, nif, details, None, user_code, name).await
}

/// The same, with the kind of company, as in [`crate::Particulars`]. Its administrators answer the rest.
pub(crate) async fn create_company_of(
    owner: &mut PgConnection,
    nif: &str,
    details: CompanyDetails<'_>,
    kind: Option<&str>,
    user_code: &str,
    name: &str,
) -> Result<(Uuid, Code), AccessError> {
    all_right(check_details(details))?;
    all_right(check_administrator(user_code, name))?;
    let code = Code::new()?;
    // Without the last one, it also works in tables that nobody updated yet.
    let sql = match kind {
        Some(_) => "select create_company($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
        None => "select create_company($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    };
    let hash = code.hash();
    let mut asking = sqlx::query_scalar(sql)
        .bind(nif)
        .bind(details.name)
        .bind(details.address)
        .bind(details.city)
        .bind(details.postal_code)
        .bind(details.time_zone)
        .bind(&hash[..])
        .bind(user_code)
        .bind(name);
    if let Some(kind) = kind {
        asking = asking.bind(kind);
    }
    let company = asking.fetch_one(owner).await?;
    Ok((company, code))
}

/// A code for another administrator, if the company has none or the first one lost the code. Also only
/// for whoever runs the installation.
pub async fn invite_administrator(
    owner: &mut PgConnection,
    company: Uuid,
    user_code: &str,
    name: &str,
) -> Result<Code, AccessError> {
    all_right(check_administrator(user_code, name))?;
    let code = Code::new()?;
    let mut tx = owner.begin().await?;
    refuse_newer(&mut tx).await?;
    sqlx::query("select invite_administrator($1, $2, $3, $4)")
        .bind(company)
        .bind(&code.hash()[..])
        .bind(user_code)
        .bind(name)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(code)
}

/// A company of the installation, and everyone who works or worked there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompanyPeople {
    pub company: Uuid,
    pub name: String,
    pub nif: String,
    pub people: Vec<Person>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    /// What [`reset_access`] asks for. `None` if the person can't sign in.
    pub login: Option<String>,
    pub user_code: String,
    pub name: String,
    pub role: Role,
    pub has_left: bool,
}

/// The companies, by name, for [`invite_administrator`] and [`reset_access`]. Also only for whoever
/// runs the installation.
pub async fn list_companies(owner: &mut PgConnection) -> Result<Vec<CompanyPeople>, AccessError> {
    let rows = sqlx::query("select * from installation_people()")
        .fetch_all(owner)
        .await?;
    let mut companies: Vec<CompanyPeople> = Vec::new();
    for row in &rows {
        let company: Uuid = row.try_get("company_id")?;
        if companies.last().is_none_or(|last| last.company != company) {
            companies.push(CompanyPeople {
                company,
                name: row.try_get("company_name")?,
                nif: row.try_get("nif")?,
                people: Vec::new(),
            });
        }
        // Null if the company has nobody yet.
        let user_code: Option<String> = row.try_get("user_code")?;
        if let (Some(user_code), Some(last)) = (user_code, companies.last_mut()) {
            last.people.push(Person {
                login: row.try_get("login")?,
                user_code,
                name: row.try_get("name")?,
                role: Role::from_name(row.try_get("role")?)?,
                has_left: row.try_get("has_left")?,
            });
        }
    }
    Ok(companies)
}

/// For someone whose password may be known by someone else, or who forgot it and can't ask an
/// administrator. It ends the sessions, and the codes from before: the ones for this person and the ones
/// that they made for others. The old password isn't good for anything any more. The code that it gives
/// works for 24 hours.
///
/// - If the one to keep out is an administrator of the same company, remove them first, because an
///   administrator can always make another code.
/// - If the account was of an administrator, see in `audit_log` who came in with codes from it.
///
/// Until the code is used, this person doesn't count as an administrator. If the company only has
/// another one, that one has to stay.
///
/// Also only for whoever runs the installation, who has to be sure of who is asking. It stays in the log
/// of their companies.
pub async fn reset_access(owner: &mut PgConnection, login: &str) -> Result<Code, AccessError> {
    let code = Code::new()?;
    sqlx::query("select reset_access($1, $2)")
        .bind(login.trim())
        .bind(&code.hash()[..])
        .execute(owner)
        .await?;
    Ok(code)
}

/// Ends every session of someone, who then has to choose another password (Despacho n.º 8632/2014,
/// 3.1.1). It's the same as [`Access::require_new_password`], in any company. Whoever knows the old
/// password can still change it, so if someone else may know it use [`reset_access`].
///
/// Also only for whoever runs the installation, and also in the log of their companies.
pub async fn expire_password(owner: &mut PgConnection, login: &str) -> Result<(), AccessError> {
    sqlx::query("select expire_password($1)")
        .bind(login.trim())
        .execute(owner)
        .await?;
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
#[path = "../tests/common/made_up.rs"]
mod made_up;

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::made_up::made_up;
    use super::*;

    /// If this fails, nobody can sign in any more. Fix the code, not the test.
    ///
    /// The expected value came from another program: `openssl kdf -keylen 32 -kdfopt pass:... -kdfopt
    /// salt:0123456789abcdef -kdfopt iter:2 -kdfopt memcost:19456 -kdfopt lanes:1 ARGON2ID`.
    #[test]
    fn a_password_always_gives_the_same_result() {
        let salt = made_up("salt").as_bytes();
        let result = Cost::CURRENT.result(made_up("right"), salt).unwrap();
        assert_eq!(
            to_hex(&result),
            "582ab87fe29f0845f1d91d74c444232f64945472fbb953373a3df6d6e4bfe426"
        );
    }

    /// Names of rules and errors in English would tell nothing to whoever is signing in.
    #[test]
    fn people_can_read_the_errors() {
        let waits = |seconds| AccessError::TooManyAttempts { seconds }.to_string();
        assert!(waits(1).ends_with("aguarde 1 minuto"));
        assert!(waits(60).ends_with("aguarde 1 minuto"));
        assert!(waits(61).ends_with("aguarde 2 minutos"));
        assert!(waits(900).ends_with("aguarde 15 minutos"));
        let waits = |seconds| AccessError::TooManyNames { seconds }.to_string();
        assert!(waits(1).ends_with("aguarde 1 hora"));
        assert!(waits(86_400).ends_with("aguarde 24 horas"));
        for error in [
            AccessError::Invalid("access_codes_role_check".into()),
            AccessError::Failed("access_codes_role_check".into()),
            AccessError::Database(sqlx::Error::Protocol("access_codes_role_check".into())),
        ] {
            assert!(!error.to_string().contains("check"), "{error}");
            assert!(format!("{error:?}").contains("access_codes_role_check"));
        }
    }

    #[test]
    fn passwords_have_between_15_and_128_characters() {
        let check = |password: &str| check_new(password, "rita");
        for right in ["á".repeat(15), "á".repeat(128)] {
            assert!(check(&right).is_ok());
        }
        // The last one has the accents apart from the letters.
        for short in [String::new(), "á".repeat(14), "a\u{301}".repeat(14)] {
            assert!(matches!(check(&short), Err(AccessError::PasswordTooShort)));
        }
        for long in ["á".repeat(129), "á".repeat(5000)] {
            assert!(matches!(check(&long), Err(AccessError::PasswordTooLong)));
        }
    }

    #[tokio::test]
    async fn only_some_passwords_at_a_time() {
        let access = Access {
            // Nothing here gets to connect.
            pool: PgPool::connect_lazy("postgres://localhost/nowhere").unwrap(),
            limits: SessionLimits::default(),
            passwords: Passwords(Arc::new(Semaphore::new(1))),
        };
        // It lasts at least three times longer than the wait below.
        let slow = Cost {
            passes: 20,
            ..Cost::CURRENT
        };
        let salt = || made_up("salt").into();
        let work = |cost| {
            access
                .passwords
                .work_out(made_up("right").into(), cost, salt())
        };
        // Whoever asked gives up, but the work goes on and still takes the place.
        let gave_up = timeout(Duration::from_millis(20), work(slow)).await;
        assert!(gave_up.is_err());
        assert_eq!(access.passwords.0.available_permits(), 0);
        let place = access.passwords.0.acquire().await.unwrap();
        assert!(matches!(work(Cost::CURRENT).await, Err(AccessError::Busy)));
        drop(place);
        assert!(work(Cost::CURRENT).await.is_ok());
    }

    #[test]
    fn accents_can_be_written_in_two_ways() {
        let whole = made_up("with accents");
        // As some devices write it, with the accents after the letters.
        let apart: String = whole.nfd().collect();
        assert_eq!(apart, "corac\u{327}a\u{303}o");
        assert_eq!(normalize(&apart), normalize(whole));
        assert_ne!(normalize(made_up("without accents")), normalize(whole));
    }

    #[test]
    fn secrets_are_read_as_they_were_written() {
        let session = Session::new().unwrap();
        assert_eq!(Session::parse(&session.expose()), Some(session.clone()));
        let code = Code::new().unwrap();
        let text = code.expose();
        assert_eq!(text.len(), 39);
        for written in [
            text.clone(),
            text.replace('-', ""),
            format!(" {} ", text.replace('-', " ").to_uppercase()),
        ] {
            assert_eq!(Code::parse(&written), Some(code.clone()));
        }
        for wrong in ["", "+1", &text[1..], &text.replace('-', "é")] {
            assert_eq!(Code::parse(wrong), None);
            assert_eq!(Session::parse(wrong), None);
        }
        // They would end up in a log.
        assert_eq!(format!("{session:?} {code:?}"), "Session(..) Code(..)");
    }
}

// SPDX-License-Identifier: AGPL-3.0-or-later
//! Which company each request is for. Each one has a database of its own (docs/duvidas-at.md, 4.4), and what is
//! wrong with one never keeps the others from working: not to open its connections, not to look at it, and not to
//! wait for it.
//!
//! What is known about whose each database is only lives here, in memory. Nothing that the companies share has it.

use crate::config::{Database, Outside};
use crate::databases::{self, NONE};
use crate::exports;
use crate::listed::{List, Listed};
use crate::log;
use crate::services::{
    Check, Common, Done, GLANCE_IS_GONE, Patience, Rhythm, Services, TOO_SLOW, connect_to_all,
    glance,
};
use open_fatura_servidor::{Access, AccessError, Mailer, Passwords, Producer};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tokio::select;
use tokio::sync::{Mutex as Turn, Notify, OwnedSemaphorePermit, Semaphore, watch};
use tokio::task::JoinSet;
use tokio::time::{sleep, timeout, timeout_at};
use uuid::Uuid;

/// How many companies have connections at the same time, with up to `services::CONNECTIONS` each. Postgres takes 100
/// in all, and for a moment a new version runs at the same time as the old one.
pub(crate) const MOST_OPEN: usize = 9;
/// How long a request waits for the connections of its company, and for another one to let go of its own.
const WAIT_FOR_ROOM: Duration = Duration::from_secs(5);
/// How long opening one can take. Whoever asked gave up before.
const OPENING_TAKES: Duration = Duration::from_secs(15);
const STILL_ANSWERS: Duration = Duration::from_secs(1);
/// Connections for looking at many companies, besides the ones of `MOST_OPEN`.
const GLANCES: usize = 8;
/// Requests that wait for a look, because nobody knows their company.
const STRANGERS: usize = 8;
const PINGS: usize = 4;
const BETWEEN_ATTEMPTS: Duration = Duration::from_millis(20);
/// With one at a time, a program with a thousand companies would take a minute to start. Each one has up to three
/// connections meanwhile.
const CHECKED_AT_ONCE: usize = 8;
/// Anyone can ask for companies that don't exist, and each time could be one that was just created.
const BETWEEN_LOOKS: Duration = Duration::from_secs(5);
/// How often the log repeats that a company is missing.
const COUNT_AGAIN: Duration = Duration::from_secs(24 * 60 * 60);
/// How long a request waits for that. After it, the next one finds the company.
const WAIT_FOR_LOOK: Duration = Duration::from_secs(2);

/// What a database said the last time that it could be read, even if it can't be used.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Said {
    /// The identifier and the NIF. An old database only says the first.
    pub companies: Vec<(Uuid, Option<String>)>,
    /// Which key each version is, for the versions that it already knows.
    pub keys: BTreeMap<u32, Vec<u8>>,
    /// The ones that aren't ours, and that signed something there. Anyone who can write in a database can add a key.
    pub denies: BTreeSet<u32>,
    /// How many times a copy of its company was put back.
    pub restored: i32,
}

/// Why a database can't be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Wrong {
    pub reason: String,
    /// It can work again by itself, such as when Postgres has too many connections.
    pub passes: bool,
}

/// One database of the installation.
#[derive(Debug, Clone)]
struct Place {
    database: Database,
    /// By itself, without looking at the others.
    wrong: Option<Wrong>,
    /// It isn't forgotten when it stops answering, or a copy of it would open in its place.
    said: Option<Said>,
    /// Something failed since the last look.
    look_again: bool,
    /// When its documents have to be checked.
    due: Instant,
}

impl Place {
    /// Someone can still create a company in one that has none.
    fn has_company(&self) -> bool {
        let said = self.said.as_ref();
        said.is_some_and(|it| !it.companies.is_empty())
    }

    /// Whether it can be the one of a company that nobody knows.
    fn is_mystery(&self) -> bool {
        self.said.is_none() || (self.wrong.is_some() && !self.has_company())
    }

    /// Whose it is only changes if it says another, or if it works without any: it can also have lost its company,
    /// or not answer.
    fn hear(&mut self, said: Option<Said>, works: bool) {
        let before = self.said.take();
        // The NIF of a company never changes, and an old copy doesn't say it.
        let said = said.map(|mut now| {
            for (company, nif) in now.companies.iter_mut().filter(|(_, nif)| nif.is_none()) {
                let mut known = before.iter().flat_map(|it| &it.companies);
                *nif = known
                    .find(|(id, _)| id == company)
                    .and_then(|(_, nif)| nif.clone());
            }
            now
        });
        self.said = match (said, before) {
            (Some(now), Some(before)) if now.companies.is_empty() && !works => Some(Said {
                companies: before.companies,
                ..now
            }),
            (now, before) => now.or(before),
        };
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum NoCompany {
    Unknown,
    /// Its database can't be used, and someone has to look at it. The log says why.
    Broken,
    /// Nobody could connect now.
    Unavailable,
    /// The other companies have all the connections.
    Busy,
}

#[derive(Debug)]
pub(crate) enum Glance<T> {
    Said(Result<T, AccessError>),
    /// There is no such company.
    Unknown,
    /// Nobody knows.
    Silent,
}

/// Databases that nobody could ever read. One could be of a company that seems lost.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Unread {
    #[default]
    None,
    /// All of them can still be read soon, such as when Postgres has too many connections.
    ForNow,
    Some,
}

/// What the file that says which companies there should be shows about the ones that were found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Count {
    /// In the file, and in no database.
    pub lost: BTreeSet<Uuid>,
    /// The other way around.
    pub not_listed: BTreeSet<Uuid>,
    /// Why nobody counted.
    pub not_counted: Option<String>,
    unread: Unread,
    /// The lost ones that already are in the log, and whether it said that they could be one that can't be read.
    told: BTreeMap<Uuid, bool>,
}

/// A line for the log.
#[derive(Debug, PartialEq, Eq)]
enum News {
    Back(Uuid),
    /// Whether it could be one of the databases that can't be read.
    Lost(Uuid, bool),
    NotListed(Uuid),
    NotCounted(String),
}

impl Count {
    #[cfg(test)]
    pub fn is_there_unread(&self) -> bool {
        self.unread != Unread::None
    }

    /// What the log doesn't have yet, or everything that is wrong if `all`.
    fn news(&mut self, before: &Self, there: &BTreeSet<Uuid>, all: bool) -> Vec<News> {
        let mut news = Vec::new();
        self.told = before.told.clone();
        for company in there {
            if self.told.remove(company).is_some() {
                news.push(News::Back(*company));
            }
        }
        self.told.retain(|it, _| self.lost.contains(it));
        // Any of them could be in a database that is only busy, and then nobody has to do anything. But one can be busy
        // for days, so whoever looks at the log hears about them the next day.
        let is_first = *before == Self::default();
        if self.unread != Unread::ForNow || (all && !is_first) {
            let is_unread = self.unread != Unread::None;
            for company in &self.lost {
                if self.told.insert(*company, is_unread) != Some(is_unread) || all {
                    news.push(News::Lost(*company, is_unread));
                }
            }
        }
        let is_new = |it: &&Uuid| !before.not_listed.contains(it);
        let not_listed = self.not_listed.iter().filter(|it| all || is_new(it));
        news.extend(not_listed.map(|it| News::NotListed(*it)));
        if all || before.not_counted != self.not_counted {
            news.extend(self.not_counted.clone().map(News::NotCounted));
        }
        news
    }
}

#[derive(Default)]
struct Found {
    places: Vec<Place>,
    /// What is wrong with each one, also when compared with the others. It's what the log already has.
    wrong: BTreeMap<String, Wrong>,
    /// If the last look failed, nobody knows which ones there are.
    looked: Option<(Instant, bool)>,
    /// With the last time that all of it went to the log.
    counted: Option<(Instant, Count)>,
    /// How many times a copy of each company was put back, as the file outside says.
    restored: BTreeMap<Uuid, i32>,
}

impl Found {
    /// Its company and how many times the file says, if this database knows of fewer. It's the one from before a copy
    /// took its place, or another installation wrote in the same file.
    fn is_from_before(&self, place: &Place) -> Option<(Uuid, i32)> {
        let said = place.said.as_ref()?;
        let known = |(it, _): &(Uuid, _)| Some((*it, *self.restored.get(it)?));
        let companies = said.companies.iter().filter_map(known);
        let (company, times) = companies.max_by_key(|(_, times)| *times)?;
        (said.restored < times).then_some((company, times))
    }
}

/// The connections of a company. A task of its own opens them, whoever gives up waiting, and only that task takes
/// this away if it can't. So a company never has two.
struct Slot {
    /// `None` until there is an answer. `Some(None)` if they can't be opened.
    services: watch::Sender<Option<Option<Arc<Services>>>>,
    used: Mutex<Instant>,
    /// Until the connections ended.
    _room: OwnedSemaphorePermit,
}

impl Slot {
    /// Nobody has it, nobody waits for it and nobody is opening it.
    fn is_free(slot: &Arc<Self>) -> bool {
        let services = slot.services.borrow();
        let open = services.as_ref().and_then(Option::as_ref);
        Arc::strong_count(slot) == 1 && open.is_some_and(|it| Arc::strong_count(it) == 1)
    }
}

type Open = Mutex<HashMap<String, Arc<Slot>>>;

pub(crate) struct Companies {
    /// How the names of the databases start.
    prefix: Database,
    /// The file that says which companies there should be.
    list: Option<List>,
    common: Arc<Common>,
    found: Arc<Mutex<Found>>,
    /// By the name of the database. Nobody waits for anything with this locked.
    open: Arc<Open>,
    rooms: Arc<Semaphore>,
    /// For whoever asks many companies at once, which never takes the connections of anyone.
    glances: Arc<Semaphore>,
    /// Whoever asks for a company that nobody knows.
    strangers: Semaphore,
    /// To see if Postgres is there, which has nothing to do with how the companies are.
    pings: Semaphore,
    /// Only one looks at a time.
    looking: Turn<()>,
    /// Someone asked for a company that isn't known.
    wanted: Arc<Notify>,
    looks: watch::Sender<u64>,
    /// `None` if nobody chose a mail server.
    mailer: Option<Arc<dyn Mailer>>,
}

fn locked<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Companies {
    /// Whoever hands the emails to the mail server that whoever installed the program chose.
    #[must_use]
    #[cfg_attr(
        not(any(test, feature = "example-producer")),
        expect(dead_code, reason = "nobody can choose a mail server yet")
    )]
    pub fn sending_by(self, mailer: Arc<dyn Mailer>) -> Self {
        Self {
            mailer: Some(mailer),
            ..self
        }
    }

    pub fn mailer(&self) -> Option<&dyn Mailer> {
        self.mailer.as_deref()
    }

    /// Waits for Postgres, if it isn't there yet. It refuses to start if something is wrong for every company.
    pub async fn open(outside: &Outside, producer: Producer) -> Result<Self, String> {
        let companies = Self {
            prefix: outside.database.clone(),
            list: outside.companies.clone().map(List::new),
            common: Arc::new(Common::new(outside, producer)?),
            found: Arc::default(),
            open: Arc::default(),
            rooms: Arc::new(Semaphore::new(MOST_OPEN)),
            glances: Arc::new(Semaphore::new(GLANCES)),
            strangers: Semaphore::new(STRANGERS),
            pings: Semaphore::new(PINGS),
            looking: Turn::default(),
            wanted: Arc::default(),
            looks: watch::Sender::new(0),
            mailer: None,
        };
        companies.look(Patience::Forever).await?;
        if companies.places().is_empty() {
            let found = locked(&companies.found);
            let reasons: BTreeSet<_> = found.wrong.values().map(|it| it.reason.clone()).collect();
            let lost = found.counted.iter().flat_map(|(_, it)| &it.lost);
            let lost: Vec<_> = lost.map(|it| format!("  {it}")).collect();
            return Err(match reasons.is_empty() {
                // Whoever creates it again has two with the same NIF when the old one comes back.
                true if !lost.is_empty() => format!(
                    "Faltam as bases de dados destas empresas, que estão no ficheiro de OPEN_FATURA_COMPANIES:\n{}\n\
                     Confirme que OPEN_FATURA_DATABASE é o Postgres certo. Se for, traga-as de onde estão, ou reponha-as de \
                     uma cópia como diz docs/servidor-http.md, em Uma empresa que desaparece. Não as crie \
                     outra vez, ou o mesmo NIF ficava em duas bases de dados. Só se foram apagadas de propósito, tire as \
                     linhas delas do ficheiro.",
                    lost.join("\n")
                ),
                true => match found
                    .counted
                    .as_ref()
                    .and_then(|(_, it)| it.not_counted.as_ref())
                {
                    Some(reason) if companies.list.is_some() => format!(
                        "{reason}\nTambém não há nenhuma base de dados. Se já houve empresas aqui, não as crie outra vez: \
                         traga as bases de dados delas. Se nunca houve: open-fatura create-company"
                    ),
                    _ => NONE.into(),
                },
                false => Vec::from_iter(reasons).join("\n\n"),
            });
        }
        Ok(companies)
    }

    pub fn passwords(&self) -> &Passwords {
        &self.common.passwords
    }

    /// Finds the databases that weren't there before, and tries the ones that were wrong again. The ones that work
    /// aren't read again.
    pub async fn look(&self, patience: Patience) -> Result<(), String> {
        let _turn = self.looking.lock().await;
        let result = self.look_now(patience, false).await;
        locked(&self.found).looked = Some((Instant::now(), result.is_ok()));
        self.looks.send_modify(|it| *it += 1);
        result
    }

    /// How many times someone looked.
    #[cfg(test)]
    pub fn looks(&self) -> u64 {
        *self.looks.borrow()
    }

    #[cfg(test)]
    pub fn free_rooms(&self) -> usize {
        self.rooms.available_permits()
    }

    /// How many wait to have their documents checked.
    #[cfg(test)]
    pub fn due(&self) -> usize {
        let now = Instant::now();
        let found = locked(&self.found);
        found.places.iter().filter(|it| it.due <= now).count()
    }

    /// The tests have many companies in a database, and create them at any time.
    #[cfg(test)]
    pub async fn look_everywhere(&self) {
        let _turn = self.looking.lock().await;
        assert!(self.look_now(Patience::Little, true).await.is_ok());
    }

    /// Each one is written down as soon as it's read, so one that takes long doesn't hide the others.
    async fn look_now(&self, patience: Patience, everywhere: bool) -> Result<(), String> {
        // Before the databases. Each company is written down after it has one, so one that is created meanwhile never
        // looks lost.
        let listed = self.listed().await;
        if let Ok(listed) = &listed {
            locked(&self.found).restored.clone_from(&listed.restored);
        }
        let listed = listed.map(|it| it.companies);
        let databases = databases::names(&self.prefix, patience).await?;
        let mut new = {
            let mut found = locked(&self.found);
            let (stay, gone) = std::mem::take(&mut found.places)
                .into_iter()
                .partition::<Vec<_>, _>(|it| databases.contains(&it.database));
            found.places = stay;
            for (company, _) in gone
                .iter()
                .flat_map(|it| &it.said)
                .flat_map(|it| &it.companies)
            {
                log::company_gone(*company);
            }
            let mut to_check = Vec::new();
            for database in databases {
                // It may have been put to use since then.
                let place = found.places.iter().find(|it| it.database == database);
                let is_from_before = place.is_some_and(|it| found.is_from_before(it).is_some());
                let place = found.places.iter_mut().find(|it| it.database == database);
                let is_good = place.is_some_and(|it| {
                    // Whatever fails from here on is for the next look.
                    let look_again = std::mem::take(&mut it.look_again);
                    it.wrong.is_none() && it.has_company() && !look_again
                });
                if !is_good || everywhere || is_from_before {
                    to_check.push(database);
                }
            }
            self.compare(&mut found);
            to_check.into_iter()
        };
        let mut fresh = Vec::new();
        let mut checking = JoinSet::new();
        loop {
            while checking.len() < CHECKED_AT_ONCE
                && let Some(database) = new.next()
            {
                let common = Arc::clone(&self.common);
                checking.spawn(async move { (common.check(&database, patience).await, database) });
            }
            let Some(checked) = checking.join_next().await else {
                break;
            };
            let ((works, said), database) =
                checked.map_err(|_| "Não foi possível ver as empresas.")?;
            // It works with the connections that it has, so something that passes by itself doesn't close it. But only if
            // they still answer: otherwise its people would wait each time, in the places of everyone.
            let goes_on = match &works {
                Err(it) if it.passes => self.still_answers(&database).await,
                _ => false,
            };
            let mut found = locked(&self.found);
            let place = found.places.iter_mut().find(|it| it.database == database);
            if let Some(place) = place {
                // One that worked before keeps its day.
                if place.wrong.is_some() && works.is_ok() {
                    place.due = Instant::now();
                }
                place.hear(said, works.is_ok());
                if place.wrong.is_none() && goes_on {
                    place.look_again = true;
                } else {
                    place.wrong = works.err();
                }
            } else {
                // All together at the end: one can be a copy of another.
                fresh.push(Place {
                    database,
                    wrong: works.err(),
                    said,
                    look_again: false,
                    due: Instant::now(),
                });
            }
            if found.looked.is_some() {
                self.compare(&mut found);
            }
        }
        {
            let mut found = locked(&self.found);
            found.places.append(&mut fresh);
            self.compare(&mut found);
        }
        // What a company knows about the keys changes when it issues, and nobody told us.
        let doubted = {
            let found = locked(&self.found);
            let doubted = self.doubted(&found.places);
            let is_in_doubt = |it: &&Place| {
                let unproved = self.common.unproved_by(it.said.as_ref());
                it.wrong.is_none() && !unproved.is_disjoint(&doubted)
            };
            let places = found.places.iter().filter(is_in_doubt);
            Vec::from_iter(places.map(|it| it.database.clone()))
        };
        for database in &doubted {
            let said = self.common.said(database).await;
            let mut found = locked(&self.found);
            let place = found.places.iter_mut().find(|it| it.database == *database);
            if let (Some(place), Some(said)) = (place, said) {
                let works = place.wrong.is_none();
                place.hear(Some(said), works);
            }
        }
        self.compare(&mut locked(&self.found));
        self.count(listed).await;
        Ok(())
    }

    async fn listed(&self) -> Result<Listed, String> {
        match &self.list {
            Some(list) => list.read().await,
            None => Err(
                "Falta OPEN_FATURA_COMPANIES, o ficheiro com as empresas que deve haver.".into(),
            ),
        }
    }

    /// Compares the companies that were found with the ones that there should be. What is new goes in the log, and
    /// all that is still wrong once a day. It never keeps anyone from working.
    async fn count(&self, listed: Result<BTreeSet<Uuid>, String>) {
        let (there, unread) = {
            let found = locked(&self.found);
            let said = found.places.iter().flat_map(|it| &it.said);
            let there = said.flat_map(|it| &it.companies);
            let there: BTreeSet<Uuid> = there.map(|(company, _)| *company).collect();
            let mut unread = found.places.iter().filter(|it| it.is_mystery()).peekable();
            let passes = |it: &Place| it.wrong.as_ref().is_some_and(|it| it.passes);
            let unread = match unread.peek().is_some() {
                false => Unread::None,
                true if unread.all(passes) => Unread::ForNow,
                true => Unread::Some,
            };
            (there, unread)
        };
        // Again, for the ones that were written down while this looked.
        let not_listed = match &listed {
            Ok(listed) if !there.is_subset(listed) => {
                let now = self.listed().await;
                now.map(|now| &(&there - listed) - &now.companies)
            }
            _ => Ok(BTreeSet::new()),
        };
        let mut found = locked(&self.found);
        let before = found.counted.take();
        let (at, before) = match before {
            Some((at, count)) if at.elapsed() < COUNT_AGAIN => (Some(at), count),
            // Nobody forgets one that was already missing.
            Some((_, count)) => (None, count),
            None => (None, Count::default()),
        };
        let all = at.is_none();
        let (lost, not_listed, not_counted) = match (listed, not_listed) {
            (Ok(listed), Ok(not_listed)) => (&listed - &there, not_listed, None),
            (Ok(listed), Err(reason)) => (&listed - &there, BTreeSet::new(), Some(reason)),
            (Err(reason), _) => (&before.lost - &there, BTreeSet::new(), Some(reason)),
        };
        let mut count = Count {
            lost,
            not_listed,
            not_counted,
            unread,
            told: BTreeMap::new(),
        };
        for news in count.news(&before, &there, all) {
            match news {
                News::Back(company) => log::company_back(company),
                News::Lost(company, is_unread) => log::company_lost(company, is_unread),
                News::NotListed(company) => log::company_not_listed(company),
                News::NotCounted(reason) => log::nobody_counts(&reason),
            }
        }
        found.counted = Some((at.unwrap_or_else(Instant::now), count));
    }

    /// Whether its database should be there, and wasn't found.
    fn is_lost(found: &Found, company: Uuid) -> bool {
        let counted = found.counted.as_ref();
        counted.is_some_and(|(_, it)| it.lost.contains(&company))
    }

    #[cfg(test)]
    pub fn counted(&self) -> Count {
        let found = locked(&self.found);
        let counted = found.counted.as_ref();
        counted.map(|it| it.1.clone()).unwrap_or_default()
    }

    /// With the connections that are already open.
    async fn still_answers(&self, database: &Database) -> bool {
        let slot = locked(&self.open).get(database.name()).cloned();
        let services = slot.and_then(|it| it.services.borrow().clone().flatten());
        let Some(services) = services else {
            return false;
        };
        timeout(STILL_ANSWERS, services.access.answers()).await == Ok(true)
    }

    /// The versions where some company signed with another key than ours, and none has ours. If one already has it,
    /// whoever has another is the one that is wrong.
    fn doubted(&self, places: &[Place]) -> BTreeSet<u32> {
        let said = || places.iter().map(|it| it.said.as_ref());
        let denied: BTreeSet<u32> = said().flatten().flat_map(|it| it.denies.clone()).collect();
        let proved: BTreeSet<u32> = said().flat_map(|it| self.common.proved_by(it)).collect();
        &denied - &proved
    }

    /// Works out why each one can't be used, and says what is new in the log.
    fn compare(&self, found: &mut Found) {
        let doubted = self.doubted(&found.places);
        // Where each company and each NIF is.
        let mut companies: HashMap<Uuid, BTreeSet<&str>> = HashMap::new();
        let mut nifs: HashMap<&str, BTreeSet<&str>> = HashMap::new();
        for place in &found.places {
            for (company, nif) in place.said.iter().flat_map(|it| &it.companies) {
                let name = place.database.name();
                companies.entry(*company).or_default().insert(name);
                if let Some(nif) = nif {
                    nifs.entry(nif).or_default().insert(name);
                }
            }
        }
        let mut wrong = BTreeMap::new();
        for place in &found.places {
            let name = place.database.name();
            let said = place.said.iter().flat_map(|it| &it.companies);
            let copy = said
                .flat_map(|(company, nif)| {
                    let same_nif = nif.as_deref().and_then(|it| nifs.get(it));
                    companies.get(company).into_iter().chain(same_nif)
                })
                .flatten()
                .find(|it| **it != name);
            let unproved = self.common.unproved_by(place.said.as_ref());
            let reason = if let Some(it) = &place.wrong {
                wrong.insert(name.to_string(), it.clone());
                continue;
            } else if let Some(copy) = copy {
                format!(
                    "A empresa dela também está em {copy}, com o mesmo identificador ou o mesmo NIF, e não abre em \
                     nenhuma das duas, porque os números dos documentos repetiam-se. Se uma for uma cópia, \
                     mude-lhe o nome para um que não comece igual aos outros."
                )
            } else if let Some((company, times)) = found.is_from_before(place) {
                format!(
                    "O ficheiro de OPEN_FATURA_COMPANIES tem a linha \"{company} restored={times}\", e esta base de \
                     dados não sabe dessa reposição. Foi mesmo esta a que se repôs? Se a linha veio de um ensaio ou de \
                     outra instalação, não corra nada nesta base: tire essa linha do ficheiro, e a empresa volta a abrir. \
                     Se uma cópia tomou o lugar desta, use a cópia, porque as séries desta repetiam números. Só se quer \
                     mesmo voltar a esta, com séries novas, corra: open-fatura use-restored-copy"
                )
            } else if let Some(version) = unproved.intersection(&doubted).next() {
                let denies = |it: &&Place| {
                    it.said
                        .as_ref()
                        .is_some_and(|it| it.denies.contains(version))
                };
                let other = found.places.iter().find(denies);
                format!(
                    "A base de dados {} conhece a versão {version} com outra chave, nenhuma empresa confirma a \
                     nossa, e esta ainda não assinou nada com ela. Cada chave tem um número só seu. Se \
                     {version}.txt, em OPEN_FATURA_KEYS, for uma chave nova, dê-lhe um número novo e reponha a \
                     antiga. Se for a certa, é essa base de dados que está errada: guarde-a como está e mude-lhe o \
                     nome, para um que não comece igual aos outros. Depois, reinicie o programa.",
                    other.map_or("de outra empresa", |it| it.database.name())
                )
            } else {
                continue;
            };
            let passes = false;
            wrong.insert(name.to_string(), Wrong { reason, passes });
        }
        for (name, it) in &wrong {
            if found.wrong.get(name) != Some(it) {
                log::company_wrong(name, &it.reason);
            }
        }
        found.wrong = wrong;
    }

    /// The databases that can be used.
    pub fn places(&self) -> Vec<Database> {
        let found = locked(&self.found);
        let good = found
            .places
            .iter()
            .filter(|it| !found.wrong.contains_key(it.database.name()))
            .filter(|it| it.has_company());
        good.map(|it| it.database.clone()).collect()
    }

    /// Where the company is, from what is already known.
    fn known(&self, company: Uuid) -> Result<Database, NoCompany> {
        let found = locked(&self.found);
        let has_it = |it: &&Place| {
            let said = it.said.as_ref();
            said.is_some_and(|it| it.companies.iter().any(|(id, _)| *id == company))
        };
        let place = found.places.iter().find(has_it).ok_or(NoCompany::Unknown)?;
        match found.wrong.get(place.database.name()) {
            Some(Wrong { passes: true, .. }) => Err(NoCompany::Unavailable),
            Some(_) => Err(NoCompany::Broken),
            None => Ok(place.database.clone()),
        }
    }

    /// The company could have been created just now. Whoever asks for one that nobody knows waits here, and only some
    /// at a time, before taking any place that the others need.
    pub async fn meet(&self, company: Uuid) -> Result<(), NoCompany> {
        if self.known(company) != Err(NoCompany::Unknown) {
            return Ok(());
        }
        let _place = self.strangers.try_acquire().map_err(|_| NoCompany::Busy)?;
        let looked = locked(&self.found).looked;
        if looked.is_none_or(|(at, _)| at.elapsed() > BETWEEN_LOOKS) {
            let mut looks = self.looks.subscribe();
            looks.mark_unchanged();
            self.wanted.notify_one();
            let _ = timeout(WAIT_FOR_LOOK, looks.changed()).await;
        }
        Ok(())
    }

    /// Where the company is, or what to say about it.
    fn find(&self, company: Uuid) -> Result<Database, NoCompany> {
        match self.known(company) {
            Err(NoCompany::Unknown) => {}
            Err(NoCompany::Unavailable) => {
                // It may already be back.
                self.wanted.notify_one();
                return Err(NoCompany::Unavailable);
            }
            known => return known,
        }
        let found = locked(&self.found);
        // It can be one of the databases that nobody could ever read, and then its people shouldn't hear that their
        // password is wrong. Nobody guesses the identifier of a company. With a NIF this isn't said.
        let mut mysteries = found.places.iter().filter(|it| it.is_mystery()).peekable();
        let passes = |it: &Place| it.wrong.as_ref().is_some_and(|it| it.passes);
        let is_lost = Self::is_lost(&found, company);
        match found.looked {
            Some((_, false)) => Err(NoCompany::Unavailable),
            // Its database is missing, and nobody should hear that their password is wrong because of that.
            _ if mysteries.peek().is_none() && is_lost => Err(NoCompany::Broken),
            _ if mysteries.peek().is_none() => Err(NoCompany::Unknown),
            // Such as one with too many connections, while the program before this one still has them.
            _ if mysteries.all(passes) => {
                self.wanted.notify_one();
                Err(NoCompany::Unavailable)
            }
            _ => Err(NoCompany::Broken),
        }
    }

    /// Only from what is already known, or it would take longer when there is no such company. `None` also if there
    /// are two, because nobody can tell which one is meant.
    pub fn with_nif(&self, nif: &str) -> Option<Uuid> {
        let found = locked(&self.found);
        let mut companies = found
            .places
            .iter()
            .flat_map(|it| it.said.iter().flat_map(|it| &it.companies))
            .filter(|(_, it)| it.as_deref() == Some(nif))
            .map(|(company, _)| *company);
        let company = companies.next()?;
        companies.next().is_none().then_some(company)
    }

    /// Whether Postgres answers, without saying anything about a company.
    pub async fn is_there(&self) -> bool {
        let asking = async {
            let _place = self.pings.acquire().await;
            connect_to_all(&self.prefix).await
        };
        timeout(WAIT_FOR_LOOK, asking).await == Ok(true)
    }

    /// Asks one thing of a company, with a connection that ends right after.
    pub async fn glance<T, F: Future<Output = Result<T, AccessError>>>(
        &self,
        company: Uuid,
        ask: impl FnOnce(Access) -> F,
    ) -> Glance<T> {
        let place = match self.known(company) {
            Ok(place) => place,
            Err(NoCompany::Unknown) if !self.has_mysteries(company) => return Glance::Unknown,
            Err(_) => return Glance::Silent,
        };
        let until = tokio::time::Instant::now() + WAIT_FOR_ROOM;
        let room = timeout_at(until, Arc::clone(&self.glances).acquire_owned()).await;
        let glancing = async {
            let access = glance(&place).await.ok()?;
            Some(ask(access).await)
        };
        if let Ok(Ok(room)) = room {
            match timeout_at(until, glancing).await {
                Ok(Some(said)) => return Glance::Said(said),
                Ok(None) => {}
                // Its connection is still there for a moment, and the next one would be one too many.
                Err(_) => {
                    tokio::spawn(async move {
                        sleep(GLANCE_IS_GONE).await;
                        drop(room);
                    });
                }
            }
        }
        self.doubt(company);
        Glance::Silent
    }

    /// Whether nobody can say that there is no such company.
    fn has_mysteries(&self, company: Uuid) -> bool {
        let found = locked(&self.found);
        let is_right = found.looked.is_some_and(|(_, is_right)| is_right);
        !is_right || found.places.iter().any(Place::is_mystery) || Self::is_lost(&found, company)
    }

    /// The connections of the company, which stay open while someone has them. Don't keep them while waiting for
    /// whoever asked: there are few, and the other companies need them.
    pub async fn of(&self, company: Uuid) -> Result<Arc<Services>, NoCompany> {
        let place = self.find(company)?;
        let until = tokio::time::Instant::now() + WAIT_FOR_ROOM;
        let slot = timeout_at(until, self.slot(&place)).await;
        let slot = slot.map_err(|_| NoCompany::Busy)?;
        let mut services = slot.services.subscribe();
        let ready = timeout_at(until, services.wait_for(Option::is_some)).await;
        match ready {
            Ok(Ok(services)) => services.clone().flatten().ok_or(NoCompany::Unavailable),
            _ => Err(NoCompany::Unavailable),
        }
    }

    /// A request of this company failed because of its database. With the connections already open, only the requests
    /// find out that it stopped answering.
    pub fn doubt(&self, company: Uuid) {
        if let Ok(place) = self.known(company) {
            look_again(&self.found, &place);
            self.wanted.notify_one();
        }
    }

    async fn slot(&self, place: &Database) -> Arc<Slot> {
        loop {
            if let Some(slot) = locked(&self.open).get(place.name()) {
                *locked(&slot.used) = Instant::now();
                return Arc::clone(slot);
            }
            if let Ok(room) = Arc::clone(&self.rooms).try_acquire_owned() {
                let mut open = locked(&self.open);
                // Someone else may have come first, and then this place goes back.
                if let Some(slot) = open.get(place.name()) {
                    return Arc::clone(slot);
                }
                let slot = Arc::new(Slot {
                    services: watch::Sender::new(None),
                    used: Mutex::new(Instant::now()),
                    _room: room,
                });
                open.insert(place.name().into(), Arc::clone(&slot));
                drop(open);
                self.start(place.clone(), Arc::clone(&slot));
                return slot;
            }
            // One at a time, or whoever waits here would close more than they need.
            if !self.close_oldest().await {
                sleep(BETWEEN_ATTEMPTS).await;
            }
        }
    }

    fn start(&self, place: Database, slot: Arc<Slot>) {
        let (common, open) = (Arc::clone(&self.common), Arc::clone(&self.open));
        let (found, wanted) = (Arc::clone(&self.found), Arc::clone(&self.wanted));
        tokio::spawn(async move {
            // If the machine of Postgres disappears, nothing else ends this, and the place would be lost.
            let services = timeout(OPENING_TAKES, Services::open(&common, &place)).await;
            let services = services.unwrap_or_else(|_| Err(TOO_SLOW.into()));
            if let Err(reason) = &services {
                log::company_wrong(place.name(), reason);
                locked(&open).remove(place.name());
                look_again(&found, &place);
                wanted.notify_one();
            }
            slot.services
                .send_replace(Some(services.ok().map(Arc::new)));
        });
    }

    /// Only one that nobody is using. Its connections end before others start.
    async fn close_oldest(&self) -> bool {
        let slot = {
            let mut open = locked(&self.open);
            let free = open.iter().filter(|(_, it)| Slot::is_free(it));
            let oldest = free.min_by_key(|(_, it)| *locked(&it.used));
            let name = oldest.map(|(name, _)| name.clone());
            name.and_then(|name| open.remove(&name))
        };
        let Some(slot) = slot else {
            return false;
        };
        // Whoever was waiting can give up, and the connections still have to end.
        let _ = tokio::spawn(async move {
            let services = slot.services.borrow().clone().flatten();
            if let Some(services) = services {
                let _ = timeout(WAIT_FOR_ROOM, services.close()).await;
            }
        })
        .await;
        true
    }

    /// Looks for new companies, and checks every document when the program starts and once a day
    /// (docs/base-de-dados.md). Also forgets what is too old or was left behind. Never ends. A company with a document
    /// that was changed stops, and that is in its database: the log only helps to find it sooner.
    pub async fn watch(&self, rhythm: Rhythm) {
        tokio::join!(self.keep_looking(rhythm.look), self.keep_checking(rhythm));
    }

    async fn keep_looking(&self, every: Duration) {
        loop {
            select! {
                () = sleep(every) => {}
                () = self.wanted.notified() => {}
            }
            if self.look(Patience::None).await.is_err() {
                log::note("nobody could look for new companies");
            }
            // However many times someone asks.
            sleep(BETWEEN_LOOKS.min(every)).await;
        }
    }

    async fn keep_checking(&self, rhythm: Rhythm) {
        loop {
            let now = Instant::now();
            let due: Vec<Database> = {
                let found = locked(&self.found);
                let due = found.places.iter().filter(|it| it.due <= now);
                due.map(|it| it.database.clone()).collect()
            };
            let mut good = self.places();
            good.retain(|it| due.contains(it));
            if !good.is_empty() {
                self.check(&good, rhythm).await;
                // The program before this one could still be running when this one started.
                exports::delete_left_over(self.common.temporary());
            }
            sleep(rhythm.look.min(rhythm.day)).await;
        }
    }

    /// Every company, one at a time. Whether all of them got to the end.
    #[cfg(test)]
    pub async fn check_all(&self, pulse: Duration) -> bool {
        let rhythm = Rhythm {
            pulse,
            ..Rhythm::default()
        };
        self.check(&self.places(), rhythm).await
    }

    async fn check(&self, places: &[Database], rhythm: Rhythm) -> bool {
        let (mut all_whole, mut checked) = (true, 0);
        for place in places {
            let opened = timeout(OPENING_TAKES, Check::open(&self.common, place, rhythm.lock));
            let opened = opened.await.unwrap_or_else(|_| Err(TOO_SLOW.into()));
            let done = match opened {
                Ok(check) => {
                    let done = check.check_all(rhythm.pulse).await;
                    check.close().await;
                    done
                }
                Err(reason) => {
                    log::company_wrong(place.name(), &reason);
                    look_again(&self.found, place);
                    Done::default()
                }
            };
            checked += done.companies;
            all_whole &= done.is_whole && done.wrong.is_none();
            let wait = if done.is_whole {
                rhythm.day
            } else {
                rhythm.soon
            };
            let mut found = locked(&self.found);
            if let Some(it) = found.places.iter_mut().find(|it| it.database == *place) {
                it.due = Instant::now() + wait;
                // As when it opens: only this company closes, and at once. The next look tries it again.
                if let Some(reason) = done.wrong {
                    let passes = false;
                    it.wrong = Some(Wrong { reason, passes });
                    self.compare(&mut found);
                }
            }
        }
        log::checked(checked);
        all_whole
    }

    pub async fn close(&self) {
        let open: Vec<_> = locked(&self.open).drain().collect();
        for (_, slot) in open {
            let services = slot.services.borrow().clone().flatten();
            if let Some(services) = services {
                services.close().await;
            }
        }
    }
}

/// The next look sees what is wrong with it.
fn look_again(found: &Mutex<Found>, place: &Database) {
    let mut found = locked(found);
    if let Some(it) = found.places.iter_mut().find(|it| it.database == *place) {
        it.look_again = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(lost: &[u128], unread: Unread) -> Count {
        Count {
            lost: lost.iter().map(|it| Uuid::from_u128(*it)).collect(),
            unread,
            ..Count::default()
        }
    }

    #[test]
    fn the_log_only_has_what_is_new() {
        let id = Uuid::from_u128;
        let lost = |it: u128| News::Lost(id(it), false);
        let maybe = |it: u128| News::Lost(id(it), true);
        let none = BTreeSet::new();
        let nothing = Count::default();
        let mut two = count(&[1, 2], Unread::None);
        assert_eq!(two.news(&nothing, &none, true), [lost(1), lost(2)]);
        let mut again = count(&[1, 2], Unread::None);
        assert_eq!(again.news(&two, &none, false), []);
        assert_eq!(again.news(&two, &none, true), [lost(1), lost(2)]);
        // One came back, also while another database is busy, and nobody repeats the other.
        let back = BTreeSet::from([id(1)]);
        let mut busy = count(&[1, 2], Unread::ForNow);
        assert_eq!(busy.news(&two, &none, false), []);
        let mut one = count(&[2], Unread::None);
        assert_eq!(one.news(&busy, &back, false), [News::Back(id(1))]);

        // A database that is only busy could be theirs. Nobody tells anyone to do something, until a day passes.
        let mut busy = count(&[1, 2], Unread::ForNow);
        assert_eq!(busy.news(&nothing, &none, true), []);
        let mut later = count(&[1, 2], Unread::ForNow);
        assert_eq!(later.news(&busy, &none, true), [maybe(1), maybe(2)]);
        let mut one = count(&[2], Unread::None);
        assert_eq!(one.news(&busy, &back, false), [lost(2)]);
        // What to do is another thing when all of them can be read.
        let mut unread = count(&[1, 2], Unread::Some);
        assert_eq!(unread.news(&nothing, &none, true), [maybe(1), maybe(2)]);
        let mut read = count(&[1, 2], Unread::None);
        assert_eq!(read.news(&unread, &none, false), [lost(1), lost(2)]);

        let mut broken = Count {
            not_counted: Some("x".into()),
            ..Count::default()
        };
        let before = broken.clone();
        assert_eq!(
            broken.news(&nothing, &none, false),
            [News::NotCounted("x".into())]
        );
        assert_eq!(broken.news(&before, &none, false), []);
    }
}

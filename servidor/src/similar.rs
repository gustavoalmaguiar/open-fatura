// SPDX-License-Identifier: AGPL-3.0-or-later
//! Records that look like what someone wrote with a mistake, such as `oficna` for `Oficina`.
//!
//! It needs the extension `fuzzystrmatch`, which comes with Postgres. Without it everything else works, and a
//! mistake only finds nothing. Each search reads every record of the company, as the others do: with the rules that
//! separate the companies, Postgres doesn't use an index for this.

use sqlx::Connection;
use sqlx::PgConnection;

/// The function of the extension, as Postgres looks for it.
const FUNCTION: &str = "public.levenshtein_less_equal(text, text, integer)";

/// The most words in a search with mistakes. Nobody writes more to look for a name.
const MOST_WORDS: usize = 6;

/// Shorter words look like too many others.
const SHORTEST: usize = 4;

/// The extension only takes 255 letters. No word has as many, but nothing says that a name has spaces.
const LONGEST: usize = 60;

/// How many of these come in an answer. Whoever wrote it with a mistake looks at the first ones.
pub(crate) const MOST_SIMILAR: i64 = 10;

/// What is between two words. The same as in `simple_words`, in the database.
const BETWEEN: &str = "\n\r\t ,.;:-/&()\"'";

/// A word with letters only, already without accents and in small letters.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Word {
    pub word: String,
    /// How many letters can be wrong.
    pub most: i32,
    /// The word with each two letters in the other order. That's one mistake, and the extension counts two.
    pub swaps: Vec<String>,
}

/// What can be wrong in a search, and what can't.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Mistaken {
    pub words: Vec<Word>,
    /// Words that are too short to have a mistake. The record has to have them.
    pub short: Vec<String>,
    /// Whatever has a digit, because a NIF, a code or a size that looks like another is something else. The record
    /// has to have each one as it is, or a code or a NIF that starts with it.
    pub numbers: Vec<String>,
}

impl Mistaken {
    /// `None` if there is nothing that could be a mistake. `letters` and `numbers` are what `without_numbers` and
    /// `only_numbers` make of a search, in the database.
    pub fn read(letters: &str, numbers: Vec<String>) -> Option<Self> {
        let mut found = Self {
            numbers,
            ..Self::default()
        };
        let words = letters.split(|it| BETWEEN.contains(it));
        for word in words.filter(|it| !it.is_empty()) {
            let length = word.chars().count();
            let has_only_letters = word.chars().all(char::is_alphabetic);
            if has_only_letters && (SHORTEST..=LONGEST).contains(&length) {
                found.words.push(Word {
                    word: word.into(),
                    most: if length < 8 { 1 } else { 2 },
                    swaps: swaps(word),
                });
            } else {
                found.short.push(word.into());
            }
        }
        let count = found.words.len() + found.short.len() + found.numbers.len();
        (!found.words.is_empty() && count <= MOST_WORDS).then_some(found)
    }
}

fn swaps(word: &str) -> Vec<String> {
    let letters: Vec<_> = word.chars().collect();
    let pairs = (1..letters.len()).filter(|&it| letters[it - 1] != letters[it]);
    let swap = |it: usize| {
        let mut letters = letters.clone();
        letters.swap(it - 1, it);
        letters.into_iter().collect()
    };
    pairs.map(swap).collect()
}

/// The identifiers of the nearest records, and how far each one is. `$1` is how many to give, `$2` the numbers, `$3`
/// the short words, and then come three for each word: itself, how many letters can be wrong, and its swaps.
///
/// A word can also be only the beginning of the one in the record, because whoever looks for it is still writing.
/// Then it can only have one mistake, and it comes after the ones that are whole. If it's right, it can be anywhere
/// that has no digits, as in any other search, or one mistake would hide what the other words find.
///
/// A number can be the beginning of a code or of a NIF, but two can't be the beginning of the same one: `599 599` isn't
/// 599999993. With the code 50 and the NIF 501234560, `50 501` is right, because each one has its own.
///
/// The distance is only worked out for the few that are near.
pub(crate) fn query(table: &str, words: usize) -> String {
    let (mut near, mut distances) = (String::new(), Vec::new());
    for word in 0..words {
        let first = 4 + 3 * word;
        let (word, most, swaps) = (first, first + 1, first + 2);
        let is_there = format!("position(${word} in t.letters) > 0");
        let whole = format!("public.levenshtein_less_equal(${word}, left(it, {LONGEST}), ${most})");
        let start = format!("left(it, length(${word}))");
        // With a letter missing, or one that is there twice, the beginning has another length.
        let near_start = |more: i32| {
            format!(
                "public.levenshtein_less_equal(${word}, left(it, length(${word}) + {more}), 1) <= 1"
            )
        };
        let is_near = format!(
            "({whole} <= ${most} or {start} = any(${swaps}) or {} or {} or {})",
            near_start(-1),
            near_start(0),
            near_start(1)
        );
        near += &format!(
            " and ({is_there} or exists (select from unnest(t.words) as it where {is_near}))"
        );
        distances.push(format!(
            "case when {is_there} then 0 else (
                 select min(case when it = any(${swaps}) then 1
                     when {whole} <= ${most} then {whole} else 2.5 end)
                 from unnest(t.words) as it where {is_near}
             ) end"
        ));
    }
    format!(
        "select t.id as found, {distance} as distance, t.sorted_by as place from {table} t
         where t.company_id = current_company()
             and (cardinality($2) = 0 or (
                 select bool_and(it = any(t.numbers) or exists (
                     select from unnest(t.codes) as code where starts_with(code, it)
                 )) from unnest($2) as it
             ))
             and not exists (
                 select from unnest(t.codes) as code where (
                     select count(*) from unnest($2) as it
                     where code ^@ it and it <> all(t.numbers) and it <> all(t.codes)
                         and not exists (
                             select from unnest(t.codes) as other where other <> code and other ^@ it
                         )
                 ) > 1
             )
             and (
                 select count(*) from unnest($2) as it
                 where it <> all(t.numbers) and it <> all(t.codes)
             ) <= cardinality(t.codes)
             and (cardinality($3) = 0 or (
                 select bool_and(position(it in t.letters) > 0) from unnest($3) as it
             )){near}
         order by distance, place, found limit $1",
        distance = distances.join(" + ")
    )
}

/// Whether this database can find what has mistakes.
pub async fn finds_mistakes(connection: &mut PgConnection) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("select to_regprocedure($1) is not null")
        .bind(FUNCTION)
        .fetch_one(connection)
        .await
}

/// Adds the extension, if this Postgres has it and lets the owner of the database do it. It isn't part of a migration,
/// because then someone who only installs it later would never have it. Nothing else depends on it, and the tables
/// are already the new ones, so it can't fail: [`finds_mistakes`] says if it's there.
pub(crate) async fn add_extension(connection: &mut PgConnection) {
    let add = "create extension if not exists fuzzystrmatch with schema public";
    // By itself, or a refusal would undo the update of whoever does all of it in one transaction.
    if let Ok(mut tx) = connection.begin().await
        && sqlx::query(add).execute(&mut *tx).await.is_ok()
    {
        let _ = tx.commit().await;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn only_a_long_word_can_be_a_mistake() {
        let read = |letters: &str| Mistaken::read(letters, Vec::new());
        for search in ["de", "", " , ", "a-b"] {
            assert_eq!(read(search), None, "{search}");
        }
        // A number by itself is right or wrong.
        assert_eq!(Mistaken::read("", vec!["599999994".into()]), None);
        let found = Mistaken::read("oficna do ze,", vec!["599999993".into()]).unwrap();
        let words: Vec<_> = found.words.iter().map(|it| it.word.as_str()).collect();
        assert_eq!(words, ["oficna"]);
        assert_eq!(found.short, ["do", "ze"]);
        assert_eq!(found.numbers, ["599999993"]);
        assert!(read("um dois tres quatro cinco seis").is_some());
        assert!(read("um dois tres quatro cinco seis sete").is_none());
        let six = vec!["1".to_string(); 6];
        assert!(Mistaken::read("oficna", six).is_none());
        let long = "a".repeat(LONGEST + 1);
        assert_eq!(read(&long), None);
    }

    #[test]
    fn two_letters_in_the_other_order_are_one_mistake() {
        assert_eq!(swaps("abbc"), ["babc", "abcb"]);
        let word = |search| {
            let found = Mistaken::read(search, Vec::new());
            found.unwrap().words.remove(0)
        };
        assert_eq!(word("silva").most, 1);
        assert_eq!(word("serralharia").most, 2);
    }
}

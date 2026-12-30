// SPDX-License-Identifier: AGPL-3.0-or-later
//! Makes `web/src/contract/`, and checks that what is in Git is what these types say. The examples
//! are in `examples/`. To write the files again: `UPDATE_CONTRACT=1 cargo test -p
//! open-fatura-servidor-contract`.

#![allow(clippy::unwrap_used)]

use crate::*;
use open_fatura_motor as motor;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::{env, fs};
use ts_rs::{Config, TS, TypeVisitor};

/// What the tests need to know about a type of a request.
pub(crate) struct Type {
    /// In TypeScript.
    name: String,
    /// What every value of this type has, whichever variant it is.
    fields: Vec<String>,
    /// The fields that are a [`Secret`], in any of its variants.
    secrets: Vec<String>,
    round_trip: fn(&Value) -> Result<Value, String>,
    read: fn(&Value) -> Result<(), Problem>,
    declare: fn(&mut Declarations),
}

impl Type {
    pub fn of<T: TS + Serialize + DeserializeOwned + 'static>() -> Self {
        Self {
            name: T::name(&config()),
            fields: common_fields(&T::inline(&config())),
            secrets: secret_fields(&T::inline(&config())),
            round_trip: |value| {
                serde_json::from_value::<T>(value.clone())
                    .and_then(serde_json::to_value)
                    .map_err(|error| error.to_string())
            },
            read: |value| read::<T>(value.to_string().as_bytes()).map(|_| ()),
            declare: |all| all.visit::<T>(),
        }
    }

    fn is_nothing(&self) -> bool {
        self.name == "null"
    }
}

/// The name and the type of each field, in each of the objects of a type, from its TypeScript.
fn objects(inline: &str) -> Vec<Vec<(String, String)>> {
    let mut objects: Vec<Vec<(String, String)>> = vec![];
    let (mut depth, mut name, mut kind) = (0, String::new(), None::<String>);
    let mut rest = inline;
    while let Some(letter) = rest.chars().next() {
        if rest.starts_with("/*") {
            rest = &rest[rest.find("*/").unwrap() + 2..];
            continue;
        }
        rest = &rest[letter.len_utf8()..];
        if "}>])".contains(letter) {
            depth -= 1;
        }
        match letter {
            '{' if depth == 0 => {
                objects.push(vec![]);
                name.clear();
            }
            // Each one ends with a comma, also the last.
            ',' if depth == 1 => {
                let field = name.trim().trim_matches('"').to_string();
                let kind = kind.take().unwrap().trim().to_string();
                objects.last_mut().unwrap().push((field, kind));
                name.clear();
            }
            ':' if depth == 1 && kind.is_none() => kind = Some(String::new()),
            _ => match &mut kind {
                Some(kind) => kind.push(letter),
                None => name.push(letter),
            },
        }
        if "{<[(".contains(letter) {
            depth += 1;
        }
    }
    objects
}

fn common_fields(inline: &str) -> Vec<String> {
    let names = |object: Vec<(String, String)>| object.into_iter().map(|(name, _)| name);
    let mut objects = objects(inline).into_iter();
    let mut common: Vec<_> = objects.next().into_iter().flat_map(names).collect();
    for object in objects {
        let others: Vec<_> = names(object).collect();
        common.retain(|name| others.contains(name));
    }
    common
}

fn secret_fields(inline: &str) -> Vec<String> {
    let mut all = vec![];
    for (name, kind) in objects(inline).into_iter().flatten() {
        if kind == "Secret" && !all.contains(&name) {
            all.push(name);
        }
    }
    all
}

/// Every type that a request reaches, by name, so that none can be forgotten.
#[derive(Default)]
struct Declarations(BTreeMap<String, String>);

impl TypeVisitor for Declarations {
    fn visit<T: TS + 'static + ?Sized>(&mut self) {
        T::visit_generics(self);
        // Only our own types have a file.
        if T::output_path().is_none() || self.0.contains_key(&T::ident(&config())) {
            return;
        }
        let docs = T::docs().unwrap_or_default();
        let declaration = format!("{docs}export {}\n", layout(&T::decl(&config())));
        self.0.insert(T::ident(&config()), declaration);
        T::visit_dependencies(self);
    }
}

/// One field or code in each line, so that a change is easy to see in a pull request.
fn layout(declaration: &str) -> String {
    let (mut all, mut depth) = (String::new(), 0);
    let mut lines = declaration.lines().peekable();
    while let Some(line) = lines.next() {
        // The lines of a comment, or the code between two of them.
        if line.starts_with("/**") || line.starts_with(" *") {
            write!(all, "\n{}{line}", "  ".repeat(depth)).unwrap();
            continue;
        }
        let mut code = line.trim().chars().peekable();
        if all.ends_with("*/") {
            write!(all, "\n{}", "  ".repeat(depth)).unwrap();
        }
        while let Some(letter) = code.next() {
            match letter {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            let is_last = code.peek().is_none() && lines.peek().is_some();
            match letter {
                '}' => write!(all, "\n{}}}", "  ".repeat(depth)).unwrap(),
                '{' | ',' if depth > 0 => {
                    all.push(letter);
                    code.next_if_eq(&' ');
                    if !is_last && code.peek().is_some_and(|next| *next != '}') {
                        write!(all, "\n{}", "  ".repeat(depth)).unwrap();
                    }
                }
                '|' if depth == 0 => all.push_str("\n  |"),
                _ => all.push(letter),
            }
        }
    }
    let lines: Vec<_> = all.lines().map(str::trim_end).collect();
    lines.join("\n")
}

fn config() -> Config {
    // `JSON.parse` never gives a `bigint`. The only integers here are revisions and seconds, which are
    // far from what a number can't hold.
    Config::new().with_large_int("number")
}

fn folder(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(name)
}

const HEADER: &str = "// SPDX-License-Identifier: AGPL-3.0-or-later
// Made from servidor/contract. To change it, see docs/contrato.md.

";

fn types() -> String {
    let mut all = Declarations::default();
    for request in Request::ALL {
        let types = request.types();
        for it in [types.query, types.body, types.answer] {
            (it.declare)(&mut all);
        }
    }
    all.visit::<Problem>();
    let declarations: Vec<_> = all.0.into_values().collect();
    format!("{HEADER}{}", declarations.join("\n"))
}

/// `SignIn` as `signIn`, which is its name in the screens, or as `sign_in`, which is its file.
fn camel_case(request: Request) -> String {
    let name = format!("{request:?}");
    name[..1].to_lowercase() + &name[1..]
}

fn snake_case(name: &str) -> String {
    let mut snake = String::new();
    for letter in name.chars() {
        if letter.is_uppercase() && !snake.is_empty() {
            snake.push('_');
        }
        snake.extend(letter.to_lowercase());
    }
    snake
}

fn code_name(code: Code) -> String {
    json!(code).as_str().unwrap().into()
}

fn parameters(path: &str) -> impl Iterator<Item = &str> {
    path.split('/')
        .filter_map(|part| part.strip_prefix('{')?.strip_suffix('}'))
}

/// As TypeScript writes a list of texts.
fn list(texts: impl IntoIterator<Item = String>) -> String {
    let texts: Vec<_> = texts.into_iter().map(|it| format!("'{it}'")).collect();
    format!("[{}]", texts.join(", "))
}

fn requests() -> String {
    let mut all = format!(
        "{HEADER}import {{ call, download, path }} from '../call.ts'\nimport type * as T from './types.ts'\n"
    );
    for request in Request::ALL {
        let (spec, types) = (request.spec(), request.types());
        let mut options = vec![];
        // First, so that a screen can't forget it.
        let entry = spec.errors.contains(&Code::OtherEntry).then(|| {
            options.push("entry");
            "entry: string".to_string()
        });
        let places = parameters(spec.path).map(|name| format!("{name}: string"));
        let mut arguments: Vec<_> = entry.into_iter().chain(places).collect();
        // Whatever was asked by its identifier has to come back with the same one.
        if parameters(spec.path).any(|it| it == "id") && types.answer.fields.contains(&"id".into())
        {
            options.push("id");
        }
        if spec.needs_revision {
            // Only what is saved can be deleted.
            let creates = spec.statuses.contains(&201);
            arguments.push(format!(
                "revision: number{}",
                if creates { " | null" } else { "" }
            ));
            options.push("revision");
        }
        for (name, it) in [("query", &types.query), ("body", &types.body)] {
            if !it.is_nothing() {
                arguments.push(format!("{name}: T.{}", it.name));
                options.push(name);
            }
        }
        let secrets = match types.body.secrets.as_slice() {
            [] => String::new(),
            secrets => format!("    secrets: {},\n", list(secrets.to_vec())),
        };
        let docs = request.docs();
        if !docs.is_empty() {
            write!(all, "\n/**").unwrap();
            docs.iter()
                .for_each(|line| write!(all, "\n *{line}").unwrap());
            write!(all, "\n */").unwrap();
        }
        arguments.push("signal?: AbortSignal".into());
        options.push("signal");
        // A file isn't JSON, and takes as long as the network of whoever wants it.
        let call = match spec.answer {
            FILE => "download".into(),
            _ => format!("call<{}>()", in_typescript(&types.answer)),
        };
        writeln!(
            all,
            "\nexport const {} = ({}) =>\n  {call}({{\n    method: '{}',\n    address: path`{}`,\n    \
             statuses: {:?},\n    fields: {},\n    errors: {},\n{secrets}    {},\n  }})",
            camel_case(*request),
            arguments.join(", "),
            spec.method.name(),
            spec.path.replace('{', "${"),
            spec.statuses,
            list(types.answer.fields),
            list(spec.errors.iter().map(|code| code_name(*code))),
            options.join(", "),
        )
        .unwrap();
    }
    all
}

/// The only answer that isn't JSON.
const FILE: &str = "ExportedFile";

/// With the prefix of the import, also inside `Page<Customer>`.
fn in_typescript(it: &Type) -> String {
    if it.is_nothing() {
        return "null".into();
    }
    format!("T.{}", it.name.replace('<', "<T."))
}

fn read_json(path: &Path) -> Value {
    let text = fs::read_to_string(path).unwrap_or_else(|_| panic!("{} is missing", path.display()));
    serde_json::from_str(&text).unwrap()
}

fn example(request: Request) -> Value {
    read_json(&folder("examples").join(snake_case(&format!("{request:?}")) + ".json"))
}

fn problem(code: Code) -> Value {
    read_json(&folder("examples/problems").join(code_name(code) + ".json"))
}

fn codes() -> String {
    let problem = Problem {
        errors: vec![FieldProblem::in_field("", FieldCode::InvalidCharacters)],
        ..Code::InvalidFields.into()
    };
    format!(
        "{HEADER}import type {{ Code, Problem, WithholdingKind }} from './types.ts'\n\n\
         /** What any request can have for an answer. */\n\
         export const commonCodes = {} as const satisfies readonly Code[]\n\n\
         /** What the server says about a text that isn't whole. It still needs the field. */\n\
         export const invalidCharacters: Problem & {{ code: 'invalid_fields' }} = {}\n\n\
         /** The laws that a customer withholds tax by. The rate only helps, over the amount without VAT, and is\n \
         * the one of the mainland on 28 December 2026. `null` is one that isn't shown. */\n\
         export const withholdingLaws = {} as const satisfies readonly {{\n  name: string\n  \
         kind: WithholdingKind\n  description: string\n  percent: string | null\n}}[]\n",
        list(COMMON_ERRORS.iter().map(|code| code_name(*code))),
        serde_json::to_string_pretty(&json!(problem)).unwrap(),
        serde_json::to_string_pretty(&WITHHOLDING_LAWS).unwrap(),
    )
}

fn examples() -> String {
    let mut all = format!(
        "{HEADER}import type * as T from './types.ts'\n\n\
         type Example<Query, Body, Answer> = {{\n  path: string\n  revision: number | null\n  \
         query: Query\n  body: Body\n  status: number\n  answer: Answer\n}}\n\n\
         /** One of each request, to use the screens without a server. The data is made up. */\n\
         export const examples = {{\n"
    );
    for request in Request::ALL {
        let types = request.types();
        let names = [types.query, types.body, types.answer].map(|it| in_typescript(&it));
        let content = serde_json::to_string_pretty(&example(*request)).unwrap();
        writeln!(
            all,
            "  {}: {} satisfies Example<{}>,",
            camel_case(*request),
            content.replace('\n', "\n  "),
            names.join(", ")
        )
        .unwrap();
    }
    all +=
        "}\n\n/** One of each problem. */\nexport const problems: Record<T.Code, T.Problem> = {\n";
    for code in Code::ALL {
        let content = serde_json::to_string_pretty(&problem(*code)).unwrap();
        writeln!(
            all,
            "  {}: {},",
            code_name(*code),
            content.replace('\n', "\n  ")
        )
        .unwrap();
    }
    all + "}\n"
}

/// What the screens need to offer the VAT of a line, from the same place that checks it.
fn tax() -> String {
    let rates = motor::vat_rates().map(|(region, category, since, percent)| {
        json!({
            "tax_region": region.code(),
            "vat_category": category.code(),
            "since": since,
            "vat_percent": percent.to_string(),
        })
    });
    // Issuing refuses the ones of the profit margin schemes, with `margin_scheme`.
    let reasons = motor::ExemptionReason::all().filter(|it| !it.is_margin_scheme());
    let reasons = reasons.map(|it| {
        json!({
            "code": it.code(),
            "mention": it.mention(),
            "law": it.law(),
            "first_day": it.period().map(|(first, _)| first),
            "last_day": it.period().map(|(_, last)| last),
            "depends_on_customer": it.depends_on_customer(),
        })
    });
    let rows = |rows: Vec<Value>| -> String {
        let mut all = String::new();
        for row in rows {
            writeln!(all, "  {row},").unwrap();
        }
        all
    };
    format!(
        "{HEADER}import type {{ Day, Decimal, VatCategory }} from './types.ts'\n\n\
         export type VatRate = {{\n  tax_region: string\n  vat_category: VatCategory\n  \
         /** It applies until the next one of the same region and category. */\n  since: Day\n  \
         vat_percent: Decimal\n}}\n\n\
         /** The VAT rates in motor/src/rates.rs, which says the law of each one. */\n\
         export const vatRates: readonly VatRate[] = [\n{}]\n\n\
         export type ExemptionReason = {{\n  code: string\n  /** What the document says. */\n  \
         mention: string\n  law: string\n  /** `null`, as the last one, if it applies on any day. */\n  \
         first_day: Day | null\n  last_day: Day | null\n  \
         /** It's about who buys, and not about what is sold: choose it in the line. The record of a product refuses it, with\n   \
         * the problem of the same name. */\n  \
         depends_on_customer: boolean\n}}\n\n\
         /** Why a line has no VAT, from motor/src/exemption.rs. The ones that can't be issued yet aren't here. */\n\
         export const exemptionReasons: readonly ExemptionReason[] = [\n{}]\n",
        rows(rates.collect()),
        rows(reasons.collect()),
    )
}

#[test]
fn the_files_of_the_screens_are_up_to_date() {
    let folder = folder("../../web/src/contract");
    let files = [
        ("codes.ts", codes()),
        ("examples.ts", examples()),
        ("requests.ts", requests()),
        ("tax.ts", tax()),
        ("types.ts", types()),
    ];
    if env::var_os("UPDATE_CONTRACT").is_some() {
        for (name, content) in &files {
            fs::write(folder.join(name), content).unwrap();
        }
    }
    let mut found: Vec<_> = fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    found.sort();
    assert_eq!(
        found,
        files.each_ref().map(|(name, _)| *name),
        "only made files go there"
    );
    for (name, content) in &files {
        let saved = fs::read_to_string(folder.join(name)).unwrap();
        assert!(
            saved == *content,
            "{name} is out of date, see docs/contrato.md"
        );
    }
}

/// The screens only offer to keep a reason in the record of a product when the server takes it there. The file only has
/// to be the same as [`tax`], so this finds a mistake there.
#[test]
fn the_screens_know_which_reasons_the_record_of_a_product_refuses() {
    let file = tax();
    let (_, table) = file.split_once("exemptionReasons:").unwrap();
    let rows = table.lines().filter_map(|line| line.strip_prefix("  "));
    let in_screens: Vec<_> = rows
        .map(|row| serde_json::from_str::<Value>(row.trim_end_matches(',')).unwrap())
        .map(|row| {
            let code = row["code"].as_str().unwrap().to_string();
            (code, row["depends_on_customer"].as_bool().unwrap())
        })
        .collect();
    // The record also refuses the ones of the profit margin schemes, and the screens don't have them at all.
    let in_motor = motor::ExemptionReason::all().filter(|it| !it.is_margin_scheme());
    let in_motor: Vec<_> = in_motor
        .map(|it| (it.code().to_string(), it.depends_on_customer()))
        .collect();
    assert_eq!(in_screens, in_motor);
    assert!(in_screens.contains(&("M10".into(), false)));
    assert!(in_screens.contains(&("M40".into(), true)));
}

/// Each problem of a list of requests that breaks a rule about where a request can be.
fn misplaced(name: &str, spec: &Spec) -> Option<&'static str> {
    let in_app = spec.path.starts_with("/app/");
    // In the API, whatever is about a receipt only reads it. The method can't be wrong, and the effect can.
    let is_about_receipts = [name, spec.path, spec.body, spec.answer]
        .iter()
        .any(|it| it.to_lowercase().contains("receipt"));
    // By its looks, in case someone gets the effect wrong.
    let looks_like_issuing = ["issue", "cancel"].iter().any(|word| {
        spec.path.contains(word)
            || name.to_lowercase().contains(word)
            || spec.body.contains("Issue")
    });
    match spec.effect {
        Effect::Issues if !in_app => Some("only the application issues"),
        _ if !in_app && is_about_receipts && spec.method != Method::Get => {
            Some("the API only reads receipts")
        }
        Effect::Reads | Effect::Writes if looks_like_issuing => {
            Some("it has to say that it issues")
        }
        Effect::Writes | Effect::Issues if spec.method == Method::Get => {
            Some("a GET changes nothing")
        }
        _ if !in_app && !spec.path.starts_with("/api/v1/") => {
            Some("neither in /app nor in /api/v1")
        }
        _ => None,
    }
}

/// AGENTS.md: the API makes drafts, and the application is what issues.
#[test]
fn only_the_application_issues() {
    for request in Request::ALL {
        assert_eq!(
            misplaced(&format!("{request:?}"), &request.spec()),
            None,
            "{request:?}"
        );
    }
    let issues = |it: &&Request| it.spec().effect == Effect::Issues;
    let all: Vec<_> = Request::ALL.iter().filter(issues).collect();
    let expected = [
        Request::IssueDraft,
        Request::IssueReplacement,
        Request::CancelDocument,
        Request::IssueReceipt,
        Request::CancelReceipt,
    ];
    assert_eq!(all, expected.each_ref());
    for request in all {
        // Only the place is wrong, and then only how it looks says what it does.
        let path = request.spec().path.replace("/app/", "/api/v1/").leak();
        for effect in [Effect::Issues, Effect::Writes, Effect::Reads] {
            let spec = Spec {
                path,
                effect,
                ..request.spec()
            };
            assert!(
                misplaced(&format!("{request:?}"), &spec).is_some(),
                "{request:?}"
            );
        }
    }
    let issue = Request::IssueDraft.spec();

    let path = "/api/v1/companies/{company}/drafts/{id}/issue";
    let refused = |spec| misplaced("IssueDraft", &spec).is_some();
    assert!(refused(Spec { path, ..issue }));
    assert!(refused(Spec {
        path,
        effect: Effect::Writes,
        ..issue
    }));
    assert!(refused(Spec {
        method: Method::Get,
        ..issue
    }));
    // The most similar one that the API can have.
    let save = Request::SaveDraft.spec();
    let path = "/api/v1/companies/{company}/drafts/{id}";
    assert_eq!(misplaced("SaveDraft", &Spec { path, ..save }), None);

    // Every request about receipts, moved to the API with any effect. Only the ones with a GET can be there.
    for request in Request::ALL {
        let spec = request.spec();
        if !spec.path.contains("/receipts") {
            continue;
        }
        let path = spec.path.replace("/app/", "/api/v1/").leak();
        for effect in [Effect::Writes, Effect::Reads] {
            let moved = Spec {
                path,
                effect,
                ..spec
            };
            let is_right = spec.method == Method::Get && effect == Effect::Reads;
            let found = misplaced(&format!("{request:?}"), &moved);
            assert_eq!(found.is_none(), is_right, "{request:?} {effect:?}");
        }
    }
    // One that saves a receipt without a word about issuing, or that only the body gives away.
    for (name, path) in [
        ("SaveReceipt", "/api/v1/companies/{company}/receipts/{id}"),
        ("Settle", "/api/v1/companies/{company}/settlements/{id}"),
    ] {
        for effect in [Effect::Writes, Effect::Reads] {
            let body = "ReceiptContent";
            let spec = Spec {
                path,
                effect,
                body,
                ..save
            };
            assert!(misplaced(name, &spec).is_some(), "{name} {effect:?}");
        }
    }
}

/// A new request can't forget it. Reading the session is how a screen finds out.
#[test]
fn whatever_needs_a_session_says_which_one() {
    for request in Request::ALL {
        let errors = request.spec().errors;
        let uses_session = errors.contains(&Code::SignedOut) || *request == Request::SignOut;
        let expected = uses_session && *request != Request::GetSession;
        assert_eq!(errors.contains(&Code::OtherEntry), expected, "{request:?}");
    }
}

/// A browser can repeat a GET by itself, and only the first PDF is the original.
#[test]
fn asking_for_the_pdf_is_never_a_get() {
    let prints = |it: &&Request| it.spec().answer == "PrintedDocument";
    let all: Vec<_> = Request::ALL.iter().filter(prints).collect();
    assert_eq!(all, [&Request::PrintDocument, &Request::PrintReceipt]);
    for request in all {
        let spec = request.spec();
        assert_eq!((spec.method, spec.effect), (Method::Post, Effect::Writes));
    }
}

/// It stays in the log of the company, so a browser can't ask for it by itself, and an address in a message can't
/// either.
#[test]
fn asking_for_a_file_is_never_a_get() {
    let exports = |it: &&Request| it.spec().answer == FILE;
    let all: Vec<_> = Request::ALL.iter().filter(exports).collect();
    assert_eq!(all, [&Request::ExportSaft]);
    let spec = Request::ExportSaft.spec();
    assert_eq!((spec.method, spec.effect), (Method::Post, Effect::Writes));
    // Whoever tries the program sees it in the name, before they send it to anyone.
    let answer = example(Request::ExportSaft)["answer"].clone();
    let name = answer["file_name"].as_str().unwrap();
    assert!(name.starts_with("TESTE-SAFT-"));
}

/// Whoever reads that there is nothing to export could think that nothing is left to do. The day isn't here,
/// because the law changes it (docs/contrato.md).
#[test]
fn a_month_without_invoices_is_still_said_to_the_at() {
    let detail = Code::NothingToExport.detail();
    for part in ["Portal das Finanças", "no prazo", "nem noutro programa"] {
        assert!(detail.contains(part), "{part}");
    }
    assert!(!detail.contains(|it: char| it.is_ascii_digit()));
}

/// Asking for the same year again gives the same, and nobody could guess what to ask for instead.
#[test]
fn a_file_that_takes_too_long_says_what_to_do() {
    let (year, month) = (Code::YearTakesTooLong, Code::MonthTakesTooLong);
    for part in ["um mês de cada vez", "a AT aceita", "sem os juntar"] {
        assert!(year.detail().contains(part), "{part}");
    }
    assert!(month.detail().contains("avise quem gere este programa"));
    // The one who hears it has to find which request it was.
    assert!(month.has_support_id() && !year.has_support_id());
    for code in [year, month] {
        // Why there is no file, instead of only that something failed.
        assert!(code.detail().contains("demorou demais"), "{code:?}");
    }
}

#[test]
fn every_request_is_different() {
    let mut all: Vec<_> = Request::ALL
        .iter()
        .map(|request| (request.spec().path, request.spec().method.name()))
        .collect();
    all.sort();
    all.dedup();
    assert_eq!(all.len(), Request::ALL.len());
}

#[test]
fn every_request_has_a_valid_example() {
    for request in Request::ALL {
        let (spec, types, example) = (request.spec(), request.types(), example(*request));
        let fields: Vec<_> = example.as_object().unwrap().keys().collect();
        assert_eq!(
            fields,
            ["answer", "body", "path", "query", "revision", "status"],
            "{request:?}"
        );
        for (name, it) in [
            ("query", &types.query),
            ("body", &types.body),
            ("answer", &types.answer),
        ] {
            assert_eq!(
                (it.round_trip)(&example[name]).as_ref(),
                Ok(&example[name]),
                "{request:?} {name}"
            );
        }
        let names = example["answer"]
            .as_object()
            .map(|it| it.keys().cloned().collect());
        let names: Vec<_> = names.unwrap_or_default();
        let mut fields = types.answer.fields.clone();
        fields.sort();
        // This one has two forms.
        let expected = match request {
            Request::AboutCode => vec!["for".to_string()],
            _ => names,
        };
        assert_eq!(fields, expected, "{request:?}");
        let status = u16::try_from(example["status"].as_u64().unwrap()).unwrap();
        assert!(spec.statuses.contains(&status), "{request:?}");
        assert!(request.is_answer(status, &example["answer"]), "{request:?}");
        assert_eq!(
            spec.statuses.contains(&204),
            types.answer.is_nothing(),
            "{request:?}"
        );
        assert_eq!(
            example["revision"].is_i64(),
            spec.needs_revision,
            "{request:?}"
        );

        let path = example["path"].as_str().unwrap();
        let (parts, pattern): (Vec<_>, Vec<_>) =
            (path.split('/').collect(), spec.path.split('/').collect());
        assert_eq!(parts.len(), pattern.len(), "{request:?}");
        for (part, pattern) in parts.iter().zip(pattern) {
            let fits = match pattern.starts_with('{') {
                true => uuid::Uuid::parse_str(part).is_ok(),
                false => *part == pattern,
            };
            assert!(fits, "{request:?} {part}");
        }
    }
}

#[test]
fn every_code_has_a_valid_example() {
    for code in Code::ALL {
        let content = problem(*code);
        let it: Problem = serde_json::from_value(content.clone()).unwrap();
        assert_eq!(serde_json::to_value(&it).unwrap(), content, "{code:?}");
        assert_eq!(
            (it.code, it.status, it.detail.as_str()),
            (*code, code.status(), code.detail())
        );
        for error in &it.errors {
            let path = error.pointer.split('/').skip(1).map(String::from).collect();
            let same = FieldProblem::at(path, error.code, error.value.clone());
            assert_eq!(*error, same, "{code:?}");
            assert_eq!(error.value.is_some(), error.code.needs_value(), "{code:?}");
        }
        let has_errors = matches!(
            code,
            Code::InvalidRequest
                | Code::InvalidFields
                | Code::InvalidDraft
                | Code::InvalidReceipt
                | Code::InvalidReplacement
                | Code::NeedsConfirmation
        );
        assert_eq!(!it.errors.is_empty(), has_errors, "{code:?}");
        assert_eq!(
            !it.to_confirm.is_empty(),
            *code == Code::NeedsConfirmation,
            "{code:?}"
        );
        if *code == Code::NeedsConfirmation {
            // With the text of each one, for whoever had nothing to check before.
            let codes: Vec<_> = it.errors.iter().map(|error| json!(error.code)).collect();
            assert_eq!(json!(it.to_confirm), json!(codes));
        }
        let waits = matches!(
            code,
            Code::TooManyAttempts | Code::TryAgain | Code::SigningUnavailable
        );
        assert_eq!(it.retry_after.is_some(), waits, "{code:?}");
        assert_eq!(it.support_id.is_some(), code.has_support_id(), "{code:?}");
    }
}

/// A code that nothing can answer would only be more text to translate.
#[test]
fn every_code_is_used() {
    for code in Code::ALL {
        let used = Request::ALL
            .iter()
            .any(|it| it.spec().errors.contains(code));
        assert!(used != COMMON_ERRORS.contains(code), "{code:?}");
    }
}

/// The folder doesn't keep examples of what is gone.
#[test]
fn no_example_is_left_over() {
    let count = |name| {
        let files = fs::read_dir(folder(name)).unwrap();
        files
            .filter(|it| it.as_ref().unwrap().path().is_file())
            .count()
    };
    assert_eq!(count("examples"), Request::ALL.len());
    assert_eq!(count("examples/problems"), Code::ALL.len());
}

/// Every place inside a value, as a pointer.
fn places(value: &Value, here: &str, all: &mut Vec<String>) {
    all.push(here.into());
    match value {
        Value::Array(items) => items
            .iter()
            .enumerate()
            .for_each(|(i, it)| places(it, &format!("{here}/{i}"), all)),
        Value::Object(fields) => fields
            .iter()
            .for_each(|(name, it)| places(it, &format!("{here}/{name}"), all)),
        _ => {}
    }
}

/// The body of every example, and the ones that no example has.
fn bodies() -> Vec<(Request, Value)> {
    let mut all: Vec<_> = Request::ALL
        .iter()
        .filter(|request| !request.types().body.is_nothing())
        .map(|request| (*request, example(*request)["body"].clone()))
        .collect();
    let others = [json!({ "action": "recover", "code": "abcd", "password": "uma frase" })];
    all.extend(others.map(|body| (Request::RedeemCode, body)));
    let note = example(Request::SaveNote)["body"].clone();
    let others = [
        json!({ "everything": { "units_returned": true } }),
        json!({ "vat": { "price_without_vat": false, "lines": [{
            "line_number": 1, "vat_category": "RED", "vat_percent": "6", "exemption_code": null,
            "description": null, "tax_point_date": null
        }] } }),
        json!({ "lines": [{
            "line_number": 1, "change": { "more": { "by": "0.50" } }, "units": "1", "description": null,
            "tax_point_date": null
        }] }),
    ];
    all.extend(others.map(|correction| {
        let mut body = note.clone();
        body["correction"] = correction;
        (Request::SaveNote, body)
    }));
    let mut body = example(Request::CheckReplacement)["body"].clone();
    body["note"] = json!({ "issued": "01980000-0000-7000-a000-00000000000c" });
    all.push((Request::CheckReplacement, body));
    // The person only writes what was received of each document.
    let mut body = example(Request::CheckReceipt)["body"].clone();
    body["payments"] = json!([{ "mechanism": "TB", "amount": null, "date": "2026-12-28" }]);
    all.push((Request::CheckReceipt, body));
    let mut body = example(Request::ChangeParticulars)["body"].clone();
    body["particulars"] = json!({
        "kind": "foreign_branch", "registry": "Lisboa", "capital": null, "paid_in": null, "equity": "above_half",
        "in_liquidation": false, "origin": { "kind": "S.L.", "seat": "Calle Uno, 1, Madrid", "registry": "Madrid", "number": "M-1" },
        "registrations": [
            { "activity": { "other": "Registo de Exemplo" }, "number": "1" },
            { "activity": { "local_lodging": "Casa de Exemplo" }, "number": "1/AL" }
        ]
    });
    all.push((Request::ChangeParticulars, body));
    all
}

/// Changes one place at a time in every body. `change` says whether it changed something.
fn try_every_body(change: impl Fn(&mut Value) -> bool, check: impl Fn(&str, Problem)) -> usize {
    let mut tried = 0;
    for (request, original) in bodies() {
        let body = request.types().body;
        assert_eq!((body.read)(&original), Ok(()), "{request:?}");
        let mut all = vec![];
        places(&original, "", &mut all);
        for place in all {
            let mut changed = original.clone();
            if !change(changed.pointer_mut(&place).unwrap()) {
                continue;
            }
            tried += 1;
            match (body.read)(&changed) {
                Ok(()) => panic!("{request:?} takes a mistake in {place:?}"),
                Err(problem) => {
                    assert_eq!(problem.code, Code::InvalidRequest);
                    check(&place, problem);
                }
            }
        }
    }
    tried
}

/// The name can be anything that someone pasted in the wrong place, so it doesn't come back.
#[test]
fn unknown_fields_are_refused_in_every_body() {
    let tried = try_every_body(
        |it| {
            let fields = it.as_object_mut();
            fields
                .map(|it| it.insert("quantidade".into(), json!("1")))
                .is_some()
        },
        |place, problem| {
            // After the only name that a choice can have, it isn't what it expected in JSON.
            let is_choice = ["/correction", "/change", "/note", "/equity", "/activity"]
                .iter()
                .any(|it| place.ends_with(it));
            let pointer = &problem.errors[0].pointer;
            assert!(
                pointer == place || (is_choice && pointer.is_empty()),
                "{place}"
            );
            assert!(!json!(problem).to_string().contains("quantidade"));
        },
    );
    assert!(tried > 8);
}

/// The name of a choice was also sent by someone.
#[test]
fn an_unknown_choice_does_not_come_back() {
    let original = example(Request::SaveNote)["body"].clone();
    for place in ["/correction", "/correction/lines/0/change"] {
        let mut body = original.clone();
        *body.pointer_mut(place).unwrap() = json!({ "segredo": {} });
        let problem = read::<SaveNote>(body.to_string().as_bytes()).unwrap_err();
        assert_eq!(problem.errors[0].pointer, place);
        assert!(!json!(problem).to_string().contains("segredo"));
    }
    let mut body = original;
    body["correction"]["lines"][1]["change"]["less"]["by"] = json!(1.5);
    let problem = read::<SaveNote>(body.to_string().as_bytes()).unwrap_err();
    let place = "/correction/lines/1/change/less/by";
    assert_eq!(problem.errors[0].pointer, place);
    assert_eq!(problem.errors[0].line, Some(2));
}

/// The body that a command of the guide sends, with an identifier in the place of each variable, such as `'$SERIE'`. The ones
/// with `--data @-` get it from the `printf` of the line before.
fn sent_by(command: &str, before: &str) -> Option<String> {
    let (_, data) = command.split_once(" --data ")?;
    if data.starts_with("@-") {
        return Some(before.split('\'').nth(1)?.replace("%s", "abcd"));
    }
    let parts = data.split('\'').map(|part| match part.starts_with('$') {
        true => "01980000-0000-7000-a000-000000000001",
        false => part,
    });
    Some(parts.collect())
}

/// Whoever installs the program writes these commands one by one. The workflow that follows the whole guide takes many
/// minutes to find the same. This doesn't check the headers nor the quotes.
#[test]
fn the_guide_sends_what_the_requests_take() {
    let guide = fs::read_to_string(folder("../../docs/servidor-http.md")).unwrap();
    let lines: Vec<_> = guide.lines().map(str::trim).collect();
    let (mut tried, mut with_body) = (0, 0);
    for (place, line) in lines.iter().enumerate() {
        let is_command = line.starts_with("pede ") || line.starts_with("curl ");
        let address = line.replace("$EMPRESA/", "http://localhost:8080/app/companies/$EMPRESA/");
        let path = address.split_once("http://localhost:8080/");
        let Some((_, path)) = path.filter(|_| is_command) else {
            continue;
        };
        let at = format!("docs/servidor-http.md:{}", place + 1);
        let sent = sent_by(line, lines[place.saturating_sub(1)]);
        let method = match line.split_once(" -X ") {
            Some((_, rest)) => rest.split(' ').next().unwrap(),
            None if sent.is_some() => "POST",
            None => "GET",
        };
        let path = path.split([' ', '"', '?']).next().unwrap();
        let path: Vec<_> = path.split('/').collect();
        let is_it = |request: &&Request| {
            let spec = request.spec();
            let wanted: Vec<_> = spec.path[1..].split('/').collect();
            let mut both = wanted.iter().zip(&path);
            spec.method.name() == method
                && wanted.len() == path.len()
                && both.all(|(wanted, it)| {
                    wanted == it || wanted.starts_with('{') && it.starts_with('$')
                })
        };
        let request = Request::ALL.iter().find(is_it);
        let request = request.unwrap_or_else(|| panic!("{at}: no request is {method} {path:?}"));
        let body = request.types().body;
        assert_eq!(
            sent.is_none(),
            body.is_nothing(),
            "{at}: the body of {request:?}"
        );
        if let Some(sent) = sent {
            let sent = serde_json::from_str(&sent).unwrap_or_else(|why| panic!("{at}: {why}"));
            if (body.read)(&sent).is_err() {
                // What people read doesn't say which field it is.
                let why = (body.round_trip)(&sent).err().unwrap_or_default();
                panic!("{at}: {request:?} doesn't take it: {why}");
            }
            with_body += 1;
        }
        tried += 1;
    }
    // If the guide writes them in another way, this has to follow it.
    assert!(tried >= 11 && with_body >= 6, "{tried} {with_body}");
}

/// Only `null` means empty. A field that someone forgot could be an amount.
#[test]
fn every_field_of_every_body_has_to_be_there() {
    let mut tried = 0;
    for (request, original) in bodies() {
        let mut all = vec![];
        places(&original, "", &mut all);
        for place in all {
            let Some(fields) = original.pointer(&place).unwrap().as_object() else {
                continue;
            };
            for name in fields.keys() {
                let mut changed = original.clone();
                let object = changed.pointer_mut(&place).unwrap();
                object.as_object_mut().unwrap().remove(name);
                let result = (request.types().body.read)(&changed);
                assert!(result.is_err(), "{request:?} doesn't miss {place}/{name}");
                tried += 1;
            }
        }
    }
    assert!(tried > 40);
}

/// And the ones that can be empty are the ones that say so.
#[test]
fn null_is_taken_where_a_draft_can_be_incomplete() {
    let mut body = example(Request::SaveDraft)["body"].clone();
    for name in [
        "product_id",
        "description",
        "quantity",
        "unit_price",
        "vat_percent",
    ] {
        body["lines"][0][name] = Value::Null;
    }
    assert!(read::<SaveDraft>(body.to_string().as_bytes()).is_ok());
    // The same in what was already received.
    let nothing = |names: &[&str]| -> Value {
        names
            .iter()
            .map(|name| (name.to_string(), Value::Null))
            .collect::<serde_json::Map<_, _>>()
            .into()
    };
    body["payments"] = json!([nothing(&["mechanism", "amount", "date"])]);
    body["withholdings"] = json!([nothing(&["kind", "description", "amount"])]);
    assert!(read::<SaveDraft>(body.to_string().as_bytes()).is_ok());
    for (list, wrong) in [
        (
            "payments",
            json!([{"mechanism": "XX", "amount": null, "date": null}]),
        ),
        (
            "payments",
            json!([{"mechanism": "NU", "amount": 10.5, "date": null}]),
        ),
        ("payments", json!([{"mechanism": "NU", "amount": null}])),
        (
            "withholdings",
            json!([{"kind": "IVA", "description": null, "amount": null}]),
        ),
        (
            "withholdings",
            json!([{"kind": null, "description": null, "amount": null, "document_id": null}]),
        ),
        ("payments", Value::Null),
    ] {
        let mut body = body.clone();
        body[list] = wrong;
        assert!(
            read::<SaveDraft>(body.to_string().as_bytes()).is_err(),
            "{}",
            body[list]
        );
    }
    body["lines"][0]["discount_percent"] = Value::Null;
    assert!(read::<SaveDraft>(body.to_string().as_bytes()).is_err());
}

#[test]
fn amounts_are_never_numbers_in_a_body() {
    let tried = try_every_body(
        |it| {
            let number = it.as_str().and_then(motor::parse_decimal);
            let number = number.and_then(|it| it.to_string().parse::<serde_json::Number>().ok());
            number.map(|number| *it = number.into()).is_some()
        },
        |place, problem| assert_eq!(problem.errors[0].pointer, place),
    );
    assert!(tried > 4);
}

/// The server refuses these with the line and the field of each one, together with everything else
/// that is wrong. Here it would only be the first, as if the page was out of date.
#[test]
fn the_values_are_for_the_server_to_check() {
    let mut body = example(Request::SaveDraft)["body"].clone();
    body["date"] = json!("1999-12-31");
    body["lines"][0]["quantity"] = json!("1,5");
    body["lines"][1]["unit_price"] = json!("0.12345678901234567890123456789012");
    let draft: SaveDraft = read(body.to_string().as_bytes()).unwrap();
    assert_eq!(serde_json::to_value(draft).unwrap(), body);
}

/// In the answers, a number with a fraction could only be an amount that someone forgot to write as
/// text.
#[test]
fn no_example_has_a_number_with_a_fraction() {
    for request in Request::ALL {
        let example = example(*request);
        let mut all = vec![];
        places(&example, "", &mut all);
        for place in all {
            let value = example.pointer(&place).unwrap();
            assert!(!value.is_f64(), "{request:?} {place}");
        }
    }
}

#[test]
fn a_mistake_in_a_line_says_where_it_is() {
    let mut body = example(Request::SaveDraft)["body"].clone();
    body["lines"][1]["quantity"] = json!(1.5);
    let problem = read::<SaveDraft>(body.to_string().as_bytes()).unwrap_err();
    let error = FieldProblem::in_line(2, "quantity", FieldCode::Invalid);
    assert_eq!(problem.errors, [error]);

    let place = |it: FieldProblem| (it.pointer, it.line, it.field);
    let code = FieldCode::Invalid;
    for (it, pointer, line, field) in [
        (
            FieldProblem::in_line(2, "quantity", code),
            "/lines/1/quantity",
            Some(2),
            Some("quantity"),
        ),
        (
            FieldProblem::in_line(1, "product.unit", code),
            "/lines/0/product/unit",
            Some(1),
            Some("product.unit"),
        ),
        (
            FieldProblem::in_line(2, "", code),
            "/lines/1",
            Some(2),
            None,
        ),
        (
            FieldProblem::in_field("date", code),
            "/date",
            None,
            Some("date"),
        ),
        (
            FieldProblem::in_field("customer.city", code),
            "/customer/city",
            None,
            Some("customer.city"),
        ),
        (
            FieldProblem::in_item("payments", 2, "amount", code),
            "/payments/1/amount",
            Some(2),
            Some("payments.amount"),
        ),
        (
            FieldProblem::in_item("withholdings", 1, "", code),
            "/withholdings/0",
            Some(1),
            Some("withholdings"),
        ),
        (
            FieldProblem::in_field("lines", code),
            "/lines",
            None,
            Some("lines"),
        ),
        (FieldProblem::in_field("", code), "", None, None),
        (
            FieldProblem::in_correction("correction.lines", 2, "change.less.by", code),
            "/correction/lines/1/change/less/by",
            Some(2),
            Some("change.less.by"),
        ),
        (
            FieldProblem::in_correction("correction.vat.lines", 1, "", code),
            "/correction/vat/lines/0",
            Some(1),
            None,
        ),
    ] {
        assert_eq!(place(it), (pointer.into(), line, field.map(String::from)));
    }
}

#[test]
fn the_text_says_what_the_value_is() {
    for code in FieldCode::ALL {
        let has_place = code.detail(Some("\u{1}")).contains('\u{1}');
        assert_eq!(has_place, code.needs_value(), "{code:?}");
    }
    let problem = FieldProblem::in_field("password", FieldCode::TooShort).with_value("15");
    assert_eq!(problem.detail, "Tem de ter pelo menos 15 caracteres.");
    assert_eq!(problem.value.as_deref(), Some("15"));
    let problem =
        FieldProblem::in_field("date", FieldCode::DateBeforeLast).with_value("2027-01-15");
    assert!(problem.detail.contains("2027-01-15"));
}

/// Whoever wrote the right rate, and left the kind of VAT as it was, isn't told to change the rate.
#[test]
fn an_odd_vat_rate_says_what_may_be_wrong() {
    for (value, ends) in [
        ("INT", "Nesta região, a taxa que escreveu é a intermédia."),
        ("RED", "Nesta região, a taxa que escreveu é a reduzida."),
        ("NOR", "Nesta região, a taxa que escreveu é a normal."),
        (
            "PT",
            "Com este tipo de IVA, a taxa que escreveu é a do continente.",
        ),
        (
            "PT-AC, PT-MA",
            "Com este tipo de IVA, a taxa que escreveu é a dos Açores ou a da Madeira.",
        ),
        (
            "PT-AC INT",
            "A taxa que escreveu é a intermédia dos Açores.",
        ),
        (
            "PT-AC RED, PT-MA RED",
            "A taxa que escreveu é a reduzida dos Açores ou a reduzida da Madeira.",
        ),
        (
            "12.5",
            "Nesta região e com este tipo de IVA, conhecemos 12,5%. Se recebeu antes da fatura, conta a taxa do dia em que recebeu.",
        ),
    ] {
        let detail = FieldCode::UnusualVatRate.detail(Some(value));
        let asks = "Confirme a região, o tipo de IVA e a taxa desta linha. ";
        assert_eq!(detail, format!("{asks}{ends}"));
    }
}

/// A warning to confirm is also in the other list, with its place.
#[test]
fn a_warning_has_the_same_name_in_both_lists() {
    for (warning, code) in [
        (Warning::FutureDate, FieldCode::FutureDate),
        (Warning::ClockBehind, FieldCode::ClockBehind),
        (Warning::UnusualVatRate, FieldCode::UnusualVatRate),
        (Warning::RepeatedReceipt, FieldCode::RepeatedReceipt),
        (Warning::LargeSaleInCash, FieldCode::LargeSaleInCash),
        (Warning::SaleStands, FieldCode::SaleStands),
        (Warning::CentsDiffer, FieldCode::CentsDiffer),
    ] {
        assert_eq!(json!(warning), json!(code));
    }
}

#[test]
fn whoever_has_to_change_the_password_does_nothing_else() {
    let works = [
        Request::GetSession,
        Request::ChangePassword,
        Request::SignOut,
    ];
    for request in Request::ALL {
        let errors = request.spec().errors;
        let needs_session = errors.contains(&Code::SignedOut) && !works.contains(request);
        // Someone who comes back to a company, with the password from before.
        let expected = needs_session || *request == Request::RedeemCode;
        assert_eq!(
            errors.contains(&Code::MustChangePassword),
            expected,
            "{request:?}"
        );
    }
}

/// Printing also writes, but someone who only reads can ask for the PDF. Not everybody can read the people of the
/// company, or what an invoice that they can't write would have.
#[test]
fn whoever_only_reads_changes_nothing() {
    for request in Request::ALL {
        let spec = request.spec();
        let changes = spec.effect != Effect::Reads && spec.answer != "PrintedDocument";
        let is_not_for_all = matches!(
            request,
            Request::ListPeople | Request::ProposeLine | Request::ProposeLines
        );
        // About how someone signs in, which each person does for themselves.
        let is_about_oneself = [
            Request::SignIn,
            Request::SignOut,
            Request::RedeemCode,
            Request::ChangePassword,
        ]
        .contains(request);
        let expected =
            (changes || is_not_for_all) && spec.path.contains("{company}") && !is_about_oneself;
        assert_eq!(
            spec.errors.contains(&Code::NotAllowed),
            expected,
            "{request:?}"
        );
    }
}

/// A secret that isn't whole is refused before it's sent, so the screen has to expect that.
#[test]
fn a_request_with_a_secret_can_refuse_its_fields() {
    let with_secrets = |it: &&Request| !it.types().body.secrets.is_empty();
    let all: Vec<_> = Request::ALL.iter().filter(with_secrets).collect();
    assert_eq!(all.len(), 5);
    for request in all {
        assert!(
            request.spec().errors.contains(&Code::InvalidFields),
            "{request:?}"
        );
    }
    assert_eq!(
        Request::RedeemCode.types().body.secrets,
        ["code", "password"]
    );
}

/// Whoever changes the password already signed in, so only the current password can be wrong.
#[test]
fn a_wrong_password_never_blames_the_name() {
    let errors = Request::ChangePassword.spec().errors;
    assert!(!errors.contains(&Code::WrongCredentials));
    for code in errors.iter().filter(|it| it.status() == 403) {
        assert!(!code.detail().contains("nome"), "{code:?}");
    }
}

/// The screen offers the last invoice of a customer again. A note isn't one, and an invoice that was
/// credited shouldn't be offered.
#[test]
fn a_list_of_documents_says_what_was_corrected() {
    let answer = &example(Request::ListDocuments)["answer"];
    let items = answer["items"].as_array().unwrap();
    let (notes, invoices): (Vec<_>, Vec<_>) = items.iter().partition(|it| it["kind"] == "NC");
    assert!(
        notes
            .iter()
            .all(|it| it["corrects"]["document_number"].is_string())
    );
    assert!(invoices.iter().all(|it| it["corrects"].is_null()));
    assert!(invoices.iter().any(|it| it["is_credited"] == true));
    assert!(invoices.iter().any(|it| it["is_credited"] == false));
}

/// Only a new signature can be tried again. Without the key of a document that already exists, nothing
/// changes by asking twice.
#[test]
fn only_issuing_waits_for_a_signature() {
    for request in Request::ALL {
        for code in [
            Code::SigningUnavailable,
            Code::KeyReused,
            Code::KeyNotProved,
        ] {
            let signs = request.spec().errors.contains(&code);
            let issuing = [
                Request::IssueDraft,
                Request::IssueReceipt,
                Request::IssueReplacement,
            ];
            assert_eq!(signs, issuing.contains(request), "{request:?}");
        }
    }
}

#[test]
fn an_answer_has_to_be_in_the_table() {
    let request = Request::DeleteDraft;
    assert!(request.is_answer(204, &Value::Null));
    assert!(!request.is_answer(200, &Value::Null));
    assert!(request.is_answer(412, &problem(Code::ChangedMeanwhile)));
    // One of every request.
    assert!(request.is_answer(500, &problem(Code::InternalError)));
    // Another status, a code that this request can't have, and something that isn't a problem.
    assert!(!request.is_answer(409, &problem(Code::ChangedMeanwhile)));
    assert!(!request.is_answer(410, &problem(Code::DraftDeleted)));
    assert!(!request.is_answer(500, &json!({ "message": "error" })));

    let mut more = problem(Code::ChangedMeanwhile);
    more["constraint"] = json!("drafts_pkey");
    assert!(!request.is_answer(412, &more));

    let mut without_value = problem(Code::InvalidDraft);
    assert!(Request::IssueDraft.is_answer(422, &without_value));
    without_value["errors"][0]["value"] = Value::Null;
    assert!(!Request::IssueDraft.is_answer(422, &without_value));

    // The characters that a locked record has wrong. The text doesn't say them, and there may be none.
    for (code, value, is_right) in [
        (FieldCode::LockedNif, Some("–"), true),
        (FieldCode::LockedNif, None, true),
        (FieldCode::Required, Some("–"), false),
    ] {
        let mut error = FieldProblem::in_field("customer.nif", code);
        error.value = value.map(String::from);
        let mut locked = problem(Code::InvalidDraft);
        locked["errors"] = json!([error]);
        assert_eq!(
            Request::IssueDraft.is_answer(422, &locked),
            is_right,
            "{code:?}"
        );
    }

    // Each warning to confirm comes with its text, and nothing else does.
    let issue = Request::IssueReceipt;
    let confirm = problem(Code::NeedsConfirmation);
    assert!(issue.is_answer(409, &confirm));
    let first = confirm["errors"][0].clone();
    for (name, value) in [
        ("errors", json!([])),
        ("errors", json!([first])),
        ("to_confirm", json!([])),
        ("to_confirm", json!([first["code"]])),
    ] {
        let mut changed = confirm.clone();
        changed[name] = value;
        assert!(!issue.is_answer(409, &changed), "{changed}");
    }
    // The same warning in two lines is confirmed once.
    let mut twice = confirm.clone();
    let repeated = twice["errors"][1].clone();
    twice["errors"].as_array_mut().unwrap().push(repeated);
    assert!(issue.is_answer(409, &twice));

    let mut draft = example(Request::GetDraft)["answer"].clone();
    assert!(Request::GetDraft.is_answer(200, &draft));
    draft.as_object_mut().unwrap().remove("corrects");
    assert!(!Request::GetDraft.is_answer(200, &draft));
}

#[test]
fn what_is_not_one_json_value_is_refused() {
    for body in ["", "{", "[]", "null", "\u{feff}{}"] {
        let problem = read::<SignIn>(body.as_bytes()).unwrap_err();
        assert_eq!(problem.code, Code::InvalidRequest, "{body:?}");
    }
    let once = r#"{"login": "ana", "password": "x"}"#;
    assert!(read::<SignIn>(once.as_bytes()).is_ok());
    assert!(read::<SignIn>(format!("{once} {once}").as_bytes()).is_err());
    // The second one would win, and whoever checked the first would never know.
    let twice = r#"{"login": "ana", "login": "rui", "password": "x"}"#;
    assert!(read::<SignIn>(twice.as_bytes()).is_err());
}

#[test]
fn passwords_and_codes_never_show() {
    let secret = "correct horse battery";
    let body = json!({ "login": "ana", "password": secret });
    let it: SignIn = read(body.to_string().as_bytes()).unwrap();
    assert_eq!(it.password.expose(), secret);
    assert!(!format!("{it:?}").contains(secret));

    // Serde repeats what it got in some of its messages.
    for body in [
        json!({ "login": "ana", "password": [secret] }),
        json!({ "login": "ana", "password": "x", secret: "x" }),
        json!({ "login": "ana", "password": "x", "a": { secret: "x" } }),
    ] {
        let problem = read::<SignIn>(body.to_string().as_bytes()).unwrap_err();
        assert!(!json!(problem).to_string().contains(secret));
    }
    // Cut in the middle, or with something wrong after a name that nobody knows.
    for body in [
        format!(r#"{{"action": "join", "{secret}": "#),
        format!(r#"{{"action": "join", "{secret}": 1 2"#),
        format!(r#"{{"{secret}": "\ud83d"}}"#),
    ] {
        let problem = read::<RedeemCode>(body.as_bytes()).unwrap_err();
        assert!(!json!(problem).to_string().contains(secret));
        assert_eq!(problem.errors[0].pointer, "");
    }
    let body = json!({ "action": secret, "code": "x" });
    let problem = read::<RedeemCode>(body.to_string().as_bytes()).unwrap_err();
    assert!(!json!(problem).to_string().contains(secret));
}

/// Nothing else can give a code, and the list of the invitations doesn't have it.
#[test]
fn a_new_code_is_only_in_the_answer_to_whoever_asked_for_it() {
    let code = json!("0123-4567-89ab-cdef-0123-4567-89ab-cdef");
    for request in Request::ALL {
        let is_new = [Request::InvitePerson, Request::OfferRecovery].contains(request);
        let answer = example(*request)["answer"].clone();
        assert_eq!(
            answer.to_string().contains(&code.to_string()),
            is_new,
            "{request:?}"
        );
        assert_eq!(
            request.types().answer.name == "NewCode",
            is_new,
            "{request:?}"
        );
        // Not in the address either, which stays in logs.
        assert!(!request.spec().path.contains("{code}"), "{request:?}");
    }
    let new = json!({ "code": code, "ends_at": 0 });
    let new: NewCode = serde_json::from_value(new).unwrap();
    assert!(!format!("{new:?}").contains("0123"));
}

/// It's half of what someone needs to come in. Only a code to recover the access says it.
#[test]
fn the_list_of_people_does_not_say_how_they_sign_in() {
    let people = &example(Request::ListPeople)["answer"];
    let mut names = vec![];
    places(people, "", &mut names);
    assert!(!names.is_empty());
    assert!(!names.iter().any(|it| it.contains("login")), "{names:?}");
}

/// Whoever is refused needs to know who can do it, because asking again changes nothing.
#[test]
fn what_nobody_in_the_company_can_do_says_who_can() {
    let text = Code::CodeForOneself.detail();
    assert!(text.contains("quem gere esta instalação"), "{text}");
}

/// The company still has to invoice while it's stopped (Decreto-Lei n.º 28/2019, articles 4-A(1) and 4(4)).
#[test]
fn a_stopped_company_knows_who_to_call_and_how_to_invoice() {
    for text in [
        Code::CompanyStopped.detail(),
        &FieldCode::CompanyStopped.detail(None),
    ] {
        for part in [
            "quem gere o programa",
            "Portal das Finanças",
            "impressos de uma tipografia autorizada",
        ] {
            assert!(text.contains(part), "{text}");
        }
    }
}

/// The amounts of a list, added up. The examples are what whoever makes the screens looks at.
fn sum(list: &Value) -> motor::Decimal {
    let amounts = list.as_array().unwrap().iter();
    amounts.map(|it| decimal(&it["amount"])).sum()
}

fn decimal(value: &Value) -> motor::Decimal {
    motor::parse_decimal(value.as_str().unwrap()).unwrap()
}

/// What each line of a request settles: what was received, and what was withheld of the same document.
fn with_settled(content: &Value) -> Vec<motor::Decimal> {
    let line = |line: &Value| {
        let of_line = |it: &&Value| it["document_id"] == line["document_id"];
        let withheld = content["withholdings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(of_line);
        let withheld: motor::Decimal = withheld.map(|it| decimal(&it["amount"])).sum();
        decimal(&line["received"]) + withheld
    };
    content["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(line)
        .collect()
}

#[test]
fn what_was_received_and_withheld_is_what_was_settled() {
    let [checked, issued] = [Request::CheckReceipt, Request::IssueReceipt].map(example);
    // What was checked is what is issued, with the day that checking showed and what was confirmed.
    assert_eq!(checked["body"]["date"], Value::Null);
    assert_eq!(issued["body"]["date"], checked["answer"]["date"]);
    let mut content = issued["body"].clone();
    content["date"] = Value::Null;
    content["confirmed"] = json!([]);
    // And what was outstanding is still what the person saw.
    assert_eq!(content["seen"], checked["answer"]["fingerprint"]);
    content["seen"] = Value::Null;
    assert_eq!(checked["body"], content);
    let settled = with_settled(&content);
    for (line, settled) in checked["answer"]["lines"]
        .as_array()
        .unwrap()
        .iter()
        .zip(settled)
    {
        assert_eq!(decimal(&line["settled"]), settled);
    }

    let receipts = [
        issued["answer"].clone(),
        example(Request::GetReceipt)["answer"].clone(),
    ];
    let shown = |it: &Value| decimal(&it["amount"]);
    let shown: Vec<_> = receipts[0]["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(shown)
        .collect();
    assert_eq!(shown, with_settled(&content));
    for receipt in receipts {
        let settled = sum(&receipt["payments"]) + sum(&receipt["withholdings"]);
        assert_eq!(settled, sum(&receipt["lines"]));
        let totals = &receipt["totals"];
        assert_eq!(decimal(&totals["total"]), sum(&receipt["lines"]));
        assert_eq!(decimal(&totals["received"]), sum(&receipt["payments"]));
        assert_eq!(decimal(&totals["withheld"]), sum(&receipt["withholdings"]));
    }
    assert_eq!(checked["answer"]["totals"], issued["answer"]["totals"]);
}

/// The new invoice has what the note took and when it was delivered, and says which one it replaces (Ofício-Circulado
/// n.º 25131/2026, points 65 and 66). Only the customer is another one.
#[test]
fn an_invoice_in_the_place_of_another_only_changes_the_customer() {
    let [checked, issued] = [Request::CheckReplacement, Request::IssueReplacement].map(example);
    assert_eq!(issued["body"]["content"], checked["body"]);
    let fingerprint = &checked["answer"]["fingerprint"];
    assert_eq!(&issued["body"]["fingerprint"], fingerprint);
    let [note, invoice] = ["note", "invoice"].map(|it| &issued["answer"][it]);
    assert_eq!(issued["answer"]["id"], invoice["id"]);
    assert_eq!([&note["kind"], &invoice["kind"]], ["NC", "FT"]);
    assert_eq!(note["corrects"]["id"], checked["body"]["invoice_id"]);
    assert_eq!(invoice["replaces"]["id"], checked["body"]["invoice_id"]);
    assert_eq!(note["totals"], invoice["totals"]);
    assert_eq!(checked["answer"]["invoice"], invoice["totals"]);
    assert_eq!(checked["answer"]["note"], note["totals"]);
    assert_ne!(note["customer"], invoice["customer"]);
    assert_eq!(checked["answer"]["customer"], invoice["customer"]);
    assert_eq!(checked["answer"]["wrong_customer"], note["customer"]);
    let lines = ["note", "invoice"].map(|it| {
        let mut lines = issued["answer"][it]["lines"].clone();
        for line in lines.as_array_mut().unwrap() {
            line["corrects_line"] = Value::Null;
            line["units_returned"] = Value::Null;
        }
        lines
    });
    assert_eq!(lines[0], lines[1]);
    // Before today, which is the date of the two documents.
    let delivered = invoice["lines"][0]["tax_point_date"].as_str().unwrap();
    assert!(delivered < invoice["date"].as_str().unwrap());
}

/// The receipt is true, so nobody is told to cancel it, nor to leave the sale without an invoice.
#[test]
fn whoever_was_paid_is_not_told_to_cancel_the_receipt() {
    let detail = FieldCode::ReceiptsStay.detail(None);
    assert!(detail.contains("Não anule um recibo"));
    assert!(detail.contains("nem credite a fatura sem passar a nova"));
    assert!(detail.ends_with("Fale com o contabilista."));
    // Nor to do by hand what has to say which invoice it corrects.
    let detail = FieldCode::InvoiceReceiptStays.detail(None);
    assert!(!detail.contains("nota de crédito"));
    // Or the payment of the new one would have the day on which it's written.
    assert!(detail.contains("emita outra, com o dia em que recebeu."));
    assert!(detail.ends_with("Se o original não voltou, fale com o contabilista."));
}

/// Every object in the examples that has this field, wherever it is.
fn with_field(name: &str) -> Vec<Value> {
    let mut found = vec![];
    for request in Request::ALL {
        let example = example(*request);
        let mut all = vec![];
        places(&example, "", &mut all);
        let objects = all.iter().map(|place| example.pointer(place).unwrap());
        found.extend(objects.filter(|it| it.get(name).is_some()).cloned());
    }
    found
}

/// Whoever makes the screens copies the examples, so they follow our own rules too.
#[test]
fn the_examples_of_receipts_follow_the_rules() {
    let day = |value: &Value| value.as_str().unwrap().to_string();
    // Of each document, in every example that has it.
    let mut documents: BTreeMap<String, String> = BTreeMap::new();
    for document in with_field("kind") {
        if let (Some(id), Some(date)) = (document.get("id"), document.get("date")) {
            let before = documents.insert(day(id), day(date));
            assert!(before.is_none_or(|it| it == day(date)), "{id}");
        }
    }
    let mut receipts = with_field("waives_withholding");
    // The draft of a sale has it too, and its lines are something else.
    receipts.retain(|it| it.pointer("/lines/0/document_id").is_some());
    assert_eq!(receipts.len(), 4);
    for receipt in receipts {
        let date = receipt["date"].as_str().unwrap_or("2026-12-28");
        for line in receipt["lines"].as_array().unwrap() {
            let of_document = &documents[line["document_id"].as_str().unwrap()];
            assert!(of_document.as_str() <= date);
            let copied = line.get("document_date");
            assert!(copied.is_none_or(|it| day(it) == *of_document));
        }
        for payment in receipt["payments"].as_array().unwrap() {
            assert!(day(&payment["date"]).as_str() <= date);
        }
    }
    // The ones in the list are of the document that was looked for.
    let list = example(Request::ListReceipts);
    let document = &documents[list["query"]["document_id"].as_str().unwrap()];
    for receipt in list["answer"]["items"].as_array().unwrap() {
        assert!(day(&receipt["date"]) >= *document);
    }
    // A document also has it, only to say how much of what settled it never came in.
    let mut totals = with_field("withheld");
    totals.retain(|it| it.get("received").is_some());
    assert!(totals.len() > 3);
    for it in totals {
        let settled = decimal(&it["received"]) + decimal(&it["withheld"]);
        assert_eq!(settled, decimal(&it["total"]));
    }
}

/// The same document has the same data in every example. What changes with time doesn't count, such as
/// what is outstanding.
#[test]
fn a_document_is_the_same_in_every_example() {
    // Another place for the same thing.
    let places = [
        ("/id", "id"),
        ("/document_id", "id"),
        ("/series_id", "series"),
        ("/kind", "kind"),
        ("/document_number", "number"),
        ("/atcud", "atcud"),
        ("/date", "date"),
        ("/document_date", "date"),
        ("/saved_at", "saved_at"),
        ("/cash_vat", "cash_vat"),
        ("/customer_id", "customer"),
        ("/customer/id", "customer"),
        ("/customer_name", "customer_name"),
        ("/customer/name", "customer_name"),
        ("/customer_nif", "customer_nif"),
        ("/customer/nif", "customer_nif"),
        ("/total", "total"),
        ("/gross", "total"),
        ("/totals/gross", "total"),
        ("/totals/total", "total"),
        ("/totals/received", "received"),
        ("/totals/withheld", "withheld"),
        ("/corrects/id", "corrects"),
        ("/system_entry_date", "system_entry_date"),
        ("/user_code", "user_code"),
        ("/lines", "lines"),
        ("/payments", "payments"),
        ("/withholdings", "withholdings"),
        ("/waives_withholding", "waives_withholding"),
    ];
    let mut documents: BTreeMap<String, BTreeMap<&str, Value>> = BTreeMap::new();
    let mut numbers = BTreeMap::new();
    let mut compared = 0;
    for mut document in with_field("document_number") {
        // These lines say what is left of the ones in the invoice.
        if document.get("credited").is_some() {
            document.as_object_mut().unwrap().remove("lines");
        }
        let id = document.get("id").or(document.get("document_id"));
        let Some(id) = id.and_then(Value::as_str) else {
            continue;
        };
        let number = document["document_number"].to_string();
        let same = numbers.entry(number).or_insert_with(|| id.to_string());
        assert_eq!(same, id, "{}", document["document_number"]);
        let known = documents.entry(id.into()).or_default();
        let in_full = document.get("cancellation").map(|it| !it.is_null());
        let in_list = document.get("is_cancelled").and_then(Value::as_bool);
        if let Some(is_cancelled) = in_full.or(in_list) {
            let is_cancelled = json!(is_cancelled);
            let before = known.entry("is_cancelled").or_insert(is_cancelled.clone());
            assert_eq!(*before, is_cancelled, "{id}");
        }
        for (place, name) in places {
            if let Some(value) = document.pointer(place) {
                let before = known.entry(name).or_insert_with(|| value.clone());
                assert_eq!(before, value, "{place} of {id}");
                compared += 1;
            }
        }
    }
    assert!(documents.len() > 4 && compared > 60, "{compared}");
}

/// Without a valid date, the check has none to show, and says what is wrong with it.
#[test]
fn a_check_can_have_no_date() {
    let mut check = example(Request::CheckReceipt)["answer"].clone();
    check["date"] = Value::Null;
    assert!(Request::CheckReceipt.is_answer(200, &check));
}

/// An invoice that was paid can have a credit note afterwards. Then nothing is outstanding, and there is
/// something to give back.
#[test]
fn what_is_outstanding_is_never_below_zero() {
    let zero = motor::Decimal::ZERO;
    let list = example(Request::ListOutstanding);
    // Without saying which ones, it's what is still to be received.
    assert_eq!(list["query"]["filter"], Value::Null);
    let items = list["answer"]["items"].as_array().unwrap();
    for item in items {
        let [total, credited, settled, outstanding, to_return] =
            ["total", "credited", "settled", "outstanding", "to_return"]
                .map(|name| decimal(&item[name]));
        assert_eq!(outstanding - to_return, total - credited - settled);
        assert!(outstanding > zero && to_return == zero);
    }
    let dates: Vec<_> = items.iter().map(|it| it["date"].as_str()).collect();
    assert!(dates.is_sorted(), "the oldest comes first");
    for (filter, is_right) in [("outstanding", true), ("to_return", true), ("all", false)] {
        let query = serde_json::from_value::<ListOutstanding>(json!({ "filter": filter }));
        assert_eq!(query.is_ok(), is_right, "{filter}");
    }
}

/// Whoever opens an invoice sees if it's paid. What isn't received by itself doesn't say anything.
#[test]
fn a_document_says_what_is_outstanding() {
    let zero = motor::Decimal::ZERO;
    let mut documents = vec![];
    for document in with_field("customer_id")
        .into_iter()
        .chain(with_field("atcud"))
    {
        // Receipts and drafts have no kind.
        if document.get("kind").is_some() {
            documents.push(document);
        }
    }
    let is_receivable = |it: &&Value| ["FT", "ND"].contains(&it["kind"].as_str().unwrap());
    let (receivable, others): (Vec<_>, Vec<_>) = documents.iter().partition(is_receivable);
    for document in &receivable {
        let [outstanding, to_return] =
            ["outstanding", "to_return"].map(|it| decimal(&document[it]));
        assert!(outstanding >= zero && to_return >= zero);
        assert!(outstanding == zero || to_return == zero);
    }
    assert!(receivable.iter().any(|it| decimal(&it["to_return"]) > zero));
    assert!(!others.is_empty());
    for document in others {
        assert_eq!(
            (&document["outstanding"], &document["to_return"]),
            (&Value::Null, &Value::Null)
        );
    }
}

/// Someone who forgot what was withheld in the last receipt makes another with only that.
#[test]
fn a_receipt_can_have_only_what_was_withheld() {
    let mut body = example(Request::IssueReceipt)["body"].clone();
    body["payments"] = json!([]);
    assert!(read::<ReceiptContent>(body.to_string().as_bytes()).is_ok());
}

/// `has_receipts` says to cancel the receipts of a document, so the screen has to be able to find them.
#[test]
fn the_receipts_of_a_document_can_be_found() {
    let example = example(Request::ListReceipts);
    let document = &example["query"]["document_id"];
    assert!(document.is_string());
    let query: ListReceipts = serde_json::from_value(json!({ "document_id": document })).unwrap();
    assert_eq!(json!(query)["document_id"], *document);
}

/// Código do IRS, article 101-B(2): whoever asks for it has to say so in the receipt. It isn't a tax that
/// was withheld, so it has its own place.
#[test]
fn a_receipt_says_if_the_withholding_was_waived() {
    let issue = Request::IssueReceipt;
    let mut body = example(issue)["body"].clone();
    for (waives, is_right) in [
        (json!(true), true),
        (json!(false), true),
        // Nobody guesses.
        (Value::Null, false),
        (json!("Sem retenção"), false),
    ] {
        body["waives_withholding"] = waives;
        let result = (issue.types().body.read)(&body);
        assert_eq!(result.is_ok(), is_right, "{}", body["waives_withholding"]);
    }
    let receipt = &example(Request::GetReceipt)["answer"];
    assert_eq!(receipt["waives_withholding"], true);
    assert_eq!(receipt["withholdings"], json!([]));
}

/// The date of a receipt isn't before any of the others: the ones of the documents and the ones of the
/// payments.
#[test]
fn a_date_out_of_order_says_which_one() {
    let line = FieldProblem::in_line(2, "document_id", FieldCode::BeforeDocument);
    let line = line.with_value("2026-12-28");
    assert_eq!(line.pointer, "/lines/1/document_id");
    assert!(line.detail.contains("2026-12-28"));
    let payment = FieldProblem::in_item("payments", 1, "date", FieldCode::PaymentAfterReceipt);
    assert_eq!(payment.pointer, "/payments/0/date");
    assert_eq!(payment.field.as_deref(), Some("payments.date"));
}

/// People write amounts with a comma. Programs don't.
#[test]
fn an_amount_in_a_text_has_a_comma() {
    let problem = FieldProblem::in_line(1, "received", FieldCode::MoreThanOutstanding);
    let problem = problem.with_value("1230.50");
    assert!(
        problem.detail.contains("1230,50\u{a0}euros"),
        "{}",
        problem.detail
    );
    assert_eq!(problem.value.as_deref(), Some("1230.50"));
    let day = FieldProblem::in_field("date", FieldCode::DateBeforeLast).with_value("2027.01");
    assert!(day.detail.contains("2027.01"));
}

/// At the end of a line, `10 000` and `€` would be read apart.
#[test]
fn an_amount_in_a_text_is_never_divided() {
    let fields = FieldCode::ALL.iter().map(|it| it.detail(Some("10.00")));
    for text in fields.chain(Code::ALL.iter().map(|it| it.detail().to_string())) {
        let words: Vec<_> = text.split(' ').collect();
        for pair in words.windows(2) {
            let is_amount =
                |it: &str| it.ends_with(|last: char| last.is_ascii_digit() || last == '}');
            let goes_on = pair[1].starts_with('€')
                || pair[1].starts_with("euros")
                || pair[1].starts_with("000");
            assert!(!(is_amount(pair[0]) && goes_on), "{} {}", pair[0], pair[1]);
        }
    }
}

/// Portaria n.º 302/2016, annex I, 4.4.4.10.1 and 4.4.4.16.1. The engine has the same lists, and
/// checks them against the official schema.
#[test]
fn saft_takes_every_payment_and_withholding() {
    use PaymentMechanism::*;
    let line = motor::saft::ReceiptLine {
        document: "FT A/1",
        document_kind: Some(motor::saft::InvoiceType::Invoice),
        document_date: "2026-12-28",
        amount: motor::Decimal::ONE,
    };
    let takes = |mechanism: &str, kind: &str, description: &str| {
        let receipt = motor::saft::Receipt {
            number: "RG A/1",
            atcud: "ABCD1234-1",
            status: motor::saft::StatusChange {
                status: motor::saft::InvoiceStatus::Normal,
                date: "2026-12-28T10:00:00",
                reason: None,
                user: "ana",
            },
            date: "2026-12-28",
            user: "ana",
            system_entry_date: "2026-12-28T10:00:00",
            customer_id: "C1",
            separate_vat: false,
            lines: &[line],
            payments: &[motor::saft::Payment {
                mechanism,
                amount: motor::Decimal::ONE,
                date: "2026-12-28",
            }],
            withholdings: &[motor::saft::Withholding {
                kind,
                description,
                amount: motor::Decimal::ONE,
            }],
        };
        receipt.check().is_ok()
    };
    let name = |it: Value| it.as_str().unwrap().to_string();
    let mechanisms = [
        CreditCard,
        DebitCard,
        Cheque,
        DocumentaryCredit,
        Gift,
        Offset,
        ElectronicMoney,
        BillOfExchange,
        Multibanco,
        Cash,
        Other,
        Exchange,
        Transfer,
        ExtraSalary,
    ];
    for mechanism in mechanisms {
        assert!(takes(&name(json!(mechanism)), "IRS", "x"), "{mechanism:?}");
    }
    use WithholdingKind::*;
    for kind in [Personal, Corporate, StampDuty] {
        assert!(takes("TB", &name(json!(kind)), "x"), "{kind:?}");
    }
    assert!(!takes("XX", "IRS", "x") && !takes("TB", "IVA", "x"));
    // Up to 60 characters (4.4.4.16.2).
    assert!(!takes("TB", "IRS", &"é".repeat(61)));
    for law in WITHHOLDING_LAWS {
        assert!(
            takes("TB", &name(json!(law.kind)), law.description),
            "{law:?}"
        );
    }
}

/// The names are what the screens have a text for, and the law has to be the one of the tax.
#[test]
fn each_law_is_of_its_tax() {
    let names: BTreeSet<_> = WITHHOLDING_LAWS.iter().map(|it| it.name).collect();
    let descriptions: BTreeSet<_> = WITHHOLDING_LAWS.iter().map(|it| it.description).collect();
    assert_eq!(
        [names.len(), descriptions.len()],
        [WITHHOLDING_LAWS.len(); 2]
    );
    for law in WITHHOLDING_LAWS {
        let code = match law.kind {
            WithholdingKind::Personal => "Artigo 101.º, n.º 1, alínea ",
            WithholdingKind::Corporate => "Artigo 94.º, n.º 1, alínea ",
            WithholdingKind::StampDuty => panic!("{law:?}"),
        };
        assert!(law.description.starts_with(code), "{law:?}");
        let tax = json!(law.kind);
        let tax = format!("do Código do {}", tax.as_str().unwrap());
        assert!(law.description.ends_with(&tax), "{law:?}");
        let percent = law.percent.map(|it| motor::parse_decimal(it).unwrap());
        assert!(percent.is_none_or(|it| it > motor::Decimal::TEN));
    }
    // It may depend on the income from 2027 on, so nobody shows one.
    let of_professions = WITHHOLDING_LAWS.iter().find(|it| it.name == "profession");
    assert_eq!(of_professions.unwrap().percent, None);
}

/// The names here have to be the ones that the engine, SAF-T and the database use.
#[test]
fn the_names_are_the_ones_of_the_engine() {
    use VatCategory::*;
    for it in [Exempt, Reduced, Intermediate, Normal, NotSubject] {
        let name = json!(it);
        let known = motor::VatCategory::from_code(name.as_str().unwrap()).unwrap();
        assert_eq!(format!("{known:?}"), format!("{it:?}"));
    }
    use motor::saft::{InvoiceType, ProductType};
    for (it, known) in [
        (DocumentKind::Invoice, InvoiceType::Invoice),
        (
            DocumentKind::SimplifiedInvoice,
            InvoiceType::SimplifiedInvoice,
        ),
        (DocumentKind::InvoiceReceipt, InvoiceType::InvoiceReceipt),
        (DocumentKind::DebitNote, InvoiceType::DebitNote),
        (DocumentKind::CreditNote, InvoiceType::CreditNote),
    ] {
        assert_eq!(json!(it), known.code());
    }
    for (it, known) in [
        (SeriesKind::Invoice, DocumentKind::Invoice),
        (
            SeriesKind::SimplifiedInvoice,
            DocumentKind::SimplifiedInvoice,
        ),
        (SeriesKind::InvoiceReceipt, DocumentKind::InvoiceReceipt),
        (SeriesKind::DebitNote, DocumentKind::DebitNote),
        (SeriesKind::CreditNote, DocumentKind::CreditNote),
    ] {
        assert_eq!(json!(it), json!(known));
    }
    for (it, known) in [
        (ProductKind::Product, ProductType::Product),
        (ProductKind::Service, ProductType::Service),
        (ProductKind::Other, ProductType::Other),
        (ProductKind::ExciseDuty, ProductType::ExciseDuty),
        (ProductKind::TaxOrCharge, ProductType::TaxOrCharge),
    ] {
        assert_eq!(json!(it), known.code());
    }
}

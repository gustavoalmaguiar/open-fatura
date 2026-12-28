// SPDX-License-Identifier: AGPL-3.0-or-later
//! The SAF-T file, from the request until the last byte leaves. It has everything about the customers of a
//! company, so nobody else can read it, and it never stays behind:
//!
//! - While it's being made, it's in a folder that only this account can open. The folder goes away however that
//!   ends, also if whoever asked is gone.
//! - After that, it has no name. The system takes it away when the answer ends, or when the program does.
//! - If the program dies while making one, the next start deletes it ([`delete_left_over`]).

use crate::answer::{Answer, Failure};
use crate::asked::Asked;
use crate::log;
use crate::people;
use crate::refusals::{no_file, refused};
use open_fatura_servidor::{Access, ExportRequest, Issuer, Period};
use open_fatura_servidor_contract as contract;
use std::fs::{self, DirBuilder, File};
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// How the folders are called, in the one for temporary files. After it comes an identifier.
const FOLDER: &str = "open-fatura-saft-";

/// A folder for one file. While it's locked, some program is using it.
struct Folder {
    path: PathBuf,
    _lock: File,
}

impl Folder {
    fn new(parent: &Path) -> io::Result<Self> {
        let path = parent.join(format!("{FOLDER}{}", Uuid::new_v4()));
        // It fails if there is something here already, whoever made it.
        DirBuilder::new().mode(0o700).create(&path)?;
        let locked = File::open(&path).and_then(|lock| lock.lock().map(|()| lock));
        match locked {
            Ok(lock) => Ok(Self { path, _lock: lock }),
            Err(error) => {
                let _ = fs::remove_dir(&path);
                Err(error)
            }
        }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        delete(&self.path);
    }
}

fn delete(folder: &Path) {
    // It never follows a link out of the folder.
    if let Err(error) = fs::remove_dir_all(folder) {
        log::failure("a file with the data of a company wasn't deleted", &error);
    }
}

/// Deletes the files of programs that died while making them. Another version can be running at the same time,
/// and the ones that it's using are locked.
pub(crate) fn delete_left_over(parent: &Path) {
    let entries = match fs::read_dir(parent) {
        Ok(entries) => entries,
        Err(error) => return log::failure("the folder for temporary files can't be read", &error),
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let id = name.to_str().and_then(|name| name.strip_prefix(FOLDER));
        let is_ours = id.is_some_and(|id| Uuid::parse_str(id).is_ok())
            && entry.file_type().is_ok_and(|kind| kind.is_dir());
        if !is_ours {
            continue;
        }
        let path = entry.path();
        // Of another account, or gone meanwhile.
        let Ok(lock) = File::open(&path) else {
            continue;
        };
        let has_something = fs::read_dir(&path).is_ok_and(|mut files| files.next().is_some());
        // An empty one can be about to be locked, and has nothing to protect.
        if lock.try_lock().is_ok() && has_something {
            delete(&path);
        }
    }
}

/// Nothing about the file goes to the log, not even its name.
pub(crate) async fn export_saft(
    access: &Access,
    issuer: &Issuer,
    temporary: &Path,
    asked: &Asked,
) -> Result<Answer, Failure> {
    let contract::ExportSaft { year, month } = asked.body()?;
    let (company, session) = (asked.company()?, asked.session()?);
    let about = access.company(company, session).await;
    let about = about.map_err(|error| people::refused(error, ""))?;
    let folder = Folder::new(temporary).map_err(|error| no_file(&error))?;
    let path = folder.path.join("saft.xml");
    let request = ExportRequest {
        company,
        session,
        period: match month {
            Some(month) => Period::Month { year, month },
            None => Period::Year(year),
        },
        path: &path,
    };
    let exported = issuer.export_saft(request).await;
    exported.map_err(|error| refused(error, company))?;
    let file = File::open(&path).map_err(|error| no_file(&error))?;
    drop(folder);
    let name = file_name(about.training, &about.nif, year, month);
    Answer::file(file, "application/xml; charset=windows-1252", &name)
        .map_err(|error| no_file(&error))
}

/// Whoever has several companies tells the files apart by the NIF, and nobody takes one that is only for
/// training for the real thing.
fn file_name(training: bool, nif: &str, year: u16, month: Option<u8>) -> String {
    let start = if training { "FORMACAO-" } else { "" };
    let nif: String = nif.chars().filter(char::is_ascii_alphanumeric).collect();
    let month = month.map(|month| format!("-{month:02}"));
    format!("{start}SAFT-{nif}-{year}{}.xml", month.unwrap_or_default())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::env;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    #[test]
    fn the_name_says_what_the_file_is() {
        for (training, month, expected) in [
            (true, Some(3), "FORMACAO-SAFT-599999993-2026-03.xml"),
            (true, None, "FORMACAO-SAFT-599999993-2026.xml"),
            (false, Some(11), "SAFT-599999993-2026-11.xml"),
        ] {
            assert_eq!(file_name(training, "599999993", 2026, month), expected);
        }
        // Nothing else can get to the header.
        let name = file_name(false, "5\"\r\n/../9", 2026, None);
        assert_eq!(name, "SAFT-59-2026.xml");
    }

    /// Only runs when the next test asks for it, in another process.
    #[test]
    #[ignore = "it waits until someone kills it"]
    fn makes_a_file_forever() {
        let Some(parent) = env::var_os("EXPORT_FOLDER") else {
            return;
        };
        let folder = Folder::new(Path::new(&parent)).unwrap();
        fs::write(folder.path.join("saft.xml.1.partial"), "").unwrap();
        std::thread::sleep(Duration::from_secs(60));
    }

    /// As when the machine has no memory left. Nothing of the program runs after that.
    #[test]
    fn a_program_that_is_killed_leaves_a_file_for_the_next_one_to_delete() {
        let parent = env::temp_dir().join(format!("open-fatura-test-{}", Uuid::new_v4()));
        fs::create_dir(&parent).unwrap();
        let test = concat!(module_path!(), "::makes_a_file_forever");
        let test = test.split_once("::").unwrap().1;
        let mut other = Command::new(env::current_exe().unwrap())
            .args(["--exact", test, "--ignored"])
            .env("EXPORT_FOLDER", &parent)
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let files = || -> usize {
            let folders = names(&parent).into_iter();
            folders.map(|name| names(&parent.join(name)).len()).sum()
        };
        let limit = Instant::now() + Duration::from_secs(20);
        while files() == 0 && Instant::now() < limit {
            std::thread::sleep(Duration::from_millis(10));
        }
        // It's still there, so nobody touches it.
        delete_left_over(&parent);
        let while_running = files();
        other.kill().unwrap();
        other.wait().unwrap();
        let after = files();
        delete_left_over(&parent);
        let next = names(&parent);
        fs::remove_dir_all(parent).unwrap();
        assert_eq!((while_running, after, next.len()), (1, 1, 0));
    }

    fn names(folder: &Path) -> Vec<String> {
        let entries = fs::read_dir(folder).unwrap();
        let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        let mut names: Vec<_> = names.collect();
        names.sort();
        names
    }

    #[test]
    fn only_what_a_dead_program_left_is_deleted() {
        let parent = env::temp_dir().join(format!("open-fatura-test-{}", Uuid::new_v4()));
        fs::create_dir(&parent).unwrap();
        let in_use = Folder::new(&parent).unwrap();
        let mode = fs::metadata(&in_use.path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        fs::write(in_use.path.join("saft.xml"), "").unwrap();
        // About to be locked by another program.
        let new = parent.join(format!("{FOLDER}{}", Uuid::new_v4()));
        fs::create_dir(&new).unwrap();
        // Someone else's, with names that are only similar.
        let others = parent.join("others");
        fs::create_dir(&others).unwrap();
        fs::write(others.join("kept"), "").unwrap();
        symlink(&others, parent.join(format!("{FOLDER}{}", Uuid::new_v4()))).unwrap();
        fs::create_dir(parent.join(format!("{FOLDER}notes"))).unwrap();
        fs::write(parent.join(format!("{FOLDER}notes/kept")), "").unwrap();
        let before = names(&parent);

        let dead = parent.join(format!("{FOLDER}{}", Uuid::new_v4()));
        fs::create_dir(&dead).unwrap();
        fs::write(dead.join("saft.xml.1.partial"), "").unwrap();
        symlink(&others, dead.join("link")).unwrap();
        delete_left_over(&parent);
        assert_eq!(names(&parent), before);
        assert_eq!(names(&others), ["kept"]);
        assert_eq!(names(&in_use.path), ["saft.xml"]);

        let path = in_use.path.clone();
        drop(in_use);
        assert!(!path.exists());
        fs::remove_dir_all(parent).unwrap();
    }
}

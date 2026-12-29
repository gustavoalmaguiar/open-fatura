// SPDX-License-Identifier: AGPL-3.0-or-later
//! Which companies there should be. Nothing in Postgres can say that a database is missing, because it goes away with
//! everything that was in it. So this is a file, outside of it, with one identifier in each line. They say nothing
//! about whose each company is.

use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;
use tokio::sync::oneshot;
use tokio::time::timeout;
use uuid::Uuid;

/// It's a small file. One that takes longer is in a disk that stopped.
const READING_TAKES: Duration = Duration::from_secs(5);
const STUCK: &str = "O ficheiro de OPEN_FATURA_COMPANIES não responde.";

/// The file, for whoever can't wait for it. Nobody can give up a read of a disk that stopped, so it has a thread of its
/// own, which doesn't keep the program from ending. There is never more than one.
#[derive(Debug, Clone)]
pub(crate) struct List {
    path: PathBuf,
    is_reading: Arc<AtomicBool>,
}

impl List {
    pub fn new(path: PathBuf) -> Self {
        let is_reading = Arc::default();
        Self { path, is_reading }
    }

    pub async fn read(&self) -> Result<BTreeSet<Uuid>, String> {
        if self.is_reading.swap(true, Ordering::AcqRel) {
            return Err(STUCK.into());
        }
        let (done, wait) = oneshot::channel();
        let (path, is_reading) = (self.path.clone(), Arc::clone(&self.is_reading));
        let started = thread::Builder::new().spawn(move || {
            let read = read(&path);
            is_reading.store(false, Ordering::Release);
            let _ = done.send(read);
        });
        if started.is_err() {
            self.is_reading.store(false, Ordering::Release);
        }
        match timeout(READING_TAKES, wait).await {
            Ok(Ok(read)) => read,
            _ => Err(STUCK.into()),
        }
    }
}

/// The reason why it can't be read is in Portuguese, for the log.
pub(crate) fn read(path: &Path) -> Result<BTreeSet<Uuid>, String> {
    let text = fs::read_to_string(path).map_err(|error| match error.kind() {
        ErrorKind::NotFound => "O ficheiro de OPEN_FATURA_COMPANIES não existe. Crie-o vazio, por exemplo com touch, e o \
                                serve diz nos registos que linhas lhe faltam."
            .into(),
        ErrorKind::PermissionDenied => {
            "Esta conta do sistema não pode ler o ficheiro de OPEN_FATURA_COMPANIES.".into()
        }
        other => format!("Não foi possível ler o ficheiro de OPEN_FATURA_COMPANIES: {other}."),
    })?;
    let lines = text.lines().enumerate();
    let lines = lines.filter(|(_, line)| !line.trim().is_empty());
    let read = |(number, line): (usize, &str)| {
        // Whatever comes after the identifier is for another version. But with half of one, nobody would know that a
        // company is missing.
        let id = line.split_whitespace().next().unwrap_or_default();
        Uuid::try_parse(id)
            .map_err(|_| format!("No ficheiro de OPEN_FATURA_COMPANIES, a linha {} não é um identificador de empresa. Corrija-a.", number + 1))
    };
    lines.map(read).collect()
}

fn open(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).append(true).create(true).open(path)
}

/// Whether a company can be added, before anyone creates one.
pub(crate) fn can_add(path: &Path) -> Result<(), String> {
    open(path).map(drop).map_err(|error| {
        format!(
            "Não foi possível escrever em {}, de OPEN_FATURA_COMPANIES: {}.",
            path.display(),
            error.kind()
        )
    })
}

/// In one write, so that two commands at the same time don't mix their lines.
pub(crate) fn add(path: &Path, company: Uuid) -> io::Result<()> {
    let mut file = open(path)?;
    let mut line = format!("{company}\n");
    // Someone could have changed it by hand and left the last line without an end.
    if file.seek(SeekFrom::End(0))? > 0 {
        let mut last = [0];
        file.seek(SeekFrom::End(-1))?;
        file.read_exact(&mut last)?;
        if last != *b"\n" {
            line.insert(0, '\n');
        }
    }
    file.write_all(line.as_bytes())?;
    file.sync_all()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn each_company_has_its_line() {
        let folder = new_folder("lines");
        let path = folder.join("empresas");
        assert!(read(&path).is_err());
        let all = [1, 2, 3].map(Uuid::from_u128);
        can_add(&path).unwrap();
        assert!(read(&path).unwrap().is_empty());
        add(&path, all[0]).unwrap();
        // As some editors leave it.
        let text = fs::read_to_string(&path).unwrap();
        fs::write(&path, format!("\n {}", text.trim_end())).unwrap();
        add(&path, all[1]).unwrap();
        add(&path, all[2]).unwrap();
        assert_eq!(read(&path).unwrap(), BTreeSet::from(all));
        fs::write(&path, format!("{} something else\n", all[0])).unwrap();
        assert_eq!(read(&path).unwrap(), BTreeSet::from([all[0]]));
        fs::write(&path, format!("{}\n{}", all[0], &text[..20])).unwrap();
        assert!(read(&path).unwrap_err().contains("linha 2"));
        assert!(can_add(&folder).is_err());
        fs::remove_dir_all(folder).unwrap();
    }

    fn new_folder(name: &str) -> std::path::PathBuf {
        let folder = std::env::temp_dir().join(format!("ofs-{name}-{}", Uuid::new_v4()));
        fs::create_dir(&folder).unwrap();
        folder
    }
}

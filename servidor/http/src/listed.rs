// SPDX-License-Identifier: AGPL-3.0-or-later
//! Which companies there should be. Nothing in Postgres can say that a database is missing, because it goes away with
//! everything that was in it. So this is a file, outside of it, with one identifier in each line. They say nothing
//! about whose each company is.

use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;
use uuid::Uuid;

/// The reason why it can't be read is in Portuguese, for the log.
pub(crate) fn read(path: &Path) -> Result<BTreeSet<Uuid>, String> {
    let text = fs::read_to_string(path)
        .map_err(|error| format!("Não foi possível ler o ficheiro: {}.", error.kind()))?;
    let lines = text.lines().enumerate();
    let lines = lines.filter(|(_, line)| !line.trim().is_empty());
    let read = |(number, line): (usize, &str)| {
        // Without half of a line, nobody would know that a company is missing.
        Uuid::try_parse(line.trim())
            .map_err(|_| format!("A linha {} não é um identificador de empresa.", number + 1))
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

// SPDX-License-Identifier: AGPL-3.0-or-later
//! The files of the screens. They are read when the program starts and stay in memory, so no address
//! can ever open another file, and an update of the folder never mixes two versions.

use crate::answer::{refuse, set};
use axum::body::Bytes;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::response::Response;
use open_fatura_servidor_contract::Code;
use std::collections::HashMap;
use std::fs;
use std::path::Path;

/// More than any version of the screens. Whoever writes the wrong folder finds out.
const MOST: u64 = 64 * 1024 * 1024;
const HOME: &str = "/index.html";
/// Where Vite puts the files that have a hash of their content in the name.
const HASHED: &str = "/assets/";

#[derive(Debug, Default)]
pub(crate) struct Screens {
    files: HashMap<String, Bytes>,
}

impl Screens {
    /// The reason is in Portuguese, for whoever installs the program.
    pub fn load(folder: &Path) -> Result<Self, String> {
        let mut screens = Self::default();
        let mut left = MOST;
        if !folder.join("index.html").is_file() {
            return Err(
                "A pasta em OPEN_FATURA_SCREENS não tem os ecrãs: falta index.html.".into(),
            );
        }
        screens.add(folder, "", &mut left)?;
        Ok(screens)
    }

    fn add(&mut self, folder: &Path, address: &str, left: &mut u64) -> Result<(), String> {
        let unread = |error: std::io::Error| {
            format!("Não foi possível ler os ecrãs em OPEN_FATURA_SCREENS: {error}.")
        };
        for entry in fs::read_dir(folder).map_err(unread)? {
            let entry = entry.map_err(unread)?;
            let kind = entry.file_type().map_err(unread)?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            // What systems and editors leave behind.
            if name.starts_with('.') {
                continue;
            }
            let address = format!("{address}/{name}");
            if kind.is_dir() {
                self.add(&entry.path(), &address, left)?;
            } else if kind.is_file() {
                let size = entry.metadata().map_err(unread)?.len();
                *left = left.checked_sub(size).ok_or(
                    "A pasta em OPEN_FATURA_SCREENS é demasiado grande. Confirme se é a dos ecrãs.",
                )?;
                let content = fs::read(entry.path()).map_err(unread)?;
                self.files.insert(address, content.into());
            } else {
                // A link could take in anything else in the machine.
                return Err(format!(
                    "{address}, na pasta em OPEN_FATURA_SCREENS, não é um ficheiro nem uma pasta."
                ));
            }
        }
        Ok(())
    }

    /// The file, or the first page for the addresses that only the screens know. A file that isn't there
    /// is never that page: a tab from before an update would run it as if it was a script.
    pub fn get(&self, path: &str) -> Response {
        let is_file = path.starts_with(HASHED)
            || path
                .rsplit('/')
                .next()
                .is_some_and(|name| name.contains('.'));
        let found = self.files.get_key_value(path);
        let home = || self.files.get_key_value(HOME).filter(|_| !is_file);
        let Some((name, content)) = found.or_else(home) else {
            return refuse(&Code::NotFound.into());
        };
        let mut response = Response::new(content.clone().into());
        set(&mut response, CONTENT_TYPE, content_type(name));
        let cache = match name.starts_with(HASHED) {
            true => "public, max-age=31536000, immutable",
            false => "no-cache",
        };
        set(&mut response, CACHE_CONTROL, cache);
        response
    }
}

fn content_type(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or_default() {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "txt" => "text/plain; charset=utf-8",
        "json" | "map" => "application/json",
        "webmanifest" => "application/manifest+json",
        "wasm" => "application/wasm",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

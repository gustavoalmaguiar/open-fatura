// SPDX-License-Identifier: AGPL-3.0-or-later
use axum::http::Uri;
use std::ffi::OsString;
use std::net::SocketAddr;
use std::path::PathBuf;

const PREFIX: &str = "OPEN_FATURA_";

/// What whoever installs the program chooses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// What people open. It's never taken from a request, because a proxy can change `Host`.
    pub origin: Origin,
    pub listen: SocketAddr,
    /// The folder with the screens.
    pub screens: Option<PathBuf>,
}

impl Config {
    /// Reads the variables of the environment. The reasons are in Portuguese and never repeat a value,
    /// because someone can paste a password in the wrong place.
    pub fn read(variables: impl IntoIterator<Item = (OsString, OsString)>) -> Result<Self, String> {
        let (mut origin, mut listen, mut screens) = (None, None, None);
        for (name, value) in variables {
            let Some(name) = name.to_str().filter(|name| name.starts_with(PREFIX)) else {
                continue;
            };
            let value = value
                .into_string()
                .map_err(|_| format!("{name} tem caracteres que não são UTF-8."))?;
            match &name[PREFIX.len()..] {
                "ORIGIN" => origin = Some(Origin::parse(&value)?),
                "LISTEN" => {
                    let address = value.parse().map_err(|_| {
                        "OPEN_FATURA_LISTEN tem de ser um endereço IP e uma porta, como 127.0.0.1:8080."
                    })?;
                    listen = Some(address);
                }
                "SCREENS" => screens = Some(PathBuf::from(value)),
                name if is_from_kubernetes(name) => {}
                // With the name of another one written wrong, the program would start without it.
                _ => return Err(format!("{name} não existe. Confirme o nome da variável.")),
            }
        }
        Ok(Self {
            origin: origin.ok_or(
                "Falta OPEN_FATURA_ORIGIN, o endereço que as pessoas abrem, como \
                 https://faturas.exemplo.pt.",
            )?,
            listen: listen.unwrap_or(SocketAddr::from(([127, 0, 0, 1], 8080))),
            screens,
        })
    }
}

/// Kubernetes puts these in every program, for each service. One called `open-fatura` gets our prefix.
/// <https://kubernetes.io/docs/concepts/services-networking/service/#environment-variables>
fn is_from_kubernetes(name: &str) -> bool {
    if ["SERVICE_HOST", "SERVICE_PORT", "PORT"].contains(&name) {
        return true;
    }
    // A port of the service can have a name.
    if let Some(port) = name.strip_prefix("SERVICE_PORT_") {
        return !port.is_empty();
    }
    // Such as `PORT_8080_TCP_ADDR`.
    let mut parts = name.split('_');
    let is_port = |port: &str| !port.is_empty() && port.bytes().all(|it| it.is_ascii_digit());
    parts.next() == Some("PORT")
        && parts.next().is_some_and(is_port)
        && matches!(parts.next(), Some("TCP" | "UDP" | "SCTP"))
        && matches!(parts.next(), None | Some("PROTO" | "PORT" | "ADDR"))
        && parts.next().is_none()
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

    fn read(variables: &[(&str, &str)]) -> Result<Config, String> {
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
        assert!(read(&[]).unwrap_err().contains("OPEN_FATURA_ORIGIN"));
    }

    /// Kubernetes writes these for a service called `open-fatura`.
    #[test]
    fn the_names_of_kubernetes_are_not_ours() {
        let origin = ("OPEN_FATURA_ORIGIN", "https://faturas.exemplo.pt");
        let expected = read(&[origin]).unwrap();
        for (name, value) in [
            ("OPEN_FATURA_SERVICE_HOST", "10.0.0.11"),
            ("OPEN_FATURA_SERVICE_PORT", "8080"),
            ("OPEN_FATURA_SERVICE_PORT_HTTP", "8080"),
            ("OPEN_FATURA_PORT", "tcp://10.0.0.11:8080"),
            ("OPEN_FATURA_PORT_8080_TCP", "tcp://10.0.0.11:8080"),
            ("OPEN_FATURA_PORT_8080_TCP_PROTO", "tcp"),
            ("OPEN_FATURA_PORT_8080_TCP_PORT", "8080"),
            ("OPEN_FATURA_PORT_8080_TCP_ADDR", "10.0.0.11"),
            ("OPEN_FATURA_PORT_53_UDP", "udp://10.0.0.11:53"),
        ] {
            assert_eq!(read(&[origin, (name, value)]).as_ref(), Ok(&expected));
        }
        for wrong in [
            "OPEN_FATURA_PORTS",
            "OPEN_FATURA_PORT_",
            "OPEN_FATURA_PORT_HTTP",
            "OPEN_FATURA_PORT_8080",
            "OPEN_FATURA_PORT_8080_HTTP",
            "OPEN_FATURA_PORT_8080_TCP_LISTEN",
            "OPEN_FATURA_PORT__TCP",
            "OPEN_FATURA_SERVICE",
            "OPEN_FATURA_SERVICE_PORT_",
            "OPEN_FATURA_SERVICE_HOSTS",
        ] {
            assert!(
                read(&[origin, (wrong, "8080")])
                    .unwrap_err()
                    .contains(wrong)
            );
        }
    }

    #[test]
    fn a_wrong_name_or_value_is_refused_without_repeating_it() {
        let origin = ("OPEN_FATURA_ORIGIN", "https://faturas.exemplo.pt");
        for wrong in [
            ("OPEN_FATURA_LISTEM", "segredo:1"),
            ("OPEN_FATURA_LISTEN", "segredo:1"),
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

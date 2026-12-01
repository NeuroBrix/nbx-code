//! The trust anchors and the client's TLS settings: made once, on the first `https://` connection.
use crate::{Address, Proxies, Proxy, TlsError};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::CertificateDer;
use rustls::{ClientConfig, RootCertStore};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

/// Where the anchors come from, besides the files added.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Roots {
    /// The system's store (rustls-platform-verifier: the OS verifier on macOS and Windows; on Linux the
    /// distribution's bundle, or what `SSL_CERT_FILE` / `SSL_CERT_DIR` name, as OpenSSL reads them).
    #[default]
    System,
    /// The Mozilla set compiled into the binary (webpki-roots), for a system with no usable store.
    Bundled,
}

impl Roots {
    pub fn from_name(name: &str) -> Result<Roots, String> {
        match name {
            "system" => Ok(Roots::System),
            "bundled" => Ok(Roots::Bundled),
            other => Err(format!("no --tls-roots {other:?}; it is system or bundled")),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Roots::System => "system",
            Roots::Bundled => "bundled",
        }
    }
}

/// The person's choice: the roots, and PEM files whose certificates are ADDED as anchors (`--ca-file`,
/// `SSL_CERT_FILE`). Nothing here removes a check.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settings {
    pub roots: Roots,
    pub ca_files: Vec<PathBuf>,
}

/// The client's TLS, shared by every connection of a session; cloned handles share one made config. It carries the
/// session's proxies too (`with_proxies`): every connection of the model's client and the MCP client is given it.
#[derive(Debug, Clone, Default)]
pub struct Tls {
    settings: Settings,
    made: Arc<OnceLock<Result<Arc<ClientConfig>, TlsError>>>,
    proxies: Proxies,
}

impl Tls {
    /// The anchors are read on the first `https://` connection, never before: an `http://` session needs none.
    pub fn new(settings: Settings) -> Tls {
        Tls { settings, made: Arc::default(), proxies: Proxies::default() }
    }

    /// The proxies nibux's own connections go through (none unless given).
    pub fn with_proxies(mut self, proxies: Proxies) -> Tls {
        self.proxies = proxies;
        self
    }

    /// The proxy `address` is reached through, if any (`Proxies::for_address`).
    pub fn proxy_for(&self, address: &Address) -> Option<&Proxy> {
        self.proxies.for_address(address)
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// The config every `https://` connection uses, made once.
    pub(crate) fn config(&self) -> Result<Arc<ClientConfig>, TlsError> {
        self.made.get_or_init(|| make(&self.settings).map(Arc::new)).clone()
    }
}

fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// TLS 1.3 and 1.2 (the provider's two; nothing older exists in rustls), the anchors of `settings`.
fn make(settings: &Settings) -> Result<ClientConfig, TlsError> {
    let extra = added(&settings.ca_files)?;
    let builder = ClientConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
        .map_err(|e| TlsError::Trust(format!("the TLS versions could not be set: {e}")))?;
    let config = match settings.roots {
        Roots::System => {
            let verifier = rustls_platform_verifier::Verifier::new_with_extra_roots(extra, provider())
                .map_err(|e| TlsError::Trust(format!("the system's certificate store could not be used ({e}); \
                                                      pass --tls-roots bundled, or --ca-file with the anchors to trust")))?;
            // `dangerous` is rustls's name for any verifier of its own choosing: this one is the platform's, which
            // checks the chain, the dates and the host as rustls's own does
            builder.dangerous().with_custom_certificate_verifier(Arc::new(verifier))
        }
        Roots::Bundled => {
            let mut store = RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
            for cert in extra {
                store.add(cert).map_err(|e| TlsError::Trust(format!("an added certificate is refused as an anchor: {e}")))?;
            }
            builder.with_root_certificates(store)
        }
    };
    Ok(config.with_no_client_auth())
}

/// Every certificate of every file, or the file refused by name (unreadable, or holding no certificate).
fn added(files: &[PathBuf]) -> Result<Vec<CertificateDer<'static>>, TlsError> {
    let mut all = Vec::new();
    for file in files {
        let found = read_pem(file)?;
        if found.is_empty() {
            return Err(TlsError::Trust(format!("{}: no PEM certificate in this file (an anchor to add)", file.display())));
        }
        all.extend(found);
    }
    Ok(all)
}

fn read_pem(file: &Path) -> Result<Vec<CertificateDer<'static>>, TlsError> {
    let bytes = std::fs::read(file).map_err(|e| TlsError::Trust(format!("{}: {e}", file.display())))?;
    CertificateDer::pem_slice_iter(&bytes).collect::<Result<Vec<_>, _>>()
        .map_err(|e| TlsError::Trust(format!("{}: not a PEM file of certificates ({e})", file.display())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_roots_are_named_and_an_unknown_name_is_refused() {
        assert_eq!(Roots::from_name("system"), Ok(Roots::System));
        assert_eq!(Roots::from_name("bundled").map(Roots::name), Ok("bundled"));
        assert!(Roots::from_name("none").unwrap_err().contains("system or bundled"));
        assert_eq!(Settings::default().roots, Roots::System);
    }

    #[test]
    fn a_ca_file_unreadable_or_without_a_certificate_is_refused_by_name() {
        let missing = Tls::new(Settings { roots: Roots::Bundled, ca_files: vec![PathBuf::from("/nonexistent/ca.pem")] });
        assert!(missing.config().unwrap_err().to_string().contains("/nonexistent/ca.pem"));
        let empty = std::env::temp_dir().join(format!("nibux-tls-empty-{}.pem", std::process::id()));
        std::fs::write(&empty, "not a certificate\n").unwrap();
        let none = Tls::new(Settings { roots: Roots::Bundled, ca_files: vec![empty.clone()] });
        assert!(none.config().unwrap_err().to_string().contains("no PEM certificate"), "said by name");
        let _ = std::fs::remove_file(&empty);
    }
}

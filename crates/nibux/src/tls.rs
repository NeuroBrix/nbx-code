//! The trust anchors of the session's `https://` servers, the model's and the MCP servers' (design page §34).
use crate::args::Options;
use nibux_tls::{Settings, Tls};
use serde_json::{json, Value};
use std::path::PathBuf;

/// `--tls-roots` (the system's store unless `bundled`); `--ca-file` (each one given), then `SSL_CERT_FILE` when it
/// is set: both ADD anchors, neither removes one. The proxies of nibux's own connections ride with it
/// (`proxied.rs`); a proxy variable that is not one is refused by name.
pub(crate) fn tls_for(options: &Options) -> Result<Tls, String> {
    Ok(Tls::new(from_env(options)).with_proxies(crate::proxied::proxies(options)?))
}

/// What the session's header keeps: the roots and the files added.
pub(crate) fn recorded(options: &Options) -> Value {
    record(&from_env(options))
}

fn from_env(options: &Options) -> Settings {
    settings(options, std::env::var_os("SSL_CERT_FILE").map(PathBuf::from))
}

fn settings(options: &Options, ssl_cert_file: Option<PathBuf>) -> Settings {
    let mut ca_files = options.ca_files.clone();
    ca_files.extend(ssl_cert_file.filter(|f| !f.as_os_str().is_empty()));
    Settings { roots: options.tls_roots, ca_files }
}

fn record(settings: &Settings) -> Value {
    json!({"roots": settings.roots.name(),
           "ca_files": settings.ca_files.iter().map(|f| f.display().to_string()).collect::<Vec<_>>()})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ca_files_given_come_first_then_ssl_cert_file() {
        let options = crate::args::parse(&["exec".into(), "t".into(), "--base-url".into(), "http://h/v1".into(), "--model".into(),
                                            "m".into(), "--ca-file".into(), "/a.pem".into(), "--ca-file".into(), "/b.pem".into()]).unwrap();
        let s = settings(&options, Some(PathBuf::from("/env.pem")));
        assert_eq!(s.ca_files, vec![PathBuf::from("/a.pem"), PathBuf::from("/b.pem"), PathBuf::from("/env.pem")]);
        assert_eq!(settings(&options, Some(PathBuf::new())).ca_files.len(), 2, "an empty SSL_CERT_FILE adds nothing");
        assert_eq!(s.roots, nibux_tls::Roots::System, "the system's store unless asked");
    }

    #[test]
    fn tls_roots_bundled_is_taken_and_recorded_with_the_files() {
        let options = crate::args::parse(&["exec".into(), "t".into(), "--base-url".into(), "https://h/v1".into(), "--model".into(),
                                            "m".into(), "--tls-roots".into(), "bundled".into()]).unwrap();
        assert_eq!(settings(&options, Some(PathBuf::from("/env.pem"))).roots, nibux_tls::Roots::Bundled);
        assert_eq!(record(&settings(&options, Some(PathBuf::from("/env.pem")))),
                   serde_json::json!({"roots": "bundled", "ca_files": ["/env.pem"]}));
    }
}

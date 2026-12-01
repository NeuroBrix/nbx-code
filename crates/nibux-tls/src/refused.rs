//! A handshake's failure, said by name: which check refused the certificate, and the server's host.
use crate::TlsError;
use rustls::pki_types::UnixTime;
use rustls::CertificateError;

/// The handshake's I/O error as the brick's: a refused certificate by name, another TLS error as said, the rest as
/// a connection failure (a wait that ran out says so).
pub(crate) fn handshake(error: std::io::Error, host: &str) -> TlsError {
    let tls = error.get_ref().and_then(|inner| inner.downcast_ref::<rustls::Error>());
    match tls {
        Some(rustls::Error::InvalidCertificate(why)) => TlsError::Certificate { host: host.to_string(), why: certificate(why) },
        Some(other) => TlsError::Handshake { host: host.to_string(), why: other.to_string() },
        None if matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) =>
            TlsError::Connect(format!("{host}: the TLS handshake did not finish in time")),
        None => TlsError::Handshake { host: host.to_string(), why: error.to_string() },
    }
}

/// Which check refused the certificate.
fn certificate(why: &CertificateError) -> String {
    match why {
        CertificateError::Expired => "it has expired".to_string(),
        CertificateError::ExpiredContext { time, not_after } =>
            format!("it has expired (valid until {}, it is now {})", day(*not_after), day(*time)),
        CertificateError::NotValidYet => "it is not valid yet".to_string(),
        CertificateError::NotValidYetContext { time, not_before } =>
            format!("it is not valid yet (valid from {}, it is now {})", day(*not_before), day(*time)),
        CertificateError::NotValidForName => "it is not for this host (the wrong host)".to_string(),
        CertificateError::NotValidForNameContext { presented, .. } =>
            format!("it is not for this host (the wrong host: it names {})", presented.join(", ")),
        CertificateError::UnknownIssuer => "its issuer is unknown (not an anchor of the system's store, the bundled set \
                                            or a --ca-file)".to_string(),
        CertificateError::Revoked => "it has been revoked".to_string(),
        CertificateError::BadSignature => "its signature is bad".to_string(),
        CertificateError::BadEncoding => "it is not a well-formed certificate".to_string(),
        CertificateError::InvalidPurpose | CertificateError::InvalidPurposeContext { .. } =>
            "it is not for a server (its purpose)".to_string(),
        // the system's own verifier (Apple's on macOS, Windows's) gives some reasons only as its own text: said as its words
        CertificateError::Other(other) => format!("the system's verifier refused it: {other}"),
        other => format!("{other:?}"),
    }
}

/// A time as its day, `YYYY-MM-DD` (UTC; the civil calendar from days since 1970).
fn day(time: UnixTime) -> String {
    let days = (time.as_secs() / 86_400) as i64 + 719_468;
    let era = days.div_euclid(146_097);
    let of_era = days.rem_euclid(146_097);
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * of_year + 2) / 153;
    let d = of_year - (153 * shifted + 2) / 5 + 1;
    let m = if shifted < 10 { shifted + 3 } else { shifted - 9 };
    let y = year_of_era + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_is_said_as_its_day() {
        assert_eq!(day(UnixTime::since_unix_epoch(std::time::Duration::ZERO)), "1970-01-01");
        assert_eq!(day(UnixTime::since_unix_epoch(std::time::Duration::from_secs(1_609_459_200))), "2021-01-01");
        assert_eq!(day(UnixTime::since_unix_epoch(std::time::Duration::from_secs(1_709_208_000))), "2024-02-29");
    }
}

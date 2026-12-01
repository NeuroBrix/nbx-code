//! A model's file fetched from the link the hub signed, into a folder the caller chose: over https only (each
//! redirection too), through the person's proxy and TLS settings (`nibux-tls`), with NO token — the link is on another
//! host than the hub's, and this module is never given one. The file is written as a new file beside its name, its
//! sha256 computed as it comes (`ring`, rustls's own provider) and checked against the hub's when it gives one, then
//! renamed to its name; on any failure the new file is removed, and a file already at the name is left as it was.
use crate::http::{self, CONNECT, WAIT};
use nibux_tls::{Address, Scheme, Tls};
use ring::digest::{Context, SHA256};
use std::fs::File;
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};

/// The most redirections followed (a signed link redirects once or twice, to its storage).
const MOST_REDIRECTIONS: usize = 5;

/// A file fetched and kept: where, how many bytes, its sha256 (lowercase hexadecimal).
#[derive(Debug, Clone, PartialEq)]
pub struct Fetched {
    pub path: PathBuf,
    pub bytes: u64,
    pub sha256: String,
}

/// `url` fetched into `folder/file_name` (the caller checked `file_name` is a plain name); `sha256` the hub's, checked
/// when given. `seen` is told the bytes so far and the total when the host declares it.
pub fn fetch(url: &str, tls: &Tls, folder: &Path, file_name: &str, sha256: Option<&str>, seen: &mut dyn FnMut(u64, Option<u64>))
             -> Result<Fetched, String> {
    let address = https(url, "the hub's link")?;
    let part = folder.join(format!(".{file_name}.{}.part", std::process::id()));
    let mut file = File::options().write(true).create_new(true).open(&part)
        .map_err(|e| format!("{} could not be created: {e}", part.display()))?;
    let kept = (|| {
        let mut hashed = Hashed { file: &mut file, digest: Context::new(&SHA256) };
        let bytes = follow(address, tls, &mut hashed, seen)?;
        let got = hex(hashed.digest.finish().as_ref());
        file.sync_all().map_err(|e| format!("{} could not be written: {e}", part.display()))?;
        drop(file);
        if let Some(stated) = sha256.filter(|stated| !stated.eq_ignore_ascii_case(&got)) {
            return Err(format!("the file fetched for {file_name} has the sha256 {got}, and the hub states {}: it is not the hub's \
                                file, and was removed", stated.to_ascii_lowercase()));
        }
        let path = folder.join(file_name);
        std::fs::rename(&part, &path).map_err(|e| format!("{} could not be renamed to {}: {e}", part.display(), path.display()))?;
        Ok(Fetched { path, bytes, sha256: got })
    })();
    if kept.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    kept
}

/// `url` as an https address; another scheme refused by name (`what` names whose link it is). Only its host is said:
/// a signed link's query is a credential for a while.
fn https(url: &str, what: &str) -> Result<Address, String> {
    let address = Address::parse(url).map_err(|_| format!("{what} is not an https:// address: the model's file is fetched over https only"))?;
    if address.scheme != Scheme::Https {
        return Err(format!("{what} ({}) is not https: the model's file is fetched over https only", address.authority()));
    }
    Ok(address)
}

/// The GET of `address` and of each redirection after it (at most `MOST_REDIRECTIONS`), the body of the last copied
/// to `out`; the bytes copied.
fn follow(mut address: Address, tls: &Tls, out: &mut dyn Write, seen: &mut dyn FnMut(u64, Option<u64>)) -> Result<u64, String> {
    for _ in 0..=MOST_REDIRECTIONS {
        let host = address.authority();
        let mut connection = nibux_tls::connect(&address, CONNECT, tls).map_err(|e| format!("the file host {host} could not be reached: {e}"))?;
        let _ = connection.set_read_timeout(Some(WAIT));
        let _ = connection.set_write_timeout(Some(WAIT));
        let target = address.path.split('#').next().unwrap_or("/");
        let head = format!("GET {target} HTTP/1.1\r\nHost: {}\r\nAccept: */*\r\nConnection: close\r\nUser-Agent: nibux/{}\r\n\r\n",
                           host_header(&address), crate::index::version());
        http::send(&mut connection, head.as_bytes(), &[]).map_err(|e| format!("the file host {host}: {}", http::said(&e, "while the request was sent")))?;
        let mut reader = BufReader::new(connection);
        let answer = http::read_head(&mut reader).map_err(|e| format!("the file host {host}: {}", http::said(&e, "before its answer")))?;
        match (answer.status, answer.location.as_deref()) {
            (200, _) => {
                let total = answer.length;
                return http::copy_body(&mut reader, &answer, out, &mut |n| seen(n, total))
                    .map_err(|e| format!("the file host {host}: {}", http::said(&e, "while the file was read")));
            }
            (301 | 302 | 303 | 307 | 308, Some(location)) => address = redirected(&address, location)?,
            (status, _) => return Err(format!("the file host {host} answered {status} for the model's file")),
        }
    }
    Err(format!("the model's file was redirected more than {MOST_REDIRECTIONS} times: nibux stopped following"))
}

/// Where a redirection leads: an `https://` address, or a path on the same host; any other refused by name.
fn redirected(from: &Address, location: &str) -> Result<Address, String> {
    if location.starts_with('/') && !location.starts_with("//") {
        return Ok(Address { path: location.to_string(), ..from.clone() });
    }
    https(location, &format!("the redirection of {}", from.authority()))
}

/// The `Host` header: the host, its port only when it is not 443 (a signed link is signed for the host as written).
fn host_header(address: &Address) -> String {
    match address.port {
        443 if address.host.contains(':') => format!("[{}]", address.host),
        443 => address.host.clone(),
        _ => address.authority(),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A file written, its sha256 computed as it is.
struct Hashed<'a> {
    file: &'a mut File,
    digest: Context,
}

impl Write for Hashed<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let n = self.file.write(bytes)?;
        self.digest.update(&bytes[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_redirection_leads_to_https_or_to_a_path_on_the_same_host() {
        let from = Address::parse("https://hub-files.example/resolve/f.nbx?sig=1").unwrap();
        let same = redirected(&from, "/cdn/f.nbx?x=2").unwrap();
        assert_eq!((same.host.as_str(), same.port, same.path.as_str()), ("hub-files.example", 443, "/cdn/f.nbx?x=2"));
        assert_eq!(redirected(&from, "https://cdn.example:8443/f").unwrap().authority(), "cdn.example:8443");
        for refused in ["http://cdn.example/f", "//cdn.example/f", "f.nbx", "ftp://cdn.example/f"] {
            assert!(redirected(&from, refused).unwrap_err().contains("https only"), "{refused}");
        }
    }

    #[test]
    fn the_host_header_leaves_the_default_port_out() {
        assert_eq!(host_header(&Address::parse("https://cdn.example/f").unwrap()), "cdn.example");
        assert_eq!(host_header(&Address::parse("https://cdn.example:8443/f").unwrap()), "cdn.example:8443");
        assert_eq!(host_header(&Address::parse("https://[::1]/f").unwrap()), "[::1]");
    }

    #[test]
    fn the_sha256_is_written_in_lowercase_hexadecimal() {
        let mut digest = Context::new(&SHA256);
        digest.update(b"a NeuroBrix container, for the test\n");
        assert_eq!(hex(digest.finish().as_ref()), "e6e01bfc6ddb941d73f0b32474103c52b1b08839e99f54fff4a0da61d81f1659");
    }
}

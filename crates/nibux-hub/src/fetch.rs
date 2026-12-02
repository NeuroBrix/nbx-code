//! A model's file fetched from the link the hub signed, into a folder the caller chose: over https only (each
//! redirection too), through the person's proxy and TLS settings (`nibux-tls`), with NO token — the link is on another
//! host than the hub's, and this module is never given one. The file is written as a new file beside its name, its
//! sha256 computed as it comes (`ring`, rustls's own provider) and always checked against the hub's, then given its
//! name, never over a file already there (`named`); on any failure the new file is removed, and a file already at the
//! name is left as it was.
//!
//! Bounded, each said by name when it ends a fetch:
//! - in size: never more bytes than the hub publishes for the file (`Expected::bytes`): a host that declares more is
//!   refused before its body is read, and one that sends more is stopped at the first byte over;
//! - in time: each read waits at most `WAIT` for the host, and the whole transfer ends at its deadline
//!   (`deadline_for`), so a host that keeps the connection alive with a byte now and then cannot hold it forever;
//! - by the person: the caller's `stop` (a Ctrl-C) ends it within `GLANCE` (`Unfetched::Stopped`).
use crate::http::{self, CONNECT, WAIT};
use nibux_tls::{Address, Scheme, Tls};
use ring::digest::{Context, SHA256};
use std::fs::File;
use std::io::{BufReader, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The most redirections followed (a signed link redirects once or twice, to its storage).
const MOST_REDIRECTIONS: usize = 5;

/// The whole transfer's deadline is never shorter than this: the connections, the TLS handshakes and the redirections
/// of a small file all fit in it with room to spare.
pub const DEADLINE_FLOOR: Duration = Duration::from_secs(10 * 60);

/// The slowest average rate the deadline allows, in bytes per second: 256 KiB/s, about 2 Mbit/s. The deadline is
/// there to end a host that trickles, not to judge a slow line: below this rate a model of tens of gigabytes takes
/// days, and the deadline grows with the size so that any line faster than this finishes in time.
pub const SLOWEST_RATE: u64 = 256 * 1024;

/// How often a read that waits for the host looks at the clock (and, while the host is silent, how long it waits at
/// once): the deadline is kept within this.
const GLANCE: Duration = Duration::from_millis(250);

/// What the hub states of the file: its sha256 (lowercase hexadecimal), and its size in bytes (the agent list's
/// `containerBytes`): the fetch is checked against the one and bounded by the other.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Expected<'a> {
    pub sha256: &'a str,
    pub bytes: u64,
}

/// Why no file was kept (the partial file is removed in each case).
#[derive(Debug, Clone, PartialEq)]
pub enum Unfetched {
    /// The caller's `stop` said so (a Ctrl-C).
    Stopped,
    /// The link, the host, the bounds, the disk or the sha256: said in words.
    Failed(String),
}

impl From<String> for Unfetched {
    fn from(why: String) -> Unfetched {
        Unfetched::Failed(why)
    }
}

/// A file fetched and kept: where, how many bytes, its sha256 (lowercase hexadecimal).
#[derive(Debug, Clone, PartialEq)]
pub struct Fetched {
    pub path: PathBuf,
    pub bytes: u64,
    pub sha256: String,
}

/// The time the whole transfer of a file of `bytes` may take: `DEADLINE_FLOOR`, plus one second for each
/// `SLOWEST_RATE` bytes (a file of 61 GB: 10 minutes plus about 65 hours).
pub fn deadline_for(bytes: u64) -> Duration {
    DEADLINE_FLOOR + Duration::from_secs(bytes / SLOWEST_RATE)
}

/// `url` fetched into `folder/file_name` (the caller checked `file_name` is a plain name), checked against and bounded
/// by what the hub states (`expected`), within `deadline_for` its size, until `stop` says to stop (looked at before
/// each connection and each read). `seen` is told the bytes so far and the total when the host declares it.
pub fn fetch(url: &str, tls: &Tls, folder: &Path, file_name: &str, expected: Expected, stop: &dyn Fn() -> bool,
             seen: &mut dyn FnMut(u64, Option<u64>)) -> Result<Fetched, Unfetched> {
    let allowed = deadline_for(expected.bytes);
    let far = || Instant::now() + Duration::from_secs(365 * 24 * 3600);
    let deadline = Instant::now().checked_add(allowed).unwrap_or_else(far);
    let limits = Limits { most: expected.bytes, deadline, allowed, stop };
    let address = https(url, "the hub's link")?;
    let part = folder.join(format!(".{file_name}.{}.part", std::process::id()));
    let mut file = File::options().write(true).create_new(true).open(&part)
        .map_err(|e| format!("{} could not be created: {e}", part.display()))?;
    let kept = (|| -> Result<Fetched, Unfetched> {
        let mut hashed = Hashed { file: &mut file, digest: Context::new(&SHA256), written: 0, most: limits.most };
        let bytes = follow(address, tls, &limits, &mut hashed, seen)?;
        let got = hex(hashed.digest.finish().as_ref());
        file.sync_all().map_err(|e| format!("{} could not be written: {e}", part.display()))?;
        drop(file);
        if !expected.sha256.eq_ignore_ascii_case(&got) {
            return Err(format!("the file fetched for {file_name} has the sha256 {got}, and the hub states {}: it is not the hub's \
                                file, and was removed", expected.sha256.to_ascii_lowercase()).into());
        }
        let path = folder.join(file_name);
        named(&part, &path)?;
        Ok(Fetched { path, bytes, sha256: got })
    })();
    if kept.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    kept
}

/// `part` given the name `path`, never over a file already there (another run may have put one there since the
/// caller looked): a hard link made at `path`, which fails when the name is taken on every system, then `part`
/// removed; on a file system without hard links, a rename after a last look.
fn named(part: &Path, path: &Path) -> Result<(), String> {
    let taken = || format!("{} already exists: nibux never replaces a container, and the file it fetched was removed", path.display());
    match std::fs::hard_link(part, path) {
        Ok(()) => {
            let _ = std::fs::remove_file(part);
            Ok(())
        }
        Err(e) if e.kind() == ErrorKind::AlreadyExists => Err(taken()),
        Err(_) if std::fs::symlink_metadata(path).is_ok() => Err(taken()),
        Err(_) => std::fs::rename(part, path).map_err(|e| format!("{} could not be renamed to {}: {e}", part.display(), path.display())),
    }
}

/// What bounds one fetch: the most bytes, the instant the whole transfer must be done by (`allowed` after its start),
/// and the caller's word to stop.
struct Limits<'a> {
    most: u64,
    deadline: Instant,
    allowed: Duration,
    stop: &'a dyn Fn() -> bool,
}

/// Why a fetch was ended by its bounds rather than by the host or the disk.
#[derive(Debug)]
enum Halt {
    /// More bytes came than the hub publishes for the file.
    Larger { most: u64 },
    /// The deadline came first.
    Late { allowed: Duration },
    /// The caller said to stop.
    Stopped,
}

impl std::fmt::Display for Halt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Halt::Larger { most } => write!(f, "it sent more than the {most} bytes the hub publishes for the model's file: nibux \
                                                stopped at the first byte over, and the partial file was removed"),
            Halt::Late { allowed } => write!(f, "the model's file was not fetched within {} min, the time allowed for its size (at \
                                                 least {} min, and {} KiB/s on average): nibux stopped, and the partial file was \
                                                 removed", allowed.as_secs().div_ceil(60), DEADLINE_FLOOR.as_secs() / 60,
                                             SLOWEST_RATE >> 10),
            Halt::Stopped => write!(f, "stopped"),
        }
    }
}

impl std::error::Error for Halt {}

/// The `Halt` an I/O error carries, if any.
fn halt(error: &std::io::Error) -> Option<&Halt> {
    error.get_ref().and_then(|inner| inner.downcast_ref::<Halt>())
}

/// An error of the host's connection: a stop as it is; a halt by its own words, else what failed and when.
fn failed(host: &str, error: &std::io::Error, when: &str) -> Unfetched {
    match halt(error) {
        Some(Halt::Stopped) => Unfetched::Stopped,
        Some(halt) => Unfetched::Failed(format!("the file host {host}: {halt}")),
        None => Unfetched::Failed(format!("the file host {host}: {}", http::said(error, when))),
    }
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
/// to `out` within `limits`; the bytes copied. A body declared larger than the most is refused before it is read.
fn follow(mut address: Address, tls: &Tls, limits: &Limits, out: &mut dyn Write, seen: &mut dyn FnMut(u64, Option<u64>))
          -> Result<u64, Unfetched> {
    for _ in 0..=MOST_REDIRECTIONS {
        let host = address.authority();
        let left = limits.deadline.saturating_duration_since(Instant::now());
        if (limits.stop)() {
            return Err(Unfetched::Stopped);
        }
        if left.is_zero() {
            return Err(Halt::Late { allowed: limits.allowed }.to_string().into());
        }
        let mut connection = nibux_tls::connect(&address, CONNECT.min(left), tls)
            .map_err(|e| format!("the file host {host} could not be reached: {e}"))?;
        let _ = connection.set_read_timeout(Some(GLANCE));
        let _ = connection.set_write_timeout(Some(WAIT));
        let target = address.path.split('#').next().unwrap_or("/");
        let head = format!("GET {target} HTTP/1.1\r\nHost: {}\r\nAccept: */*\r\nConnection: close\r\nUser-Agent: nibux/{}\r\n\r\n",
                           host_header(&address), crate::index::version());
        http::send(&mut connection, head.as_bytes(), &[]).map_err(|e| format!("the file host {host}: {}", http::said(&e, "while the request was sent")))?;
        let mut reader = BufReader::new(Watched { from: connection, deadline: limits.deadline, allowed: limits.allowed, stop: limits.stop });
        let answer = http::read_head(&mut reader).map_err(|e| failed(&host, &e, "before its answer"))?;
        match (answer.status, answer.location.as_deref()) {
            (200, _) => {
                if let Some(declared) = answer.length.filter(|&declared| declared > limits.most) {
                    return Err(format!("the file host {host} declares {declared} bytes for the model's file, more than the {} bytes the \
                                        hub publishes for it: nothing is read, and the partial file was removed", limits.most).into());
                }
                let total = answer.length;
                return http::copy_body(&mut reader, &answer, out, &mut |n| seen(n, total))
                    .map_err(|e| failed(&host, &e, "while the file was read"));
            }
            (301 | 302 | 303 | 307 | 308, Some(location)) => address = redirected(&address, location)?,
            (status, _) => return Err(format!("the file host {host} answered {status} for the model's file").into()),
        }
    }
    Err(format!("the model's file was redirected more than {MOST_REDIRECTIONS} times: nibux stopped following").into())
}

/// A connection read within the transfer's deadline and until the caller's stop: each read waits for the host at most
/// `WAIT` (then the usual timeout), looking every `GLANCE` (the connection's own read timeout) at the stop
/// (`Halt::Stopped`) and at the clock (`Halt::Late` once the deadline is past) — also while the host keeps sending, a
/// byte at a time.
struct Watched<'a, R> {
    from: R,
    deadline: Instant,
    allowed: Duration,
    stop: &'a dyn Fn() -> bool,
}

impl<R: Read> Read for Watched<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let since = Instant::now();
        loop {
            if (self.stop)() {
                return Err(std::io::Error::other(Halt::Stopped));
            }
            if Instant::now() >= self.deadline {
                return Err(std::io::Error::other(Halt::Late { allowed: self.allowed }));
            }
            match self.from.read(buffer) {
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) && since.elapsed() < WAIT => continue,
                done => return done,
            }
        }
    }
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

/// A file written, its sha256 computed as it is, never past `most` bytes: a write that would go over is refused whole
/// (`Halt::Larger`).
struct Hashed<'a> {
    file: &'a mut File,
    digest: Context,
    written: u64,
    most: u64,
}

impl Write for Hashed<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if self.written.saturating_add(bytes.len() as u64) > self.most {
            return Err(std::io::Error::other(Halt::Larger { most: self.most }));
        }
        let n = self.file.write(bytes)?;
        self.digest.update(&bytes[..n]);
        self.written += n as u64;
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

    #[test]
    fn the_fetched_file_never_takes_the_name_of_a_file_already_there() {
        let dir = std::env::temp_dir().join(format!("nibux-fetch-named-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (part, path) = (dir.join(".f.nbx.1.part"), dir.join("f.nbx"));
        std::fs::write(&part, b"fetched").unwrap();
        std::fs::write(&path, b"the person's own").unwrap();
        assert!(named(&part, &path).unwrap_err().contains("already exists"));
        assert_eq!(std::fs::read(&path).unwrap(), b"the person's own", "never replaced");
        std::fs::remove_file(&path).unwrap();
        named(&part, &path).unwrap();
        assert_eq!((std::fs::read(&path).unwrap(), part.exists()), (b"fetched".to_vec(), false), "named, the partial name gone");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_deadline_has_a_floor_and_grows_with_the_size() {
        assert_eq!(deadline_for(0), DEADLINE_FLOOR);
        assert_eq!(deadline_for(36), DEADLINE_FLOOR, "a small file: the floor");
        assert_eq!(deadline_for(61_347_210_115), DEADLINE_FLOOR + Duration::from_secs(61_347_210_115 / SLOWEST_RATE));
        assert!(deadline_for(61_347_210_115) > Duration::from_secs(60 * 3600), "a 61 GB model has days at 2 Mbit/s");
    }

    /// A host that keeps the connection alive with a byte every 20 ms: never silent for `WAIT`, ended by the deadline.
    struct Trickle;

    impl Read for Trickle {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            std::thread::sleep(Duration::from_millis(20));
            buffer[0] = b'x';
            Ok(1)
        }
    }

    #[test]
    fn a_host_that_trickles_is_ended_by_the_deadline_and_said_so() {
        let allowed = Duration::from_millis(300);
        let mut reader = BufReader::new(Watched { from: Trickle, deadline: Instant::now() + allowed, allowed, stop: &|| false });
        let head = http::Head { status: 200, chunked: false, length: Some(1_000_000), location: None };
        let started = Instant::now();
        let e = http::copy_body(&mut reader, &head, &mut std::io::sink(), &mut |_| {}).unwrap_err();
        assert!(started.elapsed() < Duration::from_secs(5), "ended near its deadline: {:?}", started.elapsed());
        assert!(matches!(halt(&e), Some(Halt::Late { .. })), "{e}");
        assert!(matches!(failed("cdn.example", &e, "while the file was read"), Unfetched::Failed(why) if why.contains("not fetched within")), "{e}");
    }

    #[test]
    fn the_callers_stop_ends_a_read_and_is_told_apart_from_a_failure() {
        let pressed = std::sync::atomic::AtomicBool::new(false);
        let stop = || pressed.load(std::sync::atomic::Ordering::SeqCst);
        let far = Instant::now() + Duration::from_secs(3600);
        let mut reader = BufReader::new(Watched { from: Trickle, deadline: far, allowed: Duration::from_secs(3600), stop: &stop });
        let head = http::Head { status: 200, chunked: false, length: Some(1_000_000), location: None };
        let mut copied = 0;
        let e = http::copy_body(&mut reader, &head, &mut std::io::sink(), &mut |n| {
            copied = n;
            if n == 5 {
                pressed.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }).unwrap_err();
        assert_eq!(copied, 5, "no read after the stop");
        assert_eq!(failed("cdn.example", &e, "while the file was read"), Unfetched::Stopped);
    }

    #[test]
    fn a_write_past_the_published_size_is_refused_whole_and_said_so() {
        let dir = std::env::temp_dir().join(format!("nibux-fetch-most-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut file = File::create(dir.join("f.part")).unwrap();
        let mut hashed = Hashed { file: &mut file, digest: Context::new(&SHA256), written: 0, most: 10 };
        hashed.write_all(b"0123456789").unwrap();
        let e = hashed.write(b"x").unwrap_err();
        assert!(matches!(halt(&e), Some(Halt::Larger { most: 10 })), "{e}");
        assert!(matches!(failed("cdn.example", &e, "while the file was read"), Unfetched::Failed(why) if why.contains("more than the 10 bytes")), "{e}");
        drop(file);
        assert_eq!(std::fs::read(dir.join("f.part")).unwrap(), b"0123456789", "nothing past the size is written");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

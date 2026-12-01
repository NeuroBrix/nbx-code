# Third-party crates

NBX Code's dependencies were the Rust standard library, `serde` and `serde_json`. Design page §34 adds
TLS in ONE brick, `nibux-tls`: `rustls` (ring provider), `rustls-platform-verifier`, `webpki-roots`, and `rcgen` for
the tests. Below, every crate these bring into `Cargo.lock`, transitive included, read from `cargo metadata` and
`cargo tree` (Linux build, `--target all` for the others) and crates.io (publication date), 2026-12-01.

Every licence is permissive and fits an Apache-2.0 project. Where a crate offers a choice, NBX Code takes it under MIT
(or ISC, or Apache-2.0); `same-file`, `walkdir`, `winapi-util` ("Unlicense/MIT") under MIT. `ring` 0.17.14
(`Apache-2.0 AND ISC`, its `LICENSE` read): its new code under ISC (Brian Smith), the code from BoringSSL (and the
OpenSSL files in it, which OpenSSL relicensed) under Apache-2.0 (`LICENSE-BoringSSL`), the fiat-crypto files under
Apache-2.0, a once_cell polyfill under MIT/Apache-2.0; no OpenSSL or SSLeay licence remains in 0.17. `webpki-roots` is
data (Mozilla's root certificates) under CDLA-Permissive-2.0, whose text must go with it: it is in
[THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md), with the copyright and permission notices of every crate linked
into the binary.

Every version in `Cargo.lock` was published at least two weeks before it was chosen (2026-12-01). Five transitive
crates had a newer release younger than that, which was not taken: `cc` stays at 1.11.2 (not 1.11.3 or 1.12.0),
`find-msvc-tools` at 0.1.15 (not 0.1.16), `walkdir` at 2.5.0 (not 2.5.1), `zeroize` at 1.9.1 (not 1.9.2), `bytes` at
1.12.1 (not 1.12.2).

| crate | version | licence (SPDX, as declared) | where | published |
|---|---|---|---|---|
| `base64` | 0.22.1 | MIT OR Apache-2.0 | tests only (dev-dependency) | 2024-04-30 |
| `bitflags` | 2.13.2 | MIT OR Apache-2.0 | another system only (macOS, Windows, Android) | 2026-09-10 |
| `bytes` | 1.12.1 | MIT | another system only (macOS, Windows, Android) | 2026-07-08 |
| `cc` | 1.11.2 | MIT OR Apache-2.0 | ring's build script (not in the binary) | 2026-11-13 |
| `cfg-if` | 1.0.5 | MIT OR Apache-2.0 | linked in the Linux binary | 2026-09-16 |
| `combine` | 4.6.9 | MIT | another system only (macOS, Windows, Android) | 2026-10-15 |
| `core-foundation` | 0.10.1 | MIT OR Apache-2.0 | another system only (macOS, Windows, Android) | 2025-05-26 |
| `core-foundation-sys` | 0.8.7 | MIT OR Apache-2.0 | another system only (macOS, Windows, Android) | 2024-08-11 |
| `deranged` | 0.5.9 | MIT OR Apache-2.0 | tests only (dev-dependency) | 2026-10-13 |
| `find-msvc-tools` | 0.1.15 | MIT OR Apache-2.0 | ring's build script (not in the binary) | 2026-10-19 |
| `getrandom` | 0.2.17 | MIT OR Apache-2.0 | linked in the Linux binary | 2026-01-11 |
| `jni` | 0.22.4 | MIT OR Apache-2.0 | another system only (macOS, Windows, Android) | 2026-03-16 |
| `jni-macros` | 0.22.4 | MIT OR Apache-2.0 | another system only (macOS, Windows, Android) | 2026-03-16 |
| `jni-sys` | 0.4.1 | MIT OR Apache-2.0 | another system only (macOS, Windows, Android) | 2026-01-09 |
| `jni-sys-macros` | 0.4.1 | MIT OR Apache-2.0 | another system only (macOS, Windows, Android) | 2026-01-09 |
| `libc` | 0.2.191 | MIT OR Apache-2.0 | linked in the Linux binary | 2026-10-16 |
| `log` | 0.4.35 | MIT OR Apache-2.0 | linked in the Linux binary | 2026-10-30 |
| `num-conv` | 0.2.2 | MIT OR Apache-2.0 | tests only (dev-dependency) | 2026-05-18 |
| `once_cell` | 1.21.4 | MIT OR Apache-2.0 | linked in the Linux binary | 2026-03-12 |
| `openssl-probe` | 0.2.2 | MIT OR Apache-2.0 | linked in the Linux binary | 2026-10-26 |
| `pem` | 3.0.6 | MIT | tests only (dev-dependency) | 2025-10-10 |
| `powerfmt` | 0.2.1 | MIT OR Apache-2.0 | tests only (dev-dependency) | 2026-10-05 |
| `rcgen` | 0.13.2 | MIT OR Apache-2.0 | tests only (dev-dependency) | 2024-12-20 |
| `ring` | 0.17.14 | Apache-2.0 AND ISC | linked in the Linux binary | 2025-03-11 |
| `rustc_version` | 0.4.1 | MIT OR Apache-2.0 | another system only (macOS, Windows, Android) | 2024-08-28 |
| `rustls` | 0.23.46 | Apache-2.0 OR ISC OR MIT | linked in the Linux binary | 2026-10-14 |
| `rustls-native-certs` | 0.8.5 | Apache-2.0 OR ISC OR MIT | linked in the Linux binary | 2026-10-13 |
| `rustls-pki-types` | 1.16.0 | MIT OR Apache-2.0 | linked in the Linux binary | 2026-11-10 |
| `rustls-platform-verifier` | 0.7.1 | MIT OR Apache-2.0 | linked in the Linux binary | 2026-09-24 |
| `rustls-platform-verifier-android` | 0.2.0 | MIT OR Apache-2.0 | another system only (macOS, Windows, Android) | 2026-09-24 |
| `rustls-webpki` | 0.103.17 | ISC | linked in the Linux binary | 2026-11-12 |
| `same-file` | 1.0.6 | Unlicense/MIT | another system only (macOS, Windows, Android) | 2020-01-11 |
| `schannel` | 0.1.30 | MIT | another system only (macOS, Windows, Android) | 2026-10-16 |
| `security-framework` | 3.7.0 | MIT OR Apache-2.0 | another system only (macOS, Windows, Android) | 2026-02-20 |
| `security-framework-sys` | 2.17.0 | MIT OR Apache-2.0 | another system only (macOS, Windows, Android) | 2026-02-20 |
| `semver` | 1.0.28 | MIT OR Apache-2.0 | another system only (macOS, Windows, Android) | 2026-04-04 |
| `shlex` | 2.0.1 | MIT OR Apache-2.0 | ring's build script (not in the binary) | 2026-05-17 |
| `simd_cesu8` | 1.2.0 | Apache-2.0 OR MIT | another system only (macOS, Windows, Android) | 2026-07-13 |
| `simdutf8` | 0.1.5 | MIT OR Apache-2.0 | another system only (macOS, Windows, Android) | 2024-09-22 |
| `subtle` | 2.6.1 | BSD-3-Clause | linked in the Linux binary | 2024-06-24 |
| `syn` | 2.0.119 | MIT OR Apache-2.0 | another system only (macOS, Windows, Android) | 2026-07-15 |
| `thiserror` | 2.0.21 | MIT OR Apache-2.0 | another system only (macOS, Windows, Android) | 2026-09-23 |
| `thiserror-impl` | 2.0.21 | MIT OR Apache-2.0 | another system only (macOS, Windows, Android) | 2026-09-23 |
| `time` | 0.3.55 | MIT OR Apache-2.0 | tests only (dev-dependency) | 2026-08-01 |
| `time-core` | 0.1.9 | MIT OR Apache-2.0 | tests only (dev-dependency) | 2026-06-12 |
| `untrusted` | 0.9.0 | ISC | linked in the Linux binary | 2021-07-13 |
| `walkdir` | 2.5.0 | Unlicense/MIT | another system only (macOS, Windows, Android) | 2024-03-01 |
| `wasi` | 0.11.1+wasi-snapshot-preview1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | another system only (macOS, Windows, Android) | 2025-06-10 |
| `webpki-root-certs` | 1.0.12 | CDLA-Permissive-2.0 | another system only (macOS, Windows, Android) | 2026-11-10 |
| `webpki-roots` | 1.0.12 | CDLA-Permissive-2.0 | linked in the Linux binary | 2026-11-10 |
| `winapi-util` | 0.1.11 | Unlicense OR MIT | another system only (macOS, Windows, Android) | 2025-09-07 |
| `windows-link` | 0.2.1 | MIT OR Apache-2.0 | another system only (macOS, Windows, Android) | 2025-10-06 |
| `windows-sys` | 0.52.0 | MIT OR Apache-2.0 | another system only (macOS, Windows, Android) | 2023-11-15 |
| `windows-sys` | 0.61.2 | MIT OR Apache-2.0 | another system only (macOS, Windows, Android) | 2025-10-06 |
| `windows-targets` | 0.52.6 | MIT OR Apache-2.0 | another system only (macOS, Windows, Android) | 2024-07-03 |
| `windows_aarch64_gnullvm` | 0.52.6 | MIT OR Apache-2.0 | another system only (macOS, Windows, Android) | 2024-07-03 |
| `windows_aarch64_msvc` | 0.52.6 | MIT OR Apache-2.0 | another system only (macOS, Windows, Android) | 2024-07-03 |
| `windows_i686_gnu` | 0.52.6 | MIT OR Apache-2.0 | another system only (macOS, Windows, Android) | 2024-07-03 |
| `windows_i686_gnullvm` | 0.52.6 | MIT OR Apache-2.0 | another system only (macOS, Windows, Android) | 2024-07-03 |
| `windows_i686_msvc` | 0.52.6 | MIT OR Apache-2.0 | another system only (macOS, Windows, Android) | 2024-07-03 |
| `windows_x86_64_gnu` | 0.52.6 | MIT OR Apache-2.0 | another system only (macOS, Windows, Android) | 2024-07-03 |
| `windows_x86_64_gnullvm` | 0.52.6 | MIT OR Apache-2.0 | another system only (macOS, Windows, Android) | 2024-07-03 |
| `windows_x86_64_msvc` | 0.52.6 | MIT OR Apache-2.0 | another system only (macOS, Windows, Android) | 2024-07-03 |
| `yasna` | 0.5.2 | MIT OR Apache-2.0 | tests only (dev-dependency) | 2023-04-06 |
| `zeroize` | 1.9.1 | Apache-2.0 OR MIT | linked in the Linux binary | 2026-10-06 |

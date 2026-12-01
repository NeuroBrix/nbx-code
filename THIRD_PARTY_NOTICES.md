# Third-party notices

NBX Code (the `nibux` binary) links the crates below, the TLS brick's (design page §34) and serde's. Each is under a
permissive licence; where a crate offers a choice, the licence NBX Code takes is named. Their copyright notices are
kept here, followed by the licence texts they ask to be carried. The full list of crates, with versions, those used
only on another system, by a build script or by the tests, is in [docs/third-party.md](docs/third-party.md).
NBX Code itself takes no file of these projects into its source (design page §2).

| crate | version | licence taken | copyright |
|---|---|---|---|
| `ring` | 0.17.14 | ISC (its own code) and Apache-2.0 (code from BoringSSL, OpenSSL and fiat-crypto) | Copyright 2015-2025 Brian Smith; Copyright Google Inc. and The BoringSSL Authors; Copyright The OpenSSL Project Authors; Copyright 2015-2020 the fiat-crypto authors |
| `rustls` | 0.23.46 | MIT (offered: Apache-2.0, ISC, MIT) | Copyright (c) 2016 Joseph Birr-Pixton |
| `rustls-webpki` | 0.103.17 | ISC | Copyright 2015 Brian Smith |
| `rustls-pki-types` | 1.16.0 | MIT (offered: MIT, Apache-2.0) | Copyright (c) 2023 Dirkjan Ochtman |
| `rustls-platform-verifier` | 0.7.1 | MIT (offered: MIT, Apache-2.0) | Copyright (c) 2022 1Password |
| `rustls-native-certs` (Linux) | 0.8.5 | MIT (offered: Apache-2.0, ISC, MIT) | Copyright (c) 2016 Joseph Birr-Pixton |
| `openssl-probe` (Linux) | 0.2.2 | MIT (offered: MIT, Apache-2.0) | Copyright (c) 2014 Alex Crichton |
| `webpki-roots` | 1.0.12 | CDLA-Permissive-2.0 (data: Mozilla's root certificates) | the rustls project; the certificates from Mozilla's CA Certificate Program |
| `untrusted` | 0.9.0 | ISC | Copyright 2015-2016 Brian Smith |
| `subtle` | 2.6.1 | BSD-3-Clause | Copyright (c) 2016-2017 Isis Agora Lovecruft, Henry de Valence; Copyright (c) 2016-2024 Isis Agora Lovecruft |
| `zeroize` | 1.9.1 | MIT (offered: Apache-2.0, MIT) | Copyright (c) 2018-2026 The RustCrypto Project Developers |
| `getrandom` | 0.2.17 | MIT (offered: MIT, Apache-2.0) | Copyright (c) 2018-2024 The rust-random Project Developers; Copyright (c) 2014 The Rust Project Developers |
| `libc` | 0.2.191 | MIT (offered: MIT, Apache-2.0) | Copyright (c) The Rust Project Developers |
| `log` | 0.4.35 | MIT (offered: MIT, Apache-2.0) | Copyright (c) 2014 The Rust Project Developers |
| `once_cell` | 1.21.4 | MIT (offered: MIT, Apache-2.0) | Aleksey Kladov and the once_cell contributors |
| `cfg-if` | 1.0.5 | MIT (offered: MIT, Apache-2.0) | Copyright (c) 2014 Alex Crichton |
| `security-framework`, `security-framework-sys` (macOS) | 3.7.0, 2.17.0 | MIT (offered: MIT, Apache-2.0) | Copyright (c) 2015 Steven Fackler |
| `core-foundation`, `core-foundation-sys` (macOS) | 0.10.1, 0.8.7 | MIT (offered: MIT, Apache-2.0) | Copyright (c) 2012-2013 Mozilla Foundation (The Servo Project Developers) |
| `bitflags` (macOS) | 2.13.2 | MIT (offered: MIT, Apache-2.0) | Copyright (c) 2014 The Rust Project Developers |
| `serde`, `serde_core`, `serde_derive` | 1.0.229 | MIT (offered: MIT, Apache-2.0) | Erick Tryzelaar, David Tolnay and the serde contributors |
| `serde_json` | 1.0.154 | MIT (offered: MIT, Apache-2.0) | Erick Tryzelaar, David Tolnay and the serde_json contributors |
| `itoa` | 1.0.19 | MIT (offered: MIT, Apache-2.0) | David Tolnay |
| `zmij` | 1.0.23 | MIT | David Tolnay |
| `memchr` | 2.8.3 | MIT (offered: Unlicense, MIT) | Copyright (c) 2015 Andrew Gallant |

## The MIT licence

Applies to the crates above taken under MIT, each with its copyright notice above.

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated
documentation files (the "Software"), to deal in the Software without restriction, including without limitation the
rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit
persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the
Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE
WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR
COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

## The ISC licence

Applies to `ring` (its own code), `rustls-webpki` and `untrusted`, each with its copyright notice above.

Permission to use, copy, modify, and/or distribute this software for any
purpose with or without fee is hereby granted, provided that the above
copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY
SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION
OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF OR IN
CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.

## The Apache License 2.0

Applies to the code of `ring` taken from BoringSSL, OpenSSL (files OpenSSL relicensed under Apache-2.0) and
fiat-crypto. Its text is NBX Code's own [LICENSE](LICENSE).

## The BSD 3-Clause licence (`subtle`)

Copyright (c) 2016-2017 Isis Agora Lovecruft, Henry de Valence. All rights reserved.
Copyright (c) 2016-2024 Isis Agora Lovecruft. All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

1. Redistributions of source code must retain the above copyright
notice, this list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright
notice, this list of conditions and the following disclaimer in the
documentation and/or other materials provided with the distribution.

3. Neither the name of the copyright holder nor the names of its
contributors may be used to endorse or promote products derived from
this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS
IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED
TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A
PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED
TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF
LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING
NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

## The Community Data License Agreement – Permissive 2.0 (`webpki-roots`)

# Community Data License Agreement - Permissive - Version 2.0

This is the Community Data License Agreement - Permissive, Version
2.0 (the "agreement"). Data Provider(s) and Data Recipient(s) agree
as follows:

## 1. Provision of the Data

1.1. A Data Recipient may use, modify, and share the Data made
available by Data Provider(s) under this agreement if that Data
Recipient follows the terms of this agreement.

1.2. This agreement does not impose any restriction on a Data
Recipient's use, modification, or sharing of any portions of the
Data that are in the public domain or that may be used, modified,
or shared under any other legal exception or limitation.

## 2. Conditions for Sharing Data

2.1. A Data Recipient may share Data, with or without modifications, so
long as the Data Recipient makes available the text of this agreement
with the shared Data.

## 3. No Restrictions on Results

3.1. This agreement does not impose any restriction or obligations
with respect to the use, modification, or sharing of Results.

## 4. No Warranty; Limitation of Liability

4.1. All Data Recipients receive the Data subject to the following
terms:

THE DATA IS PROVIDED ON AN "AS IS" BASIS, WITHOUT REPRESENTATIONS,
WARRANTIES OR CONDITIONS OF ANY KIND, EITHER EXPRESS OR IMPLIED
INCLUDING, WITHOUT LIMITATION, ANY WARRANTIES OR CONDITIONS OF TITLE,
NON-INFRINGEMENT, MERCHANTABILITY OR FITNESS FOR A PARTICULAR PURPOSE.

NO DATA PROVIDER SHALL HAVE ANY LIABILITY FOR ANY DIRECT, INDIRECT,
INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING
WITHOUT LIMITATION LOST PROFITS), HOWEVER CAUSED AND ON ANY THEORY OF
LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING
NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE DATA OR RESULTS,
EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGES.

## 5. Definitions

5.1. "Data" means the material received by a Data Recipient under
this agreement.

5.2. "Data Provider" means any person who is the source of Data
provided under this agreement and in reliance on a Data Recipient's
agreement to its terms.

5.3. "Data Recipient" means any person who receives Data directly
or indirectly from a Data Provider and agrees to the terms of this
agreement.

5.4. "Results" means any outcome obtained by computational analysis
of Data, including for example machine learning models and models'
insights.

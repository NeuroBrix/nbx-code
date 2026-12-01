# Contributing to NBX Code

## How the code is organised

NBX Code is a Rust workspace of small crates. Each crate has one responsibility and states its contract at the top of
its `lib.rs`: what it takes, what it gives, what it refuses by name. What decides is kept apart from what executes.
The dependencies are the Rust standard library, `serde` and `serde_json`; TLS is the one exception, in one crate,
`nibux-tls` (`rustls` with `ring`, `rustls-platform-verifier`, `webpki-roots`; design page §34). A new crate is a
design decision, discussed in an issue first, and its licence (transitive crates included) goes in
`docs/third-party.md` and `THIRD_PARTY_NOTICES.md`.

## Before a pull request

- `cargo test` and `cargo clippy --all-targets -- -D warnings` pass on your system.
- **A new rule comes with a test that fails without it.** Change the code the rule holds and see the test go red, then
  restore it.
- A change to the sandbox comes with an escape test: what it must refuse, and a control showing the same action
  succeeding without the sandbox.
- Nothing is cut or guessed in silence. A limit that ends a task ends it by name, with its numbers.

## Contributor Assignment Agreement

Before your first pull request is merged, you sign the [NeuroBrix Contributor Assignment
Agreement](https://github.com/NeuroBrix/neurobrix/blob/main/docs/legal/contributor-assignment-agreement.md), once for
every NeuroBrix project (neurobrix, nbxtensor, NBXGrammar, NBX Code, the hub).
- **What it does:** you assign the rights in your contribution to the owner of the NeuroBrix project (named in the
  NOTICE file) and its successors, and receive back a license to use your own contribution as you wish. The owner may
  license the projects under other terms. No trademark right is involved.
- **To sign:** post on your pull request the comment `I have read the NeuroBrix Contributor Assignment Agreement and I
  hereby sign it.` The `NeuroBrix CLA` check then passes.
- **For a company:** your employer signs the [entity
  agreement](https://github.com/NeuroBrix/neurobrix/blob/main/docs/legal/entity-contributor-assignment-agreement.md)
  first. Write to contact@neurobrix.org.

## License

NBX Code is published under the [Apache License 2.0](LICENSE).

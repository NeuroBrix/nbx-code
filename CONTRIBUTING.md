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
  restore it. The red is seen on your machine: a commit pushed is green (CI is not where a test is shown failing).
- A change to the sandbox comes with an escape test: what it must refuse, and a control showing the same action
  succeeding without the sandbox.
- Nothing is cut or guessed in silence. A limit that ends a task ends it by name, with its numbers.
- **A flaky test is fixed the same day, or quarantined:** `#[ignore = "flaky: <issue link>"]`, with an issue that
  says what fails and how often. It is never left to pass on a retry.
- Push your commits together, then ask once for a new review: each push to a pull request starts its checks again.

## CI

CI (`.github/workflows/ci.yml`) runs on a pull request, on `main`, on a tag and when started by hand, never on a push
to another branch. A newer run of the same pull request or branch cancels the older one; a tag's run and a release
run (`release.yml`) are never cancelled. Automated review skips draft pull requests (`.coderabbit.yaml`).

## Releases

Changes land on `main` and wait under the next version's section of `CHANGELOG.md`, marked `(unreleased)`. There is
no release per change: the next version is the next patch (0.1.x), made of every change waiting, once CI is green and
the release is validated. A patch ships alone, sooner, only for an urgent fix: someone blocked with no workaround, a
security issue, lost data, a regression of the last release, or an install that does not work. A new minor version is
a decision of the project's maintainers.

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

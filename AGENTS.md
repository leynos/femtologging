# Assistant Instructions

## Code Style and Structure

- **Code is for humans.** Write your code with clarity and empathy—assume a
  tired teammate will need to debug it at 3 a.m.
- **Comment *why*, not *what*.** Explain assumptions, edge cases, trade-offs, or
  complexity. Don't echo the obvious.
- **Clarity over cleverness.** Be concise, but favour explicit over terse or
  obscure idioms. Prefer code that's easy to follow.
- **Use functions and composition.** Avoid repetition by extracting reusable
  logic. Prefer generators or comprehensions, and declarative code to
  imperative repetition when readable.
- **Small, meaningful functions.** Functions must be small, clear in purpose,
  single responsibility, and obey command/query segregation.
- **Clear commit messages.** Commit messages should be descriptive, explaining
  what was changed and why.
- **Name things precisely.** Use clear, descriptive variable and function names.
  For booleans, prefer names with `is`, `has`, or `should`.
- **Structure logically.** Each file should encapsulate a coherent module. Group
  related code (e.g., models + utilities + fixtures) close together.
- **Group by feature, not layer.** Colocate views, logic, fixtures, and helpers
  related to a domain concept rather than splitting by type.
- **Use consistent spelling and grammar.** Comments must use en-GB-oxendict
  ("-ize" / "-yse" / "-our") spelling and grammar, with the exception of
  references to external APIs. Markdown spelling is enforced by the `typos`
  checker through `make markdownlint`; see the
  [Developers Guide](docs/developers-guide.md#typos-spelling-checker) for the
  pinned version and how to regenerate `typos.toml`.
- **Illustrate with clear examples.** Function documentation must include
  clear examples demonstrating the usage and outcome of the function. Test
  documentation should omit examples where the example serves only to reiterate
  the test logic.
- **Keep file size manageable.** No single code file may be longer than 400
  lines. Long switch statements or dispatch tables should be broken up by
  feature and constituents colocated with targets. Large blocks of test data
  should be moved to external data files. A file vendored byte for byte from an
  upstream, such as `scripts/uv_gate.py`, is exempt, because splitting it would
  break its canonical digest.

## Documentation Maintenance

- **Reference:** Use the markdown files within the `docs/` directory as a
  knowledge base and source of truth for project requirements, dependency
  choices, and architectural decisions.
- **Update:** When new decisions are made, requirements change, libraries are
  added/removed, or architectural patterns evolve, **proactively update** the
  relevant file(s) in the `docs/` directory to reflect the latest state.
  **Ensure the documentation remains accurate and current.**
- Documentation must use en-GB-oxendict ("-ize" / "-yse" / "-our") spelling
  and grammar. (EXCEPTION: the naming of the "LICENSE" file, which is to be
  left unchanged for community consistency.)

## Change Quality & Committing

- **Atomicity:** Aim for small, focused, atomic changes. Each change (and
  subsequent commit) should represent a single logical unit of work.
- **Quality Gates:** Before considering a change complete or proposing a commit,
  ensure it meets the following criteria:
  - New functionality or changes in behaviour are fully validated by relevant
    unittests and behavioural tests.
  - Where a bug is being fixed, a unittest has been provided demonstrating the
    behaviour being corrected both to validate the fix and to guard against
    regression.
  - Passes all relevant unit and behavioural tests according to the guidelines
    above.
  - Passes lint checks
  - Adheres to formatting standards tested using a formatting validator.
  - Passes static type checking (run `make typecheck` to verify)
- **Committing:**
  - Only changes that meet all the quality gates above should be committed.
  - Write clear, descriptive commit messages summarizing the change, following
    these formatting guidelines:
    - **Imperative Mood:** Use the imperative mood in the subject line (e.g.,
      "Fix bug", "Add feature" instead of "Fixed bug", "Added feature").
    - **Subject Line:** The first line should be a concise summary of the change
      (ideally 50 characters or less).
    - **Body:** Separate the subject from the body with a blank line. Subsequent
      lines should explain the *what* and *why* of the change in more detail,
      including rationale, goals, and scope. Wrap the body at 72 characters.
    - **Formatting:** Use Markdown for any formatted text (like bullet points or
      code snippets) within the commit message body.
  - Do not commit changes that fail any of the quality gates.

## Refactoring Heuristics & Workflow

- **Recognizing Refactoring Needs:** Regularly assess the codebase for potential
  refactoring opportunities. Consider refactoring when you observe:
  - **Long Methods/Functions:** Functions or methods that are excessively long
    or try to do too many things.
  - **Duplicated Code:** Identical or very similar code blocks appearing in
    multiple places.
  - **Complex Conditionals:** Deeply nested or overly complex `if`/`else` or
    `switch` statements (high cyclomatic complexity).
  - **Large Code Blocks for Single Values:** Significant chunks of logic
    dedicated solely to calculating or deriving a single value.
  - **Primitive Obsession / Data Clumps:** Groups of simple variables (strings,
    numbers, booleans) that are frequently passed around together, often
    indicating a missing class or object structure.
  - **Excessive Parameters:** Functions or methods requiring a very long list of
    parameters.
  - **Feature Envy:** Methods that seem more interested in the data of another
    class/object than their own.
  - **Shotgun Surgery:** A single change requiring small modifications in many
    different classes or functions.
- **Post-Commit Review:** After committing a functional change or bug fix (that
  meets all quality gates), review the changed code and surrounding areas using
  the heuristics above.
- **Separate Atomic Refactors:** If refactoring is deemed necessary:
  - Perform the refactoring as a **separate, atomic commit** *after* the
    functional change commit.
  - Ensure the refactoring adheres to the testing guidelines (behavioural tests
    pass before and after, unit tests added for new units).
  - Ensure the refactoring commit itself passes all quality gates.

## Rust-specific Guidance

This repository is written in Rust and uses Cargo for building and dependency
management. Contributors should follow these best practices when working on the
project:

- Run `make fmt`, `make lint`, `make typecheck`, and `make test` before
  committing. These targets wrap `cargo fmt`, `cargo clippy`, type checking with
  `ty`, and `cargo test` with the appropriate flags.
- The development build standard needs the pinned toolchain and, on Linux,
  `mold`. Every Cargo-building target depends on `make check-build-tools`,
  which names the missing prerequisite; `make install-build-tools` installs it.
- Clippy warnings MUST be disallowed.
- Fix any warnings emitted during tests in the code itself rather than
  silencing them.
- Where a function is too long, extract meaningfully named helper functions
  adhering to separation of concerns and CQRS.
- Where a function has too many parameters, group related parameters in
  meaningfully named structs.
- Where a function is returning a large error consider using `Arc` to reduce the
  amount of data returned.
- Write unit and behavioural tests for new functionality. Run both before and
  after making any change.
- Every module **must** begin with a module level (`//!`) comment explaining the
  module's purpose and utility.
- Document public APIs using Rustdoc comments (`///`) so documentation can be
  generated with cargo doc.
- Prefer immutable data and avoid unnecessary `mut` bindings.
- Handle errors with the `Result` type instead of panicking where feasible.
- Use explicit version ranges in `Cargo.toml` and keep dependencies up-to-date.
- Avoid `unsafe` code unless absolutely necessary and document any usage
  clearly.
- Place function attributes **after** doc comments.
- Do not use `return` in single-line functions.
- Use predicate functions for conditional criteria with more than two branches.
- Lints must not be silenced except as a **last resort**.
- Lint rule suppressions must be tightly scoped and include a clear reason.
- Prefer `expect` over `allow`.
- Use `rstest` fixtures for shared setup.
- Replace duplicated tests with `#[rstest(...)]` parameterized cases.
- Prefer `mockall` for mocks/stubs.
- Prefer `.expect()` over `.unwrap()`.
- Use `concat!()` to combine long string literals rather than escaping newlines
  with a backslash.
- Never read or mutate the process environment ambiently. `std::env::var`,
  `var_os`, `vars`, `vars_os`, `set_var`, and `remove_var` are disallowed by
  Clippy; inject the value, a reader closure, or an environment trait instead,
  and build a child process's environment explicitly. `Command::env` alone
  keeps the parent's environment, so where an inherited variable could change
  the outcome, call `Command::env_clear` first and add back only what the child
  needs, `PATH` included. See
  [docs/adrs/adr-0006-environment-seam-taxonomy.md](docs/adrs/adr-0006-environment-seam-taxonomy.md).
- **No cold compilation in tests.** A running test must never pay for a cold
  dependency build. If a test starts its own Cargo or compiler build (through
  `trybuild`, for example), a warm-up step must fill the target directory that
  build uses before the timed suite starts, with that build's own features,
  compiler flags, target and profile. Add the test to the repository's warm-up
  step, or create one if there is none. Do not raise a timeout, add a retry or
  rerun the suite to get past a cold build.
- **No online Cargo installations in tests.** Tests must not run `cargo install`
  or `cargo binstall` against a registry or any other network source, nor
  download tools or crates in any other way. Install the tools a test needs
  before the suite, at a pinned version, and run nested Cargo commands with
  `--offline` against dependencies that `cargo fetch --locked` has already
  fetched. Tests of installation logic must use a stand-in for the installer.

### Dependency Management

- **Mandate caret requirements for all dependencies.** All crate versions
  specified in `Cargo.toml` must use SemVer-compatible caret requirements (e.g.,
  `some-crate = "1.2.3"`). This is Cargo's default and allows for safe,
  non-breaking updates to minor and patch versions while preventing breaking
  changes from new major versions. This approach is critical for ensuring build
  stability and reproducibility.
- **Prohibit unstable version specifiers.** The use of wildcard (`*`) or
  open-ended inequality (`>=`) version requirements is strictly forbidden, as
  they introduce unacceptable risk and unpredictability. Tilde requirements
  (`~`) should only be used where a dependency must be locked to patch-level
  updates for a specific, documented reason.

### Error Handling

- **Prefer semantic error enums.** Use domain-specific enums to model
  recoverable errors. Derive `std::error::Error` using `thiserror`. Implement
  `From<DomainError> for PyErr` to allow automatic conversion to Python
  exceptions via `PyResult<T>`.
- **Define and export Python exceptions.** Use `create_exception!` to define
  module-level Python exception types. Map domain errors to these using
  `From<DomainError> for PyErr`. Prefer built-in Python exceptions where
  appropriate; otherwise define and expose custom exceptions for
  domain-specific cases.
- **Avoid opaque error types in public APIs.** Do not expose `anyhow::Error`,
  `eyre::Report`, or similar from PyO3 functions. Use these only in binary
  crates or application-level code. Convert to domain enums before returning
  from any `#[pyfunction]` or `#[pymethod]`.
- **Return `PyResult<T>` from exposed functions.** Ensure all exposed functions
  return `PyResult<T>` or `Result<T, E>` with a `From<E> for PyErr`
  implementation. Export exception classes from the module for explicit
  Python-side error handling.
- **Preserve error context for debugging.** Where necessary, use
  `pyerr.set_cause(py, Some(inner_pyerr))` to attach a cause to a raised
  exception. This enables chained tracebacks in Python.
- **Use structured Python exceptions only when required.** If additional data
  must be exposed in exceptions, define `#[pyclass(extends=PyException)]` types
  and expose relevant fields using `#[pyo3(get)]`. Avoid unnecessary complexity.
- **Prevent panics across the FFI boundary.** Ensure Rust panics do not cross
  into Python. Handle all expected failures using error returns. Treat any
  panic as a logic bug to be resolved internally.

## Python Development Guidelines

For Python development, refer to the detailed guidelines in the `.rules/`
directory:

- [Python Code Style Guidelines](.rules/python-00.md) — Core Python style
  conventions
- [Python Context Managers](.rules/python-context-managers.md) — Best
  practices for context managers
- [Python Exception Design](.rules/python-exception-design-raising-handling-and-logging.md)
  — Exception hierarchies, raising, handling, and logging conventions
- [Python Generators](.rules/python-generators.md) — Generator and iterator
  patterns
- [Python Project Configuration](.rules/python-pyproject.md) — pyproject.toml
  and packaging
- [Python Return Patterns](.rules/python-return.md) — Function return
  conventions
- [Python Typing](.rules/python-typing.md) — Type annotation best practices

### Python lint and dead-code gate

`make lint` runs five Python stages in order: Ruff, `interrogate` for docstring
coverage, Pylint (on managed PyPy 3.12), `df12-python-lints` with its companion
`ambrleaks` snapshot scanner, and a strict Skylos production dead-code gate. See
[Python linting](docs/developers-guide.md#python-linting) for the full
pipeline and pin details, recorded in
[ADR-0005](docs/adrs/adr-0005-four-tier-python-lint-architecture.md).

Suppressions must carry reasons; prefer `# ruff: ignore[CODE] reason` over an
unexplained `# noqa`-style suppression.

Skylos exceptions are only for verified false positives, after investigating
every finding and removing genuine dead code. Prefer a typed
`[[tool.skylos.dead_code.entrypoints]]` rule in `pyproject.toml` for implicit
runtime callers. Only when an entry-point rule cannot describe the boundary,
record a named exception with
`make skylos-allow SYMBOL=<symbol> REASON="<reason>"` — use `SYMBOL`, not
`NAME` (WSL may inject `NAME` with the host name), and both values must be
non-whitespace.

Skylos runs as the installed `df12-skylos` command from df12-python-lints,
which is tested there; this repository keeps only its configuration
(`[tool.df12_skylos]`, `[tool.skylos]`) and recorded exceptions. Contract tests
pin the lint tier order through the pinned `makeutil` Makefile parser.

## Markdown Guidance

- Validate Markdown files using `make markdownlint`.
- Run `make fmt` after any documentation changes to format all Markdown
  files and fix table markup.
- Validate Mermaid diagrams in Markdown files by running `make nixie`.
- Markdown paragraphs and bullet points must be wrapped at 80 columns.
- Code blocks must be wrapped at 120 columns.
- Tables and headings must not be wrapped.
- Use dashes (`-`) for list bullets.
- Use GitHub-flavoured Markdown footnotes (`[^1]`) for references and
  footnotes.

<!-- typos-config-builder:agents-md:start -->

## Spelling

- `make spelling` runs the pinned `typos-config-builder gate`, which
  regenerates `typos.toml` from the shared en-GB-oxendict dictionary and
  `typos.local.toml`, then checks spelling and the shared phrase corrections.
- `typos.toml` is generated: never edit it by hand. Put narrow
  repository-specific exceptions in `typos.local.toml`, as exact or full-line
  patterns rather than bare accepted words.
- When `make spelling` changes `typos.toml`, commit the regenerated file. If
  the change is unrelated to your work, commit it in a separate base pull
  request and stack your branch on it, so each review diff stays focused.

<!-- typos-config-builder:agents-md:end -->

The block between those markers is copied verbatim from the release the
repository pins, so its wording is not ours to edit. That includes its
second-person phrasing, which is exempt from the pronoun rule in
[docs/documentation-style-guide.md](docs/documentation-style-guide.md); the
rest of this file is not.

## Key Takeaway

These practices help maintain a high-quality codebase and facilitate
collaboration.

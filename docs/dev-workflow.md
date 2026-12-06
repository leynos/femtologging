# Development Workflow

This project uses a `Makefile` to keep routine development tasks consistent
across Python and Rust code.

## Commands

- `make fmt` – format Python, Rust and Markdown sources.

- `make check-fmt` – verify formatting without modifying files.

- `make lint` – run the pinned Ruff checker and `cargo clippy` with
  `PYO3_USE_ABI3_FORWARD_COMPATIBILITY=0`.

- `make check-lock` – verify that `uv.lock` matches `pyproject.toml`, is
  tracked by Git and is not ignored.

- `make typecheck` – run the pinned `ty` command

  ```shell
  ty check --python ./.venv
  ```

  This target depends on `make build`. The explicit Python path selects the
  project virtual environment. The release is pinned by the Makefile; use this
  target rather than an independently installed `ty` version.

- `make build` – install the locked development group and build the extension
  with `maturin develop --features python,test-util`. Property-test modules
  import Hypothesis at collection time, so run this target before
  `uv run --locked pytest`; `make test` already depends on it.

- `make check-api-boundary` – build the extension, then build a release wheel
  from the production maturin configuration and compile three default-feature
  Rust probes to prove the test-only seams stay absent. See
  [Maturin build features](developers-guide.md#maturin-build-features). This
  suite is excluded from default pytest collection, and therefore from
  `make test` and the CI coverage run, because it builds its own wheel rather
  than exercising the development extension.

- `make release` – build the extension with optimizations.

- `make clean` – remove build artefacts.

- `make tools` – verify required commands like `uv`, `ty`, `cargo` and
  `rustfmt` are installed.

- `make test` – run formatting checks, clippy, cargo tests and pytest. This
  target depends on `make build`.

- `make markdownlint` – lint Markdown files.

- `make nixie` – validate Mermaid diagrams embedded in Markdown.

- `make help` – list available targets.

## CI compatibility matrix

Pull-request CI uses a Python-version matrix in `.github/workflows/ci.yml`:

- Required lane: Python `3.12`, on Ubicloud. It owns the required coverage run.
- Further lanes: Python `3.13`, `3.14` and `3.15`, on GitHub-hosted
  `ubuntu-latest`. They are not required checks, and 3.15 is a general
  availability release like the others.

All lanes run the same gates: `make check-fmt`, `make lint`, `make spelling`,
`make typecheck`, and pytest with coverage. The Python `3.12` lane alone also
runs the default and `log-compat` Cargo test lanes, because they do not depend
on the interpreter, and `make check-api-boundary`, because that target builds
and inspects its own release wheel.

Every lane installs from the same universal `uv.lock`, and no lane enables
prereleases. See
[Python lockfile policy](developers-guide.md#python-lockfile-policy) for the
lock update and prerelease procedure.

Ruff is pinned in the root `Makefile` with `RUFF_VERSION`; the `RUFF` variable
uses `uvx ruff==$(RUFF_VERSION)` so formatting and linting use the same Ruff
release locally and in CI. The CI workflow installs `uv` and `ty`, then relies
on the Makefile targets to resolve the pinned Ruff version. Do not add a
separate hard-coded Ruff installation to CI; update `RUFF_VERSION` in the
Makefile when the project intentionally changes Ruff versions.

ABI3 forward compatibility is disabled to simplify building for the currently
supported Python versions. Producing a library that worked across multiple
Python releases proved problematic; therefore,
`PYO3_USE_ABI3_FORWARD_COMPATIBILITY=0` is set both locally and in CI.

These targets ensure style, type safety and correctness across the project.

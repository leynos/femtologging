# femtobench

The benchmark harness for comparing Python logging libraries against
femtologging. It is repository tooling, not part of the published
`femtologging` wheel: it is absent from Maturin's `python-packages`, has no
runtime dependency of its own, and is never built into a distribution.

This directory is a **skeleton**. It establishes where the harness lives, how a
contributor runs it, and where its results will go. It measures nothing. The
adapter layer, result schema, timing engine, comparison reporting, and
benchmark CI arrive in roadmap tasks 6.1.2 to 6.1.5; until then, no command
here produces a performance figure, and a passing smoke run is evidence of
packaging and dispatch only.

## Run the smoke stub

From the repository root, after the normal development setup (`make build`):

```bash
uv run python -m benchmarks.femtobench.runner --smoke
```

It prints one line and exits 0:

```text
femtobench smoke: stub passed (no measurements)
```

This command selects the **root** uv project and its `uv.lock`, because the
stub has no external runtime requirement. That is deliberate: the root
acceptance command must work from a fresh checkout without preparing a second
environment.

`--help` prints usage and exits 0. No arguments and unknown options are usage
errors: they exit 2, explain themselves on standard error, and run no case.

## The benchmark project

`benchmarks/` is a separate, private uv application project with its own
`uv.lock`. It is not a uv workspace member, so competitor pins never constrain
the root project's resolution.

`tool.uv.package = false` marks the project as unbuilt: there is no
`[build-system]` table and nothing is installed into the environment. Its
runtime dependency list is empty.

External competitors live in an opt-in dependency group rather than in
`project.dependencies`, so preparing them is an explicit choice:

```bash
uv lock --project benchmarks                      # regenerate the benchmark lock
uv lock --project benchmarks --check              # verify it matches the manifest
uv sync --project benchmarks --locked --group competitors --python 3.12
uv run --project benchmarks --locked python -m benchmarks.femtobench.runner --smoke
```

The last command checks the **separate** benchmark environment and lock. It is
a different boundary from the root command above and is not a substitute for it.

### Competitor pins

| Distribution  | Pin     | Role                                  |
| ------------- | ------- | ------------------------------------- |
| `picologging` | `0.9.3` | C++-backed drop-in comparison         |
| `loguru`      | `0.8.0` | Idiomatic and enqueue-mode comparison |

Verify an installation rather than only the resolution. With the group
selected, the installed distributions report their own versions:

```bash
uv run --project benchmarks --locked --group competitors --python 3.12 \
  python -c 'import picologging, loguru; from importlib.metadata import \
version; print(version("picologging"), version("loguru"))'
```

The expected standard output is `0.9.3 0.8.0`.

### Case matrix reservation

The standard library `logging` module is not a distribution: it ships with the
interpreter. Its rows are therefore identified by the Python implementation and
full interpreter version, never by a package pin, and it is never entered in
`uv.lock` or the competitors group. Two rows are reserved but not implemented:

| Family    | Mode                             | Status        |
| --------- | -------------------------------- | ------------- |
| `logging` | Synchronous direct handler       | Unimplemented |
| `logging` | `QueueHandler` + `QueueListener` | Unimplemented |

Full runtime metadata capture, including interpreter identity, belongs to
roadmap task 6.1.2. This skeleton records only the ownership rule: the
interpreter identifies the standard library row.

No comparator runs yet. The reserve marks where the standard library rows will
appear; it is not a claim that a comparison exists.

## Results

Generated benchmark results will live under `benchmarks/results/`. Everything
in that directory is ignored by Git except its `.gitkeep` placeholder, so
results stay local to the measuring host and are never committed as source. The
smoke command writes no result artefact.

## Scope

This directory implements only roadmap item 6.1.1. The result schema (6.1.2),
adapters and the fairness contract (6.1.3), timing and comparison (6.1.4), and
the benchmark Make targets and CI jobs (6.1.5) remain future work. See
[benchmarking-and-optimization-design.md](../docs/benchmarking-and-optimization-design.md)
for the design those steps implement.

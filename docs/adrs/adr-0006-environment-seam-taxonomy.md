# Architectural decision record (ADR) 0006: environment seam taxonomy

## Status

Accepted — 2026-09-06: ban ambient process-environment access in the Rust
extension, enforce it with Clippy, and require an injected seam in its place.

## Date

2026-09-06

## Context and problem statement

The Rust extension reads no process environment variable today. Nothing in
`rust_extension/src`, `rust_extension/tests`, or `rust_extension/benches` calls
`std::env::var`, `var_os`, `vars`, `vars_os`, `set_var`, or `remove_var`. That
is a property worth keeping rather than an accident worth leaving unguarded.

The property matters most for the test suite. A test that mutates the parent
process environment mutates it for every other test in the same process, so a
suite containing one such test has to serialize around it. `make test` already
runs Cargo with `--test-threads=$(TEST_THREADS)`, defaulting to one thread, and
the crate carries `serial_test` for the tests that coordinate the global
logging manager and the Python interpreter. Adding environment mutation to that
list would add a second, unrelated reason to serialize and would make restoring
parallel execution harder later. Ambient reads have the mirror-image problem: a
value the caller cannot supply is a value the test cannot vary.

`leynos/netsuke` solved this with a Clippy `disallowed-methods` policy plus a
stated taxonomy of injection shapes, recorded in its ADR 008. Adopting the same
policy here keeps the two repositories reviewable against one yardstick.

Two related pieces of lint work are still open: issue #420 aligns the crate's
whole lint baseline with Netsuke's, and issue #421 centralizes the feature-lane
matrix and adds rustdoc. This ADR depends on the narrow parts of both — a
`deny` severity and a lint that reaches test code — and this decision installs
those parts directly rather than waiting.

## Decision

Ban ambient process-environment access in the Rust extension and choose an
injection shape by the size of the boundary.

### Enforcement

`rust_extension/clippy.toml` disallows all six methods. Each entry carries the
remedy, because Clippy prints the reason in the diagnostic:

| Method                 | Reason printed                  |
| ---------------------- | ------------------------------- |
| `std::env::var`        | inject an environment reader    |
| `std::env::var_os`     | inject an environment reader    |
| `std::env::vars`       | inject an environment reader    |
| `std::env::vars_os`    | inject an environment reader    |
| `std::env::set_var`    | use a stub environment in tests |
| `std::env::remove_var` | use a stub environment in tests |

`rust_extension/Cargo.toml` denies `clippy::disallowed_methods` in its
`[lints.clippy]` table, so the severity travels with the crate rather than
living in one Clippy invocation.

The `lint-env-policy` Make target then runs that lint over the whole crate, one
Cargo invocation per feature selection:

```make
ENV_POLICY_FEATURE_LANES ?= none extension-module python test-util log-compat tracing-compat all
ENV_POLICY_CARGO_ARGS ?= --all-targets
ENV_POLICY_LINT_ARGS ?= -A clippy::all -D clippy::disallowed_methods
```

`--all-targets` reaches integration tests and benches. The lane list is what
reaches every feature arm. `none` maps to `--no-default-features`, `all` maps to
`--all-features`, and every other entry maps to
`--no-default-features --features <name>`, so a named lane enables exactly one
feature and nothing else. `--all-features` alone would never compile a
`#[cfg(not(feature = ...))]` block, and the crate has such blocks; `none` and
`all` between them compile both arms of every single-feature gate, and each
named lane compiles that feature's code with the others absent. Intermediate
combinations are not linted, which is a deliberate limit: the policy bans a
call outright rather than under a condition, so a violation cannot be reachable
only under a combination and not under a lane that enables the feature it sits
behind.

The lanes are walked by `scripts/lint_rust_lanes.py`, not by a shell loop in
the Makefile. This is the second attempt at that walk and the reason for the
change is worth recording. The first attempt was a `for` loop in the recipe,
and a shell `for` loop reports the status of its last command, so a rejection
in any earlier lane was discarded and the target exited 0. Only the `all` lane
could fail it, which is the wrong one: `none` is the only lane that compiles a
`#[cfg(not(feature = ...))]` block and it runs first. The gate did not gate. A
`|| exit 1` guard on each call fixes it, but that guard is one character short
of absent, invisible in review, and its loss looks exactly like success.

Moving the walk into a script per the estate's scripting standards makes the
failure path ordinary code with ordinary tests:
`scripts/tests/test_lint_rust_lanes.py` covers a failing first lane, a failing
last lane, and the all-pass case with `cmd-mox` shimming `cargo`, so no Rust is
compiled to exercise them. The script stops at the first failing lane and names
it, so the log ends at the lane a contributor has to reproduce. `make lint`
runs those tests before it trusts the driver.

`-A clippy::all` keeps the policy lane focused on its contract. The ordinary
`lint-rust` matrix separately denies all warnings with `--all-targets` in the
`none`, single-feature, and `all` lanes. Test and benchmark warnings therefore
remain build failures while the focused policy lane continues to prove its
diagnostic contract.

### Seam selection

Choose the lightest shape the boundary justifies:

- **An explicit value**, for one-off configuration. The caller passes the
  resolved value as an argument. Nothing behind the boundary knows the value
  came from an environment variable.
- **A narrow reader closure**, for a small reusable boundary. The module owns a
  private function taking an `FnOnce(&str) -> Result<String, env::VarError>`
  (or the `OsString`-typed equivalent) instead of reading the process itself.
- **A shared environment trait**, only when several variables and several tests
  justify one. A trait for a single-variable, single-caller site recreates the
  ambient coupling the seam exists to remove, one layer down.

A direct read is permitted only at a genuine executable composition root, and
only under an item-scoped attribute:

```rust,no_run
#[expect(clippy::disallowed_methods, reason = "composition root: <what and why>")]
```

`allow` is not an alternative anywhere, and a source scan enforces that: no
Rust source may allow `clippy::disallowed_methods`, `clippy::all`, or
`warnings`, inner or outer. A crate-level `#![allow(...)]` is the dangerous
shape, because it disables the policy for a whole crate while the Clippy
configuration, the manifest severity, the lane list and the compiled fixture
all stay exactly as they are, and `clippy::allow_attributes` does not fire on
inner attributes. Measured: with that one line added and a real `std::env::var`
call beneath it, every other contract stayed green and the policy lane exited 0.

`expect` rather than `allow` is deliberate. The expectation goes unfulfilled,
and therefore warns, once the site is migrated, so the backlog removes itself
instead of rotting.

The Rust extension is loaded as a Python extension module and has no `main`, so
it has no composition root of its own. It has one all the same, in the tests:
the point where a child process's environment is built. The isolated test
runner obtains the executable with `current_exe()` before clearing the child
environment, so it does not read `PATH` to locate the child. The one sanctioned
ambient read is Cargo's dynamic-library search path: `LD_LIBRARY_PATH` on Linux,
`DYLD_FALLBACK_LIBRARY_PATH` on macOS, or `PATH` on Windows. The runner
supplies it so a cleared child can load the same Python shared library as its
parent. Tests may forward that value, under an item-scoped expectation, to the
isolated child; they must still clear every other inherited variable.

The exception is narrow on purpose. It covers only the platform-specific loader
path the cleared environment cannot supply. Every other variable the child
needs is set explicitly, and reading a different variable would require a
separate decision. Although the loader variable is named `PATH` on Windows, the
test executable has already been obtained through `current_exe()`. The loader
path is set explicitly for the child, so a cleared environment does not need
any other inherited value. `option_env!` is not a way around the rule: it
resolves at compile time and would bake in the building machine's environment.

### Tests

A test never mutates the parent process environment, and never reads it
ambiently either. Where a test needs a child process to see a variable, it
builds the child's environment explicitly rather than setting the variable in
the harness and letting the child inherit it. `tests/env_access_policy.rs`
holds itself to this: its `clippy-driver` probe clears the environment and adds
back only `CLIPPY_CONF_DIR` and `PATH`, so the diagnostics it counts cannot be
perturbed by an inherited `RUSTFLAGS`, `CLIPPY_ARGS`, or a `CLIPPY_CONF_DIR`
pointing at another configuration. `Command::env` alone leaves the parent's
environment in place, so a test whose outcome could depend on an inherited
variable calls `Command::env_clear` first and then adds back every variable the
child legitimately needs, `PATH` included. Where a test needs the code under
test to observe a value, it supplies that value through the seam.

Serialization is not an accepted substitute. A `#[serial]` attribute or a
reduced `TEST_THREADS` value stays only where a genuine structural reason
demands it, such as the process-global logging manager or the Python
interpreter state, and never as compensation for environment mutation.

### Scope

This ADR governs `rust_extension` only. The Python package's configuration
access is governed by the Python architecture and its own lint stack.

## Consequences

- A contributor who reaches for `std::env` gets a build failure naming the
  remedy, in every feature lane and every target kind.
- `rust_extension/tests/env_access_policy.rs` fails if any of the six entries
  leaves `clippy.toml` or if the manifest stops denying the lint. It also
  compiles `tests/fixtures/env_policy_probe.rs` through `clippy-driver` under
  this crate's `clippy.toml` and checks that all six methods are rejected, that
  each diagnostic carries the remedy this ADR promises, and that the
  composition-root `expect` suppresses exactly one call. Each of its assertions
  records the mutation that proved it.
- `tests/test_env_access_policy_contract.py` fails if the policy lane stops
  covering every target and feature, if the recipe stops passing its inputs, if
  the lane list drifts behind the feature list, or if the lane drops out of
  `make lint`. The failure path is held at two levels: the driver's own unit
  tests, and a contract that runs the real `make lint-env-policy` with a
  failing lane ahead of a passing one. Because that contract puts a recording
  fake `cargo` first on `PATH`, it can require the target to fail, and to stop,
  at the rejected lane without waiting on Cargo's package-cache lock; see the
  addendum below.
- Adding a new environment-dependent boundary means choosing among three named
  shapes, so a reviewer can reject one that is heavier or lighter than the
  call-site count warrants.
- The suite keeps only the serialization it structurally needs, leaving the
  route to parallel test execution open.
- The contract test embeds the three checked-in configuration files with
  `include_str!`, which resolves relative to the test source at compile time
  and so reaches the `Makefile` above `CARGO_MANIFEST_DIR` without any runtime
  filesystem access. Whitaker's `no_std_fs_operations` therefore never fires
  and the crate needs no `dylint.toml` exclusion, while moving or deleting one
  of the three files becomes a compile error rather than a runtime failure.

## Alternatives considered

- **Documenting the rule without enforcing it.** Rejected: the property being
  preserved is the absence of something, and prose cannot detect the first
  reintroduction. The audit that found the zero-state would have to be repeated
  by hand on every change.
- **A single shared environment trait for every boundary.** Rejected for the
  same reason Netsuke rejected it: indirection with no matching test-surface
  benefit at single-variable sites.
- **Allowing environment mutation in tests behind `#[serial]`.** Rejected: it
  trades a compile-time guarantee for a convention that only holds while every
  future author remembers it, and it entrenches serialization the suite is
  trying to shed.
- **Waiting for issues #420 and #421.** Rejected: the zero-state is guarded
  cheaply now, and both issues subsume this configuration rather than
  conflicting with it.

## References

- Netsuke seam taxonomy:
  <https://github.com/leynos/netsuke/blob/main/docs/adr-008-environment-seam-taxonomy.md>
- Netsuke Clippy configuration:
  <https://github.com/leynos/netsuke/blob/main/clippy.toml>
- Contract test: `rust_extension/tests/env_access_policy.rs`

## Addendum: what the parsed scan refuses (2026-09-18)

The decision above stands unchanged: `allow` is not an alternative anywhere,
and a source scan enforces it. What changed is the scan. It parses every Rust
source and walks every attribute rather than searching the text line by line,
because a scan that reads lines can be walked past in at least six ways, each
of which was measured. This addendum records the enforcement as it now stands.
It narrows nothing the accepted decision permits; it closes routes around it.

**The protected set is the group, not one lint.** No source may suppress
`clippy::disallowed_methods`, the `clippy::style` group that contains it, the
wider `clippy::all`, or `warnings`. Naming the lint is not required to silence
it, which is why the scan parses rather than searches. Measured against Clippy
0.1.98, each on a probe reporting one diagnostic without an attribute:
`#![allow(clippy::style)]` and `#![allow(clippy::all)]` each reduce it to none,
as does `#![cfg_attr(all(), allow(clippy::disallowed_methods))]`, which Clippy
honours, `clippy::allow_attributes` does not report, and a scan looking for a
line that begins with an attribute cannot see. `warnings` silences the lint
only where it sits at its configured level, and the policy lane denies it on
the command line, so `warnings` does not evade that lane. It is guarded anyway,
against the manifest severity ever softening.

**Scope decides whether an `expect` is the sanctioned form or a way round it.**
An item-scoped `#[expect(..., reason = "...")]` is the sanctioned form the
decision names, and it warns once the site grows a seam. A crate-scoped
`#![expect(...)]` is not: one call anywhere in the crate fulfils it and every
other goes unreported, and no unfulfilled expectation is raised either, so
nothing is left to notice. Measured: with that attribute at a crate root, the
probe reports neither the disallowed method nor an unfulfilled expectation. The
scan therefore judges `expect` by scope, and a `cfg_attr` carries the outermost
scope down however deeply it nests.

**Raw identifiers are the same identifiers.** `#![r#allow(...)]` and
`clippy::r#style` each silence the lint, so paths are normalized before they
are compared.

**The attribute need not sit where a reader can see it.** An `allow` emitted
from a `macro_rules!` arm is expanded and honoured by Clippy while `syn` keeps
the arm's body an opaque token stream, so the scan walks macro token streams as
well as parsed attributes. Measured: a macro arm emitting
`#[allow(clippy::disallowed_methods)]` around a `std::env::var` call reports
zero diagnostics where the same file without it reports one.

**Nor need the attribute be complete where it is written.** A `macro_rules!`
arm may write `#[$attr]` and let its caller supply the path, and neither half
is a suppression alone: the arm's attribute does not parse, and the invocation
carries no `#` for a walk to notice. Invoked as
`forward!(allow(clippy::disallowed_methods))`, the expansion silences every
call the item contains. The scan refuses a forwarded path, but only where it
could bear on the policy: at inner scope, which applies to everything around
it, or where the arm either writes an `env` access itself or forwards a
fragment the caller fills with code. That leaves the `$(#[$meta:meta])*` idiom
for carrying doc comments onto a generated setter alone, which this crate's own
builders use twice. Only the path counts, so `#[doc = $text]` and
`#[derive($traits)]` report nothing however much of their argument is forwarded.

Only a `macro_rules!` transcriber is walked, not the arguments of an ordinary
invocation. An attribute handed to a macro that discards it never reaches the
compiler, and a contract that reports a false positive gets switched off.
Narrowing the walk is safe only because the forwarded-path rule above catches
the definition any emitted attribute has to pass through.

**Nor need the suppression be in the file at all.** `rustc` parses an
`include!` target as Rust whatever its extension, so an `allow` inside a
`.rs.txt` fixture silences the calls around the inclusion while an enclosing
`expect` stays fulfilled and warns about nothing. The scan cannot read the
target, which need not exist when the scan runs, so the inclusion itself is the
finding unless it names a literal `.rs` path, which is scanned in its own right.
`include_str!` and `include_bytes!` embed bytes rather than compiling source
and are not inclusions at all.

The inclusion target is judged by what the literal means, not by how it was
typed. `r"support.rs"` and `"support\x2Ers"` name the same file as
`"support.rs"`, so the whole argument is parsed as one string literal and its
value read; parsing it as one literal is also what refuses a target assembled
at compile time, which the scan cannot resolve however much of it looks like a
path. The extension is then compared the way the walk selects sources, against
the same constant, so `include!(".rs")` is a finding: a bare extension is a
name the walk never collects, and the file it reaches would go unread.

`#[path]` names a second source the same way.
`#[path = "../../bypass.rs"] mod bypass;` compiles a file outside the crate
directory, and the walk reads only below it, so a crate-level `allow` written
there switches the policy off for everything the module covers while the scan
never opens it. The two routes are judged by one rule, against the walk's own
reachability test, because an `include!` rule that drifted from a `#[path]`
rule would close one route and leave its twin open. The idiom this crate itself
uses is unaffected: `#[path = "source_scan/discovery.rs"]` names a `.rs` file
under a walkable directory, which the scan reads in its own right.

**An argument list that will not parse reports every protected lint.** This
reads back oddly and is deliberate. A `macro_rules!` arm may forward a
`cfg_attr` condition, as in
`#[cfg_attr($cond, allow(clippy::disallowed_methods))]`, whose attribute path
is written out as `cfg_attr` and so is not a forwarded path. The expansion
compiles and the suppression is real, while the arm's own attribute does not
parse. The scan cannot say which lint is switched off there, and the honest
answer to "which of these" is "any of them"; reporting none was a silent bypass.

**The walk reads the whole crate.** `lint-env-policy` passes `--all-targets`,
which compiles an `examples` target once one exists, so the scan starts at the
crate directory and reads every `.rs` file it can reach rather than a fixed
list of roots. `src`, `tests` and `benches` remain named as a tripwire: a walk
that returned nothing, or stopped at the first directory, fails rather than
reporting a clean crate. Build output and dot-prefixed tool state are the only
directories it does not enter.

The scan is `rust_extension/tests/test_utils/source_scan/`, and its contracts
are `rust_extension/tests/env_policy_source_scan.rs`,
`rust_extension/tests/test_utils/policy_routes.rs` and
`rust_extension/tests/test_utils/policy_walk.rs`.

## Addendum: the contract test runs a fake Cargo (2026-11-18)

The decision above stands unchanged: the extension reads the process
environment only through a named seam, and the lint enforcing that still runs
in every feature lane and every target kind. What changed is the Make-level
contract test. The Consequences section above describes the failure path as
held partly by "a test that runs the real `make lint-env-policy` with a failing
lane ahead of a passing one". That test still runs the real Make, `uv` and lane
driver, but a recording fake `cargo` now sits first on `PATH`, so it compiles
nothing and observes no real policy violation
([#537](https://github.com/leynos/femtologging/issues/537)).

The cause is scheduling rather than policy. The accepting lane once waited 420
seconds on Cargo's package-cache lock while another agent's dependency resolve
held it, so a slow run measured the host's load rather than this repository's
wiring. What the contract keeps is what the Make target owns: that a failing
lane fails the target, that the driver names it and forwards every lane's
diagnostic on standard error, and that Cargo receives the exact argument vector
the Makefile's defaults imply, lane by lane and in order.

The child still inherits this process's environment, because `uv` and Make need
it. The helper therefore applies the rule in this ADR in the other direction:
it clears every Make variable assigned with `?=`, since an exported value would
replace the Makefile default the contract reads, together with Make's own
controls (`MAKEFLAGS`, `GNUMAKEFLAGS` and `MAKEFILES`) and the fake's
`FAKE_CARGO_REJECT` control. A test that needs an inherited value supplies the
parent environment as an argument instead of editing this process's environment.

Enforcement therefore remains where it compiled before —
`rust_extension/tests/env_access_policy.rs`, its probe and `syn` source scan,
and the `make lint` lanes. The Make-level Consequences entry belongs to
`tests/test_env_access_policy_contract.py`, the test this addendum describes.
This addendum records that the Make-level contract test is a wiring test, not a
compile test. The measurements behind it, and the rejected alternatives, are in
`docs/debugging/debugging-plan-2026-09-08-env-policy-timeout.md`.

## Addendum — 2026-11-30: issues #420 and #421 after #698

Issue #420 is closed as superseded rather than completed. Its last two pieces
are carried by #698, the successor issue: the panic-style Clippy baseline
(including a `deny` severity for the lints this ADR depends on) and
`unsafe_code = "forbid"`, which rewrote the dispatcher's two raw-pointer sites.
The two divergences #698 found are recorded in ADR 0011: `missing_const_for_fn`
remains unenabled rather than a warning, and `too-many-arguments-threshold`
stays 8 for the PyO3 binding surface. The environment-seam entries in
`rust_extension/clippy.toml` are unchanged by that work.

The paragraph above that calls both issues "still open" records the position
when this ADR was accepted, and is left as written. With #698 merged, the last
criterion of issue #421 — that the Netsuke-aligned policy applies to the
complete Rust surface — becomes satisfiable; the other #421 criteria remain its
own work.

## Addendum: tests run on four threads (2026-12-04)

The context section says `make test` defaults to one test thread. It now
defaults to four (`TEST_THREADS` overrides it), and the CI Rust test steps use
Cargo's default threads on the 3.12 lane alone. A test that shares process-wide
state stays `#[serial]` and says which state in a comment; the decision above,
that serialization never compensates for environment mutation, is unchanged.

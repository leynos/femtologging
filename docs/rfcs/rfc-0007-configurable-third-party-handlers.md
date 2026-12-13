# RFC 0007: Configurable third-party handlers

## Preamble

- **RFC number:** 0007
- **Status:** Proposed
- **Created:** 2026-12-10
- **Tracking issue:** [#732](https://github.com/leynos/femtologging/issues/732)
- **Decision records:** [ADR 0019][adr0019] (accepted 2026-12-10), building on
  [ADR 0007][adr0007] and [ADR 0011][adr0011]. Stdlib and picologging handler
  adaptation is out of scope and belongs to [ADR 0020][adr0020].

## Summary

Let `dictConfig()` resolve a fully qualified Python class path for a handler
and construct one instance per configured handler identifier, but only when the
caller passes `allow_handler_classes=True`. The policy is keyword-only,
defaults to `False`, and is independent of `allow_factories`, which keeps its
`True` default for filters. Each instance must implement the existing
femtologging Python handler protocol.

Instances are constructed during preflight and attached through the same staged
`ConfigBuilder` publication path as built-in handlers. A rejected configuration
leaves live state unchanged, and no custom handler is attached after a failed
build. This RFC specifies the grammar, error contract, preflight order,
protocol checks, wrapping, budgets, rollback boundaries and verification. It
makes no production change.

## Problem

`dictConfig()` maps 15 built-in handler class names to native builders and
rejects every other name ([`config.py`][config-py]). An application that owns a
handler class must construct it in code and call `add_handler()` after
`dictConfig()` returns, so the declarative configuration describes only part of
the logging setup.

The two attachment paths also use different contracts. Configuration stores
native `HandlerBuilder` values, whereas `FemtoLogger.add_handler()` wraps
Python instances through `validate_handler` and `PyHandler`. Replacing the
allow-list lookup alone cannot bridge them, because
`ConfigBuilder.with_handler()` accepts only native builders.

## Current state

- [`config.py`][config-py]: `_HANDLER_CLASS_MAP` holds 15 names. The seven
  `logging.*` aliases map to native builders without importing anything.
  `_resolve_handler_class()` raises
  `ValueError("unsupported handler class '<name>'")` for other names.
  `_build_handler_from_dict()` constructs the builder before it checks that
  `formatter` is a string.
- `dictConfig(config, *, allow_factories=True)` is the entry point this RFC
  extends. No `.pyi` stub declares it. The only stub,
  [`_femtologging_rs.pyi`][pyi], covers native classes.
- [`config_sections.py`][config-sections]: `_process_sections()` constructs
  handlers, and only then does `_process_root_logger()` check for a root
  logger. A missing root therefore fails after handler constructors have run.
- [`_filter_factory.py`][filter-factory]: `resolve_factory()` imports the first
  segment, traverses attributes, and imports dotted prefixes on demand. Its
  messages say "filter factory".
- [`file_config.py`][file-config] calls `dictConfig(config)` with default
  policies.
- [`validate_handler`][py-handler] checks only that `handle` is callable.
  `PyHandler::new` caches whether `handle_record` is callable, once. The
  [`flush` path][calls] looks up `flush` on each call.
- [`native_handler.rs`][native-handler] classifies a wrapped object with
  `is_instance_of`, so a Python subclass of a built-in handler dispatches
  natively and never reaches its own `handle_record`.
- [`HandlerBuilder`][handler-builder] is a closed enum of six variants, and
  [`py.rs`][config-py-rs] extracts only those six builder types.
- [`build.rs`][config-build]: `build_and_init()` builds runtime components
  before the commit under `Python::attach`. Its `MissingRootLogger` check is
  unreachable for a missing root, because the Python check raises first.
- [`validation.rs`][validation] bounds logger names to 255 bytes and 32
  segments. [`capacity.rs`][capacity] caps the registry at 10,000 loggers. No
  bound on handler instances appears in the Rust tree.
- The users' guide covers Python handlers in
  [Write a custom handler in Python][users-custom] and filter trust in
  [Filter factories run code][users-factories].

Divergences from CPython's `dictConfig` [^1] that this RFC keeps:

- CPython accepts a handler `()` factory key. femtologging does not.
- CPython forwards identifier-named handler keys as constructor keyword
  arguments. femtologging takes arguments only from `args` and `kwargs`.
- CPython applies a handler `level`. femtologging rejects it.
- CPython has no handler protocol. femtologging requires `handle`.

## Goals and non-goals

- Goals:
  - A keyword-only `allow_handler_classes` policy, default `False`, that
    controls whether non-built-in class paths may be imported.
  - A path grammar and a deterministic error contract.
  - Protocol checks that never call the handler.
  - Construction and publication through the existing `dictConfig()` and
    `ConfigBuilder` path, with no attachment after a failed build.
  - Finite, tested budgets for instances, attachments, identifiers and path
    length.
- Non-goals:
  - General factories, entry points, callable objects in the mapping, `ext://`,
    `cfg://`, and stdlib or picologging adaptation.
  - A process-global class registry or a cache of resolved classes.
  - A sandbox. Both policies are trust decisions, not isolation.
  - A `close()` protocol for Python handlers, or any change to the defaults of
    either policy.

## Proposed design

### Authority and policy

```python
# femtologging/config.py (proposed signature)
def dictConfig(
    config: cabc.Mapping[str, object],
    *,
    allow_factories: bool = True,
    allow_handler_classes: bool = False,
) -> None: ...
```

`validate_allow_handler_classes()` joins `validate_allow_factories()` in
`_config_policy.py`. It accepts only a real `bool` and otherwise raises
`TypeError("allow_handler_classes must be a bool")`. Configuration content
cannot set the policy. `fileConfig()` gains no parameter, so INI files inherit
`False` and cannot import handler classes.

### Class path grammar and resolution order

```plaintext
class-path = identifier 1*( "." identifier )
identifier = ( ALPHA / "_" ) *( ALPHA / DIGIT / "_" )
```

A path is ASCII, contains no whitespace, and has at least one dot. It must not
exceed 255 bytes or 32 segments. Nested classes such as `pkg.mod.Outer.Handler`
are valid. The `pkg:Class` form, `ext://` and `cfg://` prefixes, and empty
segments are invalid.

Each `class` value is resolved in this order:

1. A name in `_HANDLER_CLASS_MAP` takes the existing native path. The policy is
   not consulted.
2. Any other name with `allow_handler_classes=False` raises the existing
   `unsupported handler class` error before grammar checks, import, attribute
   access, construction or protocol inspection. Malformed names therefore get
   the same message as valid ones.
3. Any other name with the policy enabled is grammar-checked, imported and
   traversed. The traversal reuses the attribute-first shape of
   `_filter_factory._resolve_from_root()`, generalized so its label reads
   "handler class". Resolution runs once per configuration operation. No cache
   survives the call.

The proposed module is `femtologging/_handler_factory.py`, beside
`_filter_factory.py`.

### Error contract

| Condition                                | Exception    | Message shape                                                  |
| ---------------------------------------- | ------------ | -------------------------------------------------------------- |
| Policy is not a `bool`                   | `TypeError`  | `allow_handler_classes must be a bool`                         |
| Unknown name, policy disabled            | `ValueError` | `unsupported handler class '<name>'` (unchanged)               |
| Grammar, length or segment violation     | `ValueError` | `invalid handler class path '<escaped>': <reason>`             |
| Module import fails                      | `ValueError` | `failed to import handler class '<escaped>'`, chained          |
| Attribute missing during traversal       | `ValueError` | `handler class '<escaped>' not found`                          |
| Resolved object is not a `type`          | `ValueError` | `handler class '<escaped>' is not a class`                     |
| Instance lacks callable `handle`         | `ValueError` | `handler '<id>' does not implement callable 'handle'`          |
| Known incompatible `handle` signature    | `ValueError` | `handler '<id>' handle() cannot take (logger, level, message)` |
| Constructor raises an `Exception`        | `ValueError` | `failed to construct handler '<id>': <exception type name>`    |
| `formatter` key on a third-party handler | `ValueError` | `handler '<id>' formatter is not supported for Python classes` |
| Instance or attachment budget exceeded   | `ValueError` | `too many Python handler instances: limit <n>`                 |

_Table 1: Error contract for third-party handler classes._

Escaped names are control-escaped and truncated to 255 bytes, following the
quoting rule in ADR 0007. Messages never include constructor arguments, keyword
values, or exception text beyond the exception type name, so credentials in
handler arguments stay out of diagnostics. Protocol and construction failures
use `ValueError`, matching the existing `failed to construct handler` wrapper.
`TypeError` is reserved for argument and policy types.

### Preflight and budgets

Preflight runs before any third-party import, in this order:

1. Validate the policy and the top-level mapping shape.
2. Classify each handler as native or third-party. Check the grammar, the
   budgets, and the absence of a `formatter` key on third-party entries.
3. Check every logger, root and filter reference in Python. Rust reports these
   only at `build_and_init()` today.
4. Resolve classes and construct instances in identifier order.

_Table 2 lists the proposed budgets. Each is enforced in step 2._

| Budget                                    | Proposed limit | Basis                                   |
| ----------------------------------------- | -------------- | --------------------------------------- |
| Class path bytes                          | 255            | Logger name bytes in `validation.rs`    |
| Class path segments                       | 32             | Logger name segments in `validation.rs` |
| Third-party handler identifier bytes      | 255            | Same as logger names                    |
| Third-party instances per configuration   | 64             | No existing handler bound found         |
| Third-party attachments per configuration | 256            | Sum over loggers and root               |

_Table 2: Proposed finite budgets for third-party handlers, pending outstanding
decision 3._

Overlap is part of the budget. During reconfiguration the old and new
configurations coexist until displacement, so the peak is at most twice the
instance limit. Native handler identifiers keep their current behaviour.

### Construction and protocol validation

```python
# femtologging/_handler_factory.py (proposed)
@dataclasses.dataclass(frozen=True, slots=True)
class HandlerClassSpec:
    """Validated third-party handler request built during preflight."""

    handler_id: str
    class_path: str
    args: tuple[object, ...]
    kwargs: cabc.Mapping[str, object]
    filter_ids: tuple[str, ...]


def resolve_handler_class(class_path: str) -> type:
    """Import ``class_path`` and return the class it names."""


def construct_handler(spec: HandlerClassSpec, cls: type) -> object:
    """Call ``cls`` with the configured arguments and wrap its errors."""


def validate_handler_signature(handler_id: str, handler: object) -> None:
    """Reject a known incompatible ``handle`` without calling it."""
```

`validate_handler_signature()` binds three positional arguments to
`handler.handle` with `inspect.signature(...).bind()`. Binding checks arity and
invokes nothing. If the signature cannot be introspected, the callable is
opaque and accepted. When `handle_record` is present, it must bind one
positional argument, under the same rule. Introspection may read
`__signature__` or a descriptor, which is attribute access the policy already
admits. Class-level checks are limited to `isinstance(cls, type)`, because
reading methods from a class can trigger metaclass hooks. The protocol is
checked on the instance.

### Wrapping into the native handler protocol

Python constructs the instance. Rust receives a finished object, so no Python
code runs inside the Rust build step.

1. Python calls `ConfigBuilder.with_python_handler(id, handler)`, a new
   binding.
2. Rust stores `HandlerBuilder::Python(PythonHandlerBuilder)`, a variant behind
   `#[cfg(feature = "python")]`. It holds `Arc<Py<PyAny>>` and the filter
   identifiers. The `Arc` keeps the variant `Clone` without enabling a `pyo3`
   feature that the manifest does not select.
3. At `build_and_init()`, the variant runs `validate_handler()`, then
   `PyHandler::new(py, obj)` inside `Python::attach`, and returns the result as
   `Arc<dyn FemtoHandlerTrait>`.
4. `build_with_formatters()` refuses a formatter for this variant. Preflight has
   already refused the key, so the Rust check is defence in depth.

`PyHandler`, `validate_handler`, the dispatch and flush paths, and the
`handle_record` preference are reused unchanged. No second callback protocol
and no worker per custom handler are introduced.

Flush follows the existing contract. A callable `flush` is looked up on each
call, so a handler without `flush` counts as flushed. ADR 0019's "stable after
attachment" rule therefore covers `handle` and `handle_record` only.

### Staged publication, rollback and cleanup

Side effects occur in this order:

1. Pure validation and budgets, with no import.
2. Imports and constructors, in identifier order, held only in a local staging
   list.
3. Native and Python wrappers are built in `build_and_init()` before the manager
   commit.
4. The commit publishes every logger and registry together, as
   `manager::commit_configuration` already does.

If a step fails, the staging list and the builder are dropped on the caller's
thread, outside every collection lock. Displaced instances are released only
after the commit guard ends, through `displaced.drop_without_gil(py)`, as ADR
0011 requires.

Rollback restores femtologging's live configuration only. It cannot undo a
module's import-time code, a constructor's file, socket or thread effects, or
external state the instance changed. Finalizers run when an instance is
dropped, and they are not a rollback. Reconfiguration calls no close hook.

### Policy matrix

| `allow_factories` | `allow_handler_classes` | Filter `"()"` entries   | Third-party handler `class` |
| ----------------- | ----------------------- | ----------------------- | --------------------------- |
| `True` (default)  | `False` (default)       | Imported and invoked    | `ValueError`, no import     |
| `True`            | `True`                  | Imported and invoked    | Imported and constructed    |
| `False`           | `False`                 | `ValueError`, no import | `ValueError`, no import     |
| `False`           | `True`                  | `ValueError`, no import | Imported and constructed    |

_Table 3: The four combinations of the two policies. Built-in aliases behave
identically in every row, and each policy governs only its own capability._

Lower-trust documents must disable both policies. The application must also
validate destinations and permitted built-in handlers itself, because built-in
handlers still open files and sockets. A lower-trust document must be parsed
into plain data before `dictConfig()` sees it.

## Requirements traceability

| Requirement (ADR 0019)                              | RFC section                   | Verification |
| --------------------------------------------------- | ----------------------------- | ------------ |
| Keyword-only policy, `bool` only, default `False`   | Authority and policy          | HC-1, HC-3   |
| Built-in aliases keep precedence and builder path   | Resolution order              | HC-2         |
| Zero imports and constructor calls when denied      | Resolution order, Preflight   | HC-1         |
| Path grammar and deterministic error contract       | Grammar, Error contract       | HC-4         |
| Protocol checks without a sample call               | Construction and protocol     | HC-5         |
| Reuse `validate_handler` and `PyHandler`            | Wrapping                      | HC-6         |
| No second protocol, worker or class cache           | Wrapping, Resolution order    | HC-7         |
| Validate before executing selected code             | Preflight                     | HC-1, HC-8   |
| Staged publication and rollback boundaries          | Staged publication            | HC-8         |
| Imports and constructors outside collection locks   | Staged publication (ADR 0011) | HC-9         |
| Finite budgets with overlap accounting              | Preflight and budgets         | HC-10        |
| Formatter and filter attachment, ownership          | Preflight, Wrapping           | HC-6, HC-11  |
| Bounded, credential-safe diagnostics                | Error contract                | HC-4         |
| Filter permission independent of handler permission | Policy matrix                 | HC-3         |
| No `unsafe`, panic-style lint policy kept           | Wrapping                      | Lint gate    |

_Table 4: Traceability from ADR 0019 requirements to this RFC._

## Verification obligations

- **HC-1, denial performs no work:** with the policy disabled, a module that
  records import and a class that records construction produce zero events for
  every rejected path, including malformed names.
- **HC-2, built-in resolution unchanged:** each `_HANDLER_CLASS_MAP` name yields
  the same builder under both policy values, and no alias is imported.
- **HC-3, independent permissions:** all four rows of the policy matrix are
  tested, with filter factories and handler classes each governed by their own
  policy.
- **HC-4, grammar and contract:** table-driven `rstest` cases cover each error
  row. Hypothesis generates identifiers and malformed paths, including `:`,
  `ext://`, empty segments, Unicode and length boundaries.
- **HC-5, protocol without invocation:** a handler whose methods count calls
  shows zero calls after registration. Arity mismatches are refused, and opaque
  callables are accepted.
- **HC-6, dispatch and wrapping:** `handle_record` is preferred, the legacy
  `handle(logger, level, message)` path is used without it, flush follows the
  documented rules, and a formatter key is refused.
- **HC-7, no shared state:** two consecutive `dictConfig()` calls with the same
  path import and construct again. No worker thread starts per custom handler.
- **HC-8, failure cleanup:** a constructor that raises on the second of three
  instances leaves the first finalized, observed through a weak reference, with
  no attachment and the live configuration unchanged. A missing root refuses
  before any import.
- **HC-9, re-entrant destruction:** a displaced instance's finalizer logs and
  calls `get_logger()` during reconfiguration, and the operation completes
  without deadlock, as the ADR 0011 regression tests require.
- **HC-10, capacity refusal:** instance and attachment limits are exercised at
  the boundary and one past it, with refusal before any import. Overlap is
  checked against twice the instance limit.
- **HC-11, documentation:** the four-combination example and the custom handler
  example carry `tested-example` markers and run through the shared loader.

Proposed test locations are a new `tests/test_dict_config_handler_classes.py`,
extensions of `tests/test_dict_config_factory_rejection.py` and
`tests/test_dict_config_filters.py`, a feature under `tests/features/`, and
Rust unit tests beside `config/handler_builder.rs` and
`logger/py_handler/tests.rs`.

## Compatibility and migration

- Existing calls are unchanged. The new parameter defaults to `False`, and an
  unknown class name still raises the same `ValueError`.
- Adding a keyword-only parameter is backward compatible. Non-bool values raise
  `TypeError`, as `allow_factories` does.
- `fileConfig()` keeps its signature and inherits the default, so INI handler
  classes outside the built-in map remain refused.
- Enabling the policy allows import of any path the configuration names. It
  should be enabled only for trusted documents.
- Release notes must describe the default, the import side effects, and the
  fact that rollback does not undo them.

## Roadmap requirements

After acceptance, ADR 0019 requires phase 3 work in this order. The task titles
below are descriptive, and no tasks are filed yet.

1. Capacity and ownership: inventory handler ownership and add the instance and
   attachment budgets with boundary tests. This must complete before any task
   enables imports.
2. Resolver and policy: add the grammar, the shared resolver, the policy
   validator and the four-combination tests.
3. Configuration integration: add preflight, the `with_python_handler` binding,
   the `HandlerBuilder::Python` variant and failure cleanup. Depends on task 2.
4. Compatibility and verification: update the users' guide and migration
   guidance, then run the end-to-end and re-entrancy tests. Depends on task 3.

## Alternatives considered

- **Keep the fixed allow-list.** Smallest trust surface, but application-owned
  handlers stay outside declarative configuration. Rejected by ADR 0019.
- **Import any class by default, as CPython does.** Rejected: refused
  configurations would gain import authority without a caller decision.
- **Reuse `allow_factories`.** Rejected: its `True` default would silently grant
  the new capability to existing calls.
- **Process-global class registration.** Avoids imports from document text, but
  adds mutable registry ownership and cardinality questions.
- **Attach instances after `build_and_init()`.** Rejected: it exposes partial
  configuration and bypasses common validation.
- **Store the class and construct it in `build_and_init()`.** Rejected: Python
  constructors would run inside the Rust build step, after preflight could have
  refused the configuration.
- **Accept any callable constructor, or only `handle_record`.** Rejected by
  ADR 0019 as wider than the existing registration model.
- **Adapt stdlib handlers automatically.** Deferred to ADR 0020, because record
  conversion, filtering, locking and flush need their own design.

## Outstanding decisions

Reviewers must confirm:

1. **Constructor exception mapping.** Should every `Exception` from a
   constructor become a chained `ValueError`? Recommendation: yes.
   `_create_handler_instance()` wraps only four types today, so a custom
   constructor's `RuntimeError` would otherwise escape with a different type.
2. **Formatter and filter attachment.** Should `formatter` be refused and
   `filters` allowed? Recommendation: refuse `formatter`, because the handler
   formats records in `handle_record`. Allow `filters`, once the implementation
   confirms that handler-level filter identifiers apply before dispatch.
3. **Numeric budgets.** Are the values in Table 2 acceptable? Recommendation:
   adopt them as initial limits, reusing the logger name bounds, and revisit
   them with measured capacity data.
4. **Subclasses of built-in handlers.** `NativeHandlerKind::from_object()`
   matches by `is_instance_of`, so an override of `handle_record` in a subclass
   is bypassed. Recommendation: refuse, in the configuration path only, a
   third-party class that subclasses a built-in handler type. The programmatic
   `add_handler()` behaviour is a separate correction.
5. **Signature strictness.** Should only known incompatible signatures be
   refused? Recommendation: yes, as specified above. Opaque callables then fail
   at dispatch, where `PyHandler` already logs the error.

## Recommendation

Accept this RFC after ADR 0019's snapshot status is updated to match its
recorded acceptance, then file the phase 3 tasks with dependency links. No
production change should start before both are merged. Resolve outstanding
decisions 1 to 5 during review, because decisions 3 and 4 change the budgets
and the Rust variant.

[^1]: [CPython logging configuration reference][cpython], particularly the
    dictionary schema, user-defined objects and security considerations.

[adr0007]: ../adrs/adr-0007-bounded-logger-cardinality-and-shared-dispatch.md
[adr0011]: ../adrs/adr-0011-release-collection-locks-before-dropping-user-resources.md
[adr0019]: ../adrs/adr-0019-configurable-third-party-handlers.md
[adr0020]: ../adrs/adr-0020-foreign-handler-compatibility.md
[config-py]: ../../femtologging/config.py
[config-sections]: ../../femtologging/config_sections.py
[filter-factory]: ../../femtologging/_filter_factory.py
[file-config]: ../../femtologging/file_config.py
[pyi]: ../../femtologging/_femtologging_rs.pyi
[py-handler]: ../../rust_extension/src/logger/py_handler/mod.rs
[native-handler]: ../../rust_extension/src/logger/py_handler/native_handler.rs
[calls]: ../../rust_extension/src/logger/py_handler/calls.rs
[handler-builder]: ../../rust_extension/src/config/handler_builder.rs
[config-py-rs]: ../../rust_extension/src/config/py.rs
[config-build]: ../../rust_extension/src/config/build.rs
[validation]: ../../rust_extension/src/manager/validation.rs
[capacity]: ../../rust_extension/src/manager/registry/capacity.rs
[users-custom]: ../users-guide.md#write-a-custom-handler-in-python
[users-factories]: ../users-guide.md#filter-factories-run-code
[cpython]: https://docs.python.org/3/library/logging.config.html

# Architectural decision record (ADR) 0019: configurable third-party handlers

## Status

Accepted — 2026-12-10. This resolves the scope decision in [issue #732][issue];
it neither enables imports nor authorizes production implementation.
[RFC 0007][rfc0007] is the implementation RFC that this acceptance authorizes.
Phase 3 roadmap entries and implementation issues follow acceptance of that RFC.

## Date

2026-12-01

## Context and problem statement

CPython's `logging.config.dictConfig` resolves a handler's dotted `class` name
and constructs the class. Its configuration documentation warns that
user-defined objects can execute arbitrary code.[^1] This is a useful extension
point for application-owned handlers, but importing a module already crosses
the trust boundary: validating the resulting object cannot undo import code.

Femtologging currently maps 15 supported names to native builders through
`_HANDLER_CLASS_MAP` in `femtologging/config.py`. `_resolve_handler_class`
rejects every other name with `ValueError: unsupported handler class '<name>'`.
The aliases include stdlib names but do not import those stdlib classes.
[Migration guide section 5][migration] documents the supported configuration
subset; the current resolver is the implementation evidence for this boundary.

Filter factories establish the precedent for treating configuration-selected
code as trusted-code-equivalent. However, the current `dictConfig` keyword
`allow_factories` defaults to `True`; `False` rejects filter factories.
Extending that flag to handlers would silently grant a new import capability to
existing calls. The proposed handler policy therefore shares the trust model,
while intentionally using a different default.

There is also a construction boundary. Configuration stores native
`HandlerBuilder` values, whereas programmatic `FemtoLogger.add_handler` wraps
Python instances through `validate_handler` and `PyHandler`. Merely replacing
the allow-list lookup cannot bridge those contracts.

## Decision

Accept third-party Python handler classes in `dictConfig` only behind a new,
keyword-only `allow_handler_classes=False` policy. This is the accepted
decision, not yet current behaviour.

### Authority and resolution

The application supplies the policy outside the configuration mapping. Only
actual booleans are valid. Configuration content cannot enable the capability.
The existing built-in aliases retain their native builder path and precedence.
With the policy disabled, unknown class names are rejected before module
import, attribute traversal, constructor invocation, or protocol inspection.

With the policy enabled, a fully qualified class path may resolve to a Python
class and construct one instance per configured handler identifier. General
factories, entry-point discovery, callable objects in the mapping, `ext://`,
`cfg://`, and stdlib handler adaptation are outside this decision. The RFC must
specify the path grammar and deterministic error contract.

`allow_factories` continues to govern filters independently and retains its
existing default. Lower-trust configuration must disable both capabilities and
validate destinations and allowed built-ins separately. Neither policy is a
sandbox: built-in handlers can open files and sockets, and arbitrary Python
mapping methods can themselves run code. A lower-trust document must first be
parsed into ordinary data containers by the application.

### Handler protocol

The first implementation uses the existing femtologging Python protocol:

- A callable `handle(name, level, message)` is required for registration.
- A callable `handle_record(record_dict)`, when present, is preferred for
  dispatch; the dictionary is the existing structured record payload.
- Capability inspection occurs once, matching `PyHandler`; methods must remain
  stable after attachment.
- Optional flushing follows the existing Python handler flush contract.

An `emit(record)` method alone is insufficient. A stdlib `logging.Handler`
subclass also has `handle(record)`, so checking callability alone cannot prove
compatibility. The RFC must define how known incompatible signatures are
rejected, how opaque extension signatures are treated, and which remaining
contract violations are reported during dispatch. It must not invoke a sample
handler call to validate a signature: that call could emit a record or perform
other effects.

Reuse `validate_handler`, `PyHandler`, and the existing dispatch and flush
paths. Do not introduce a second callback protocol or a worker per custom
handler. Python callbacks remain trusted application code and can block a
shared dispatch shard; queue bounds do not bound callback execution time.

### Construction, publication, and resource bounds

The RFC must connect custom instances to configuration's builder and staged
publication paths. Attaching instances after `build_and_init` is not an
acceptable substitute: it would expose partial configuration and bypass common
validation. Imports, constructors, attribute access, and finalizers must run
outside logger and manager collection locks, in accordance with the
[resource-release decision][release].

Preserve the logger name, registry and shared-dispatch bounds in
[ADR 0007][bounds]. Those bounds do not establish a bound on arbitrary handler
instances. Before enabling the feature, the RFC must inventory current handler
ownership and specify finite limits for configured instances, attachments,
identifiers, and class-path length, including overlapping old and new
configurations and failure cleanup. Any missing handler bound is an explicit
implementation prerequisite, not an assumed existing guarantee.

Do not extend `_HANDLER_CLASS_MAP` with user paths or introduce a
process-global class cache. Resolve within one configuration operation and
release temporary references on failure. Python's own import cache and
resources retained by trusted constructors are outside the library's resource
guarantee.

Validate structure, references, policy, and capacity before executing selected
code wherever possible. Stage constructed instances before publication. The RFC
must distinguish runtime configuration rollback from irreversible import and
constructor side effects; no transaction can undo arbitrary Python code. It
must also specify formatter and filter attachment, ownership transfer, cleanup
after partial construction, and bounded, credential-safe diagnostics.

## Alternatives considered

- **Keep the fixed allow-list permanently.** Preserves the smallest trust
  surface, but prevents application-owned handlers from participating in
  declarative configuration. Programmatic attachment remains useful but does
  not provide one validated configuration operation.
- **Import any class by default, matching CPython.** Reject because previously
  rejected configuration would acquire code-execution authority without a
  caller decision.
- **Reuse `allow_factories` unchanged.** Reject because its current `True`
  default implicitly enables a new capability. Changing its default would also
  disrupt existing filter users and belongs to a separate decision.
- **Require explicit process-global class registration.** Avoids imports from
  document text but introduces mutable registry ownership and cardinality
  questions. It is not needed for the selected application-authorized route.
- **Accept stdlib handlers through an automatic adapter.** Reject for this
  scope: record conversion, filtering, locking, exception handling, and flush
  semantics need a separate compatibility design.
- **Accept any callable constructor or only `handle_record`.** Reject for the
  first implementation: both widen the selected class contract beyond the
  existing registration model.

## Consequences

Existing dictionaries retain their present behaviour by default. Applications
must deliberately authorize handler imports and supply handlers implementing
the femtologging protocol. This provides configurable third-party integration
without claiming drop-in stdlib handler compatibility or safe execution of
untrusted plugins.

The extra policy is intentional API complexity. Documentation must distinguish
filter and handler permissions with examples for all four combinations. The
implementation requires a builder integration and capacity accounting, not just
a resolver change. No production files change under issue #732.

## Required follow-up and acceptance sequence

1. Review and accept this ADR, recording the decision and acceptance date.
2. Write and accept an RFC defining resolution, preflight, construction,
   protocol validation, attachment, publication, cleanup, and finite budgets.
   Include failure semantics and the existing modules to extend.
3. Only after RFC acceptance, add a phase 3 workstream and file dependent
   implementation tasks. Capacity and ownership prerequisites must precede
   enabling imports; resolver and policy work must precede configuration
   integration; compatibility documentation and end-to-end verification must
   precede release. Record concrete issue dependencies when tasks are filed.
4. Implement through separate production changes. Require tests proving zero
   imports and constructor calls when denied, unchanged built-in resolution,
   independent filter permission, protocol rejection and dispatch behaviour,
   failure cleanup, boundary capacity refusal, repeated reconfiguration, and
   re-entrant destruction without collection locks.

The ADR, RFC, and roadmap acceptance requirements of issue #732 remain open
until their respective reviews and merges complete. A draft ADR pull request
must not be treated as acceptance or as completion of the issue.

## Integration with main (2026-12-01)

Rebasing onto `161cf139` incorporates the picologging migration guide and the
safe shared-dispatch publication changes from issue #698. The RFC must reuse
the existing dispatcher and its post-fork rebind path, preserve the crate-wide
`unsafe_code` prohibition, and follow the panic-style lint policy. Custom
handler integration must not introduce a separate pool or weaken those
publication guarantees. ADR 0007 records the publication lifetime and fork
constraints; the handler permission and protocol decision above is unchanged.

## References

- [Issue #732: handler trust boundaries][issue].
- [Configuration resolver and policy](../../femtologging/config.py).
- [Section processing](../../femtologging/config_sections.py).
- [Python handler bridge](../../rust_extension/src/logger/py_handler/mod.rs).
- [Configuration handler builders](../../rust_extension/src/config/handler_builder.rs).
- [Filter factory policy](../../femtologging/_config_policy.py).

[^1]: [CPython logging configuration reference][cpython], particularly the
    dictionary schema, user-defined objects, and security considerations.

[issue]: https://github.com/leynos/femtologging/issues/732
[rfc0007]: ../rfcs/rfc-0007-configurable-third-party-handlers.md
[cpython]: https://docs.python.org/3/library/logging.config.html
[bounds]: adr-0007-bounded-logger-cardinality-and-shared-dispatch.md
[release]: adr-0011-release-collection-locks-before-dropping-user-resources.md

[migration]: ../picologging-migration-guide.md#5-translate-configuration

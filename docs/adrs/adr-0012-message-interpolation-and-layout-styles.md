# Architectural decision record (ADR) 0012: message interpolation and layout styles

## Status

Accepted for the message-interpolation half, implemented in roadmap task 3.5.1.
The record-layout, configuration-wiring, and network-handler parts remain
proposed for tasks 3.5.3–3.5.9 and are not implemented. Original context, for
[issue #697][issue]: this decision did not make message arguments available in
0.2.0-beta1.

## Date

2026-11-28.

## Context and problem statement

Python logger methods currently accept a single `str`. Calls such as
`logger.info("user %s logged in", name)` raise `TypeError`, even below the
logger threshold. `FormatterBuilder` compiles percent record layouts, while
`dictConfig()` rejects `style` and `basicConfig()` does not wire formatters.
Message interpolation and record layout are separate operations.

The existing exception capture contract bounds retained data, contains failed
conversions, and keeps exception objects out of worker queues. The same
ownership boundary should govern message arguments. The stdlib handler adapter
already exports final text as `msg`, with empty `args`.

## Decision drivers

- Accept familiar Python logging calls without changing single-string calls.
- Keep rejected levels cheap and native workers independent of Python message
  objects and their finalizers.
- Preserve filter ordering, bounded exception capture, and non-blocking queue
  admission.
- Keep message syntax independent of handler layout configuration.

## Requirements

### Functional requirements

Support positional `%` message arguments, the stdlib single-mapping convention,
non-string messages, and explicitly selected brace message interpolation.
Support brace record layouts through builders and configuration. Preserve
existing return values and percent-layout behaviour. State compatibility limits
rather than claiming full stdlib equivalence.

### Technical requirements

Materialize messages once on the caller after the level gate and before
filters. Queue only owned text for this feature. Bound newly produced retained
text and avoid recursive diagnostics or repeated conversions after failure.
Validate syntax, ownership, failure behaviour, and cost before release.

## Options considered

### Worker-side lazy interpolation

Queue Python references and acquire the global interpreter lock (GIL) to format
on a worker. This can avoid formatting records discarded after queue admission,
but retains arbitrary object graphs, observes later mutations, and makes queue
eviction and shutdown responsible for Python finalizers. Filters and the
synchronous return string would either force early formatting or need new
semantics. Rejected for this iteration.

### Caller-side interpolation after the level gate

Convert once before record construction and filtering, then preserve the
existing owned-message pipeline. Later mutation cannot alter queued text and
workers require no new Python attachment. Filters and saturated queues can
still discard records whose interpolation has already run. Selected.

### Primitive snapshots or explicit lazy wrappers

Snapshot only selected primitive arguments, or require a wrapper with its own
formatting protocol. These can reduce retention but do not transparently
support existing `%s`, `%r`, mapping, and custom-object calls. Deferred rather
than presented as drop-in compatibility.

### Raising failures or copying stdlib diagnostics

Raising every formatting error would expose application failures from logging.
Copying the stdlib diagnostic could stringify the same broken objects again and
dump unbounded argument data. Instead, contain ordinary conversion and
formatting errors with fixed fallback text and counters. Process-control
exceptions and `MemoryError` still propagate; configuration misuse raises.

### Layout parity, removal, or explicit compatibility boundaries

Expanding percent layouts to every stdlib field and conversion would change
currently literal output and silent missing-field behaviour. Reject that
expansion in this workstream: preserve the small percent language, unknown
fields as empty, and invalid-date fallback, and test those contracts end to
end. Brace layouts share the field and timestamp policies, with their already
specified narrower syntax.

Deleting the dormant INI formatter parser would preserve an avoidable
configuration gap. Instead, wire `fileConfig()` through the existing
`dictConfig()`/builder route for text handlers. Applying layouts to socket or
HTTP handlers would change their structured receiver contracts; retain their
serializers and reject layout options explicitly. Keeping shipped layouts
Python-only would leave Rust formatter declarations unusable for rendering;
expose native compiled layouts and a formatter-map build operation while
leaving global Python runtime configuration feature-gated.

## Proposed direction

In the context of Python logging compatibility, facing unsupported message
arguments and bounded asynchronous capture, this proposal selects caller-side
interpolation after level admission, rejects worker-held message objects and
implicit syntax switching, achieves owned records and familiar call shapes, and
accepts interpolation cost before later filtering or queue rejection.

- Default messages use Python `%` semantics, including a single non-empty
  mapping. An explicit keyword-only `message_style="{"` selects Python brace
  messages. No-argument strings remain literal. Arbitrary formatting keyword
  arguments are not introduced; `extra` remains structured context.
- `FormatterBuilder.with_style("{")` and formatter `style="{"` in `dictConfig()`
  select a compiled, deliberately limited named-field record layout. The
  percent default remains unchanged. Dollar style is rejected, not inferred.
  Message syntax does not depend on either setting.
- Preserve percent layouts' `s`/`d`/`f` and `%%` subset. Unsupported width,
  flags, and precision remain literal; unknown fields remain empty rather than
  gaining automatic stdlib aliases. Both styles share UTC `asctime`, the
  default date-format fallback, and stack-then-exception suffixes. Full Python
  message interpolation does not imply full record-layout parity.
- Wire percent and brace layouts through `fileConfig()` and `basicConfig()`
  for text handlers. Keep socket and HTTP serializers. Reject layout options on
  configured socket handlers with `ValueError`. HTTP handlers remain available
  through direct construction and unsupported in dict/INI configuration.
- Expose feature-independent `FormatterBuilder::build()` and
  `ConfigBuilder::build_formatters()` returning compiled native layouts for
  direct rendering and text-handler attachment. Retain the declaration getters;
  do not remove public APIs based on absent in-repository callers.
- Ordinary failures produce `<message formatting failed>` and increment a
  logger counter without writing a recursive diagnostic. New interpolation
  paths have explicit retained-text budgets; legacy single-string calls do not
  acquire a new truncation limit.
- Require the pre-approved `bytebudget` crate for checked byte quantities and
  template/output budget admission. UTF-8 prefix selection remains boundary
  logic; this dependency does not bound Python execution or transient memory.

The normative signatures, limits, failure cases, layout grammar, and validation
matrix are in the [message formatting design][design].

## Goals and non-goals

The goal is useful Python call compatibility with a clear ownership contract.
Full stdlib record mutability, deferred worker conversions, dollar layouts, new
Rust formatting macros, and a hard execution-time or transient-allocation
sandbox for user Python code are out of scope.

## Migration plan

1. Add the shared caller interpolation boundary and extend logger methods,
   wrappers, module-level functions, and type stubs.
2. Verify filter, adapter, queue, and capture integration with adversarial
   objects and mutation tests.
3. Establish independent percent-layout end-to-end and rendered-output BDD
   coverage, then add compiled brace layouts and wire text-handler
   configuration consistently. Expose native Rust layout construction and
   explicitly reject network layout options.
4. Publish capability-aware benchmarks and migration examples before release.

[Roadmap step 3.5](../roadmap.md#35-message-arguments-and-independent-layout-styles)
splits these outcomes into separately reviewable tasks.

## Known risks and limitations

Python operators and user conversions can allocate or run arbitrarily before
returning. Retained-text limits cannot prevent this. The new path deliberately
caps template size and argument count, so it is not unlimited stdlib parity.
Interpolation precedes all filters, including name-only filters. Adapter
consumers cannot recover the original template or objects from `msg`/`args`.
Brace layouts initially support named string fields, not Python's full format
specification language.

## Outstanding decisions

No semantic question is left to the implementer. Maintainer acceptance of this
proposal is pending. If the performance budgets cannot be met, evidence must
return to this decision before changing evaluation order or ownership.

## Architectural rationale

Python-specific conversion belongs to the inbound adapter. The record and queue
boundary carry owned domain data; native layout rendering remains a Rust
operation, and `StdlibHandlerAdapter` remains an outbound translation. Existing
interfaces suffice without a general formatting service. The pre-approved
`bytebudget` dependency is mandatory for interpolation byte accounting, keeping
checked arithmetic and budget admission in a shared implementation.

## Consequences

- Existing single-string calls and native bridges retain their semantics.
- Filters and adapters see final text; enabled calls pay interpolation cost.
- Runtime implementation and release claims remain separate follow-up work.

## Addendum: 2026-12-01 — `basicConfig` format and datefmt wiring

`basicConfig()` now accepts percent `format` and `datefmt` and applies them to
the handler it builds. `datefmt` without `format` selects the standard library's
`%(levelname)s:%(name)s:%(message)s` layout for baseline parity; that layout
has no `%(asctime)s` field, so `datefmt` affects output only when the layout
includes one. An empty `format` selects message-only output, matching
`logging.Formatter`. This partial wiring does not change the brace-style or
message-argument work described above. `style`, `filemode`, `encoding`, and
`errors` remain unsupported, and combining `format` or `datefmt` with
caller-supplied `handlers` raises `ValueError` before the root logger changes.

## Addendum — 2026-12-10: full acceptance

The maintainer accepted this record in full on 2026-12-10. The
message-interpolation half was already accepted and is implemented in roadmap
task 3.5.1. Acceptance now extends to the record-layout, configuration-wiring,
and network-handler parts. Those parts remain unimplemented except for the
percent `format` and `datefmt` wiring in `basicConfig()` recorded in the
2026-12-01 addendum; roadmap tasks 3.5.3–3.5.9 deliver the rest, and no other
part described here is released.

This addendum supersedes the Status sentence that the record-layout,
configuration-wiring, and network-handler parts "remain proposed", and the
Outstanding decisions sentence that maintainer acceptance "is pending". The
rest of the record stands.

[issue]: https://github.com/leynos/femtologging/issues/697
[design]: ../message-interpolation-and-layout-design.md

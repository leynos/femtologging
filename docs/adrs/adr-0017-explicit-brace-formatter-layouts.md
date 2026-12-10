# Architectural decision record (ADR) 0017: explicit brace formatter layouts

## Status

Accepted — 2026-12-10. This record resolves the layout-specific decision
requested by [issue #730][issue]. It makes no production change.
[RFC 0002][rfc0002] is the implementation request for comments (RFC) that this
acceptance authorizes; it is proposed, not accepted.

[ADR 0012][adr0012], accepted in full on 2026-12-10, and the
[message formatting design][message-design] specify brace layouts, and
[phase 3.5][phase35] schedules their implementation. That acceptance settles
the layout direction; it is not evidence of implementation or of an accepted
layout RFC, and tasks 3.5.3–3.5.9 remain unchecked. This record isolates the
layout decision for issue #730, restating ADR 0012's accepted grammar and error
policy, without changing the message-interpolation contract or superseding ADR
0012.

## Date

2026-12-01.

## Context and problem statement

A record layout combines an already materialized message with record fields.
Message interpolation produces that message earlier. Selecting a layout must
never change message interpolation, call signatures, or argument ownership.

The implementation baseline is commit
`161cf13973ed256d4a87a069906c383bc48f5ac5`. [`FormatterBuilder`][builder] stores
`format` and `datefmt`; its Python-gated build operation constructs a
[`PercentFormatter`][percent]. That formatter compiles segments once. It
supports `s`, `d`, and `f` conversions and `%%` and renders absent fields
empty. On unsupported directive syntax, it preserves the leading `%` and
resumes scanning immediately after it. Later escapes and valid directives still
take effect: `%(bad%%)q` renders as `%(bad%)q`, rather than preserving the
entire malformed input literally. The [users' guide][guide] and
[picologging migration guide, section 7][migration] document percent-only
layouts and the need to rewrite brace layouts when migrating today.

### Rebase reconciliation

The PR #743 stack is based on `161cf139`, which adds the migration guide and
its executable documentation examples. Future migration guidance must extend
those examples and the source-baseline runner in
`tests/picologging_baseline.py`, not create a separate example registry. This
ADR's upstream comparison remains source inspection; the rebase does not turn
it into an executed differential result.

The target also adds the [Rust panic-style lint policy][rust-lints] and checked
string access in the existing percent compiler's `text` and `suffix` helpers.
The future brace parser must follow that boundary discipline: validate offsets,
use checked string access, and return typed syntax errors without production
`unwrap`, `expect`, unchecked indexing, or unsafe code. These private helpers
remain local to the percent compiler; their pattern is reusable without making
them a new public parsing abstraction. Percent recovery semantics and the
accepted brace grammar remain unchanged. ADR acceptance, RFC authoring, and
roadmap reconciliation retain their existing prerequisites.

Rebase validation also exposed CPython's expected multithreaded-fork warning in
the inherited shard-guard test. That test now reuses the existing fork warning
capture and checks its category and message in the parent. The child keeps its
explicit exit path. This test-only repair preserves the adversarial fork
scenario without adding a blanket warning suppression or changing production
dispatch behaviour.

### External baselines

CPython 3.14.0 explicitly selects `%`, `{`, or `$` through the `style` argument
to `logging.Formatter()`. Its brace style delegates rendering to `str.format`
and validates field expressions, conversions, and format specifications.
Missing mapping fields become formatting errors; this differs from
femtologging's empty-field policy. Layout selection does not change
`LogRecord.getMessage()` interpolation.[^1]

Picologging 0.9.3 accepts `%` and `{`; requesting `$` raises
`NotImplementedError`. Its brace matcher recognizes simple `{name}` fragments,
and its style validation function is a no-op. That source does not establish
full CPython brace compatibility. Unsupported expressions must be recorded as
separate capability cases in comparisons, not assumed equivalent merely because
construction accepts `style="{"`.[^2]

These are source-inspection findings, not measurements or executed differential
results. Neither upstream library's complete language or failure policy is the
proposed femtologging contract.

## Decision drivers

- Make named structured fields readable without changing existing percent
  output or accidentally interpreting braces in literal templates.
- Keep native workers independent of Python objects and formatting hooks.
- Reject unsupported brace syntax before a handler uses the formatter.
- Reuse field resolution, timestamps, and payload suffix policies.
- Compile once and measure construction separately from repeated rendering.
- Respect the issue's ADR, RFC, and roadmap acceptance sequence.

## Requirements

- **LAY-1:** Select percent or brace layout explicitly; retain percent as the
  default. Reject dollar and unknown style values.
- **LAY-2:** Compile a deliberately restricted brace language at construction.
  Rendering must neither parse templates nor call Python.
- **LAY-3:** Preserve percent semantics and share field resolution, missing
  values, timestamp fallback, and stack/exception suffix ordering.
- **LAY-4:** Route configuration through a single native compilation boundary;
  validate new layouts before replacing live configuration.
- **LAY-5:** Require capability-aware correctness and cost evidence before
  release, with no speed claim based solely on a successful build.

## Options considered

| Option                               | Benefit                                 | Cost or failure mode                                                            | Disposition |
| ------------------------------------ | --------------------------------------- | ------------------------------------------------------------------------------- | ----------- |
| Keep percent only                    | No second grammar                       | Leaves named brace layouts unsupported                                          | Rejected    |
| Infer style from template            | No new option                           | Reinterprets literal braces and mixed punctuation                               | Rejected    |
| Full Python brace language           | Broad syntax parity                     | Adds traversal, conversions, nested specifications, and Python-object semantics | Deferred    |
| Translate braces to percent text     | Reuses the existing parser              | Conflates escaping and validation with permissive percent recovery              | Rejected    |
| Explicit compiled named-field subset | Predictable syntax and native rendering | Some upstream templates need rewriting                                          | Recommended |
| Call Python formatting on workers    | Reuses Python grammar                   | Requires Python attachment and object-lifetime changes                          | Rejected    |

_Table 1: Layout selection and engine alternatives._

## Proposed direction

In the context of structured record layouts, facing ambiguous implicit syntax
and a permissive existing percent renderer, this proposal selects an explicit
compiled brace subset, rejects inference and worker-side Python formatting,
achieves readable field selection with early syntax errors, and accepts a
smaller language than CPython's formatter.

The proposed Python builder selector is `FormatterBuilder.with_style(style)`;
configuration accepts `style="%"` or `style="{"`. Rust uses a corresponding
style enum. An omitted style remains percent regardless of template contents.
For a constructed layout with no format supplied, use `%(message)s` or
`{message}` for the selected style. For `basicConfig()`, construct that layout
only when a `format`, `datefmt`, or `style` option is supplied. Calls such as
`basicConfig(level="INFO")` retain the existing default formatter, including
its message line-separator escaping. Non-string Python styles raise
`TypeError`; dollar and unknown string styles raise `ValueError`.

Brace syntax consists of literal text, `{{`, `}}`, `{identifier}`, and
`{identifier!s}`. Identifiers start with an ASCII letter or underscore and
continue with ASCII letters, digits, or underscores. Empty and literal-only
brace templates are valid. Reject unmatched braces, positional fields,
attribute/index access, nested fields, every format specification (including an
empty `:`), and conversions other than `!s`. No fallback silently switches to
the percent engine.

Invalid brace syntax raises `ValueError` at the Python boundary and a typed
Rust error during construction. A well-formed but absent field renders empty.
These are distinct cases: syntax can be checked before records exist, whereas
metadata may legitimately vary between records. Preserve percent's permissive
syntax policy rather than making a new selector alter old templates.

Reuse the [existing field and suffix contract][field-contract]: built-ins
`name`, `levelname`, `levelno`, `message`, and `asctime` take precedence over
metadata; other matching names address record key-values. Retain UTC
timestamps, invalid-date fallback, and stack-then-exception suffixes. Do not
introduce new stdlib aliases or reserved-name exceptions. Keys such as
`request-id`, dotted keys, and non-ASCII names remain available through percent
layouts but cannot be addressed by this brace subset.

## Scope and compatibility

This decision covers layout selection, grammar, error categories, compilation,
and the obligations of a later implementation RFC. It excludes message
interpolation, dollar layouts, full `str.format` parity, arbitrary object
traversal, formatter factories, and changes to network payload serialization.
No runtime code or dependency manifest changes belong to this issue. New layout
test implementations remain follow-up work; the inherited fork-test warning
repair above only reconciles the rebased branch with the validation policy.

The project is pre-1.0; this proposal requires no compatibility wrappers or
parallel obsolete APIs. Preserving percent output is an explicit product
requirement, not a claim that every internal source interface is frozen. Native
text handlers and Python configuration must use the same compiled layout.
Socket and HTTP serialization remain governed by the existing design.

## RFC and roadmap handoff

Maintainer acceptance of this ADR is the prerequisite for authoring the
implementation RFC. The RFC must use the repository's next available RFC number
and cover the following outline; [RFC 0002][rfc0002] does so:

1. Baseline, LAY-1 through LAY-5, and the relationship to ADR 0012.
2. Grammar, compiled representation, typed construction errors, and parser
   progress. Name reusable `PercentFormatter::field_value`, timestamp, and
   suffix handling rather than duplicating field policies.
3. Builder, Python stub, and dict/INI/basic configuration contracts, including
   validation before publication and native builds without Python.
4. Verification obligations and capability-aware benchmark protocol.
5. Migration, exclusions, implementation dependencies, and acceptance evidence.

After RFC acceptance, reconcile the existing phase 3.5 tasks rather than adding
a duplicate layout workstream. Preserve their unchecked implementation state.
The expected mapping is baseline evidence to 3.5.6, compiler to 3.5.3, Python
configuration to 3.5.4 and 3.5.7, native exposure to 3.5.8, network-option
rejection to 3.5.9, and measurement/publication to 3.5.5. File or reuse linked
implementation issues with explicit prerequisite edges at that point. Existing
task text is historical overlap, not evidence that the new RFC was accepted. No
new roadmap step, task, or implementation issue is created by this ADR.

The RFC must separate layout dependencies from message work: native compilation
does not require message interpolation, while combined release benchmarks may
require both. The RFC must inspect the existing task dependencies before
proposing changes; no new dependency is established by this outline.

## Verification obligations

All obligations below are planned evidence for the RFC and implementation, not
results claimed by this documentation change.

- **LAY-1 / LAY-3:** Compare omitted style with explicit percent, including
  brace-looking literals and malformed percent recovery. Use equivalent
  supported percent/brace templates to compare resolved fields and suffixes.
- **LAY-2:** Exercise accepted and rejected grammar partitions and generated
  Unicode literals. Require parser progress, valid string boundaries, and
  panic-free typed rejection. Include unmatched braces and `{message:}` as
  negative controls; reject a parser that simply accepts every input.
- **LAY-3:** Separate grammar validity from field presence. Verify a missing
  identifier renders empty, built-ins win over metadata, and unsupported key
  syntax fails construction. Check timestamp fallback and suffix order.
- **LAY-4:** Cross both styles with direct/registered builders, dict/INI/basic
  configuration, and stream/file/rotating/timed-rotating text handlers. Invalid
  brace configuration must preserve previously installed handlers. Require
  native consumer evidence with Python disabled.
- **LAY-5:** Measure construction, repeated rendering, caller enqueue cost, and
  fully drained delivery separately. Pin CPython and picologging versions,
  workload, output bytes, sample protocol, and environment. Probe each
  baseline's capability; report unsupported cases separately. Include literal,
  field-heavy, escaped-brace, timestamp, missing-field, and Unicode cases.
  Reuse the [existing performance acceptance][performance] rather than weaken
  its regression limits. Record uncertainty and return failed budgets for
  decision before release.

No new concurrency protocol is proposed. Parser properties and configuration
publication tests are proportionate; a separately transcribed concurrency model
would not establish layout correctness. Performance, parser correctness, and
configuration atomicity remain unverified until implementation evidence exists.

## Outstanding decisions

ADR 0012's acceptance already settles the explicit subset and error policy, and
this record applying them to issue #730 was accepted on 2026-12-10.
[RFC 0002][rfc0002] carries the remaining implementation decisions. This ADR
recommends the full scope above; it does not delegate unresolved syntax choices
to an implementer. The RFC receives separate review and acceptance before
roadmap changes. Neither a draft pull request nor a green documentation gate
satisfies those acceptance events.

## Consequences

- Brace layouts become a separate compiled native engine with explicit syntax
  limits; percent templates keep their output contract.
- The RFC must reuse the existing formatter/configuration seams and demonstrate
  failure behaviour and cost before implementation can claim compatibility.
- Issue #730 remains incomplete until the ADR and RFC are accepted and merged
  and dependent roadmap tasks are reconciled and filed.

[^1]: [CPython 3.14.0 logging source](https://github.com/python/cpython/blob/v3.14.0/Lib/logging/__init__.py),
    especially `LogRecord.getMessage`, `StrFormatStyle`, and `Formatter`.

[^2]: Picologging 0.9.3
    [formatter selection](https://github.com/microsoft/picologging/blob/0.9.3/src/picologging/formatter.cxx)
    and
    [style compilation and validation](https://github.com/microsoft/picologging/blob/0.9.3/src/picologging/formatstyle.cxx).

[issue]: https://github.com/leynos/femtologging/issues/730
[adr0012]: adr-0012-message-interpolation-and-layout-styles.md
[rfc0002]: ../rfcs/rfc-0002-explicit-brace-record-layouts.md
[message-design]: ../message-interpolation-and-layout-design.md
[phase35]: ../roadmap.md#35-message-arguments-and-independent-layout-styles
[builder]: ../../rust_extension/src/config/formatter_builder.rs
[percent]: ../../rust_extension/src/formatter/percent.rs
[guide]: ../users-guide.md#format-output
[migration]: ../picologging-migration-guide.md#7-pass-a-formatted-handler
[rust-lints]: ../developers-guide.md#rust-extension-build-toolchain
[field-contract]: ../message-interpolation-and-layout-design.md#existing-percent-layout-contract
[performance]: ../message-interpolation-and-layout-design.md#validation-and-performance-acceptance

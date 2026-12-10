# Architectural decision record (ADR) 0024: decline dollar layouts

## Status

Proposed. Recommend declining built-in `$` formatter layouts for
[issue #738][issue]. Maintainer acceptance is pending; this assessment makes no
production change and does not authorize implementation.

## Date

2026-12-01.

## Context and problem statement

Femtologging currently compiles percent-style record layouts. A layout such as
`$levelname: ${message}` remains literal text: the percent parser recognizes
percent directives, not dollar placeholders. The
[migration guide](../picologging-migration-guide.md#7-pass-a-formatted-handler)
records this limitation. Record layout is separate from interpolation of
arguments passed to logger methods.

[ADR 0012][layouts], accepted in full on 2026-12-10, specifies a limited brace
layout engine and excludes dollar layouts. This assessment considers dollar
support alongside that accepted brace design and the related
[brace assessment, issue #730][brace-issue], and supplies the missing
assessment of need. It supplements ADR 0012 without changing its grammar,
implementation tasks, or status.

## Assessment of need against both baselines

| Baseline           | Dollar layout support                                                                          | Need established by the evidence                                                                                                                             |
| ------------------ | ---------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| CPython `logging`  | `Formatter(..., style="$")` supports `string.Template` layouts.[^logging]                      | A real compatibility gap for applications already using dollar layouts, but no concrete adopting application or migration blocker is supplied by issue #738. |
| picologging 0.9.3  | `style="$"` raises `NotImplementedError`, verified by the tagged formatter test.[^picologging] | No working dollar-layout configuration in this baseline needs preserving; this is not a picologging-parity gap.                                              |
| Femtologging today | Only percent layouts are implemented; dollar placeholders remain literal.                      | Existing percent users gain no required capability from a third syntax. CPython dollar users must adapt their layouts.                                       |

_Table 1: Capability and demonstrated need are separate questions._

CPython support does not establish how many applications use the feature, but
neither does picologging's rejection prove that CPython users do not depend on
it. No usage survey or adoption telemetry is available in this assessment. The
issue's description of dollar style as the least-used style is therefore not
treated as a measured ranking. The recommendation rests on an unsubstantiated
project requirement and an additional compatibility contract, not on a claim
that demand cannot exist.

Brace layouts have a stronger compatibility basis: both CPython and picologging
support them, and ADR 0012 already defines a bounded, accepted design for
femtologging. Supporting braces does not imply supporting every CPython layout
syntax. Shared field lookup, timestamp handling, and compiled literal segments
could reduce future implementation work, but dollar tokenization and failure
semantics still require separate specification and tests.

## Semantic cost

`string.Template` recognizes `$name` and `${name}`, with `$$` representing one
literal dollar sign. Its default identifiers use ASCII letters or an underscore
first, followed by ASCII letters, digits, or underscores. These rules differ
from both percent directives and brace format specifications. Malformed
placeholders and missing fields require explicit policies.[^template]

CPython's `StringTemplateStyle` uses `Template.substitute()`, not
`safe_substitute()`. Missing fields therefore do not silently survive as
placeholders: the logging style converts a missing-key failure to `ValueError`.
The formatter also validates its layout by default.[^source] By contrast,
`Template.safe_substitute()` preserves missing placeholders and tolerates some
malformed dollar syntax. Choosing that behaviour would be a deliberate
compatibility divergence, not CPython logging parity.

A native implementation would need construction-time validation, rendering,
field-resolution and error contracts, escaping coverage, configuration wiring,
and migration documentation. Adding a permissive substitution pass to the
percent engine would also risk changing existing literal dollar output.
Implementing dollar syntax first would establish those choices before the brace
workstream's shared boundaries are delivered. No performance benefit is claimed
or measured here.

## Options considered

1. Implement dollar layouts alongside braces. This would help CPython dollar
   users retain syntax, but would add a third engine without an evidenced
   migration requirement. Rejected for the current scope.
2. Add a partial dollar replacement or use `safe_substitute()`. This would
   reduce initial work but introduce a new dialect and incomplete validation.
   Rejected because it would not meet the stated baseline.
3. Decline built-in dollar layouts and retain the documented compatibility
   boundary. This avoids an unsupported commitment while leaving a specific
   route to reconsideration. Recommended.

## Proposed direction

In the context of record-layout compatibility with CPython and picologging,
facing an unestablished migration need and distinct Template semantics, this
proposal declines built-in dollar layouts and rejects both a third engine and
partial substitution, to keep the existing brace workstream bounded, accepting
that CPython dollar-layout adopters must rewrite or adapt their configuration.

Do not create a dollar-layout RFC or phase 3 implementation tasks. The ADR's
assessment and recommendation are the deliverable permitted by issue #738.
Review this recommendation together with issue #730. Keep its separate brace
decision and RFC requirements, and [roadmap step 3.5][roadmap], unchanged; this
ADR does not close issue #730 or decide ADR 0017. ADR 0012 accepts an explicit
rejection of dollar style, but that rejection is not yet implemented (tasks
3.5.3 and 3.5.4); today's literal dollar output is not an implemented rejection
API.

For straightforward supported fields, a CPython layout such as
`$levelname: ${message}` can be rewritten as `%(levelname)s: %(message)s`.
Migration must check rendered output, available fields, escaping, and missing
values; this example is not a general mechanical conversion rule. In particular,
`$$` needs separate treatment because the percent engine does not collapse
dollar escapes.

## Known risks and reconsideration

The compatibility gap remains for CPython applications using dollar layouts.
Absence of a supplied use case is weak evidence about the wider ecosystem; this
decision should be revisited when an adopter provides a concrete layout and
explains why rewriting it or adapting formatting is impractical.

Reconsideration must compare that need with the brace workstream's current
state and explicitly choose CPython-compatible substitution and validation or
justify divergences. If a later ADR chooses implementation, it must be followed
by an RFC and phase 3 steps and tasks before production work begins.

## Outstanding decisions

Maintainers must accept or reject the recommendation to decline dollar layouts.
Merging this draft assessment and accepting its recommendation are review
decisions. The merged-ADR acceptance condition in [issue #738][issue] remains
outstanding until merge.

## Consequences

- No production code, dependency, formatter API, or current output changes.
- The CPython compatibility gap is explicit; picologging parity is not claimed
  as a reason to implement dollar layouts.
- No dollar RFC or roadmap tasks follow unless new evidence changes the
  decision.

[issue]: https://github.com/leynos/femtologging/issues/738
[brace-issue]: https://github.com/leynos/femtologging/issues/730
[layouts]: ./adr-0012-message-interpolation-and-layout-styles.md
[roadmap]: ../roadmap.md#35-message-arguments-and-independent-layout-styles

[^logging]: [CPython 3.12 Formatter documentation](https://docs.python.org/3.12/library/logging.html#logging.Formatter).

[^template]: [CPython 3.12 Template strings](https://docs.python.org/3.12/library/string.html#template-strings).

[^source]: [CPython 3.12.0 logging implementation](https://github.com/python/cpython/blob/v3.12.0/Lib/logging/__init__.py),
    `StringTemplateStyle._format` and `PercentStyle.format`.

[^picologging]: [picologging 0.9.3 formatter tests](https://github.com/microsoft/picologging/blob/0.9.3/tests/unit/test_formatter.py),
    `test_formatter_templates`.

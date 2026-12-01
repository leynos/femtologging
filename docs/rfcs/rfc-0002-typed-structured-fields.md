# RFC 0002: Typed structured fields

## Preamble

- **RFC number:** 0002
- **Status:** Proposed
- **Created:** 2026-12-01
- **Audience:** Runtime implementers, handler authors, and release reviewers.
- **Scope:** Scalar fields from capture through rendering and transport.

## Summary

Preserve scalar types in one owned native field map. Python `extra`, scoped
context, bound loggers, and filter enrichment must produce the same values for
handlers and formatters. Native JSON output can then distinguish `200` from
`"200"`, `False` from `"False"`, and an absent field from `None`.

The proposal retains existing field limits and reserved names. It changes
Python callback and native record values atomically, while preserving the
existing HTTP and MessagePack wire representations through explicit output
projections. It does not add recursive values or arbitrary-object conversion.

## Conformance basis and current state

The implementation baseline is commit
`161cf13973ed256d4a87a069906c383bc48f5ac5`, inspected on 2026-12-01.
`RecordMetadata.key_values` is a `BTreeMap<String, String>`.[^1] Python context
capture accepts scalar inputs but converts them to strings; Python callback
enrichment also exports a string map.[^2] A renderer cannot infer whether
`"00123"` originally represented text or an integer.

The existing capture boundary owns strings before asynchronous dispatch,
validates structured fields before the logger's level gate, and limits retained
fields.[^3] These remain constraints. The proposed
[message interpolation design](../message-interpolation-and-layout-design.md)
owns message conversion; this RFC owns structured values. It does not change
the message contract or declare that proposal implemented.

The maintainer's 2026-12-01 request supplies the narrow product scope:
structured logging within femtologging's logger, filter, handler, and formatter
model. No separate terms-of-reference or domain-context document exists at this
baseline. This RFC supplies the corresponding field contract; its status does
not imply implementation or release approval.

| Concern and consumer                               | Baseline gap                                | Proposed response                                          |
| -------------------------------------------------- | ------------------------------------------- | ---------------------------------------------------------- |
| Application and collector: retain value identity   | Field strings lose types                    | `FIELD-1`: native scalar values                            |
| Runtime: freeze data before dispatch               | Existing string ownership works             | `FIELD-2`: extend owned capture                            |
| Runtime: retain bounded admission                  | Limits currently count string bytes         | `FIELD-3`: typed byte accounting                           |
| Existing handlers and peers: understand transition | Python views and wire fields expose strings | `FIELD-4`: atomic API change and explicit wire projections |

_Table 1: Requirements, baseline gaps, and component responsibilities._

## Goals and non-goals

The first delivery preserves scalar identity across Python and Rust entry
points, filters, Python record views, and native rendering. It reuses the
existing capture, admission, and dispatch boundaries.

Nested mappings, lists, arbitrary objects, custom encoders, automatic parsing
of strings, new transport schemas, and new global record-size limits remain
outside this proposal. Later recursive-value work needs explicit depth,
element-count, cycle, and aggregate-retention contracts.

## Proposed design

### Scalar representation

`FIELD-1` defines the Python surface as:

```python
StructuredValue = str | int | float | bool | None
```

Only exact built-in value types and `None` qualify. The native representation
distinguishes owned UTF-8 text, signed integers, unsigned integers, finite
64-bit floating-point values, booleans, and null. It must never retain a Python
object to represent a captured value. Python booleans must reach the Boolean
variant, despite their relationship to integers.

| Input     | Admitted native value | Constraint                              |
| --------- | --------------------- | --------------------------------------- |
| `"00123"` | String                | Preserve text; never infer another type |
| `200`     | Signed integer        | `-2**63 <= value <= 2**63 - 1`          |
| `2**63`   | Unsigned integer      | `2**63 <= value <= 2**64 - 1`           |
| `12.5`    | Floating-point value  | Finite; preserve negative zero          |
| `False`   | Boolean               | Distinct from integer zero              |
| `None`    | Null                  | Present field; not deletion or absence  |

_Table 2: Initial scalar domain and canonical integer representation._

Reject integers outside the combined range with `OverflowError`, non-finite
floats with `ValueError`, and other value types with `TypeError`. No field
admission path calls user `__str__`, `__repr__`, `__int__`, or `__float__`
hooks. Applications can convert unsupported values explicitly before calling
the logger. Mapping iteration can still execute application code; retained data
limits do not bound that code's execution time or transient allocation.

### Capture and ownership

`FIELD-2` changes the field-map value type throughout the existing pipeline:

- Python `extra`, `log_context()`, and
  [bound fields](rfc-0003-bound-loggers.md) use one scalar conversion boundary.
- Native metadata, Rust scoped context, and typed `tracing` visitor methods
  retain supplied scalar types. Existing Rust fields already supplied as text
  remain strings; the implementation must not parse them opportunistically.
- Callback filters receive typed custom attributes on their temporary
  `logging.LogRecord`; accepted enrichment returns owned typed values.
- Python `handle_record` payloads and `StdlibHandlerAdapter` preserve those
  values. The JSON and key/value formatters read the same native map.

Retain `metadata.key_values` as the field location and replace its value type
in every affected caller together. Reuse the existing field-ordering map and
reserved-name definition. Built-in record metadata remains outside the custom
field collision domain.

For custom fields, detect callback replacements by exact built-in type and
scalar content, rather than Python's general equality. Finite floats require
bit identity, including the sign of zero. Assigning `1` to `True`, `1` to
`1.0`, or `0.0` to `-0.0` changes the field even though Python equality may
report equal values. This comparison must not invoke arbitrary equality hooks.
Omit invalid replacement values under the enrichment failure policy.

An unchanged callback attribute keeps its original native value and captured
output projection. Recapture the projection only for an accepted replacement; a
no-op Python filter must not convert Rust-origin `true` to the Python projection
`True` or change the original float spelling.

Capture keys and admitted values before queue admission. Subsequent changes to
the caller's mapping cannot alter a queued record. Mutation while a custom
mapping is being iterated has the mapping's own semantics; this proposal does
not promise an atomic snapshot of concurrent Python mutations. Existing
handler/context references are outside the new scalar-ownership guarantee.

Keep Python task context separate from Rust thread-local context. Neither this
RFC nor typed Rust bridge fields transfers ambient scopes implicitly across
that boundary.

### Admission and bounds

`FIELD-3` retains 64 unique fields, 64 UTF-8 bytes per key, 1,024 value bytes,
and 16,384 bytes for the retained keys and values of a field map. Keys are
non-empty strings and must avoid the existing exact, case-sensitive reserved
names. Invalid or oversized explicit fields fail on the producer thread.

String value cost is its unescaped UTF-8 length. Scalar cost is the UTF-8
length of its retained output-projection text, defined below: minimal decimal
integers, four or five bytes for booleans, four for null, and the captured
finite float spelling. These are field-payload budgets, not full heap-size
measurements. The 64-field limit separately bounds fixed-size native scalar,
origin-tag, and map-entry overhead.

Every source must satisfy its own admission contract. Resolve precedence before
applying the final merged-map budget, charging a replaced key once and charging
only its winning value. Do not reject an intermediate merge whose larger values
a later layer replaces within the final budget. Temporary capture remains
bounded by the admitted source maps.

Use the shared `bytebudget` dependency selected by the message interpolation
design for checked byte arithmetic. Its integration into this field boundary is
proposed work; the baseline does not establish that integration. The
reserved-name predicate and diagnostic policy remain shared with existing
context admission.

Preserve validation before the level gate. Invalid explicit fields still raise
on a below-threshold call. Callback enrichment follows its existing
contained-error contract: omit an invalid added field, issue the existing
bounded warning, and preserve the accepted record. Filter callback failure
continues to use the existing rejection behaviour. Do not let a structured
value escape validation through an enrichment or native-record path.

Rust APIs return typed admission errors. A `tracing` visitor cannot raise a
Python error: omit out-of-range `i128`/`u128` and non-finite `f64` values, and
count each omission through its existing capture-loss diagnostics. Admit
numeric scalars only when their full projection fits; omit them instead of
truncating a spelling or changing their type. Do not silently stringify
unsupported scalars. Existing bounded string, `Debug`, and `Display` bridge
fields remain text and keep their truncation policy.

[ADR 0014](../adrs/adr-0014-third-party-stdlib-logging.md) defines contained
admission for incoming third-party standard-library records. That boundary uses
these types and limits, but omits invalid fields under its own policy instead
of raising into a library's logging call.

### Output projections

`FIELD-4` keeps native values authoritative. The
[JSON formatter](rfc-0005-json-formatter.md) serializes numbers, booleans, and
nulls as JSON values. The
[key/value formatter](rfc-0006-key-value-formatter.md) chooses unambiguous text
from the value type. Neither renderer guesses types from strings.

The existing HTTP payload and socket MessagePack payload retain string-valued
custom fields for this delivery.[^4] Capture an output projection once at the
producer boundary. Python values project strings unchanged, integers as decimal
text, booleans as `"True"` or `"False"`, null as `"None"`, and floats with the
exact built-in `str(float)` spelling. Existing percent layouts use the same
projection for custom fields, retaining their conversion rules.

The current `tracing` visitor stores Rust scalar `to_string()` output.[^5] When
those bridge values become typed, retain their existing spelling: decimal
integers, lowercase booleans, and Rust float text. Newly introduced Rust scalar
entry points use this same policy, with `"None"` for null. This defines their
new projection; it does not claim that the baseline stored native numeric field
values. Fields already supplied as strings stay strings.

Retain projection text or an equivalent fixed literal/origin tag beside the
native scalar value. A text cache belongs to that scalar entry, not a second
field map; its UTF-8 length counts towards `FIELD-3`. Propagation preserves the
captured projection. Replacing a value captures the replacement at its source
boundary. Typed JSON and key/value output use the native value; workers must
not call Python to recover legacy text. Golden fixtures must cover
source-specific booleans, exponent thresholds, integral floats, and negative
zero.

The transport projections preserve an existing wire format. They do not
preserve an obsolete Python or Rust source API. No configuration switch selects
between old and new record-map value types.

## Compatibility and migration

The native record value type and Python callback payload values change.
Consumers comparing `fields["status"] == "200"` must compare with `200` when
the producer supplied an integer. Explicitly supplying `"200"` still yields a
string. Empty keys, out-of-range integers, and non-finite floats now fail
admission. Every entry point applies the same exact built-in type restriction,
removing the baseline differences in string-subclass handling. Document these
changes in the migration guide for the release that implements the RFC; no
release number is assigned here. Native bridges now omit an unrepresentable or
oversized scalar where the former string capture could retain a shortened
spelling. Include this boundary change and its loss diagnostics in the
migration guide.

Femtologging's pre-1.0 source APIs do not need aliases, parallel record maps,
or deprecation shims. Update source consumers, stubs, examples, filters, and
adapter tests atomically. The HTTP/MessagePack projections address wire
behaviour separately; they neither introduce a new schema nor claim that an
external collector has been tested.

Plain messages, logger identity, existing return values, propagation, queue
overflow, and exception capture retain their contracts. Accepted formatter RFCs
define new output choices; they do not change the default formatter.

## Alternatives considered

- **String-valued JSON:** retains the present model but loses numeric and
  Boolean meaning; it cannot satisfy `FIELD-1`.
- **Renderer-side inference:** confuses identifiers such as `"00123"` with
  numbers and cannot reconstruct the original value.
- **Arbitrary Python objects on queues:** couples workers to conversion hooks,
  mutable object graphs, and Python finalization; it defeats `FIELD-2`.
- **Recursive JSON values immediately:** expands capture and budget semantics
  without being necessary for the selected scalar workflows.
- **Two mutable record maps:** creates disagreement between filters and
  handlers; one typed map plus explicit presentation projections is smaller.

## Verification obligations

All obligations below remain planned. Repository-owned conversion and merge
logic must supply the functions exercised by generated tests; a separately
transcribed model alone does not establish implementation conformance.

| Obligation | Requirement and discharge condition                                                                                               | Witness and negative control                                                                                                                                                                                           |
| ---------- | --------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `FIELD-V1` | `FIELD-1`: generated admitted scalars retain type and value through capture, callback enrichment, Python views, and JSON decoding | Include `"00123"`, `False`, zero, null, both integer endpoints, negative zero, and callback replacements `1` to `True`, `1` to `1.0`, and `0.0` to `-0.0`; stringification or equality-only change detection must fail |
| `FIELD-V2` | `FIELD-2`: delaying workers and mutating the input mapping after emission leaves captured values unchanged                        | Emit a real accepted record, replace the source entry, and drain; reference retention must fail                                                                                                                        |
| `FIELD-V3` | `FIELD-3`: admission accepts exact limits and rejects one-byte/key overflow without retaining a partial explicit map              | Exercise UTF-8 boundaries and replacements that shrink the final merge; incorrect replacement charging must fail                                                                                                       |
| `FIELD-V4` | `FIELD-4`: existing HTTP/MessagePack and percent-layout fixtures retain their field types and scalar text                         | Include Python and Rust booleans, float exponent cases, `None`, and no-op callback round trips; normalizing source projections must fail fixtures                                                                      |

_Table 3: Required evidence and non-vacuity controls._

Integration coverage must cross field source (scope, binding, per-call,
callback, native bridge), delivery (Python view, native formatter, transport),
and logger admission (enabled, below threshold). Exercise every source and
delivery boundary, plus the combined scope/bind/extra/filter path. Report
unsupported build-feature combinations explicitly. Native `log` and `tracing`
bridges retain their existing feature gates; do not make the scalar model
Python-dependent.

Measure enabled and below-threshold producer cost against the pinned baseline
using equivalent fields and sinks. Record allocation, caller latency,
throughput, queue drops, and workload/environment details. No performance
improvement or numerical regression ceiling is claimed by this proposal.

## Open questions and handoff

Maintainer acceptance remains outstanding. The field domain, budgets,
ownership, and migration policy above are the proposed decisions, not choices
left to an implementer. If a consumer requires wider integers or recursive
values, revise this RFC before expanding the initial domain.

The proposed work closes the gaps in Table 1 when `FIELD-V1` through `FIELD-V4`
have implementation evidence. The [roadmap](../roadmap.md) allocates delivery
tasks. A receiving execution plan must carry these IDs, the accepted revision,
and its actual verification commands. Recheck the baseline on rebase or changes
to interpolation, callback enrichment, or wire serialization. Documentation
approval alone does not establish runtime conformance.

## Recommendation

Adopt one owned scalar representation and update the field pipeline atomically.
Preserve existing transport shapes through explicit output projections, and
make typed output available through the new formatters.

[^1]: Baseline
    [native record representation](https://github.com/leynos/femtologging/blob/161cf13973ed256d4a87a069906c383bc48f5ac5/rust_extension/src/log_record.rs).
[^2]: Baseline
      [Python field conversion](https://github.com/leynos/femtologging/blob/161cf13973ed256d4a87a069906c383bc48f5ac5/rust_extension/src/python_context.rs),
    [scoped context](https://github.com/leynos/femtologging/blob/161cf13973ed256d4a87a069906c383bc48f5ac5/femtologging/_log_context.py),
    and [callback enrichment](https://github.com/leynos/femtologging/blob/161cf13973ed256d4a87a069906c383bc48f5ac5/rust_extension/src/filters/python_callback.rs).
[^3]: Baseline
      [context bounds](https://github.com/leynos/femtologging/blob/161cf13973ed256d4a87a069906c383bc48f5ac5/rust_extension/src/log_context/mod.rs)
    and [Python emission ordering](https://github.com/leynos/femtologging/blob/161cf13973ed256d4a87a069906c383bc48f5ac5/rust_extension/src/logger/convenience_methods.rs).
[^4]: Baseline
      [HTTP serialization](https://github.com/leynos/femtologging/blob/161cf13973ed256d4a87a069906c383bc48f5ac5/rust_extension/src/http_handler/record.rs)
    and [socket serialization](https://github.com/leynos/femtologging/blob/161cf13973ed256d4a87a069906c383bc48f5ac5/rust_extension/src/socket_handler/serialize.rs).
[^5]: Baseline
      [tracing scalar capture](https://github.com/leynos/femtologging/blob/161cf13973ed256d4a87a069906c383bc48f5ac5/rust_extension/src/tracing_compat/visitor.rs).

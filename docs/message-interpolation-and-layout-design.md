# Message interpolation and record layout design

## Status and scope

This is the implementation contract for
[ADR 0012](adrs/adr-0012-message-interpolation-and-layout-styles.md) and
[issue #697](https://github.com/leynos/femtologging/issues/697).

**Implementation status.** Caller-side message interpolation, as specified in
[Python call contract](#python-call-contract), [Caller-to-worker data flow](#caller-to-worker-data-flow),
and [Bounds and failure model](#bounds-and-failure-model), is implemented
(roadmap task 3.5.1) in `rust_extension/src/message_interpolation/`. The
sections on brace *record layouts*, configuration reachability, and
network-handler restrictions are accepted design (ADR 0012, accepted
2026-12-10) for roadmap tasks 3.5.3–3.5.9, and are not yet implemented.

Message interpolation produces the record's `message`. Record layout later
combines that text with logger name, level, time, and structured fields.
Python's formatter `style` selects the latter operation, not the former.[^1]
This distinction also applies here.

## Python call contract

Extend `log`, `debug`, `info`, `warning`, `error`, `critical`, and `exception`
with positional arguments and a keyword-only `message_style`, defaulting to
`"%"`. Preserve existing positional-only parameters, keyword options, aliases,
and return types. The general signature is:

```python
logger.log(level, message, /, *args, message_style="%",
           exc_info=None, stack_info=False, extra=None)
```

`message` accepts an object. `exception()` keeps its omitted-`exc_info`
sentinel and default capture; this change does not add unrelated keywords to
that wrapper. The existing module-level `debug`, `info`, `warn`, and `error`
functions gain the same message arguments and `message_style`, while retaining
keyword-only `name` and caller-location capture. Stubs and signatures must
match each actual entry point; no new module-level aliases are implied.

The following calls illustrate future behaviour, not executable current API
examples:

| Call                                                        | Message              |
| ----------------------------------------------------------- | -------------------- |
| `logger.info("user %s logged in", "Ada")`                   | `user Ada logged in` |
| `logger.info("%(user)s", {"user": "Ada"})`                  | `Ada`                |
| `logger.info("user {}", "Ada", message_style="{")`          | `user Ada`           |
| `logger.info("{user}", {"user": "Ada"}, message_style="{")` | `Ada`                |
| `logger.info("100% ready; {}")`                             | `100% ready; {}`     |

*Table 1: Message syntax, independent of record layout.*

### Percent and brace semantics

For the percent path with arguments, normalize the operand before converting
the message. As in `logging.LogRecord`, use a single `collections.abc.Mapping`
as the operand if it is truthy. Otherwise retain the positional tuple,
including when it holds one empty mapping. Do not enumerate or copy the mapping
during normalization.

Obtain `str(message)` once after normalization. Only an exact `str` takes the
direct path. Convert string subclasses so their `__str__` override determines
the template. Check the normalized operand for truthiness again before applying
`%`, as `getMessage()` does. Use Python's Unicode percent operator to preserve
numeric conversions, precision, width, `%s`, and `%r`. Use the stdlib
implementation as a differential test oracle for calls with arguments.[^2]

For a no-argument `str` or `str` subclass, use the underlying string contents
directly, as the existing call does. Both message styles skip `str(message)`,
user conversion hooks, interpolation, and escape substitution on this path.

For brace messages, no arguments likewise means literal text. With exactly one
mapping, use `str.format_map(mapping)`; otherwise use `str.format(*args)`. This
mapping rule is explicit: positional access to a lone mapping is not supported
by the brace shortcut. Named fields come from that mapping, never from `extra`,
context, or arbitrary keyword arguments. Python conversions `!s`, `!r`, `!a`,
format specifications, and escaped braces follow those native operations. There
is no syntax detection and no fallback from one style to another on failure.

`message_style` must be a string equal to `"%"` or `"{"`; other types raise
`TypeError`, and other strings raise `ValueError`, even at a disabled level.
The existing `extra` and active-context validation stays before the level gate.
Unknown keywords and invalid levels retain their existing errors. Message
conversion, mapping recognition/truthiness, and argument inspection occur only
after level acceptance. Python itself still evaluates argument expressions and
binds a variadic tuple before entering the library.

## Caller-to-worker data flow

The Python inbound boundary owns interpolation. `FemtoLogRecord` continues to
own a final Rust string, not a Python template, argument tuple, callable, or
lazy wrapper. The implementation should share one interpolation helper between
logger methods, the exception wrapper's underlying entry point, and
module-level convenience functions.

1. Bind the call and validate its existing context contract and style selector.
   Resolve the target logger and reject disabled/below-threshold calls without
   stringification, template parsing, argument copying, or record construction.
   Source-location capture for module-level functions belongs after this gate.
2. Resolve and validate `exc_info` before conversions, preserving the active
   exception selected by `exception()`. Keep that temporary reference on the
   caller; defer bounded traversal to its existing filter split point.
3. Under the caller's Python attachment (and GIL on GIL-enabled interpreters),
   materialize the message once, using the bounds and error policy below. Do
   not hold logger, manager, handler, or queue locks during Python callbacks or
   while dropping temporary Python references. Snapshot configuration as needed
   rather than letting a conversion execute under a collection lock.
4. Copy only the resulting UTF-8 prefix into owned Rust text and release all
   helper-owned template/argument references before dispatch. The Python call
   frame may retain its original arguments until return; queues do not.
5. Construct the record and run logger filters in their existing order.
   Exception/stack capture remains deferred until immediately before the first
   traceback-inspecting filter. Message interpolation is already complete; this
   design does not reuse `inspects_traceback()` as a message capability.
6. Produce the existing synchronous default rendering, apply handler filters
   and their snapshots, and attempt non-blocking dispatch. Preserve
   propagation, handler levels, queue-drop accounting, and return semantics. A
   returned string still does not prove delivery or queue acceptance.
7. Workers render layouts and perform I/O. Native layouts need no new GIL
   acquisition. Existing Python handlers, callable formatters, and context
   propagation retain their existing Python attachment requirements.

After the call returns, mutation of a list or mapping cannot change the queued
message. Mutation during interpolation, including callbacks that release the
GIL or free-threaded execution, is not an atomic snapshot guarantee: the result
reflects whatever the Python operation observed, or the contained failure.
There is no deep copy of argument object graphs.

A full or disconnected queue releases the prepared owned record through the
existing admission path; it does not accumulate rejected Python arguments or
schedule their finalizers on a worker. Queued handler/context references that
already exist are outside this new ownership guarantee. Shutdown and eviction
need no new message-object finalization protocol.

## Bounds and failure model

New interpolation and non-string-message paths use these fixed initial limits:

| Component                  | Limit and action                                                                     |
| -------------------------- | ------------------------------------------------------------------------------------ |
| Positional arguments       | 32; exceeding this yields the failure sentinel without visiting arguments.           |
| Interpolation template     | 64 KiB UTF-8; exceeding this yields the failure sentinel before interpolation.       |
| Newly materialized message | 64 KiB UTF-8, including an ASCII `...` truncation suffix.                            |
| Error detail retained      | None; only fixed text and integer counters.                                          |
| Nested message conversion  | One active conversion per caller thread; recursive attempts are counted and dropped. |

*Table 2: Retained-data and entry bounds.*

The no-argument `str` path preserves the existing complete string without a new
limit. This exception is necessary for additive compatibility; it means the
design does not impose a global record-size bound. A non-string message with no
arguments is converted once and its result is truncated to the message limit,
without treating it as a template. For an interpolated call, an oversized
converted template fails instead of being truncated into new syntax.

The implementation must use the pre-approved `bytebudget` crate for byte
accounting in this boundary: `ByteCount` for checked byte quantities and
`ByteBudget` for template admission and bounded output accumulation.[^3] Do not
introduce parallel ad hoc counters or saturating arithmetic for these byte
limits. The argument-count limit and recursion guard remain separate controls;
they are not byte quantities. Adding the dependency belongs to implementation
task 3.5.1, not this documentation PR.

The implementation work is tracked in the
[3.5.1 ExecPlan](execplans/3-5-1-bounded-python-message-interpolation-boundary.md).
It uses one caller-side materializer for logger methods, the exception
wrapper, and module-level functions. That helper owns the Python conversion
boundary and hands only final Rust text to the existing record path. It uses
public PyO3/Python Unicode operations to inspect and encode bounded pieces,
avoiding an additional full-size UTF-8 buffer for oversized results. Process
output in scalar order: an unencodable code point encountered before capacity
exhaustion follows the ordinary formatting-failure policy. Once the first
over-budget valid scalar establishes truncation, ignore the remaining suffix;
an unencodable code point there does not change truncation into failure. Encode
chunks only up to the first over-budget scalar so chunk size cannot make a
later error override truncation. Tests place lone surrogates before, at, and
after the boundary and compare the scalar-at-a-time output reader with a
scalar-order oracle; the output reader's chunk size does not vary.
Template-admission chunk sizes are tested separately in
`rust_extension/src/message_interpolation/tests/chunking.rs`, without surrogate
cases, and those tests are not output-precedence evidence. The legacy
no-argument string path keeps its existing extraction behaviour.

Keep template and output budgets separate, each with the specified 64 KiB
limit; this is not a new shared 64 KiB allowance for their combined lifetime.
Charge the UTF-8 bytes of text, including the truncation suffix, rather than
Unicode scalar counts or Python object size. These are logical text limits, not
estimates of allocator capacity or total process memory. Check template
admission before invoking the interpolation operator. Reserve output bytes with
`ByteBudget::try_reserve` before appending each complete UTF-8 scalar or
bounded chunk to the owned result. A non-fitting template fails; a non-fitting
output is clipped at a scalar boundary. Preserve an exactly fitting result
without a suffix. Once truncation is necessary, retain only a prefix that fits
alongside the three-byte `...` suffix and charge both within the output budget.
Release any removed prefix bytes before charging that suffix.

Checked-arithmetic failure follows the existing failure-sentinel/counter path;
capacity exhaustion follows the template-failure or output-truncation policy
above. Failed reservations must not change the budget. Any release must match
bytes previously charged; over-release is an implementation defect, not a
reason to reset accounting and continue. Keep this accounting local to message
materialization; it does not add queue-wide budgeting or change exception,
context, record-layout, or legacy no-argument string limits.

`bytebudget` accounts for supplied charges; it does not inspect allocations,
choose UTF-8 boundaries, or implement bounded Python interpolation. The caller
boundary must still select valid UTF-8 prefixes and avoid encoding an entire
oversized result into an additional temporary buffer. Retain no raw arguments,
template, exception traceback, or error representations for diagnostics. The
argument-count bound does not bound a mapping's size. An unkeyed percent
conversion such as `%s` can stringify the whole mapping, and custom conversions
or lookups can traverse it. The template bound limits library-requested format
operations, but a single lookup, conversion, or `__format__` implementation may
execute arbitrary Python. Native percent/brace operations may also allocate
large intermediate strings, including from width specifications, before the
result can be clipped. This is a retained-data bound, not a transient-memory or
CPU sandbox.

An ordinary `Exception` from conversion, mapping lookup/truthiness, format
mismatch, or `__format__` becomes `<message formatting failed>`. Except for
recursive-conversion attempts described below, the normal filter and dispatch
pipeline receives that message. Increment a new `message_format_errors` logger
counter once per failed call, including limit and recursive-conversion
failures; increment `message_truncations` once when a successful result is
clipped. These fixed-cardinality counters are separate from queue drops. No
partial formatted output or exception text is emitted.

`MemoryError` and exceptions outside `Exception` (including `KeyboardInterrupt`,
`SystemExit`, and `GeneratorExit`) propagate without emitting the record. The
conversion guard must remain active through cleanup of temporary Python
references and reset on every exit. A nested log call requiring conversion may
pass its level gate but must not attempt another conversion. Increment that
nested call's `message_format_errors` counter once, return `None`, and drop it
before record construction, filters, or dispatch. Do not send a nested sentinel
through filters: this stops conversion-time re-entry. The outer conversion may
complete normally; a dropped nested call does not poison its result. If the
outer conversion itself raises an ordinary exception, its own call emits the
sentinel and increments its counter once, after leaving the conversion guard.
Hold a separate caller-thread sentinel-dispatch guard throughout that failed
record's synchronous filter and dispatch pipeline, including cleanup. While
either guard is active, apply the same count-once, return-`None`, pre-filter
drop rule to calls requiring conversion, across all logger instances. Reset
both guards on every exit. This also stops a sentinel filter from recursively
logging another failing interpolation. A nested no-argument `str` or `str`
subclass call follows the direct path and bypasses both guards because it
invokes no conversion hook. Arbitrary recursion using only that legacy path is
outside this guard contract. Counter updates and fallback creation must not
call user formatting methods.

No diagnostic is sent recursively through a logger, and
`logging.raiseExceptions` does not control this policy. This differs from
handlers which use stdlib `handleError()` to print a diagnostic.[^1] Ordinary
formatting errors are contained, while call-shape/configuration errors remain
visible programming errors.

The exception/stack budgets from [ADR 0001][capture] remain independent and
unchanged: message arguments are not exception `args_repr`. Failed message
formatting does not prevent requested exception capture on a record that passes
filters. Like that capture mechanism, interpolation cannot pre-empt a user
conversion already executing. Neither feature promises bounded total caller
latency for hostile Python objects.

## Filter, handler, and adapter contract

All logger and handler filters see final `message` text, including truncation
suffixes or the failure sentinel. They do not receive raw arguments or a raw
format string. This preserves the current record shape and avoids executing
conversions again for each filter, handler, or propagation target.
Interpolation runs even if a later name-only filter rejects the record;
delaying it past such filters is a separate optimization requiring an explicit
capability contract.

`extra` retains its existing key/value validation, limits, precedence, reserved
names, and enrichment behaviour. A message mapping is never merged into it.
Structured fields are independently selected by layouts and transports. No new
record fields or reserved `extra` names are necessary for this design.

`StdlibHandlerAdapter` continues to construct
`LogRecord(msg=final_text, args=(), …)`. Consequently, `getMessage()` returns
that text unchanged, including percent signs and braces; it never interpolates
twice. Adapter filters which inspect `msg`/`args` see this normalized
representation, not the original stdlib template/argument pair. Existing
exception text and stack conversion remain unchanged. Template-based
aggregation in third-party handlers is not provided by this contract.

## Existing percent layout contract

This design preserves the existing percent record-layout language. It does not
expand it to the Python percent operator used for message interpolation. The
distinction is intentional: extending layouts would reinterpret strings that
currently render literally and would require a separate migration choice.

- Built-in fields remain `name`, `levelname`, `levelno`, `message`, and
  `asctime` and take precedence over record key-values. Other names are looked
  up directly in the record's `key_values`. Missing fields render as an empty
  string without a construction or rendering error. Names such as `created`,
  `lineno`, `pathname`, `funcName`, `thread`, and `process` have no built-in
  field mapping and normal context and `extra` admission rejects them as
  reserved. Direct Rust construction with `FemtoLogRecord::with_metadata` can
  supply them because that constructor skips admission. The renderer uses such
  values when present. Preserve this lookup policy in both styles.
- Directives remain `%(field)s`, `%(field)d`, `%(field)f`, and `%%`. String
  conversion uses the field text; integer conversion parses a signed 64-bit
  integer; float conversion parses a 64-bit float and prints six fractional
  digits. Missing or unparsable numeric values render empty. The native
  `levelno` representation remains unchanged, without a new stdlib-level
  remapping.
- Width, flags, precision, and other conversion letters remain unsupported.
  For example, `%(levelname)-8s` and `%(x).2f` remain literal text, not padded
  or rounded fields. Malformed syntax preserves its `%` and resumes scanning
  immediately after it, so later valid directives and escapes still work. It is
  not a construction error and is not a promise to copy the entire malformed
  suffix unchanged.
- `asctime` formats the record timestamp in UTC using the existing Chrono
  patterns. An absent or invalid `datefmt` falls back to `%Y-%m-%d %H:%M:%S`
  without raising. Keep this fallback for both percent and brace layouts;
  `datefmt` errors are distinct from rejected brace-layout syntax. This is not
  a promise of complete Python `strftime` parity.
- After the layout, append captured stack text first and exception text second,
  each preceded by a newline when present. Preserve this order for both styles.

Brace layouts use the same field resolver, missing-field policy, timestamp
fallback, and payload suffixes. Their grammar still restricts which metadata
keys can be named, as specified below. `message_style` never changes these
record-layout rules: Python message `%` interpolation supports width, flags,
and precision even though percent record layouts do not.

## Independent record-layout styles

Add `FormatterBuilder.with_style(style)` to Python and a corresponding Rust
style enum, defaulting to percent. Formatter entries in `dictConfig()` accept
`style="%"` or `style="{"`. Neither setting changes `message_style`. Use the
existing compiled percent renderer unchanged, including its permissive handling
of malformed directives. Compile brace layouts once at construction; rendering
must not parse the layout or invoke Python.

The initial brace grammar is deliberately small: literal text, `{{`/`}}`, and
`{identifier}` or `{identifier!s}`. Identifiers use ASCII letters/underscore
followed by letters/digits/underscore. Resolve built-in fields (`name`,
`levelname`, `levelno`, `message`, and `asctime`) and structured fields whose
keys match that grammar, using the existing percent field resolver. Other
admitted metadata keys, such as `request-id`, dotted names, or non-ASCII keys,
cannot be addressed by this first brace grammar: `{request-id}` is a
construction error even though `%(request-id)s` works. Keeping field names
restricted makes the initial parser small and unambiguous alongside the ban on
attribute/index traversal. Applications with those keys must retain percent or
callable layouts, or explicitly rename their structured keys before migrating.
Missing supported fields render empty, matching the existing percent renderer.
Values use the same string representation as those fields today. No positional
fields, attribute/index traversal, other conversions, nested fields, or format
specifications are accepted. Invalid brace syntax fails construction with
`ValueError` at the Python boundary and a typed error in Rust; it never fails
for the first time on a worker. This is a documented subset of stdlib brace
layouts, not full `str.format` parity.

Dollar style and unknown style values raise `ValueError`; non-string Python
style values raise `TypeError`. Do not infer a style from a layout's content.
With no explicit format, use `%(message)s` or `{message}` according to style.
`datefmt` retains the existing timestamp implementation and its documented
semantics. New layout errors must be validated before replacing live
configuration, preserving existing handlers if configuration fails.

## Configuration reachability

### Text handlers and Python configuration

Support percent and brace layouts on stream, file, rotating-file, and
timed-rotating-file handlers through direct `FormatterBuilder` attachment and
named `ConfigBuilder` registrations. Keep `dictConfig()` on that same
registration/build path; no configuration parser should implement a separate
renderer.

Wire `fileConfig()` rather than deleting its dormant formatter parser. Today
its guard removes the `[formatters]` section before parsing and rejects a
non-empty section; handler `formatter=` is also rejected. Remove those guards
when support lands. Parse `[formatters] keys`, each referenced
`[formatter_<id>]` section's `format`, `datefmt`, and optional `style`, and
handler `formatter=<id>` into the existing `dictConfig()` representation. That
path registers definitions through `ConfigBuilder.with_formatter` and resolves
references for text handlers. Preserve layout percent tokens verbatim; INI
defaults substitution for handler constructor arguments must not interpolate
formatter text or date patterns. Missing sections, unknown formatter IDs,
unsupported options, unsupported styles, and invalid brace syntax raise
`ValueError` before publishing replacement configuration. Do not introduce
formatter factories, arbitrary class loading, or `eval` through this path.

Wire `basicConfig(format=..., datefmt=..., style=...)` through the same
builder, including corresponding optional `BasicConfig` dataclass fields. This
includes the existing percent style with omitted or explicit `style="%"`, as
well as the new brace style. With none of these options supplied, preserve
today's default output. When `format` is supplied, use it as the layout. When
`datefmt` is supplied without `format`, preserve the shipped standard-library
layout, `%(levelname)s:%(name)s:%(message)s`, rather than the message-only
default above; a future style must keep that datefmt-only layout. Apply this to
handlers constructed from `filename`/`stream`. For an explicit `handlers`
iterable, reject simultaneous formatter options with `ValueError` before
changing the root; arbitrary already-built handlers need not expose a mutable
formatter. Preserve existing root configuration semantics: `force=True` clears
handlers first; configuration and level updates still run without `force`. In
particular, supplied `handlers` are added even to an already-configured root.
Do not introduce stdlib-style no-op semantics in this task. Validate new
formatter options before changing handlers, including forced replacement;
regression tests must cover configured roots with and without `force`.

**Implemented percent subset (2026-12-01):** `basicConfig()` accepts `format`
and `datefmt` now; see the
[ADR-0012 addendum](adrs/adr-0012-message-interpolation-and-layout-styles.md).
An explicit empty `format` selects message-only output, and `datefmt` without
`format` selects `%(levelname)s:%(name)s:%(message)s` for baseline parity.
Style selection and brace layouts remain future work.

### Network handlers

Socket and HTTP handlers keep their transport serializers and do not acquire
`with_formatter`. Socket output remains framed MessagePack; HTTP output remains
record serialization with its existing URL-encoded/JSON choices. Human-readable
layouts would replace structured fields with presentation text and change the
receiver contract. Message interpolation still determines the message field
before serialization, but record layout does not rewrite the wire payload.

Keep the supported socket class names in `dictConfig()` and `fileConfig()`.
These are `logging.handlers.SocketHandler`, `femtologging.SocketHandler`, and
`femtologging.FemtoSocketHandler`. They still work without a layout. Reject a
handler-level `formatter` option with `ValueError` naming the handler and
option before constructing handlers or replacing live configuration.

HTTP remains available via its direct handler and builder APIs. `dictConfig()`
and `fileConfig()` continue to raise the unsupported-class `ValueError` for
`logging.handlers.HTTPHandler` and `femtologging.FemtoHTTPHandler`, with or
without a formatter option on an otherwise valid entry. The formatter-option
error applies to supported socket entries. HTTP requires no special
configuration validation beyond class resolution.

Direct Python network builders expose no `with_formatter` method
(`AttributeError` on an attempted call). Rust callers cannot compile a call to
an absent method. A formatter registered elsewhere must never be applied to a
network handler.

## Rust boundary and migration

Python message interpolation is an inbound-adapter feature. Rust macros retain
their existing `format_args!`/`Display` contract and level gating; `log` and
`tracing` bridges continue to materialize their own message text before core
dispatch. Do not queue borrowed `fmt::Arguments`, reinterpret Rust messages as
Python syntax, or apply the new Python conversion limits to native messages.
The compiled record layout can serve either origin once text is owned.

Today the shipped percent renderer and the builder's internal `build()` are
Python-feature-gated, as is runtime configuration application. Rust-only
callers can declare formatter definitions and attach custom formatter
implementations, but cannot construct the shipped percent renderer through the
public builder. This design makes native layout construction reachable without
expanding the Python manager into a second global Rust runtime:

- Make `FormatterBuilder::build()` a public, feature-independent operation
  returning `Result<SharedFormatter, LayoutBuildError>` for either style. Export
  `SharedFormatter`, the layout style enum, and the typed build error at the
  crate root. Keep concrete percent/brace renderers encapsulated;
  `SharedFormatter::format(&record)` supplies the public rendering operation.
- Add a feature-independent `ConfigBuilder::build_formatters()` which compiles
  its registered definitions into a map of IDs to `SharedFormatter`, returning
  an error that identifies any invalid definition. Native callers select a
  compiled instance and pass it to the existing text-handler `with_formatter`
  path. Building the map neither opens handlers nor applies global
  configuration. Unknown IDs in caller lookup are absent map entries;
  unresolved named IDs passed directly to handler builders retain their
  existing build errors.
- Keep Python runtime configuration application feature-gated, but make it
  consume the same compiled-map operation. Python callable adapters remain
  behind the Python feature. Removing a guard from the whole configuration
  module is not the specified implementation.
- Retain `format_string()` and `datefmt_string()` as public declaration
  inspection APIs, with native tests for defaults and configured values. Lack
  of in-repository callers is not evidence that downstream callers do not use
  them. Both renderers must build and render in an external-consumer test with
  the Python feature disabled, and attach to native text handlers.

Existing single-string calls, percent layouts, callable formatters, and
configuration without `style` require no migration. After implementation,
applications can replace caller-side formatting with `%` arguments or opt into
brace messages explicitly. Existing `dictConfig()` percent configurations stay
valid; brace layout configurations must satisfy the restricted grammar above.
Until then, guides must continue describing the current unsupported API, and
benchmark adapters must report unsupported cases rather than silently emulate
them. These design examples must not enter the executable users' guide before
implementation lands.

## Validation and performance acceptance

### Existing-layout baseline before new features

[Roadmap task 3.5.6][layout-roadmap] establishes end-to-end pytest and
pytest-bdd coverage on the current API independently of message arguments or
brace support. Some Python builder and `dictConfig()` output tests already
exist; extend them rather than treating all percent coverage as Rust-only. The
current formatter-registration BDD scenario stores a brace-looking string and
checks configuration, not emitted output. Replace that scenario with
percent-layout scenarios which emit, flush/drain, and assert real output through
`FormatterBuilder`, `ConfigBuilder`, and `dictConfig()`.

The baseline must cover `asctime` with valid and invalid `datefmt`, `d`/`f`
conversions and invalid numeric values, unknown fields (including the named
stdlib attributes above), stack then exception suffixes, `%%`, malformed
syntax, and unsupported width/precision through `dictConfig()`. Exercise
`FormatterBuilder` on stream, rotating-file, and timed-rotating-file handlers
as well as the existing file path; callable-formatter tests do not establish
this integration. Cover percent `basicConfig(format=..., datefmt=...)` output,
which is now supported; keep rejection tests for `style` and the other
unsupported keywords. Assert output after deterministic drain, not just a
configuration snapshot, and control time when asserting timestamps or rollover
behaviour.

Also pin the admission boundary. Assert that Python context and `extra` reject
reserved names such as `created` and `lineno`. A native formatter test must
render those same names from a record built directly with
`FemtoLogRecord::with_metadata` and show that a metadata entry cannot override
a built-in field such as `message`.

Use Rust proptest to generate malformed percent directives from known invalid
forms, followed by a separator and a valid field or `%%`. Compare rendered
output with the expected literal malformed text and expanded suffix. Keep fixed
cases for individual directives and numeric fallbacks.

### Wiring and new-feature acceptance

[Task 3.5.3][layout-roadmap] extends rendered-output BDD scenarios to brace
layouts through direct and registered builders. [Task 3.5.4][layout-roadmap]
adds percent and brace `dictConfig()` BDD rendering when its style wiring
lands; percent `basicConfig` support tests have already replaced the rejection
expectation, brace support tests follow with the style wiring, and rejection
tests remain for genuinely unsupported or conflicting options.
[Task 3.5.7][layout-roadmap] proves INI formatter routing and error atomicity;
[task 3.5.8][layout-roadmap] proves Rust-only construction, rendering, and
handler attachment for both styles; [task 3.5.9][layout-roadmap] proves network
option rejection without changing serializer output. Each task's success
criteria are release gates, not assertions that these features exist today.

For task 3.5.3, use Rust proptest to generate brace layouts from the supported
grammar and to exercise arbitrary text. Compare generated valid layouts with
their expected literal and field segments, including escaped braces, and
compare equivalent named fields with the percent renderer. The parser must
never panic on generated input. Generate invalid templates separately to assert
the typed build error.

The message-argument tasks 3.5.1–3.5.2 and release task 3.5.5 additionally
require unit and behavioural coverage for:

- Re-entrant conversion with a sentinel-logging filter: nested calls are counted
  and dropped before filters, while outer success and outer failure each follow
  their specified result. String-subclass templates with arguments match the
  stdlib oracle. No-argument subclass calls, including while a guard is active,
  preserve the underlying text without calling an overriding `__str__`.
- Every logger method, alias, exception sentinel path, module-level function,
  and stub; no-argument literals containing `%`, `%%`, and braces.
- Differential percent tests against `logging.LogRecord.getMessage()` for
  tuples, numeric formats, single non-empty/empty mappings, custom mappings,
  and non-string messages. Pin normalization before message conversion with a
  mapping whose first truthiness check changes the message. Test explicit brace
  positional and mapping calls.
- Disabled calls with raising `__str__`, `__repr__`, mapping methods, and
  `__format__`: none executes; existing invalid-context errors still occur.
- Mismatches, ordinary conversion failures, fatal exceptions, recursion,
  UTF-8 boundaries, 32/33 arguments, and template/output limit boundaries; each
  applicable counter increments once and no raw payload is retained.
- `bytebudget` integration at template/output admission: exact-limit acceptance,
  one-byte-over rejection or truncation as appropriate, multibyte UTF-8
  prefixes, suffix charging inside the limit, checked-arithmetic failure,
  unchanged state after rejected reservations, and balanced release after
  prefix trimming. Assert the emitted byte length as well as the recorded
  charge.
- Use Hypothesis to exercise the Python boundary with generated Unicode text
  and lengths around both byte limits. Assert valid UTF-8, the longest prefix
  that fits with the suffix when truncated, unchanged exactly fitting output,
  and rejection of oversized templates before interpolation. Use Rust proptest
  to exercise the accounting against a reference model with generated reserve
  and release sequences. Assert that rejections leave the charge unchanged,
  that releases balance accepted charges, and that the budget is never
  exceeded. The reference model and fixed boundary cases suffice for this
  integration task. Checked arithmetic and budget admission are supplied by
  `bytebudget`, so the implementation does not require a new formal proof or
  bounded model checker.
- Filter ordering and final-message views, bounded exception capture despite a
  message failure, handler snapshots, propagation, and adapter `getMessage()`.
- Weak-reference lifetime tests after accepted calls, queue saturation,
  disconnected dispatch, and shutdown, plus mutation-after-return tests. Use a
  Hypothesis state machine with controlled queue and worker transitions to vary
  submit, drain, disconnect, and shutdown orderings, including submissions
  while saturated. Release the test's own strong references after each call and
  check that its argument is no longer reachable while accepted records may
  still be queued. Keep fixed tests for each outcome.
- Brace parser/renderer unit tests without Python; configuration round trips,
  unchanged percent output, inaccessible metadata keys, invalid syntax before
  live replacement, and `basicConfig` defaults, explicit handlers, and
  configured roots with and without `force`.

Use the [benchmark design §11.1][budgets] on the same pinned host/interpreter,
configuration, and significance method. Against the pre-change release, reject
significant regressions above 3% for disabled literals, 5% for enabled literal
null calls and drained throughput, 5% p50/10% p99 for queued caller latency,
and 10% peak memory without an explicitly reviewed justification. Configuration
warns above 10% and fails above 20%. Correctness mismatches and non-saturation
drops always fail.

New argument cases have no valid pre-change femtologging timing baseline:
record the old version as unsupported. Establish separate percent and brace
baselines, report both caller and drained costs, then enforce the corresponding
3% disabled/5% enabled budgets on subsequent changes. Compare enabled arguments
with a separately labelled, semantically equivalent caller-preformatted case
that includes that formatting cost; do not claim a speedup over `TypeError`.
Test filter rejection and saturation explicitly to expose the eager trade-off.
Performance results may require revisiting this design; they may not silently
change its ownership or failure semantics.

[^1]: [Python logging reference](https://docs.python.org/3.14/library/logging.html#logging.Formatter).

[^2]: [CPython logging implementation](https://github.com/python/cpython/blob/3.14/Lib/logging/__init__.py),
    `LogRecord.__init__` and `getMessage`.

[^3]: [bytebudget accounting model](https://docs.rs/bytebudget/0.0.1-rc.1/bytebudget/).

[capture]: adrs/adr-0001-python-exception-logging.md#bounded-capture-and-truncation-markers
[budgets]: benchmarking-and-optimization-design.md#111-regression-gates

[layout-roadmap]: roadmap.md#35-message-arguments-and-independent-layout-styles

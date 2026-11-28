# Message interpolation and record layout design

## Status and scope

This is the proposed implementation contract for
[ADR 0012](adrs/adr-0012-message-interpolation-and-layout-styles.md) and
[issue #697](https://github.com/leynos/femtologging/issues/697). None of the
new APIs below exists in 0.2.0-beta1. That release rejects message arguments
and non-string messages with `TypeError`; its formatter layouts are
percent-only.

Message interpolation produces the record's `message`. Record layout later
combines that text with logger name, level, time, and structured fields.
Python's formatter `style` selects the latter operation, not the former.[^1]
This distinction also applies here.

## Python call contract

Extend `log`, `debug`, `info`, `warning`, `error`, `critical`, and `exception`
with positional arguments and a keyword-only `message_style`, defaulting to
`"%"`. Preserve existing positional-only parameters, keyword options, aliases,
and return types. The proposed general signature is:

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

_Table 1: Proposed message syntax, independent of record layout._

### Percent and brace semantics

For the percent path, obtain `str(message)` once, except that an existing
string takes the direct path. With no arguments, perform no interpolation,
including no `%%` substitution. With arguments, use Python's Unicode percent
operator, preserving numeric conversions, precision, width, `%s`, and `%r`.
Normalize a single non-empty `collections.abc.Mapping` to the operand as
`logging.LogRecord` does; otherwise retain the positional tuple. In particular,
an empty mapping remains a tuple operand. Do not enumerate or copy a mapping.
Check the normalized operand for truthiness again before applying `%`, as
`getMessage()` does. Use the stdlib implementation as a differential test
oracle.[^2]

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
   proposal does not reuse `inspects_traceback()` as a message capability.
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

| Component                  | Limit and action                                                                      |
| -------------------------- | ------------------------------------------------------------------------------------- |
| Positional arguments       | 32; exceeding this yields the failure sentinel without visiting arguments.            |
| Interpolation template     | 64 KiB UTF-8; exceeding this yields the failure sentinel before interpolation.        |
| Newly materialized message | 64 KiB UTF-8, including an ASCII `...` truncation suffix.                             |
| Error detail retained      | None; only fixed text and integer counters.                                           |
| Nested message conversion  | One active conversion per caller thread; recursive attempts use the failure sentinel. |

_Table 2: Proposed retained-data and entry bounds._

The no-argument `str` path preserves the existing complete string without a new
limit. This exception is necessary for additive compatibility; it means the
proposal does not impose a global record-size bound. A non-string message with
no arguments is converted once and its result is truncated to the message
limit, without treating it as a template. For an interpolated call, an
oversized converted template fails instead of being truncated into new syntax.

Bound UTF-8 copying without encoding an entire oversized result into an
additional temporary buffer. Retain no raw arguments, template, exception
traceback, or error representations for diagnostics. The argument-count bound
does not bound a mapping's size; only referenced keys are accessed. The
template bound limits library-requested format operations, but a single lookup,
conversion, or `__format__` implementation may execute arbitrary Python. Native
percent/brace operations may also allocate large intermediate strings,
including from width specifications, before the result can be clipped. This is
a retained-data bound, not a transient-memory or CPU sandbox.

An ordinary `Exception` from conversion, mapping lookup/truthiness, format
mismatch, or `__format__` becomes `<message formatting failed>`. The normal
filter and dispatch pipeline receives that message. Increment a new
`message_format_errors` logger counter once per failed call, including limit
and recursive-conversion failures; increment `message_truncations` once when a
successful result is clipped. These fixed-cardinality counters are separate
from queue drops. No partial formatted output or exception text is emitted.

`MemoryError` and exceptions outside `Exception` (including `KeyboardInterrupt`,
`SystemExit`, and `GeneratorExit`) propagate without emitting the record. The
conversion guard must remain active through cleanup of temporary Python
references and reset on every exit. A nested log call requiring conversion may
pass its level gate but must not attempt another conversion; its sentinel and
counter follow the same pipeline. A nested no-argument string call needs no
conversion and retains its existing behaviour. Counter updates and fallback
creation must not call user formatting methods.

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
record fields or reserved `extra` names are necessary for this proposal.

`StdlibHandlerAdapter` continues to construct
`LogRecord(msg=final_text, args=(), …)`. Consequently, `getMessage()` returns
that text unchanged, including percent signs and braces; it never interpolates
twice. Adapter filters which inspect `msg`/`args` see this normalized
representation, not the original stdlib template/argument pair. Existing
exception text and stack conversion remain unchanged. Template-based
aggregation in third-party handlers is not provided by this contract.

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

Wire `basicConfig(format=..., datefmt=..., style=...)` through the same
builder, including corresponding optional `BasicConfig` dataclass fields. With
none of these supplied, preserve today's default output. When any is supplied,
use the selected style and message-only default above unless `format` is
explicit. Apply this to handlers constructed from `filename`/`stream`. For an
explicit `handlers` iterable, reject simultaneous formatter options with
`ValueError` before changing the root; arbitrary already-built handlers need
not expose a mutable formatter. Already-configured roots still follow the
existing `force`/no-op rules, with validation before any forced replacement.

## Rust boundary and migration

Python message interpolation is an inbound-adapter feature. Rust macros retain
their existing `format_args!`/`Display` contract and level gating; `log` and
`tracing` bridges continue to materialize their own message text before core
dispatch. Do not queue borrowed `fmt::Arguments`, reinterpret Rust messages as
Python syntax, or apply the new Python conversion limits to native messages.
The new compiled record layout can serve either origin once text is owned.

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

Implementation is complete only with unit and behavioural coverage for:

- Every logger method, alias, exception sentinel path, module-level function,
  and stub; no-argument literals containing `%`, `%%`, and braces.
- Differential percent tests against `logging.LogRecord.getMessage()` for
  tuples, numeric formats, single non-empty/empty mappings, custom mappings,
  and non-string messages; explicit brace positional and mapping tests.
- Disabled calls with raising `__str__`, `__repr__`, mapping methods, and
  `__format__`: none executes; existing invalid-context errors still occur.
- Mismatches, ordinary conversion failures, fatal exceptions, recursion,
  UTF-8 boundaries, 32/33 arguments, and template/output limit boundaries; each
  applicable counter increments once and no raw payload is retained.
- Filter ordering and final-message views, bounded exception capture despite a
  message failure, handler snapshots, propagation, and adapter `getMessage()`.
- Weak-reference lifetime tests after accepted calls, queue saturation,
  disconnected dispatch, and shutdown, plus mutation-after-return tests.
- Brace parser/renderer unit tests without Python; configuration round trips,
  unchanged percent output, inaccessible metadata keys, invalid syntax before
  live replacement, and `basicConfig` defaults, explicit handlers, `force`, and
  no-op behaviour.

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
Performance results may require revisiting the proposal; they may not silently
change its ownership or failure semantics.

[^1]: [Python logging reference](https://docs.python.org/3.14/library/logging.html#logging.Formatter).

[^2]: [CPython logging implementation](https://github.com/python/cpython/blob/3.14/Lib/logging/__init__.py),
    `LogRecord.__init__` and `getMessage`.

[capture]: adrs/adr-0001-python-exception-logging.md#bounded-capture-and-truncation-markers
[budgets]: benchmarking-and-optimization-design.md#111-regression-gates

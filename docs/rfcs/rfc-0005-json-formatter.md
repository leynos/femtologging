# RFC 0005: JSON formatter

## Preamble

- **RFC number:** 0005
- **Status:** Proposed
- **Created:** 2026-12-01
- **Audience:** application authors, operators, and logging implementers.
- **Scope:** native JSON rendering through existing formatter configuration.

## Summary

Add `JsonFormatter`, a native formatter that emits a versioned JSON envelope
with typed fields and structured exception data. Applications select it on an
ordinary femtologging handler, through a named formatter definition, or through
`basicConfig(formatter=JsonFormatter())`. The proposal adds no processor chain
or second configuration system.

The formatter consumes the owned record defined by [RFC 0002][fields]. It does
not collect context or decide field precedence. Those operations finish before
dispatch, under [RFC 0003][binding] and [RFC 0004][context-filter]. Successful
output contains one compact JSON object per physical line. An explicit, bounded
diagnostic object replaces a record that cannot be rendered.

## 1. Conformance basis and current state

The implementation baseline is femtologging commit
`161cf13973ed256d4a87a069906c383bc48f5ac5`, inspected on 2026-12-01. The
2026-12-01 maintainer request supplies the feature scope; no repository terms
of reference defines structured logging separately. Companion RFCs remain
proposals. This RFC records design decisions, not implementation evidence.

The current guide demonstrates JSON through a Python callable, and its example
receives custom values as strings. `PythonFormatter` attaches to Python and
builds a record dictionary during rendering. Native handlers already consume the
`FemtoFormatter` trait through `SharedFormatter`; that seam provides the
integration point.[^1] `FormatterBuilder` and `dictConfig()` currently describe
percent layouts, so accepting a native structured formatter requires explicit
builder and configuration changes.[^2]

The repository already has versioned exception and stack payloads and uses
`serde_json` for HTTP records. The HTTP envelope is a separate transport
contract.[^3] This proposal reuses the payload types and JSON library without
reusing the HTTP envelope. Recheck these findings after formatter, record, or
exception-schema changes. The envelope table serves consumers; the integration
contract serves implementers; the failure policy serves operators.

## 2. Requirements

| ID      | Required behaviour                                                                                         | Owning mechanism                           |
| ------- | ---------------------------------------------------------------------------------------------------------- | ------------------------------------------ |
| JSON-01 | Select JSON through existing formatter attachment and named configuration.                                 | Native formatter registration              |
| JSON-02 | Preserve admitted scalar types and distinguish absent fields from null values.                             | Typed record serialization                 |
| JSON-03 | Emit a versioned envelope with no metadata collisions or trailing traceback text.                          | Envelope and payload contract              |
| JSON-04 | Return valid UTF-8 JSON without literal line separators, with at most 1,048,576 bytes per rendered record. | Bounded serializer and diagnostic envelope |
| JSON-05 | Render entirely from the owned native snapshot without Python callbacks or context reads.                  | `FemtoFormatter` implementation            |
| JSON-06 | Retain existing text defaults and independent HTTP and MessagePack wire contracts.                         | Explicit adoption and transport boundary   |

_Table 1: JSON requirements and their owning mechanisms._

Flat JSON, configurable serializers, arbitrary Python-object encoding,
redaction policy, and replacement transport protocols are outside this
proposal. Field admission belongs to RFC 0002; third-party stdlib ingestion
belongs to [ADR 0014][stdlib-adr].

## 3. Proposed design

### 3.1. Public interface and configuration

The proposed constructor takes no options. The following example describes
future behaviour and uses the existing logging-call shape.

```python
from femtologging import JsonFormatter, basicConfig, get_logger

basicConfig(level="INFO", formatter=JsonFormatter())
get_logger("jobs.worker").info(
    "Job completed",
    extra={
        "job_id": 42,
        "cached": False,
        "duration_ms": 12.5,
        "request_id": "req-7",
    },
)
```

`JsonFormatter` is an immutable native formatter. Stream, file, rotating-file,
and timed-rotating-file builders accept its instance through `with_formatter()`.
`ConfigBuilder.with_formatter("json", JsonFormatter())` registers the same
definition for reuse by name. Rust callers construct the native formatter
without enabling the Python feature.

The Python conversion path recognizes native formatter instances before its
generic callable or `.format(record)` branch. Named registration resolves to
the same native `SharedFormatter`; neither path wraps a Python callback. This
contract also applies to [RFC 0006's `KeyValueFormatter`][key-value]. These
objects implement femtologging's handler contract; this RFC does not declare
them subclasses of `logging.Formatter`.

`basicConfig()` and `BasicConfig` gain a `formatter` argument. Combining it
with explicit `format`, `datefmt`, `style`, or `handlers` arguments raises
`ValueError` before configuration takes effect. Layout style work follows the
existing roadmap phase 3.5; this proposal must reconcile with that work rather
than add another layout selector. `format="json"` remains a layout string.

`dictConfig()` gains an explicit built-in formatter-class allowlist. The
following fragment defines a formatter for an existing handler's
`"formatter": "json"` reference.

```python
formatter_definitions = {
    "json": {"class": "femtologging.JsonFormatter"},
}
```

The allowlist includes `femtologging.JsonFormatter` and
`femtologging.KeyValueFormatter`. It performs no dynamic import or arbitrary
factory call, so `allow_factories=False` does not disable these definitions.
Unknown classes, unsupported options, and combinations with layout options
raise configuration errors before runtime publication. A missing `class`
retains the existing layout definition. Direct native handler attachment can
land independently of these named and declarative configuration extensions.

Roadmap items 3.5.7 and 7.3.5 sequence the corresponding `fileConfig()` path.
Its `[formatter_<name>]` sections use the same `class` allowlist and definition
model. `KeyValueFormatter` reads `key_order` as a raw JSON array string,
decodes it with `json.loads()`, and applies the constructor's validation, as
shown in RFC 0006. This path evaluates neither Python expressions nor generic
keyword-argument dictionaries. Native attachment and other configuration routes
do not depend on the INI extension.

### 3.2. Envelope and scalar values

The normal envelope has the members in Table 2. The serializer writes them in
that order and writes custom fields in lexical key order. JSON consumers must
not infer semantics from object-member order.[^4]

| Member           | Type and meaning                                                                               |
| ---------------- | ---------------------------------------------------------------------------------------------- |
| `schema_version` | Integer `1`, identifying this formatter's envelope.                                            |
| `timestamp`      | Record capture time in UTC RFC 3339 form, with nine fractional digits and `Z`.                 |
| `level`          | The record's canonical level string, such as `INFO` or `WARN`.                                 |
| `logger`         | The record's source logger name. A private dispatch route does not replace it.                 |
| `message`        | The already interpolated message string.                                                       |
| `fields`         | Object containing every admitted custom field, including an empty object when no fields exist. |
| `exc_info`       | Existing versioned `ExceptionPayload` object, omitted when absent.                             |
| `stack_info`     | Existing versioned `StackTracePayload` object, omitted when absent.                            |

_Table 2: Version 1 normal JSON envelope._

RFC 0002 owns the scalar domain and numeric ranges. Strings remain strings,
integers remain integer tokens, finite floats remain numeric tokens, booleans
become `true` or `false`, and `None` becomes `null`. The serializer does not
coerce large integers through a floating-point intermediate. Consumers that
decode every number as binary64 may lose integer precision; JSON itself does
not require arbitrary-precision consumer arithmetic.[^4]

The following example expands whitespace for readability. Actual output is
compact and contains no indentation or trailing newline; the handler supplies
its normal record terminator.

```json
{
  "schema_version": 1,
  "timestamp": "2026-12-01T18:00:00.000000000Z",
  "level": "INFO",
  "logger": "jobs.worker",
  "message": "Job completed",
  "fields": {
    "cached": false,
    "duration_ms": 12.5,
    "job_id": 42,
    "request_id": "req-7"
  }
}
```

The nested `fields` object separates application data from envelope metadata.
Shared reserved-key validation still applies. The formatter never promotes a
custom field into an envelope member or substitutes `str()` or `repr()` for an
unsupported value.

The serializer preserves Unicode and applies JSON string escaping to every
string, including keys and exception text. It additionally escapes U+007F
through U+009F, U+2028, and U+2029, covering terminal controls and Unicode line
separators. Backslashes remain distinguishable from actual control characters.

### 3.3. Exceptions and native execution

`exc_info` and `stack_info` reuse their existing schema versions and validation
rules. They are nested objects, never JSON strings containing another encoded
object. The formatter appends no textual traceback. An envelope version does
not replace the independent payload version, and unknown payload versions
produce the diagnostic envelope below.[^3]

Serialization borrows the record and uses the existing `serde_json` library
with a bounded writer. It must not construct an unbounded intermediate JSON
value, clone the exception tree, or stringify custom values. Payload traversal
must remain stack-safe within the existing validation depth and node limits;
calling a recursive serializer without enforcing those limits is insufficient.
Checked timestamp conversion reports an out-of-range timestamp as a formatting
failure rather than panicking or substituting the current time.

The formatter reads the captured record only. It neither re-enters Python nor
reads `ContextVar` state on a handler worker. Choosing a handler formatter does
not change the logging method's existing producer-side return value.[^5]

### 3.4. Output bound and failure behaviour

Each rendered record has a fixed 1,048,576-byte UTF-8 limit, excluding the
handler's terminator. This is a new policy for the two opt-in structured
formatters. It covers the envelope, message, fields, escaping expansion, and
all exception and stack data together. Existing source capture and caller
allocations retain their own contracts; the output limit cannot retroactively
bound a message that already exists in memory.

The limit matches the existing text exception formatter's per-payload budget,
but here constrains the complete rendered record.[^6] A single bounded buffer
and checked writer reject a write before it exceeds the budget. The serializer
must account for escaping while writing; serializing without a bound and then
slicing bytes would risk both excess allocation and invalid JSON.

On failure, discard the incomplete buffer and return the diagnostic envelope:

```json
{"schema_version":1,"format_error":"output_limit"}
```

`format_error` is one of `output_limit`, `invalid_payload`,
`timestamp_out_of_range`, or `serialization_failed`. Payload version, depth,
and node-limit failures use `invalid_payload`. This alternate envelope contains
only `schema_version` and `format_error`; consumers must recognize it
separately from a normal event. The formatter includes no original data in the
fallback and does not log recursively. It returns the completed normal or
diagnostic object atomically to the handler; sink write failures remain the
handler's responsibility. Recovery from process termination or exhausted memory
is outside this contract.

## 4. Compatibility and migration

Adoption is explicit. Existing default and percent-style text output retain
their behaviour. Applications can replace their Python JSON callable with
`JsonFormatter()` after adapting consumers to the envelope and typed values.
The new envelope is not wire-compatible with an application's custom JSON
layout; this RFC provides no automatic migration of stored log data.

HTTP and MessagePack handlers retain their independent schemas and the legacy
string projection specified by RFC 0002. They do not select this text
formatter. Python callback formatters remain available, but the pre-1.0 typed
record change updates affected callers together rather than adding a parallel
source-API compatibility layer.

Envelope changes that remove a member or change its meaning or type require a
new `schema_version`. Consumers should ignore unknown optional members within a
supported version. Introducing a new diagnostic reason requires documenting its
meaning; consumers should retain unknown reason strings for diagnosis.

## 5. Gaps and verification obligations

| Gap     | Baseline to target                                                                      | Owner and unblock condition                                                              |
| ------- | --------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------- |
| JSON-G1 | Python callable rendering to a native bounded serializer and direct handler attachment. | Formatter implementation; RFC 0002's owned typed representation must exist.              |
| JSON-G2 | Layout-only named definitions to native formatter selection.                            | Configuration implementation; reconcile phase 3.5 and register both new formatter types. |
| JSON-G3 | Application-specific JSON to a documented envelope and fallback.                        | Consumer documentation; publish examples and the following acceptance evidence.          |

_Table 3: Proposed implementation gaps; none has completion evidence._

| Obligation                     | Property and method                                                                                                                      | Positive witness and negative control                                                                                                                    |
| ------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------- |
| JSON-V1 (`JSON-02`, `JSON-03`) | Generate admitted scalar records and parse the emitted JSON with an independent parser; assert value, presence, and envelope separation. | Integer bounds, null, negative zero, and a Unicode string survive; coercing `42` to `"42"` fails the oracle.                                             |
| JSON-V2 (`JSON-04`)            | Check byte bounds and framing across message, key, value, and nested payload strings, including escape expansion.                        | A small quoted/newline-containing message parses as one record; one byte over the output limit produces the exact diagnostic, never a truncated object.  |
| JSON-V3 (`JSON-03`, `JSON-05`) | Exercise native payload validation and captured-context independence through a real queued handler.                                      | A supported chained exception yields an object after the caller resets context; an unknown version or oversized payload yields the specified diagnostic. |
| JSON-V4 (`JSON-01`, `JSON-05`) | Compare direct, named, and declarative attachment with an execution-path probe below Python dispatch.                                    | All routes reach the native formatter; a Python callable control reaches the Python path, proving the probe can distinguish them.                        |
| JSON-V5 (`JSON-06`)            | Compare existing text and transport fixtures before and after explicit adoption.                                                         | Only the selected text handler emits the new envelope; applying its schema to HTTP or MessagePack fails the compatibility check.                         |

_Table 4: Required verification evidence; every obligation remains pending._

Cover every scalar type, absent/null distinctions, Unicode separator, exact
size boundary, and supported payload form. Pairwise coverage spans formatter
attachment, direct formatting or queued handler operation, context source, and
exception presence. Fully cross exception presence with the byte boundary and
each string-bearing envelope component: those combinations directly threaten
framing. Generated samples do not prove all Unicode strings or all resource
failures; the bounded-writer invariant and native-path review remain necessary.

Record caller latency, drain throughput, and allocation measurements for empty
fields, typical fields, and bounded exception payloads, comparing the existing
Python callable on the same hardware. No performance improvement is claimed
until measurements identify the executed path and retained work.

## 6. Alternatives and recommendation

Keeping only a Python callable would retain the interpreter boundary for a
common output format. Flattening fields would require collision policy at every
metadata addition. Reusing the HTTP envelope would couple a local text
formatter to a transport protocol. Truncating an encoded object would violate
JSON framing. The proposed native, nested envelope avoids those dependencies at
the cost of a defined schema and a complete-record diagnostic on overflow.

The proposal is ready for design review and implementation planning against
JSON-G1 to JSON-G3, subject to acceptance of the schema, fixed output budget,
and fallback variant. [Roadmap phase 7][roadmap] records the shared planning
basis and execution-instruction availability. Implementation and verification
remain outstanding.

[fields]: rfc-0002-typed-structured-fields.md
[binding]: rfc-0003-bound-loggers.md
[context-filter]: rfc-0004-contextvar-filter.md
[key-value]: rfc-0006-key-value-formatter.md
[stdlib-adr]: ../adrs/adr-0014-third-party-stdlib-logging.md
[roadmap]: ../roadmap.md#7-structured-logging

[^1]: [Formatter contract](../../rust_extension/src/formatter/mod.rs),
    [Python callback path](../../rust_extension/src/formatter/python.rs), and
    [current JSON example](../users-guide.md#format-output).
[^2]: [Formatter builder](../../rust_extension/src/config/formatter_builder.rs)
    and [dictionary configuration](../../femtologging/config.py).
[^3]: [Exception schema](../../rust_extension/src/exception_schema/mod.rs),
    [HTTP encoding](../../rust_extension/src/http_handler/serialize.rs), and
    [native dependencies](../../rust_extension/Cargo.toml).
[^4]: [RFC 8259](https://www.rfc-editor.org/rfc/rfc8259), sections 4 and 6.
[^5]: [Producer dispatch](../../rust_extension/src/logger/producer/mod.rs).
[^6]: [Exception text budgets](../../rust_extension/src/formatter/exception.rs).

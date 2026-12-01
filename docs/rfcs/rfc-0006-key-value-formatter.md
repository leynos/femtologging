# RFC 0006: Key-value formatter

## Preamble

- **RFC number:** 0006
- **Status:** Proposed
- **Created:** 2026-12-01
- **Audience:** application authors and logging-runtime implementers.
- **Scope:** readable native text rendering of typed structured fields.

## Summary

Add `KeyValueFormatter` for a timestamp, level, logger, quoted message, and
readable `key=value` fields. Deterministic ordering makes related records easy
to compare, and quoting distinguishes strings from numbers, booleans, and null.
Applications use the existing handler and formatter configuration.

The formatter consumes the owned typed record from [RFC 0002][fields] after
context merging and filtering. It shares the native attachment and bounded
output contracts of [RFC 0005][json]. It adds no processor configuration,
ambient-context lookup, or Python formatting callback.

## 1. Conformance basis and current state

The implementation baseline is femtologging commit
`161cf13973ed256d4a87a069906c383bc48f5ac5`, inspected on 2026-12-01. The
2026-12-01 maintainer request supplies the feature scope. No repository terms
of reference defines this feature separately. All companion RFCs remain
proposals; the contracts below have no implementation evidence.

`DefaultFormatter` currently emits the logger, level, and escaped message,
followed by stack or exception text. Percent layouts can name individual custom
fields but do not automatically show all fields.[^1] `FemtoFormatter` and
`SharedFormatter` already provide a native handler seam. This proposal adds a
renderer through that seam and retains existing default output.

Structlog's `KeyValueRenderer` demonstrates field ordering and quoting as
independent rendering concerns.[^2] The proposed femtologging renderer fixes
one typed spelling policy and uses ordinary formatter attachment. The format
contract below answers application authors' readability questions; its byte
budget and native path answer implementers' resource questions.

## 2. Requirements

| ID    | Required behaviour                                                                               | Owning mechanism                                     |
| ----- | ------------------------------------------------------------------------------------------------ | ---------------------------------------------------- |
| KV-01 | Attach an immutable native formatter through existing handlers and named configuration.          | Shared registration contract in RFC 0005             |
| KV-02 | Show every admitted field in deterministic order, with optional preferred keys first.            | Field ordering                                       |
| KV-03 | Distinguish strings from other scalars and escape ambiguous keys and values.                     | Rendering grammar                                    |
| KV-04 | Keep the header on one physical line while retaining readable optional traceback text.           | Header escaping and bounded native payload rendering |
| KV-05 | Limit the complete result to 1,048,576 UTF-8 bytes and use a bounded diagnostic on failure.      | Shared bounded writer                                |
| KV-06 | Consume only the captured native record without Python callbacks, value hooks, or context reads. | Native renderer                                      |

_Table 1: Key-value requirements and their owning mechanisms._

Colour, terminal detection, column padding, field redaction, arbitrary object
rendering, and strict logfmt compatibility are outside the proposal. The
human-readable prefix deliberately has its own grammar; [JsonFormatter][json]
provides the versioned interchange format.

## 3. Proposed design

### 3.1. Interface and registration

The proposed constructor accepts a preferred field order:

```python
from collections.abc import Sequence


class KeyValueFormatter:
    def __init__(self, *, key_order: Sequence[str] = ()) -> None: ...
```

Construction copies the sequence into an immutable native definition. A bare
string is not a valid sequence argument. Non-string entries raise `TypeError`;
duplicates, invalid field names, or more than 64 entries raise `ValueError`.
Field-name validation reuses RFC 0002, including its reserved-name rules. The
formatter never retains the caller's mutable list.

The following example describes future behaviour:

```python
from femtologging import KeyValueFormatter, basicConfig, get_logger

basicConfig(
    level="INFO",
    formatter=KeyValueFormatter(key_order=("request_id", "job_id")),
)
get_logger("jobs.worker").info(
    "Job completed",
    extra={"job_id": 42, "cached": False, "request_id": "req-7"},
)
```

Direct handler builders, `ConfigBuilder.with_formatter()`, and `basicConfig()`
use the native recognition and conflict rules in RFC 0005, section 3.1. A named
`dictConfig()` formatter definition takes this form:

```python
formatter_definitions = {
    "readable": {
        "class": "femtologging.KeyValueFormatter",
        "key_order": ["request_id", "job_id"],
    },
}
```

Roadmap item 7.3.5 adds the equivalent `fileConfig()` definition after the
existing INI formatter work in 3.5.7. The following stanza uses the same
built-in class allowlist:

```ini
[formatters]
keys=readable

[formatter_readable]
class=femtologging.KeyValueFormatter
key_order=["request_id", "job_id"]
```

The parser reads `key_order` without interpolation and decodes it with
`json.loads()`. It requires a JSON array, then applies the constructor's entry,
duplicate, and size validation. Omitting the option uses the empty order.
Malformed JSON, other decoded types, unknown classes, and unknown options fail
configuration before publication. This path uses no `eval()` or generic Python
keyword-argument expression. Other attachment routes can land before the INI
extension.

Rust callers use the native type independently of the Python feature.
Registration must not send either new formatter through `PythonFormatter`.
Formatter selection does not change the existing logging-method return value or
the record that another handler receives.

### 3.2. Header and field ordering

The header contains timestamp, level, logger, and quoted message, followed by
the optional field sequence. One ASCII space separates adjacent components; an
empty field sequence contributes no trailing space. The timestamp uses the JSON
formatter's UTC spelling and captured record time; logger and level identify
the source record, not a private dispatch route.

```plaintext
2026-12-01T18:00:00.000000000Z INFO jobs.worker "Job completed" request_id=req-7 job_id=42 cached=false
```

`key_order` emits each named field that exists, in the supplied order. Missing
preferred keys contribute nothing; a present null value still appears. All
remaining fields follow in lexical key order, separated by one space. Every
field appears exactly once, and changing the input mapping's insertion order
does not change the output.

The message always uses double-quoted string syntax. The logger uses the
string-value rule in Table 2. The level uses its canonical record spelling.
This separates message content from fields without a configurable template.

### 3.3. Scalar spelling and quoting

The following rules define the initial rendering grammar. Matching operates on
ASCII characters; other characters use the quoted form.

| Input                                                                             | Rendering rule                                     | Example                                     |
| --------------------------------------------------------------------------------- | -------------------------------------------------- | ------------------------------------------- |
| Key matching `[A-Za-z_][A-Za-z0-9_.-]*`                                           | Bare key.                                          | `request_id=req-7`                          |
| Any other admitted key                                                            | JSON double-quoted key.                            | `"request id"=req-7`                        |
| String matching `[A-Za-z_][A-Za-z0-9_.:/@+-]*`, except `true`, `false`, or `null` | Bare string.                                       | `source=worker:7`                           |
| Any other string                                                                  | JSON double-quoted string.                         | `code="200"`, `literal="false"`, `empty=""` |
| Integer                                                                           | Exact base-10 integer token.                       | `status=200`                                |
| Finite float                                                                      | JSON numeric spelling that retains a float marker. | `ratio=2.0`, `offset=-0.0`                  |
| Boolean                                                                           | Lowercase `true` or `false`.                       | `cached=false`                              |
| Null                                                                              | Lowercase `null`.                                  | `parent_id=null`                            |

_Table 2: Key and value grammar; RFC 0002 defines admissible values._

The bare-string rule excludes numeric spellings, whitespace, `=`, quotes, and
backslashes. Reserved scalar words always receive quotes when their value is a
string. A reader can therefore distinguish `count=2` from `count="2"`, and
`cached=false` from `cached="false"`. No missing field renders as null unless
the record actually contains a null value.

Quoted strings use JSON escaping, including escaped backslashes and U+0000
through U+001F. The shared helper additionally escapes U+007F through U+009F,
U+2028, and U+2029. These rules cover terminal controls and line separators.
Messages, keys, and values containing line breaks remain on the header's single
physical line. Unicode text remains readable inside quotes. There is no Python
`repr()` call, user serializer, or implicit object conversion.

### 3.4. Exceptions, limits, and failures

When present, stack and exception payloads follow the header on subsequent
lines, in the existing native formatter order: stack first, then exception. The
renderer reuses the bounded native exception presentation, including its chain,
group, capture-truncation, and depth-truncation conventions.[^3] It validates
payload versions and structural limits under RFC 0005's contract. The header's
escaping guarantee does not make the complete record single-line; traceback
presentation remains deliberately multiline. Applications requiring one
physical line select JSON.

The fixed output budget is 1,048,576 UTF-8 bytes for the complete result,
including the header, separators, and all traceback text, but excluding the
handler's final terminator. This new opt-in renderer policy also applies to
legacy messages without a source-size bound. It does not limit allocation that
happened before rendering.

Shared native helpers must accept the remaining output budget and account for
escaping as they write. The renderer must not assemble an unbounded header or
traceback and then truncate it. The budget may reject a combination whose
individual exception and stack renderings fit their existing per-payload
limits; the complete-record bound takes precedence for this formatter. The
shared helper reports byte-budget exhaustion to the formatter instead of
concealing it behind the existing text formatter's byte-truncation marker.

If the result would exceed the budget, discard it and return the fixed text:

```plaintext
femtologging [ERROR] Key/value formatting failed reason=output_limit
```

Use `invalid_payload`, `timestamp_out_of_range`, or `serialization_failed` for
the corresponding failures, as defined by RFC 0005. Diagnostics contain no
original data, retain one-line framing, and do not invoke logging again. Sink
failures remain the handler's responsibility. This policy does not promise
recovery from process termination or exhausted memory.

## 4. Compatibility and migration

Applications adopt the renderer explicitly. Default and percent layouts keep
their existing behaviour. Replacing a handwritten layout changes its textual
contract: shell commands or parsers that consume it must adopt the grammar
above. Key ordering and scalar spelling are intentional defaults, not runtime
locale settings.

HTTP and MessagePack serialization remain separate, as specified by RFC 0002.
Third-party stdlib behaviour belongs to [ADR 0014][stdlib-adr]; the renderer
consumes a record without installing an ingress bridge. Native configuration
changes update the pre-1.0 builders and affected callers together; they require
no obsolete parallel source API.

## 5. Gaps and verification obligations

| Gap   | Baseline to target                                                                              | Owner and unblock condition                                                                |
| ----- | ----------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------ |
| KV-G1 | Individually named layout fields to an automatic typed renderer with direct handler attachment. | Formatter implementation; RFC 0002 supplies the owned scalar representation.               |
| KV-G2 | Layout-only named definitions to native key-value selection.                                    | Configuration implementation shared with JSON-G2 in RFC 0005.                              |
| KV-G3 | Per-payload text bounds to one complete-record bound.                                           | Native text helpers; expose bounded writing and verify header plus traceback combinations. |

_Table 3: Proposed implementation gaps; all remain unimplemented._

| Obligation               | Property and method                                                                                     | Positive witness and negative control                                                                                                    |
| ------------------------ | ------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------- |
| KV-V1 (`KV-02`, `KV-03`) | Generate admitted key/scalar pairs and decode field tokens with an independent grammar oracle.          | Numeric-looking strings, booleans, null, and quoted keys retain their types; removing required quotes makes the oracle fail.             |
| KV-V2 (`KV-02`)          | Permute insertion order, preferred keys, and absent fields; assert stable complete output.              | Reversed input maps produce identical output; an absent preferred key emits nothing and cannot mask a present null.                      |
| KV-V3 (`KV-04`, `KV-05`) | Check separator escaping and byte accounting at exact boundaries, including native traceback rendering. | A control-character message remains one header line; escaping or a traceback that crosses the total budget produces only the diagnostic. |
| KV-V4 (`KV-01`, `KV-06`) | Exercise each attachment route and queued delivery using RFC 0005's native-path probe.                  | Context reset after capture cannot change output; a Python callback control proves the probe detects the interpreter path.               |

_Table 4: Required verification evidence; every obligation remains pending._

Cover all scalar classes, empty strings, whitespace, punctuation, terminal
controls, Unicode separators, and integer bounds. Use pairwise combinations of
preferred-key presence, attachment route, context source, and exception form.
Fully cross quoted-string expansion with output boundaries and traceback
presence because those combinations affect the shared byte budget. Generated
sampling does not prove universal grammar correctness; review the grammar and
bounded writer alongside the collected counterexamples.

Compare caller latency, drain throughput, and allocations against default text
and a Python key-value callable on identical records and hardware. Record field
cardinality and traceback presence. Performance remains unmeasured; native
execution is a required path property, not a benchmark result.

## 6. Alternatives and recommendation

A configurable template would make applications enumerate fields and repeat
quoting rules. Python `repr()` would tie output to Python representations and
permit arbitrary object behaviour. Strict logfmt would need a different
metadata-prefix contract. Colour and terminal detection would add environment
dependent output. The proposed fixed prefix and typed grammar provide one
reviewable default; JSON supplies the separate machine interchange contract.

The proposal is ready for design review and implementation planning against
KV-G1 to KV-G3, subject to acceptance of the grammar, multiline traceback
choice, and fixed output budget. [Roadmap phase 7][roadmap] records the shared
planning basis and execution-instruction availability. Implementation and
verification remain outstanding.

[fields]: rfc-0002-typed-structured-fields.md
[json]: rfc-0005-json-formatter.md
[stdlib-adr]: ../adrs/adr-0014-third-party-stdlib-logging.md
[roadmap]: ../roadmap.md#7-structured-logging
[structlog-kv]: https://www.structlog.org/en/stable/api.html#structlog.processors.KeyValueRenderer

[^1]: [Default formatter](../../rust_extension/src/formatter/mod.rs) and
    [percent formatter](../../rust_extension/src/formatter/percent.rs).
[^2]: [Structlog's KeyValueRenderer][structlog-kv], inspected on 2026-12-01.
[^3]: [Exception formatter](../../rust_extension/src/formatter/exception.rs).

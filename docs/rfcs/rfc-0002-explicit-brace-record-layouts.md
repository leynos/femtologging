# RFC 0002: Explicit brace record layouts

## Preamble

- **RFC number:** 0002
- **Status:** Proposed
- **Created:** 2026-12-10
- **Tracking issue:** [#730](https://github.com/leynos/femtologging/issues/730)
- **Decision records:** [ADR 0012][adr0012] (accepted 2026-12-10) and
  [ADR 0017][adr0017] (accepted 2026-12-10)

## Summary

Add an explicitly selected brace record layout beside the existing percent
layout. A layout is compiled once, from a deliberately small grammar, into a
native renderer that neither parses templates nor calls Python while records
are rendered. Percent stays the default, and its output is unchanged. Invalid
brace syntax fails when the layout is built, never on a handler worker.

This RFC turns the accepted direction of ADR 0012 and ADR 0017 into an
implementation contract. It names the types and seams to change, the error
model, the configuration contracts, the verification obligations and the
mapping onto the existing phase 3.5 roadmap tasks. It makes no production
change. Roadmap reconciliation follows acceptance of this RFC.

## Problem

`FormatterBuilder` only produces a `PercentFormatter`. Applications migrating
from CPython or picologging must rewrite `{levelname}`-style layouts by hand,
as [section 7 of the picologging migration guide][migration] records.
`dictConfig()` rejects a formatter `style` key, `fileConfig()` rejects every
formatter, and `basicConfig()` accepts only percent `format` and `datefmt`.
Rust-only consumers cannot build the shipped renderer at all, because
`FormatterBuilder::build()` is `pub(crate)` and gated on the `python` feature.

## Current state

The relevant seams, at the stack base, are:

- [`FormatterBuilder`][builder] stores optional `format` and `datefmt` strings.
  Its setters are `const`-compatible and `#[must_use]`, as [ADR 0011][adr0011]
  requires. `build()` returns a `SharedFormatter` wrapping
  `PercentFormatter::new(format.unwrap_or("%(message)s"), datefmt)` and cannot
  fail.
- [`PercentFormatter`][percent] compiles segments once. `field_value()`
  resolves `name`, `levelname`, `levelno`, `message` and `asctime` before
  record key-values; `asctime()` formats the UTC timestamp and falls back to
  `%Y-%m-%d %H:%M:%S` when `datefmt` is invalid; `format()` appends stack text,
  then exception text, each after a newline. Unsupported directives keep their
  `%` as literal text.
- `ConfigBuilder::build_runtime_components()` in
  [`config/build.rs`][build] builds every registered formatter before any
  handler is constructed, then builds filters and handlers through `build_map`,
  which maps failures to `ConfigError::FilterBuild` and
  `ConfigError::HandlerBuild`.
- Python [`_build_formatter()`][config-py] accepts only `format` and
  `datefmt`. [`file_config.py`][file-config] rejects a non-empty `[formatters]`
  section and handler `formatter` options. [`_basic_config.py`][basic] accepts
  `format` and `datefmt` and rejects `style`.
- The [`FormatterBuilder` stub][stub] exposes `with_format`, `with_datefmt` and
  `as_dict`.

## Goals and non-goals

- Goals:
  - Explicit style selection, defaulting to percent (LAY-1).
  - A compiled, restricted brace grammar with typed construction errors
    (LAY-2).
  - One field resolver, timestamp policy and suffix order for both styles
    (LAY-3).
  - One native compilation boundary for builders, `dictConfig()`,
    `fileConfig()` and `basicConfig()`, validated before live configuration
    changes (LAY-4).
  - Capability-aware correctness and cost evidence before release (LAY-5).
- Non-goals:
  - Message interpolation, which ADR 0012 already settles and task 3.5.1
    shipped.
  - Dollar layouts, declined under [issue #738][issue738].
  - Full `str.format` parity: format specifications, conversions other than
    `!s`, positional fields, attribute or index traversal, and nested fields.
  - Formatter classes, factories or `defaults`.
  - Layouts on socket or HTTP handlers, whose serializers stay unchanged.
  - Any change to percent-layout output or its permissive recovery.

## Proposed design

### Style selection

Add a public Rust enum, exported at the crate root:

```rust
/// Record-layout syntax selected for a formatter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LayoutStyle {
    /// `%(field)s` directives, the existing language.
    #[default]
    Percent,
    /// `{field}` placeholders, the restricted brace grammar.
    Brace,
}
```

`FormatterBuilder` gains a `style: LayoutStyle` field, a `const`, `#[must_use]`
setter `with_style(self, style: LayoutStyle) -> Self`, and a `style()`
accessor. The setter does not validate: ADR 0011 keeps scalar setters
infallible and `const`. Validation happens in `build()`.

An omitted format uses `%(message)s` for percent and `{message}` for brace.
Style is never inferred from the template's contents.

### Brace grammar

The grammar, in ABNF over Unicode scalar values:

```abnf
layout      = *( literal / escape / field )
escape      = "{{" / "}}"
field       = "{" identifier [ "!s" ] "}"
identifier  = ( ALPHA / "_" ) *( ALPHA / DIGIT / "_" )   ; ASCII only
literal     = 1*( %x00-7A / %x7C / %x7E-10FFFF )         ; any scalar except "{" and "}"
```

Empty and literal-only layouts are valid. Everything else is rejected,
including an unmatched `{` or `}`, `{}`, `{0}`, `{a.b}`, `{a[0]}`, `{a!r}`,
`{a!a}`, `{a:}`, `{a:>8}` and `{{a}`-style nesting. `!s` is accepted and
renders identically to the bare field, because every resolved value is already
text.

### Compiled representation and parser

Add `formatter/brace.rs` with a private `BraceFormatter`:

```rust
pub(crate) struct BraceFormatter {
    segments: Vec<BraceSegment>,
    datefmt: Option<String>,
    template_len: usize,
}

enum BraceSegment {
    Literal(Box<str>),
    Field(Box<str>),
}
```

The compiler makes one forward pass over `char_indices()`. Every iteration
consumes at least one character, so parsing always terminates and is linear in
the template length. Adjacent literal text, including escapes, is merged into
one `Literal` segment. String slicing uses checked access (`str::get`) at
offsets produced by `char_indices()`, following the panic-style lint policy in
the [developers' guide][rust-lints]. Production code uses no `unwrap`,
`expect`, unchecked indexing or `unsafe`.

### Typed construction errors

```rust
/// A record layout that cannot be compiled.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum LayoutBuildError {
    #[error("unmatched '{{' at byte {offset}")]
    UnmatchedOpenBrace { offset: usize },
    #[error("unmatched '}}' at byte {offset}")]
    UnmatchedCloseBrace { offset: usize },
    #[error("invalid field name at byte {offset}")]
    InvalidFieldName { offset: usize },
    #[error("unsupported conversion at byte {offset}; only '!s' is allowed")]
    UnsupportedConversion { offset: usize },
    #[error("format specifications are not supported, at byte {offset}")]
    FormatSpecification { offset: usize },
}
```

Each `offset` is the byte offset of the opening brace of the rejected field, or
of the lone brace. Errors carry offsets and kinds, not template excerpts, so a
diagnostic cannot echo a long or sensitive layout. Percent layouts never
produce a `LayoutBuildError`.

### Shared field, timestamp and suffix policy

Move `PercentFormatter::field_value()`, `asctime()` and the suffix-appending
tail of `format()` into a private `formatter/layout_fields.rs` module, with the
functions `resolve_field(record, name, datefmt)` and
`append_payload_suffixes(&mut String, record)`. Both renderers call them. This
is a move, not a behaviour change: the existing percent tests must pass
unmodified before the brace renderer is added.

Consequences for brace layouts, inherited unchanged:

- Built-ins (`name`, `levelname`, `levelno`, `message`, `asctime`) take
  precedence over record key-values.
- A well-formed but absent field renders empty.
- `asctime` uses UTC, and an invalid `datefmt` falls back silently.
- Stack text, then exception text, follow the layout.
- Keys that do not match `identifier`, such as `request-id`, stay reachable
  only through percent layouts.

### Building formatters

`FormatterBuilder::build()` becomes public and independent of the `python`
feature:

```rust
pub fn build(&self) -> Result<SharedFormatter, LayoutBuildError>;
```

Add a feature-independent `ConfigBuilder::build_formatters()` returning
`Result<BTreeMap<String, SharedFormatter>, ConfigError>`. It uses `build_map`
and a new variant,
`ConfigError::FormatterBuild { id, source: LayoutBuildError }`.
`build_runtime_components()` calls it first, so an invalid layout fails before
any filter or handler is built and before live configuration changes.
`SharedFormatter`, `LayoutStyle` and `LayoutBuildError` are exported at the
crate root; the concrete renderers stay private. `format_string()` and
`datefmt_string()` remain public.

### Python builder and stubs

`FormatterBuilder.with_style(style)` accepts the strings `"%"` and `"{"`. `"$"`
and any other string raise `ValueError`, and a non-string raises `TypeError`.
Because a Python builder is a declaration, the setter also compiles the current
`(style, format)` pair. The call that completes an invalid pair raises
`ValueError` with the `LayoutBuildError` message, whichever setter that is.
`as_dict()` gains `"style": "%"` or `"style": "{"`. The stub becomes:

```python
class FormatterBuilder:
    def __init__(self) -> None: ...
    def with_format(self, format_string: str) -> Self: ...
    def with_datefmt(self, datefmt: str) -> Self: ...
    def with_style(self, style: Literal["%", "{"]) -> Self: ...
    def as_dict(self) -> dict[str, object]: ...
```

Setter-time validation gives Python callers an immediate error. The Rust build
remains the authoritative check, so declarations that reach configuration
through other routes are still validated before publication.

### Configuration contracts

- **`dictConfig()`:** `_build_formatter()` accepts an optional `style` key
  with the values `"%"` and `"{"`. An omitted style is percent. Any other value
  raises `ValueError` naming the formatter ID and key. `class`, `defaults` and
  `validate` stay rejected as unsupported keys. An invalid brace layout raises
  `ValueError` naming the formatter ID, before any handler is constructed.
- **`basicConfig()`:** add a `style` keyword and a matching optional
  `BasicConfig` field. When none of `format`, `datefmt` or `style` is supplied,
  the existing default formatter, including its line-separator escaping, is
  kept. When `format` is supplied, it is the layout in the selected style. When
  `datefmt` or `style` is supplied without `format`, the basic layout is used
  in the selected style: `%(levelname)s:%(name)s:%(message)s` or
  `{levelname}:{name}:{message}`. Combining any of the three with `handlers`
  raises `ValueError` before the root logger changes, extending today's
  `format`/`datefmt` rule.
- **`fileConfig()`:** `[formatter_ID]` sections accept `style`, and handler
  `formatter=ID` references resolve through the same dictionary path. The INI
  grammar, diagnostics and filter boundary belong to the INI RFC for
  [issue #731][issue731]; this RFC requires only that INI formatters reach the
  same `FormatterBuilder` and therefore the same compiler.
- **Network handlers:** a `formatter` option on a configured socket handler
  raises `ValueError` naming the handler and option, before construction. HTTP
  stays unsupported in dictionary and INI configuration. Socket and HTTP
  builders gain no `with_formatter`.

## Requirements traceability

| Requirement            | Satisfied by                                                                    |
| ---------------------- | ------------------------------------------------------------------------------- |
| LAY-1 explicit style   | `LayoutStyle`, `with_style`, `style` keys; no inference                         |
| LAY-2 compiled grammar | `BraceFormatter`, single-pass compiler, `LayoutBuildError`                      |
| LAY-3 shared semantics | `layout_fields` module used by both renderers; percent tests unchanged          |
| LAY-4 one boundary     | `FormatterBuilder::build`, `ConfigBuilder::build_formatters`, pre-publish check |
| LAY-5 evidence         | Verification obligations and benchmark protocol below                           |

_Table 1: ADR 0017 requirements and the design elements that meet them._

## Verification obligations

These are release gates for the implementation, not results claimed here.

- **Parser (LAY-2):** fixed cases for every accepted and rejected partition,
  with the expected error kind and offset. Rust proptest generates valid
  layouts from the grammar and compares compiled segments with the expected
  literal and field sequence, including escapes and non-ASCII literals. A
  separate generator of arbitrary strings asserts that compilation never panics
  and either succeeds or returns a `LayoutBuildError` whose offset lies on a
  character boundary. Negative controls include `{message:}`, `{` and `}`, so a
  parser that accepts everything fails.
- **Shared semantics (LAY-3):** run the existing percent suite before and
  after the `layout_fields` move. For equivalent percent and brace templates
  over generated records, assert identical output, covering built-in
  precedence, missing fields, invalid `datefmt` and stack-then-exception
  suffixes.
- **Configuration (LAY-4):** pytest-bdd scenarios cross both styles with
  direct and registered builders, `dictConfig()`, `fileConfig()` and
  `basicConfig()`, and stream, file, rotating and timed-rotating handlers.
  Assert drained output, not configuration snapshots. Seed a working
  configuration, apply one with an invalid brace layout, then emit and drain
  through the original handlers. An external-consumer test, built without the
  `python` feature, builds both styles directly and by registered ID, renders
  records and attaches them to native text handlers.
- **Cost (LAY-5):** use the regression gates in
  [section 11.1 of the benchmark design][budgets] and the
  [existing performance acceptance][performance]. Measure layout construction,
  repeated rendering, caller enqueue and fully drained delivery separately.
  Cases cover literal-only, field-heavy, escaped-brace, `asctime`,
  missing-field and Unicode layouts. Probe each baseline's capability (pinned
  CPython and picologging 0.9.3) and report unsupported cases as such rather
  than emulating them. Percent rendering must not regress beyond the existing
  gates.

## Compatibility and migration

Percent layouts, callable formatters, and configurations without `style` need
no change. Brace layouts from CPython or picologging work unchanged when they
use only bare or `!s` fields with identifier-shaped names. Layouts with format
specifications, such as `{levelname:8}`, fail at configuration time with the
offending offset; rewrite them without the specification or keep a percent
layout. After implementation, extend section 7 of the picologging migration
guide and the users' guide through the existing documentation-example harness.
Examples must not enter the executable guides before the feature ships.

## Implementation dependencies

Reconcile the existing phase 3.5 tasks after acceptance rather than adding a
new workstream. The proposed amendments are:

| Task  | Content under this RFC                                                                      | Depends on               |
| ----- | ------------------------------------------------------------------------------------------- | ------------------------ |
| 3.5.6 | Percent baseline coverage, including the `layout_fields` move with unchanged tests          | —                        |
| 3.5.3 | `LayoutStyle`, `BraceFormatter`, `LayoutBuildError`, Python `with_style` and stub           | 3.5.6                    |
| 3.5.8 | Public fallible `FormatterBuilder::build`, `ConfigBuilder::build_formatters`, crate exports | 3.5.3, 3.5.6             |
| 3.5.4 | `dictConfig()` and `basicConfig()` style wiring                                             | 3.5.3, 3.5.6             |
| 3.5.7 | INI formatter wiring, under the INI RFC for issue #731                                      | 3.5.3, 3.5.4, 3.5.6      |
| 3.5.9 | Socket formatter-option rejection                                                           | 3.5.6, 3.5.7             |
| 3.5.5 | Benchmarks, migration examples and release notes                                            | 3.5.2–3.5.4, 3.5.7–3.5.9 |

_Table 2: Proposed mapping onto roadmap step 3.5._

Native compilation does not require message interpolation. Only the combined
release benchmarks in 3.5.5 depend on the message tasks.

## Alternatives considered

- **Validate in the Rust setter.** Rejected: it would make `with_style`
  fallible and non-`const`, breaking ADR 0011's setter contract.
- **Validate only at `build()` in Python too.** Rejected as the only check:
  errors would surface far from the faulty call. Kept as the authoritative
  check behind setter-time validation.
- **Error messages quoting the template.** Rejected: layouts can be long or
  contain sensitive literals; byte offsets locate the fault without echoing it.
- **A single generic renderer over a shared segment enum.** Deferred: it would
  couple percent's permissive recovery to brace's strict grammar. The shared
  `layout_fields` module gives reuse without merging the parsers.

## Outstanding decisions

Reviewers must confirm:

1. Setter-time validation of the `(style, format)` pair in Python, in addition
   to the authoritative Rust build.
2. Byte offsets without template excerpts in `LayoutBuildError`.
3. The `basicConfig()` rule that `datefmt` or `style` without `format`
   selects the basic layout in the chosen style.

None of these changes the grammar or the error policy that ADR 0012 and ADR
0017 accepted.

## Recommendation

Accept this RFC and reconcile roadmap step 3.5 as in Table 2. Start with task
3.5.6, whose `layout_fields` move gives both renderers one field policy before
any brace code lands.

[adr0011]: ../adrs/adr-0011-builder-setter-const-contract.md
[adr0012]: ../adrs/adr-0012-message-interpolation-and-layout-styles.md
[adr0017]: ../adrs/adr-0017-explicit-brace-formatter-layouts.md
[issue738]: https://github.com/leynos/femtologging/issues/738
[issue731]: https://github.com/leynos/femtologging/issues/731
[migration]: ../picologging-migration-guide.md#7-pass-a-formatted-handler
[builder]: ../../rust_extension/src/config/formatter_builder.rs
[percent]: ../../rust_extension/src/formatter/percent.rs
[build]: ../../rust_extension/src/config/build.rs
[config-py]: ../../femtologging/config.py
[file-config]: ../../femtologging/file_config.py
[basic]: ../../femtologging/_basic_config.py
[stub]: ../../femtologging/_femtologging_rs.pyi
[rust-lints]: ../developers-guide.md#rust-extension-build-toolchain
[budgets]: ../benchmarking-and-optimization-design.md#111-regression-gates
[performance]: ../message-interpolation-and-layout-design.md#validation-and-performance-acceptance

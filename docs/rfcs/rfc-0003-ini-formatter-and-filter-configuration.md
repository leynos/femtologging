# RFC 0003: INI formatter and filter configuration

## Preamble

- **RFC number:** 0003
- **Status:** Proposed
- **Created:** 2026-12-10
- **Tracking issue:** [#731](https://github.com/leynos/femtologging/issues/731)
- **Decision records:** [ADR 0018][adr0018] (accepted 2026-12-10), building on
  [ADR 0012][adr0012] and [ADR 0017][adr0017] (both accepted 2026-12-10)

## Summary

Make `fileConfig()` accept CPython's formatter schema (`[formatters] keys`,
`[formatter_ID]` sections and handler `formatter=ID` references) and route it
through the existing `dictConfig()` and `FormatterBuilder` path. Reject every
filter declaration in INI, explicitly and before anything is constructed, and
point the caller to `dictConfig()`. Every rejection names the INI section and
key that caused it.

INI stays a deliberately narrower format than dictionary configuration. This
RFC specifies the grammar, validation order, diagnostics, migration route and
verification obligations. It makes no production change.

## Problem

Today an INI file cannot select a layout at all. `_reject_formatters()` removes
the `[formatters]` section and rejects any non-empty one, so the existing
`_parse_formatters()` never receives a usable index, and handler validation
rejects `formatter` even though `_build_handler_config()` already translates
it. Filters fail inconsistently: a `filters` option on a handler or logger
fails generic unknown-option validation, while top-level `[filters]` and
`[filter_ID]` sections are silently ignored. A file that looks filtered can
therefore apply unfiltered.

## Current state

- [`fileConfig()`][file-config] reads and parses the file with
  `parse_ini_file` in [`file_config.rs`][parser], which enforces the 1 MiB
  source limit, the regular-file restriction and decoding, and exposes the
  nameless section as `DEFAULT`.
- `_ini_to_dict_config()` flattens sections with `_materialise_sections()`
  (later duplicates win, key by key), merges `[DEFAULT]` into a placeholder
  pool used only for handler `args` and `kwargs`, then calls `dictConfig()`
  once. A rejected call leaves live configuration unchanged.
- `_split_csv()` splits `keys` values into stripped, non-empty tokens.
  `_parse_handlers()` tolerates a handler ID listed more than once.
- [`config.py`][config-py] builds formatters from `format` and `datefmt` and
  accepts filter lists on handlers, loggers and root.
- [RFC 0002][rfc0002] adds the `style` key and brace layouts to the dictionary
  path and makes Python `FormatterBuilder` setters validate the layout.

## Goals and non-goals

- Goals:
  - CPython-compatible formatter declarations for text handlers, in percent
    and brace styles (FC-1).
  - Explicit, early rejection of every filter declaration (FC-2).
  - Diagnostics that name the originating section and key (FC-3).
  - No live-configuration change on any schema or reference failure (FC-4).
  - Unchanged parsing, size and expansion contracts (FC-5).
- Non-goals:
  - An INI filter schema, which CPython does not have.
  - Formatter `class`, `defaults` or `validate`, dollar layouts, `eval`, or
    factory resolution through INI.
  - An automatic INI-to-dictionary migration tool.
  - Parser replacement or relaxed resource limits.

## Proposed design

### Formatter index grammar

- `[formatters]` is optional. Its only option is `keys`, a comma-separated
  list split by `_split_csv()`. Other options raise `ValueError` naming
  `[formatters]` and the option.
- A missing `[formatters]` section, an empty one, or `keys=` with no tokens
  declares no formatters. That is valid while no handler references one.
- An ID listed more than once is resolved once, matching handler indexes.
- Each listed ID requires a `[formatter_ID]` section. A missing section raises
  `ValueError` naming `[formatters] keys` and the missing section.
- A `[formatter_ID]` section not listed in `keys` is ignored, as CPython
  ignores it. An orphan formatter cannot change behaviour, unlike an orphan
  filter, so silent acceptance is safe.

### Formatter definition options

| Option    | Value                        | Empty value                         |
| --------- | ---------------------------- | ----------------------------------- |
| `format`  | Layout text, passed verbatim | Treated as absent: default layout   |
| `datefmt` | Chrono pattern, verbatim     | Treated as absent: default fallback |
| `style`   | `%` or `{`                   | `ValueError`                        |

_Table 1: Accepted `[formatter_ID]` options._

`class`, `defaults` and `validate` raise `ValueError` naming the section and
option as unsupported. Any other option raises the existing unknown-option
error, now naming the section. `format` and `datefmt` values are never sent
through the handler placeholder expander, and `[DEFAULT]` entries are not
merged into formatter sections. This differs from CPython, whose `configparser`
would apply a `[DEFAULT]` `format` to every formatter; the difference is
documented rather than reproduced.

### Handler references

A handler's `formatter` option names one listed formatter ID. An empty value
means no formatter, as in CPython. An unknown ID raises `ValueError` naming the
handler section and `formatter` key. A `formatter` option on a supported socket
handler raises `ValueError` naming the handler and option (roadmap task 3.5.9).
HTTP handler classes keep their existing unsupported-class error.

### Filter rejection

Reject, with `ValueError`:

- a `[filters]` section, including an empty one;
- any `[filter_ID]` section, listed or not, including an empty one;
- a `filters` option on any handler, logger or root section.

The message names the section (and the `filters` key, for an attachment) and
directs the caller to `dictConfig()`. This tightens today's silent acceptance
of filter sections, which the release notes must call out as a behaviour change.

### Source provenance

The translator records where each value came from, so diagnostics need not be
reconstructed from downstream exception text:

```python
@dataclasses.dataclass(frozen=True, slots=True)
class _IniSource:
    """Section and key that supplied a translated value."""

    section: str
    key: str | None = None

    def label(self) -> str:
        """Return ``[section] key`` or ``[section]`` for a diagnostic."""
        return f"[{self.section}] {self.key}" if self.key else f"[{self.section}]"
```

A new private `_IniConfigError(ValueError)` carries an `_IniSource` and a short
reason. Its message is `"<label>: <reason>"`, for example
`[handler_console] formatter: unknown formatter 'brief'`. Messages never
include handler arguments, factory targets or layout text. Empty sections have
no key, and the label omits it.

### Validation order

1. Parse with `parse_ini_file`; size, regular-file and decoding errors are
   unchanged.
2. Reject filter sections and `filters` options.
3. Validate the `[formatters]` index and each listed definition's options.
4. Build a `FormatterBuilder` for each listed definition. Under RFC 0002 the
   setters compile the layout, so a brace syntax error is reported here with
   the definition's provenance.
5. Validate handler options and resolve handler `formatter` references.
6. Validate logger and root options and their `handlers` references,
   reporting existing reference failures with provenance too.
7. Call `dictConfig()` once with the translated mapping.

Steps 1 to 6 construct no handler, import no factory and change no live state.
Step 7 keeps `dictConfig()`'s existing guarantee that a failed build leaves
live configuration unchanged. That guarantee does not extend to external side
effects of a valid handler's constructor.

### Reuse

Keep `parse_ini_file`, `_materialise_sections`, `_split_csv`,
`_require_section`, `_parse_formatters` and `_build_handler_config`. Delete
`_reject_formatters()` and the `formatter` branch of
`_check_unsupported_handler_options()`. Extend `_parse_formatters()` for
`style` and empty values. Add provenance to `_require_section()` and the
reference checks. No second formatter builder or renderer is introduced.

## Migration

A file using filters moves to `dictConfig()`. This INI file:

```ini
[loggers]
keys=root,app

[handlers]
keys=console

[formatters]
keys=brief

[formatter_brief]
format={levelname} {name}: {message}
style={

[handler_console]
class=femtologging.StreamHandler
args=()
formatter=brief

[logger_root]
level=WARNING
handlers=console

[logger_app]
level=INFO
handlers=console
qualname=app
propagate=0
```

becomes, once filters are needed:

```python
dictConfig({
    "version": 1,
    "formatters": {"brief": {"format": "{levelname} {name}: {message}", "style": "{"}},
    "filters": {"app_only": {"name": "app"}},
    "handlers": {
        "console": {
            "class": "femtologging.StreamHandler",
            "formatter": "brief",
            "filters": ["app_only"],
        }
    },
    "root": {"level": "WARNING", "handlers": ["console"]},
    "loggers": {"app": {"level": "INFO", "handlers": ["console"], "propagate": False}},
})
```

Identifiers carry over unchanged, reference lists become Python lists, and
filters use the existing `level`, `name` or `()` forms, with ordering and
attachment semantics from [ADR 0003][adr0003]. Trusted callback filters use the
`()` factory form under the default `allow_factories=True`. Lower-trust
dictionaries use `allow_factories=False`, which is a factory boundary, not a
sandbox. Both examples enter the migration guide through the existing
documentation-example harness when the feature ships.

## Verification obligations

- **FC-1, translation equivalence:** for generated and fixed configurations,
  an INI file and its dictionary equivalent produce identical drained text
  through stream, file and rotating handlers, including shared formatter
  references, percent and date tokens, and brace layouts. Switching the
  selected formatter must change the output.
- **FC-2, filter boundary:** root, logger, handler, indexed, unindexed, empty
  and unreferenced filter declarations all fail before `dictConfig()` is
  called. A valid file without filters still applies.
- **FC-3, contextual references:** missing definitions, unknown handler
  formatters and unknown logger handlers name their section and key. Each case
  uses several owners, so a fixed or guessed label cannot pass.
- **FC-4, failure isolation:** seed a working configuration, submit each
  invalid case, then emit and drain through the original handlers. Assert that
  no handler constructor ran for translator failures.
- **FC-5, preserved parsing:** retain the size, decoding, literal-token,
  duplicate and default-expansion contracts. Hypothesis generates layout and
  date tokens, including `%`, `{`, `}` and `$`, and asserts they reach the
  `FormatterBuilder` unchanged through the real Rust parser.

Extend `tests/test_file_config.py`, `tests/test_file_config_paths.py`,
`tests/features/file_config.feature` and its steps, and the Rust `file_config`
tests. CPython differential checks apply only to the common supported subset.

## Roadmap requirements

After acceptance:

1. Amend task 3.5.7 with this RFC's grammar, provenance diagnostics and FC-1,
   FC-3 and FC-5. It keeps its dependencies on 3.5.3, 3.5.4 and 3.5.6.
2. Add a task under step 3.1 for filter rejection, provenance for existing
   handler references, FC-2 and FC-4, and the migration guidance. It depends
   only on acceptance of ADR 0018 and this RFC, not on brace rendering.
3. Add joint conformance coverage after 3.5.7, 3.5.9 and the new 3.1 task.

Issue #731 completes when ADR 0018 and this RFC are merged and these tasks are
filed with dependency links.

## Alternatives considered

- **Reject orphan formatter sections.** Rejected: CPython ignores them, and
  they cannot alter behaviour.
- **Inherit `[DEFAULT]` into formatter sections.** Rejected: it would let a
  placeholder pool intended for handler arguments silently change layouts.
- **Map downstream `dictConfig()` errors back to INI sections by message.**
  Rejected by ADR 0018: provenance is recorded at translation instead.
- **Accept filters through a femtologging-specific schema.** Rejected by
  ADR 0018: it would invent a second filter language with no CPython precedent.

## Outstanding decisions

Reviewers must confirm:

1. Ignoring unlisted `[formatter_ID]` sections.
2. Not merging `[DEFAULT]` into formatter sections, a documented divergence
   from CPython.
3. Treating empty `format` and `datefmt` values as absent, while an empty
   `style` is an error.

## Recommendation

Accept this RFC and file the roadmap work above. The filter-rejection task can
start immediately; formatter wiring follows RFC 0002's tasks 3.5.3 and 3.5.4.

[adr0003]: ../adrs/adr-0003-python-stdlib-filter-parity.md
[adr0012]: ../adrs/adr-0012-message-interpolation-and-layout-styles.md
[adr0017]: ../adrs/adr-0017-explicit-brace-formatter-layouts.md
[adr0018]: ../adrs/adr-0018-fileconfig-filters-and-formatters.md
[rfc0002]: rfc-0002-explicit-brace-record-layouts.md
[file-config]: ../../femtologging/file_config.py
[parser]: ../../rust_extension/src/file_config.rs
[config-py]: ../../femtologging/config.py

# Architectural decision record (ADR) 0018: fileConfig filters and formatters

## Status

Proposed for [issue #731](https://github.com/leynos/femtologging/issues/731).
Maintainer acceptance is pending. This change contains no production changes.
The request for comments (RFC) follows acceptance of this ADR; additions to
phase 3 of the roadmap follow acceptance of that RFC. Neither acceptance nor
merge is established by this document.

## Date

2026-12-01.

## Context and verified baseline

The issue asks whether INI configuration should reach `dictConfig()` parity or
remain a deliberately narrower format with a migration route. Its premise
requires correction: CPython `logging.config.fileConfig()` supports formatter
definitions and handler formatter references, but does not configure filters.
The Python documentation explicitly identifies filters as a reason to use
`dictConfig()`.[^1] A Femtologging `[filters]` schema would therefore be a
project-specific extension, not CPython INI compatibility.

CPython 3.12.0 supplies the pinned source baseline. `_create_formatters()` reads
`[formatters] keys` and `[formatter_ID]` entries with `format`, `datefmt`,
`style`, `class`, and `defaults`. It reads the format and date tokens without
configuration interpolation. `_install_handlers()` resolves a handler's
`formatter` identifier against that map. Neither it nor `_install_loggers()`
reads filter attachments.[^2] The newer unversioned documentation was also
checked on 2026-12-01; it retains the filter limitation.[^1] This establishes
schema ancestry, not a promise to reproduce all CPython rendering or execution
semantics.

The source assessment below was verified against main commit
`161cf13973ed256d4a87a069906c383bc48f5ac5`, the base of PR #744 at the bottom
of this stack. PR #747 is based on PR #743 head
`1ab1961581be47df85ef33920430139f39c94eec`; this layer uses PR #747 head
`fa9bdf785c6d7a9a665ea138bc62a1b5946a7955`. The ancestry therefore includes the
lower stack and its pinned main base. Main has since advanced to
`85d258dba5bfd2269161c22ddc3adacc032be7ce`; findings here remain tied to the
pinned source snapshot and the explicitly referenced upstream PRs.

- [`file_config.py`](../../femtologging/file_config.py) delegates bounded file
  reading and INI parsing to
  [`parse_ini_file`](../../rust_extension/src/file_config.rs), translates the
  result in `_ini_to_dict_config()`, and calls `dictConfig()` once.
- `_reject_formatters()` removes the `[formatters]` section and rejects every
  non-empty mapping, including `keys=`. `_parse_formatters()` therefore cannot
  receive a usable formatter index. Handler validation rejects `formatter` even
  though `_build_handler_config()` contains a translation for it.
- Handler and logger `filters` options fail unknown-option validation.
  Top-level `[filters]` and `[filter_ID]` sections are not consumed or rejected
  by the translator. They can be silently ignored in an otherwise valid file.
  The [user guide](../users-guide.md#use-fileconfig) overstates the rejection
  behaviour by saying filters raise `ValueError` without this distinction.
- [`config.py`](../../femtologging/config.py) already builds formatters with
  `format` and `datefmt`, attaches named formatters to handlers, and accepts
  filter lists on handlers, named loggers, and root. Its formatter schema
  currently rejects `style`, `class`, and `defaults`.
- [`_config_filters.py`](../../femtologging/_config_filters.py) supports one of
  the declarative `level` and `name` forms, or the trusted `()` factory form.
  These are existing dictionary semantics, not an INI schema.

[ADR-0003](adr-0003-python-stdlib-filter-parity.md) governs producer-side
filter semantics and the factory trust boundary. [ADR-0012][layout-adr],
accepted in full on 2026-12-10, specifies percent and brace INI formatter
wiring. Acceptance does not establish implementation: that wiring is unbuilt.
Existing [roadmap task 3.5.7][layout-task] owns that wiring, and task 3.5.9
owns network handler layout rejection. This decision must not create competing
ownership for either capability.

## Reconciliation with the current stack base

The Rust safety and lint baseline from
[PR #710](https://github.com/leynos/femtologging/pull/710) and picologging
migration guidance from
[PR #718](https://github.com/leynos/femtologging/pull/718) are ancestors of
this stack through PR #744's base at main commit
`161cf13973ed256d4a87a069906c383bc48f5ac5`. The INI parser's borrowed error
arguments and string conversions preserve its parsing and resource-limit
contracts; no competing parser or compatibility wrapper is needed. Future Rust
changes must retain the manifest's `unsafe_code` ban and panic-style Clippy
checks recorded in PR #710.

Reuse the migration guide's “Translate configuration” section in
[PR #718](https://github.com/leynos/femtologging/pull/718) for the dictionary
migration route and factory trust boundary. Extend that guide when formatter
support lands, so its current INI limitation does not become stale. Its
handler-level migration caveat is also applicable:
`LevelFilterBuilder.with_max_level()` accepts records at or below its threshold
and must not be presented as a replacement for a minimum handler level. Future
migration examples must use the existing documentation-example harness;
Before/After examples require both source and target checks. No source-side
example changes in this ADR. These constraints refine the RFC handoff without
changing the proposed narrower INI scope or acceptance gates.

## Decision drivers

- Give INI users usable layouts through the existing configuration model.
- Describe CPython compatibility accurately, including its limitations.
- Keep one filter vocabulary and one producer-side execution model.
- Reject misleading configuration before it can replace live logger state.
- Avoid introducing executable factory resolution through another file format.
- Reuse the formatter work already recorded under phase 3.

## Proposed decision

Retain INI as a deliberately narrower configuration format. Support named
formatters through the existing `dictConfig()` and builder path, as accepted in
ADR-0012, once its implementation prerequisites land. Do not introduce
`[filters]`, `[filter_ID]`, or handler/logger `filters` attachments in INI.
Applications needing filters use `dictConfig()` or the builder API.

In the context of existing INI applications, facing an unreachable formatter
parser and no CPython filter schema, select bounded formatter compatibility and
explicit filter rejection. This provides layouts without inventing a second
filter configuration language, at the cost of requiring dictionary migration
for declarative and callback filters alike.

### Formatter boundary

The accepted implementation must use `[formatters] keys`, `[formatter_ID]`
definitions, and handler `formatter=ID` references. Missing or empty formatter
indexes remain valid when no handler references a formatter. Definitions map to
the same dictionary fields and builder operations as `dictConfig()`.

The target fields are `format`, `datefmt`, and the percent or brace `style`
from ADR-0012. Brace support is accepted there but depends on its
implementation (tasks 3.5.3, 3.5.4, and 3.5.7); it is not available at the
inspected baseline. Formats and dates are passed literally through INI
translation. They must not be sent through the handler-argument placeholder
expander.

Full CPython formatter parity is excluded. Custom formatter `class`, formatter
`defaults`, dollar layouts, arbitrary evaluation, and unsupported record fields
do not become supported merely because CPython accepts them. Preserve
ADR-0012's narrower layout grammar and output contracts. Configured socket
handlers reject layouts; text handlers consume them. HTTP configuration remains
unsupported, as specified by ADR-0012.

### Filter boundary and migration

Recognize and reject every `[filters]` or `[filter_ID]` section, including
empty and unreferenced sections. Reject a `filters` option on any handler or
logger section, including root. Rejection must occur before calling
`dictConfig()`, importing a factory, constructing a handler, or replacing live
configuration. This deliberately tightens the currently ignored-section
behaviour; release guidance must call out that change.

The rejection should direct the caller to `dictConfig()`. Migration retains
handler and logger identifiers, turns reference lists into dictionary lists,
and adds a `filters` map using the existing `level`, `name`, or `()` forms.
Filter order and attachment semantics remain those of ADR-0003; migration must
not claim worker-side CPython handler-filter semantics.

Lower-trust dictionary input must use `allow_factories=False` for the filter
factory boundary. Trusted callback factories may use the existing default
policy. That option is not a sandbox and does not restrict handler
destinations. No automatic INI-to-dictionary migration tool or factory-string
encoding is introduced by this decision. The RFC must include one complete
declarative migration example and a separate explanation of trusted callback
factories.

### Validation and diagnostics

Every failing formatter or handler reference must identify the source section
and key, for example `[handler_console] formatter` or `[logger_root] handlers`.
An index that names a missing definition must identify `[formatters] keys` and
the missing section. Invalid formatter options must name their definition
section and option. Filter section rejection must identify the section;
attachment rejection must also identify the `filters` key. Empty sections have
no offending key and must not invent one.

Validate references before handing the translated dictionary to construction.
The RFC must account for both existing handler references and new formatter
references, rather than claiming that current diagnostics already satisfy the
contract. Preserve source ownership during translation so errors need not be
reconstructed by matching downstream exception strings. Do not include raw
handler arguments, factory targets, or configuration contents in diagnostics.

Preserve the existing 1 MiB source limit, regular-file restriction, decoding
errors, handler-argument limits, and cumulative placeholder-expansion budget.
No parser replacement or resource-limit relaxation is authorized. A rejected
schema or reference leaves the live configuration unchanged; this guarantee
does not imply rollback of arbitrary external side effects from valid handler
construction.

## Alternatives considered

### Full dictionary parity through an INI extension

A new filter index and definition syntax could reuse dictionary builders, but
would need its own typing, factory-argument, trust-policy, and diagnostic
rules. There is no CPython INI filter convention to adopt. Rejected for this
scope: the existing dictionary interface already expresses those capabilities
without another executable configuration surface.

### Declarative INI filters only

Adding just `level` and `name` would avoid factories, but would still invent a
Femtologging-only schema and leave callback users needing migration. Rejected
because the proposed narrower contract has a single, explicit migration route.
A demonstrated INI-only consumer requirement could reopen this decision.

### Leave INI unchanged and document every limitation

This avoids implementation work but preserves unreachable formatter code and
silently ignored filter declarations. Rejected because existing task 3.5.7
already addresses a useful CPython-compatible formatter schema, and silent
filter omission can produce unexpectedly unfiltered output.

### Reproduce CPython configuration evaluation

Delegating to `logging.config.fileConfig()` or emulating its `eval()` and class
resolution would introduce a second construction path and different resource
and trust boundaries. Rejected. Reuse Femtologging's Rust INI parser, Python
translator, dictionary validators, and builders.

## RFC and roadmap requirements

After maintainer acceptance of this ADR, write an RFC covering the exact
formatter index and option grammar, empty values, duplicate handling, orphan
definitions, source provenance, validation ordering, migration examples, and
verification obligations below. It must reconcile its formatter contract with
ADR-0012 and reference the existing implementation seams by name.

Only after RFC acceptance, update phase 3, Configuration, compatibility, and
ecosystem integration, and file implementation tasks with dependency links:

1. Reconcile task 3.5.7 with the accepted RFC, preserving its dependencies on
   3.5.3, 3.5.4, and 3.5.6. Extend its acceptance criteria for section/key
   diagnostics rather than filing a duplicate formatter implementation task.
2. Add a task under step 3.1 for explicit INI filter rejection and dictionary
   migration guidance. It depends on the accepted ADR and RFC; it need not wait
   for brace rendering or formatter wiring.
3. Record joint conformance coverage after the formatter and rejection tasks,
   including task 3.5.9's socket-layout boundary. Separate tracking must name
   those prerequisite tasks and their issue links before work starts.

These are requirements for a later roadmap update, not filed tasks or checked
implementation milestones. The roadmap remains unchanged in this proposal.
Issue #731 remains incomplete until its ADR and RFC are merged and its roadmap
work and dependencies are filed. Draft PR publication alone cannot close its
acceptance criteria.

## Verification obligations

The RFC must preserve these observable requirements:

- **FC-1, translation equivalence:** supported INI and dictionary configurations
  produce identical drained text through real text handlers, including shared
  formatter references, percent/date tokens, and brace layouts once available.
  A different selected formatter must change output, proving the test reaches
  rendering rather than merely registration.
- **FC-2, explicit filter boundary:** root, named logger, handler, indexed,
  unindexed, empty, and unreferenced filter declarations all fail before the
  dictionary application boundary. A valid file without filters must still
  apply, preventing an always-reject implementation from satisfying the check.
- **FC-3, contextual references:** missing formatter definitions and handler
  references name their originating section and key. Tests must include
  multiple owners so a fixed or guessed section name cannot pass.
- **FC-4, failure isolation:** seed a working live configuration, submit each
  invalid schema/reference case, then emit and drain a record through the
  original handlers. Verify that construction was not entered for translator
  failures. This establishes the promised boundary without asserting rollback
  of external I/O from arbitrary constructors.
- **FC-5, preserved parsing:** retain size, decoding, literal-token, duplicate,
  and default-expansion contracts. Generated token strings can exercise
  preservation beyond the finite examples; the real Rust parser must appear in
  the end-to-end path.

Existing `tests/test_file_config.py`, `tests/test_file_config_paths.py`,
`tests/steps/test_file_config_steps.py`, and Rust file-configuration tests are
starting points, not evidence that these future obligations already pass.
CPython differential checks apply only to the common supported subset;
Femtologging-specific rejection and rendering differences require explicit
expectations. No formal proof or performance claim is made by this decision.

## Consequences and acceptance

INI users gain a defined formatter route and an explicit filter limitation.
Dictionary users retain the existing richer model. Files that previously hid
filter declarations will fail rather than appear filtered. Future release notes
and the user guide must distinguish that behaviour change from the formatter
addition.

Maintainers must accept or reject the narrower filter scope and confirm that
the formatter dependency matches accepted ADR-0012. Acceptance authorizes RFC
design, not runtime implementation. RFC acceptance authorizes roadmap/task
filing; implementation remains a separate change. Rebase, formatter-schema
changes, or amendments to ADR-0012 require rechecking this baseline and the
listed dependency edges.

[^1]: [Python logging configuration reference](https://docs.python.org/3/library/logging.config.html#configuration-file-format),
    configuration file format; retrieved 2026-12-01.

[^2]: [CPython 3.12.0 logging configuration source](https://github.com/python/cpython/blob/v3.12.0/Lib/logging/config.py),
    `fileConfig`, `_create_formatters`, `_install_handlers`, and
    `_install_loggers`.

[layout-adr]: adr-0012-message-interpolation-and-layout-styles.md
[layout-task]: ../roadmap.md#35-message-arguments-and-independent-layout-styles

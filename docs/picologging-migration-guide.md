# Migration guide: picologging 0.9.3 to femtologging 0.2.0-beta1

## Who should read this

Read this guide if an application logs through [picologging][picologging] and
is moving to [femtologging](../README.md). Readers new to femtologging need
none of it: start with the [users' guide](users-guide.md) instead. Applications
upgrading from an earlier femtologging release should read the
[0.2.0 migration guide](v0-2-0-migration-guide.md) first.

Femtologging keeps picologging's shape but not all of its behaviour. Names such
as `getLogger`, `info`, `basicConfig`, and `dictConfig` exist, and a simple
message call often reads the same before and after. Underneath, femtologging
hands every accepted record to Rust worker threads, which changes when a record
reaches its destination, what a log call returns, and how a handler is written.
Table 1 sorts every difference this guide covers by what it asks of the
application.

The source side of each pair runs against picologging 0.9.3 on CPython 3.12 and
the target side against femtologging in the project's own suite, so both halves
work as printed. A fence marked `<picologging>` is source-side: it needs
picologging installed, which femtologging does not depend on.

Femtologging 0.2.0 is a pre-release, so installers skip it unless asked:

<!-- tested-example: picologging-migration-install -->
```bash
python -m pip install "femtologging==0.2.0b1"
```

## Impact at a glance

| Priority           | Area                                              | Picologging assumption                                            | Femtologging behaviour                                                                    | Migration action                                               | Evidence                                  |
| ------------------ | ------------------------------------------------- | ----------------------------------------------------------------- | ----------------------------------------------------------------------------------------- | -------------------------------------------------------------- | ----------------------------------------- |
| Required           | [Imports](#1-change-the-import-and-keep-names)    | `import picologging as logging` replaces the stdlib module        | `femtologging` is imported explicitly and owns a separate registry                        | Import `femtologging`; do not rely on the alias                | [§1](#1-change-the-import-and-keep-names) |
| Required if called | [Message arguments](#2-build-the-message-first)   | `logger.info("%s", x)` interpolates lazily in the handler         | One string message; extra positional arguments raise `TypeError`                          | Interpolate before the call                                    | [§2](#2-build-the-message-first)          |
| Required if called | [Return values](#3-stop-relying-on-a-none-return) | Level methods return `None`                                       | They return the rendered record, or `None` when rejected                                  | Stop using `is None` to mean "logged"                          | [§3](#3-stop-relying-on-a-none-return)    |
| Required if called | [Handlers](#4-rewrite-custom-handlers)            | Subclass `Handler` and override `emit(record)`                    | Implement `handle(logger, level, message)` or `handle_record(record)`, on a worker        | Rewrite custom handlers, or wrap stdlib ones                   | [§4](#4-rewrite-custom-handlers)          |
| Required if called | [Configuration](#5-translate-configuration)       | `dictConfig` accepts any handler class and a handler `level`      | An allow-list of class names; a handler `level` raises `ValueError`                       | Translate to the supported subset                              | [§5](#5-translate-configuration)          |
| Recommended        | [Shutdown](#6-shut-down-before-exit)              | A record is written on the calling thread before the call returns | A record is queued; interpreter exit flushes nothing                                      | Flush, check, detach, and close every handler-owning logger    | [§6](#6-shut-down-before-exit)            |
| Recommended        | [`basicConfig`](#7-pass-a-formatted-handler)      | `basicConfig(format=...)` sets the layout                         | `format` and `datefmt` are accepted; `style`, `encoding`, `errors` and `filemode` are not | Pass `format`/`datefmt`, or a built handler through `handlers` | [§7](#7-pass-a-formatted-handler)         |
| Review if enabled  | [Levels](#8-set-every-level-you-rely-on)          | A logger inherits its effective level from its parent             | Every logger starts at `INFO` and never inherits                                          | Set a level on each logger, or name it in the configuration    | [§8](#8-set-every-level-you-rely-on)      |
| Review if enabled  | [Drops](#9-expect-drops-instead-of-blocking)      | A full destination slows the caller                               | Bounded queues drop and count; logger admission runs before handler policy                | Choose an overflow policy and watch `get_dropped()`            | [§9](#9-expect-drops-instead-of-blocking) |
| Review if enabled  | [Records](#10-rebuild-record-dependent-code)      | Handlers read `LogRecord` fields and `%`-style layouts            | A handler gets strings; `record.args`, `pathname`, and `line` are not captured            | Rebuild code that reaches into a record                        | [§10](#10-rebuild-record-dependent-code)  |

_Table 1: Obligations when moving from picologging 0.9.3 to femtologging
0.2.0-beta1. Each row states the picologging assumption, what femtologging does
instead, the action it asks of the application, and where the evidence is._

## 1. Change the import and keep names

A picologging application usually replaces the standard library module with
`import picologging as logging`. That does not carry over: import femtologging
directly and call its names.

### Before: aliasing the module

<!-- tested-example: picologging-before-imports -->
```python-picologging
import io

import picologging as logging

stream = io.StringIO()
logger = logging.getLogger("checkout")
logger.setLevel(logging.INFO)
handler = logging.StreamHandler(stream)
logger.addHandler(handler)
logger.propagate = False

emitted = logger.info("imported as logging")
assert emitted is None
print(stream.getvalue(), end="")
```

It prints:

<!-- tested-example: picologging-before-imports-output -->
```text
imported as logging
```

The logger name survives unchanged, which is why the after example keeps it:

### After: importing femtologging

<!-- tested-example: picologging-after-imports -->
```python
from femtologging import FemtoStreamHandler, get_logger

logger = get_logger("checkout")
handler = FemtoStreamHandler.stderr()
logger.add_handler(handler)

emitted = logger.info("imported as logging")
assert emitted == "checkout [INFO] imported as logging"
flushed = logger.flush_handlers()
assert flushed
handler.close()
```

`getLogger()` is an alias for `get_logger()`, so acquisition keeps working.
Everything else that took the module alias — `logging.INFO`,
`logging.StreamHandler()`, `logging.Formatter` — must name its femtologging
equivalent, listed below and in
[the users' guide](users-guide.md#log-from-application-code). Femtologging's
registry is its own: `femtologging.getLogger("app")` does not return the
`logging` logger of that name, so an application that mixed both must configure
femtologging explicitly.

## 2. Build the message first

Picologging defers `%`-style interpolation until a handler formats the record
and accepts the arguments after the message. Femtologging accepts one string
message: arguments, a mapping argument, or a non-string message raise
`TypeError`. Interpolate first.

### Before: percent arguments

<!-- tested-example: picologging-before-message -->
```python-picologging
import io

import picologging

stream = io.StringIO()
handler = picologging.StreamHandler(stream)
logger = picologging.getLogger("checkout")
logger.setLevel(picologging.INFO)
logger.propagate = False
logger.addHandler(handler)

total = 3
emitted = logger.info("processed %d orders", total)
assert emitted is None
print(stream.getvalue(), end="")
```

It prints:

<!-- tested-example: picologging-before-message-output -->
```text
processed 3 orders
```

### After: an interpolated message

<!-- tested-example: picologging-after-message -->
```python
from femtologging import FemtoStreamHandler, get_logger

logger = get_logger("checkout")
handler = FemtoStreamHandler.stderr()
logger.add_handler(handler)

total = 3
emitted = logger.info(f"processed {total} orders")
assert emitted == "checkout [INFO] processed 3 orders"
flushed = logger.flush_handlers()
assert flushed
handler.close()
```

It prints:

<!-- tested-example: picologging-after-message-output -->
```text
checkout [INFO] processed 3 orders
```

The change is mechanical, but it can move some work earlier. Python evaluates
every argument before the call, so an f-string is built even when the record is
then suppressed: the logger's level check happens inside the call and cannot
prevent work the caller already did.

Picologging had the same cost for its arguments —
`logger.debug("%s", expensive())` runs `expensive()` too — so argument
construction is not where the two differ. What picologging deferred was the `%`
_formatting_ of those arguments until a handler formatted an accepted record.
An f-string therefore formats eagerly where `%` formatted lazily.

Guard construction that is both expensive and often suppressed with
`logger.isEnabledFor("DEBUG")`, as [Emit records](users-guide.md#emit-records)
shows, so the argument is only built when the record will be accepted.

## 3. Stop relying on a `None` return

Picologging's level methods return `None`. Femtologging's return the record's
default rendering when it is accepted, and `None` when it is filtered out,
below the logger's level, or the logger is disabled. Code that ignores the
return is unaffected; code that tests `is None` to detect rejection now sees a
string instead.

<!-- tested-example: picologging-after-return-values -->
```python
from femtologging import get_logger

logger = get_logger("billing")

emitted = logger.info("invoice sent")
assert emitted == "billing [INFO] invoice sent"
suppressed = logger.debug("filtered out")
assert suppressed is None
```

The string is the _default_ rendering; a handler with its own formatter still
writes its own layout, as [Format output](users-guide.md#format-output)
explains.

## 4. Rewrite custom handlers

Picologging handlers subclass `picologging.Handler` and override `emit(record)`
with a `LogRecord`. Femtologging handlers implement
`handle(logger, level, message)` and, optionally, `handle_record(record)` with
a plain dictionary. They run on shared dispatch workers rather than on the
calling thread, and no base class is required.

### Before: an emit(record) handler

<!-- tested-example: picologging-before-handler -->
```python-picologging
import picologging


class Collector(picologging.Handler):
    def __init__(self):
        super().__init__()
        self.seen = []

    def emit(self, record):
        self.seen.append(record.getMessage())


logger = picologging.getLogger("audit")
logger.setLevel(picologging.INFO)
logger.propagate = False
collector = Collector()
logger.addHandler(collector)

logger.info("signed in")
assert collector.seen == ["signed in"]
print(collector.seen[0])
```

It prints:

<!-- tested-example: picologging-before-handler-output -->
```text
signed in
```

### After: a handle(logger, level, message) handler

<!-- tested-example: picologging-after-handler -->
```python
from femtologging import get_logger


class Collector:
    def __init__(self):
        self.seen = []

    def handle(self, logger, level, message):
        self.seen.append(message)


logger = get_logger("audit")
collector = Collector()
logger.add_handler(collector)

emitted = logger.info("signed in")
assert emitted is not None
flushed = logger.flush_handlers()
assert flushed
assert collector.seen == ["signed in"]
```

- `handle()` receives plain strings, so it cannot read `record.args`,
  `record.pathname`, or `record.exc_info`. An exception arrives already
  rendered in the message text.
- It runs on a dispatch worker, so its output must be thread-safe and must not
  assume the calling thread's `threading.local` state. Context variables are
  captured on the calling thread and restored for the handler.
- To keep an existing standard-library handler, wrap it in
  `StdlibHandlerAdapter` rather than rewriting it; see
  [Reuse standard library handlers](users-guide.md#reuse-standard-library-handlers).
  The adapter takes a `logging.Handler`, so a picologging-specific subclass
  must be restated against the standard library first.
- A handler that buffers must offer `flush()` returning `None` or a truthy
  value; `flush_handlers()` consults it.

## 5. Translate configuration

Femtologging's `dictConfig()` reads the standard dictionary format within
limits, and `fileConfig()` reads the INI format within narrower ones. Handler
`level`, `incremental`, and handler classes outside the supported list are
rejected with a diagnostic naming the offending key, so a configuration either
applies whole or raises.

### Before: incremental configuration

<!-- tested-example: picologging-before-config-boundary -->
```python-picologging
import picologging
import picologging.config

try:
    picologging.config.dictConfig({
        "version": 1,
        "incremental": True,
        "root": {"level": "DEBUG"},
    })
except ValueError as error:
    print(str(error))
```

It prints:

<!-- tested-example: picologging-before-config-boundary-output -->
```text
Incremental option is not supported.
```

### After: a refused incremental configuration

<!-- tested-example: picologging-after-config-boundary -->
```python
import femtologging

try:
    femtologging.dictConfig({
        "version": 1,
        "incremental": True,
        "root": {"level": "DEBUG"},
    })
except ValueError as error:
    assert str(error) == "incremental configuration is not supported"
else:
    raise AssertionError("incremental configuration should be refused")
print("incremental configuration is not supported")
```

It prints:

<!-- tested-example: picologging-after-config-boundary-output -->
```text
incremental configuration is not supported
```

Both libraries refuse the call.
[ADR-0013](adrs/adr-0013-decline-incremental-dictconfig.md) assesses the
separate CPython compatibility gap and recommends existing runtime APIs for
live changes. The remaining configuration differences include supported keys
with different behaviour and keys or values that femtologging refuses:

- **Handler classes.** The configuration front end accepts an exact set of
  names and rejects the rest. The complete list is `femtologging.StreamHandler`,
  `femtologging.FileHandler`, `femtologging.SocketHandler`,
  `femtologging.FemtoSocketHandler`, `femtologging.RotatingFileHandler`,
  `femtologging.FemtoRotatingFileHandler`,
  `femtologging.TimedRotatingFileHandler`,
  `femtologging.FemtoTimedRotatingFileHandler`, and the standard library's
  `logging.StreamHandler`, `logging.FileHandler`, `logging.RotatingFileHandler`,
  `logging.TimedRotatingFileHandler`, `logging.handlers.RotatingFileHandler`,
  `logging.handlers.SocketHandler`, and
  `logging.handlers.TimedRotatingFileHandler`. Anything else is refused: there
  is no `femtologging.FemtoStreamHandler`, `femtologging.FemtoFileHandler`,
  `femtologging.handlers.*`, `logging.SocketHandler`, or
  `logging.handlers.FileHandler`, and no `picologging.*` name is recognized.
- **Handler `level`.** A `level` key raises
  `ValueError: handler level is not supported`; see
  [Move a handler level onto its logger](#51-move-a-handler-level-onto-its-logger).
- **Formatters.** Only the `%` style is implemented, with `s`, `d`, and `f`
  fields. A `{`- or `$`-style string is not translated for you.
- **`disable_existing_loggers`.** `dictConfig()` does not disable existing
  loggers by default, where picologging does, so pass
  `disable_existing_loggers=True` if the application relied on that. Passing it
  is _not_ a like-for-like replacement, though: femtologging also disables
  children of loggers the configuration names, which picologging and the
  standard library exempt. Name every child logger that must keep emitting,
  keeping the handler layout it had: a child that already reached an ancestor's
  handler through propagation should stay handler-less with the same
  `propagate` setting, because giving it its own handler as well would deliver
  each record twice. Set an explicit level on the child where it needs one, and
  read
  [Disable loggers a configuration omits](users-guide.md#disable-loggers-a-configuration-omits).
- **`fileConfig()`.** It also lacks filters and formatters. Use `dictConfig()`
  or `ConfigBuilder` when either is needed; `ConfigBuilder` is the most capable
  route and validates every reference before touching live loggers. See
  [Build a configuration in code](users-guide.md#build-a-configuration-in-code).

Filter factories (`"()"` entries) are trusted-code-equivalent: they import and
call a target. `dictConfig()` accepts them by default and refuses them under
`allow_factories=False`, the setting for lower-trust configuration. See
[Filter factories run code](users-guide.md#filter-factories-run-code).

### 5.1 Move a handler level onto its logger

A picologging `dictConfig` can give a handler its own `level`; femtologging's
refuses one. Where every destination of a logger should share the threshold,
move it onto the logger, which checks its own level on the calling thread.

<!-- tested-example: picologging-before-handler-level -->
```python-picologging
import picologging
import picologging.config

picologging.config.dictConfig({
    "version": 1,
    "handlers": {
        "alerts": {
            "class": "picologging.FileHandler",
            "level": "ERROR",
            "filename": "alerts.log",
        }
    },
    "loggers": {"shop": {"level": "DEBUG", "handlers": ["alerts"], "propagate": False}},
})
logger = picologging.getLogger("shop")
logger.info("below the handler level")
logger.error("at the handler level")

with open("alerts.log", encoding="utf-8") as log_file:
    print(file_text := log_file.read().strip())
assert file_text == "at the handler level"
```

It prints:

<!-- tested-example: picologging-before-handler-level-output -->
```text
at the handler level
```

<!-- tested-example: picologging-after-handler-level -->
```python
from femtologging import (
    ConfigBuilder,
    FileHandlerBuilder,
    LoggerConfigBuilder,
    get_logger,
)

(
    ConfigBuilder()
    .with_handler("alerts", FileHandlerBuilder("alerts.log"))
    .with_logger(
        "shop",
        LoggerConfigBuilder()
        .with_level("ERROR")
        .with_handlers(["alerts"])
        .with_propagate(False),
    )
    .with_root_logger(LoggerConfigBuilder())
    .build_and_init()
)
logger = get_logger("shop")
below = logger.info("below the logger level")
assert below is None
shown = logger.error("at the logger level")
assert shown is not None
flushed = logger.flush_handlers()
assert flushed

with open("alerts.log", encoding="utf-8") as log_file:
    assert log_file.read() == "shop [ERROR] at the logger level\n"
```

The default rendering adds the logger name and level, so the file text differs.

This rewrite is only equivalent in two conditions, and neither holds in a
typical application.

First, every destination of the logger must share the threshold. A logger sends
each accepted record to all of its handlers, and its level gate runs before any
of them, so moving one handler's threshold onto the logger also changes what
the logger's other handlers receive.

Second, the logger must have no children that log. A logger's level filters
only its **own** records: a record accepted by `shop.worker` propagates to
`shop`'s handlers without `shop`'s level being checked again. Raising `shop` to
`ERROR` therefore silences `shop`'s own `INFO` records but not `shop.worker`'s,
which still reach the shared alerts handler.

Where either condition fails — a logger with several destinations, or one with
children — keep the logger at the lower level and filter the handler instead:

- A `PythonCallbackFilterBuilder` on the handler can reject everything below
  `ERROR`, which is the general route for an "at or above" threshold.
  `LevelFilterBuilder` does **not** do this in 0.2.0-beta1: `with_max_level()`
  accepts records at or _below_ its level, so it suits a quiet sink rather than
  an alerts one.
- A standard-library handler wrapped in `StdlibHandlerAdapter` keeps its own
  `level`, and the adapter compares each record against it, so the wrapped
  handler still filters independently.

The first release after 0.2.0-beta1 adds
`LevelFilterBuilder().with_min_level(level)`, which accepts records at or above
`level` and forms an inclusive band with `with_max_level()`. It is not
available in the beta1 release this guide targets.

See
[Filter every record a handler receives](users-guide.md#filter-every-record-a-handler-receives).

## 6. Shut down before exit

Picologging writes on the calling thread, so an emitted record has reached its
handler by the time the call returns. Femtologging enqueues it: a process that
exits immediately can leave accepted records queued, and interpreter exit does
not flush them. Stop the threads that log, flush every handler-owning logger
(including propagation ancestors such as `root`), then detach and close each
handler. A closed handler still attached fails every later flush.

<!-- tested-example: picologging-after-shutdown -->
```python
from femtologging import FemtoFileHandler, get_logger

logger = get_logger("billing")
handler = FemtoFileHandler("billing.log")
logger.add_handler(handler)

emitted = logger.info("invoice 7 sent")
assert emitted is not None
# An explicit branch rather than an assert: `python -O` removes asserts, and a
# failed flush must still be reported under it.
if not logger.flush_handlers():
    raise RuntimeError("records may still be queued")

logger.remove_handler(handler)
handler.close()

with open("billing.log", encoding="utf-8") as log_file:
    print(repr(log_file.read()))
```

It prints:

<!-- tested-example: picologging-after-shutdown-output -->
```text
'billing [INFO] invoice 7 sent\n'
```

`flush_handlers()` returning `True` means every handler it consulted finished
inside its deadline. It does not mean a remote endpoint acknowledged anything,
and it does not mean the record is durable: a socket or HTTP handler can still
discard its queue at `close()`, and a file write is only as durable as the
operating system makes it. See
[Shut down cleanly](users-guide.md#shut-down-cleanly) and
[Flush network handlers before closing them](v0-2-0-migration-guide.md#11-flush-network-handlers-before-closing-them).
Supplying the sequence through `atexit`, as the users' guide demonstrates, is
a convenience for the ordinary exit path, not a guarantee: a `SIGKILL` or a
crash loses whatever is still queued.

## 7. Pass a formatted handler

`basicConfig()` accepts `level`, `filename`, `stream`, `force`, `handlers`,
`format`, and `datefmt`, so a picologging call that sets a layout translates
directly. It refuses the standard library's remaining formatting keywords —
`style`, `encoding`, `errors`, and `filemode` — with
`TypeError: basicConfig() got an unexpected keyword argument '<name>'`.

`format` and `datefmt` configure the handler `basicConfig()` builds. Combining
either with `handlers` raises `ValueError`, because a handler the caller
supplies already owns its layout.

A custom layout therefore moves from `basicConfig(format=...)` to the same
argument, or to a `FormatterBuilder` when the handler is built separately.

### Before

<!-- tested-example: picologging-before-format -->
```python-picologging
import io

import picologging

stream = io.StringIO()
picologging.basicConfig(
    stream=stream,
    level=picologging.INFO,
    format="%(levelname)s %(name)s: %(message)s",
)

logger = picologging.getLogger("api")
emitted = logger.info("served")
assert emitted is None
print(stream.getvalue(), end="")
```

It prints:

<!-- tested-example: picologging-before-format-output -->
```text
INFO api: served
```

### After

<!-- tested-example: picologging-after-format -->
```python
from femtologging import FormatterBuilder, StreamHandlerBuilder, get_logger

handler = (
    StreamHandlerBuilder
    .stderr()
    .with_formatter(
        FormatterBuilder().with_format("%(levelname)s %(name)s: %(message)s")
    )
    .build()
)
logger = get_logger("api")
logger.add_handler(handler)

emitted = logger.info("served")
assert emitted is not None
flushed = logger.flush_handlers()
assert flushed
handler.close()
```

It prints:

<!-- tested-example: picologging-after-format-output -->
```text
INFO api: served
```

Only the `%` style is implemented, with `s`, `d`, and `f` fields. Picologging
accepts `%` and `{` styles and raises `NotImplementedError` for `$`, so a `%`
layout is the one that can migrate, and a `{` layout has to be rewritten.

A `%` layout migrates unchanged only when every directive is a plain `%(name)s`,
`%(name)d`, or `%(name)f`. A flag or width such as `%(levelname)-8s` is not
parsed: femtologging writes the directive text literally and applies no
padding, so the migrated line shows `%(levelname)-8s` where the level name
should appear. Drop the flag, or pad the field in a callable formatter, and
check the rendered output rather than assuming it survived.

The same change through `basicConfig()`, which now takes the layout directly:

<!-- tested-example: picologging-after-basic-config -->
```python
from pathlib import Path

from femtologging import basicConfig, get_logger

log_path = Path("configured.log")
log_path.unlink(missing_ok=True)
basicConfig(
    level="INFO",
    filename=str(log_path),
    format="%(levelname)s %(name)s: %(message)s",
)

emitted = get_logger("root").info("configured")
assert emitted is not None
flushed = get_logger("root").flush_handlers()
assert flushed

assert log_path.read_text(encoding="utf-8") == "INFO root: configured\n"
```

`stream` accepts only `sys.stdout` or `sys.stderr`, not an arbitrary file-like
object, so capture output with a file handler or a custom handler rather than
by passing a `StringIO`.

Per-record enrichment moves from a filter that mutates the record to `extra=`,
whose fields appear in the formatter's `%(name)s` lookup. Values may be `str`,
`int`, `float`, `bool`, or `None`; a nested structure is refused where
picologging's `setattr` accepted anything, a reserved name such as `message`
raises `ValueError`, and a callback filter still receives a temporary
`logging.LogRecord` and decides whether to accept. A whole block of enrichment
has a direct equivalent in `log_context()`; see
[Attach fields to a block of code](users-guide.md#attach-fields-to-a-block-of-code)
and [Filter and enrich records](users-guide.md#filter-and-enrich-records).

## 8. Set every level you rely on

Picologging inherits a logger's effective level from its parent, so a
`root`-level `basicConfig(level=...)` reaches loggers that never set one.
Femtologging loggers do not inherit: every logger starts at `INFO` and changes
only when you set it. A configuration must _name_ a logger to change its level.

<!-- tested-example: picologging-after-levels -->
```python
from femtologging import ConfigBuilder, LoggerConfigBuilder, get_logger

noisy = get_logger("reports.detail")
assert noisy.level == "INFO"

(
    ConfigBuilder()
    .with_default_level("WARNING")
    .with_root_logger(LoggerConfigBuilder().with_level("WARNING"))
    .build_and_init()
)

# A logger that already existed keeps its own level. Name it to change it.
assert noisy.level == "INFO"
(
    ConfigBuilder()
    .with_logger("reports.detail", LoggerConfigBuilder().with_level("WARNING"))
    .with_root_logger(LoggerConfigBuilder().with_level("WARNING"))
    .build_and_init()
)
assert noisy.level == "WARN"
filtered = noisy.info("filtered")
assert filtered is None
shown = noisy.warning("shown")
assert shown is not None
```

`with_default_level()` gives a level to loggers the configuration creates, not
to one that already exists; name the logger, as the second configuration does,
or call `set_level()`. The root logger's level filters only the root logger's
own records: a child's records reach the root handlers only if the child
accepted them first, so raising the root level does not silence a child still
logging at `INFO`. `isEnabledFor()` reflects the level and disabled state, and
is the cheap guard for expensive construction.

## 9. Expect drops instead of blocking

Picologging writes synchronously, so a full destination slows the caller.
Femtologging queues records, and a bounded queue drops rather than blocking.
Three limits apply: each shard's queue, each logger's share of it, and each
handler's capacity. Drops are counted, not reported per record.

<!-- tested-example: picologging-after-drops -->
```python
from femtologging import FemtoFileHandler, get_logger

logger = get_logger("bulk")
# A blocking policy trades latency for not losing records at this handler's
# queue. Logger admission and the shard queue can still drop a record first.
handler = FemtoFileHandler("bulk.log", capacity=16, policy="block")
logger.add_handler(handler)

for index in range(50):
    logger.info(f"record {index}")

flushed = logger.flush_handlers()
assert flushed
dropped = logger.get_dropped()
assert dropped == 0
handler.close()

with open("bulk.log", encoding="utf-8") as log_file:
    assert len(log_file.read().splitlines()) == 50
print("no records dropped")
```

It prints:

<!-- tested-example: picologging-after-drops-output -->
```text
no records dropped
```

- `get_dropped()` counts records the logger refused because its own allowance
  or its shard was full. `get_context_dropped()`,
  `get_context_capture_failures()`, and `get_disabled_drops()` count other
  losses, and `get_flush_diagnostics()` explains a failed flush.
- A file handler's overflow policy is `"drop"` (the default), `"block"`, or
  `"timeout:<ms>"`; `OverflowPolicy` builds the same values for a builder. Only
  a file handler offers the blocking choice.
- `"block"` waits without a time limit, so a stalled disk holds the wait as
  long as it lasts. Through a logger it is the shared dispatch worker that
  waits, delaying every logger on its shard.
- A drop is a lost record. A blocking policy prevents drops only at the file
  handler's own queue. Logger admission runs first, so a record refused by the
  logger's allowance or by its shard queue is dropped before any handler policy
  applies, and `"block"` never sees it. Treat `get_dropped()` as the signal for
  those losses, and treat the network handlers' documented shutdown discard as
  a loss you have accepted.
- The counters are per logger and never include record content, so they are
  safe to export as metrics.

See
[Handle back-pressure and dropped records](users-guide.md#handle-back-pressure-and-dropped-records).

## 10. Rebuild record-dependent code

Code that reaches _into_ a record rather than formatting a message rarely
transfers unchanged:

- **`LogRecord` fields.** `record.args`, `record.pathname`, `record.funcName`,
  and `record.lineno` have no femtologging equivalent for Python callers.
  Calling-module details are not captured, and a message arrives interpolated.
- **Exception fields.** An exception reaches a handler as rendered text, and a
  formatter as a structured payload. `record.exc_info` holds no live traceback.
- **`{`- and `$`-style formatters.** Only the `%` style is implemented. An
  unsupported directive is not an error: its `%` is written as text and the
  rest is still processed, so a typo shows up as odd output rather than a
  `KeyError`.
- **`levelno`.** It is femtologging's own number (`INFO` is 2), not the standard
  library's (20). Only `StdlibHandlerAdapter` converts it.
- **Custom levels and record factories.** Picologging supports neither, and
  neither does femtologging, so code built around them needs a redesign rather
  than a rename. [ADR 0022](adrs/adr-0022-decline-logrecord-factories.md)
  assesses the CPython factory gap and recommends existing enrichment seams.

Where a record is genuinely needed, use `handle_record(record)`, which receives
a plain dictionary with `logger`, `level`, `message`, and a `metadata` mapping,
or wrap a standard-library handler in `StdlibHandlerAdapter`. See
[Format output](users-guide.md#format-output) and
[Reuse standard library handlers](users-guide.md#reuse-standard-library-handlers).

## What does not need to change

- Dotted logger names and the parent chain: `get_logger("shop.api").parent` is
  `"shop"`, and `root` is the top.
- Level names `TRACE`, `DEBUG`, `INFO`, `WARN`/`WARNING`, `ERROR`, and
  `CRITICAL`, in any letter case.
- `setLevel()`/`set_level()`, `propagate`, and `isEnabledFor()` for code that
  used the standard-library spelling, and `getLogger()` as an alias.
- `exc_info=True` inside an `except` block, and `logger.exception()`.
- The `%` formatter fields `%(name)s`, `%(levelname)s`, `%(message)s`, and
  `%(asctime)s`, plus application fields supplied through `extra`.
- The `dictConfig()` shape, for the subset listed in
  [section 5](#5-translate-configuration), and existing standard-library
  handlers through `StdlibHandlerAdapter`.
- Anything picologging did not support either: custom levels, record factories,
  and `incremental` configuration were never available, so no working
  picologging code depends on them.

## Migration checklist

- [ ] Replace `import picologging as logging` with explicit femtologging
      imports, and check nothing still reads the old alias.
- [ ] Interpolate every message with arguments before the call.
- [ ] Replace any `is None` rejection test with a check against the rendered
      string.
- [ ] Rewrite custom handlers as `handle(logger, level, message)`, or wrap
      standard-library handlers in `StdlibHandlerAdapter`.
- [ ] Translate configuration to the supported subset. Move a handler `level`
      onto its logger only where every destination of that logger shares the
      threshold; otherwise filter the handler itself, as section 5.1 explains.
- [ ] Give every logger that relied on inheritance an explicit level, or name
      it in the configuration.
- [ ] Keep `basicConfig(format=...)` and `datefmt` where the layout uses only
      the supported directives; check
      [section 7](#7-pass-a-formatted-handler) and rewrite unsupported flags or
      widths. Pass a built handler through `handlers` when more control is
      needed.
- [ ] Move per-record enrichment to `extra=` or `log_context()`.
- [ ] Add a shutdown routine that flushes each handler-owning logger, checks the
      result, detaches, and closes, and register it with `atexit`.
- [ ] Decide, per handler, whether a dropped record is acceptable, and choose an
      overflow policy accordingly.
- [ ] Re-run the application's own logging assertions against femtologging.

## Common errors and fixes

- **Error:** `TypeError: info() takes 1 positional argument but 2 were given`
  - **Fix:** Interpolate the message first. See
    [section 2](#2-build-the-message-first).
- **Error:** `ValueError: handler level is not supported`
  - **Fix:** Remove the handler's `level`. If every destination of that logger
    shares the threshold, set it on the logger; otherwise filter the handler.
    See
    [section 5.1](#51-move-a-handler-level-onto-its-logger).
- **Error:** `ValueError: incremental configuration is not supported`
  - **Fix:** Apply a full configuration instead. See
    [section 5](#5-translate-configuration).
- **Error:** `ValueError: unsupported handler class 'picologging.StreamHandler'`
  - **Fix:** Use the femtologging class name or a supported alias. See
    [section 5](#5-translate-configuration).
- **Error:** `TypeError: basicConfig() got an unexpected keyword argument
  'style'`
  - **Fix:** `format` and `datefmt` are accepted; the other formatting keywords
    are not. Build a formatted handler and pass it through `handlers` when more
    control is needed. See [section 7](#7-pass-a-formatted-handler).
- **Error:** `ValueError: logger name cannot exceed 255 bytes; got 256 bytes`
  - **Fix:** Keep names to stable components and move identifiers into fields.
    See [Name loggers](users-guide.md#name-loggers).
- **Error:** `ValueError` on `extra` containing a reserved name such as
  `message`
  - **Fix:** Rename the field. See [section 7](#7-pass-a-formatted-handler).
- **Symptom:** records missing at exit, with no error
  - **Fix:** Flush and close before the interpreter exits. See
    [section 6](#6-shut-down-before-exit).
- **Symptom:** `logger.info(...)` returns a string where `None` was expected
  - **Fix:** Compare against `None` only to detect rejection. See
    [section 3](#3-stop-relying-on-a-none-return).

[picologging]: https://microsoft.github.io/picologging/

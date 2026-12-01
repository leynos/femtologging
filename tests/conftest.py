"""Shared pytest fixtures for femtologging tests."""

from __future__ import annotations

import collections.abc as cabc
import gc
import os
import shutil
import subprocess  # ruff: ignore[suspicious-subprocess-import] - fixed child interpreter argv
import sys
import warnings
from contextlib import AbstractContextManager, contextmanager
from pathlib import Path

import pytest

import femtologging
from femtologging import (
    ConfigBuilder,
    FemtoFileHandler,
    LevelFilterBuilder,
    LoggerConfigBuilder,
    StreamHandlerBuilder,
)
from tests.fake_cargo import FakeCargo, write_fake_cargo
from tests.stdlib_adapter_support import AdapterProbe, build_adapter_probe

# This BDD step module is loaded as a plugin during collection, so register it
# before pytest imports it and the assertion-rewrite hook can process it.
pytest.register_assert_rewrite("tests.steps.logging_context_steps")

warnings.filterwarnings(
    "ignore",
    message="'maxsplit' is passed as positional argument",
    category=DeprecationWarning,
    module=r"gherkin\.gherkin_line",
)
# The warning originates in the vendored Gherkin parser, so filter it out until
# the dependency releases a fix rather than letting our test suite go noisy.

type FileHandlerFactory = cabc.Callable[
    [Path, int, int], AbstractContextManager[FemtoFileHandler]
]

_MISSING_TEST_UTIL_MESSAGE = "expected test-util hooks, but the extension lacks them"


def pytest_configure(config: pytest.Config) -> None:
    """Reject test runs that promised hooks but built without them.

    Parameters
    ----------
    config : pytest.Config
        Pytest configuration object. This hook does not use it.

    Raises
    ------
    pytest.exit.Exception
        If ``FEMTOLOGGING_EXPECT_TEST_UTIL`` is ``"1"`` and test-util hooks
        are unavailable.
    """
    del config
    if (
        os.environ.get("FEMTOLOGGING_EXPECT_TEST_UTIL") == "1"
        and not femtologging._has_test_util
    ):
        raise pytest.exit.Exception(
            _MISSING_TEST_UTIL_MESSAGE,
            returncode=pytest.ExitCode.USAGE_ERROR,
        )


@pytest.fixture
def reset_logger_state() -> cabc.Iterator[None]:
    """Reset the global manager around a test that requests isolation."""
    femtologging.reset_manager()
    yield
    femtologging.reset_manager()


@pytest.fixture(name="core_config")
def fixture_core_config(reset_logger_state: None) -> None:
    """Install the baseline ``core`` logger used by runtime tests."""
    (
        ConfigBuilder()
        .with_handler("stderr", StreamHandlerBuilder.stderr())
        .with_filter("lvl", LevelFilterBuilder().with_max_level("DEBUG"))
        .with_root_logger(LoggerConfigBuilder().with_level("DEBUG"))
        .with_logger(
            "core",
            LoggerConfigBuilder()
            .with_level("DEBUG")
            .with_handlers(["stderr"])
            .with_filters(["lvl"]),
        )
        .build_and_init()
    )


@pytest.fixture
def probe() -> AdapterProbe:
    """Return an adapter wrapping a StreamHandler over a fresh StringIO."""
    return build_adapter_probe()


@pytest.fixture
def file_handler_factory() -> FileHandlerFactory:
    """Return a context manager creating a ``FemtoFileHandler``.

    The factory yields a handler that flushes every ``flush_interval`` records.
    The handler is automatically closed when the ``with`` block exits to ensure
    the worker thread shuts down.

    Returns
    -------
    FileHandlerFactory
        Callable taking ``(path, capacity, flush_interval)`` and returning a
        context manager that yields the configured handler.
    """

    @contextmanager
    def factory(
        path: Path, capacity: int, flush_interval: int
    ) -> cabc.Generator[FemtoFileHandler, None, None]:
        """Yield a file handler for ``path``, closing it on exit."""
        handler = FemtoFileHandler(
            str(path),
            capacity=capacity,
            flush_interval=flush_interval,
            policy="drop",
        )
        try:
            yield handler
        finally:
            # Ensure the worker thread shuts down deterministically.
            # Close explicitly, then force finalization in case any ref-cycles
            # or delayed drops remain that could otherwise leak threads in CI.
            handler.close()
            del handler
            gc.collect()

    return factory


@pytest.fixture
def active_exception() -> cabc.Callable[[str], AbstractContextManager[None]]:
    """Return a context manager that establishes an active exception.

    The returned callable accepts a message and yields inside a
    ``try/except`` block so that ``sys.exc_info()`` is populated for
    the duration of the ``with`` block.

    .. note::

        Because ``@contextmanager`` creates a generator frame,
        ``sys.exc_info()`` is scoped to that frame and is **not**
        visible to the ``with``-body in the calling test.  Tests that
        need the exception visible to ``sys.exc_info()`` in their own
        frame must still use an inline ``try/except``.  This fixture
        is useful for tests where an active handler context is
        required but the captured traceback content is not asserted.

    Returns
    -------
    cabc.Callable[[str], AbstractContextManager[None]]
        Callable taking the exception message and returning a context manager
        whose body runs inside an ``except ValueError`` block.

    Examples
    --------
    >>> def test_example(active_exception):
    ...     with active_exception("boom"):
    ...         output = logger.exception("caught")

    """

    @contextmanager
    def _raise(message: str = "test error") -> cabc.Generator[None, None, None]:
        """Yield inside an ``except ValueError`` block so ``sys.exc_info()`` is set."""
        try:
            # ruff: ignore[raise-within-try] the raise is the fixture's whole
            # purpose: it populates sys.exc_info() for the generator frame.
            raise ValueError(message)
        except ValueError:
            yield

    return _raise


@pytest.fixture
def fake_cargo(tmp_path: Path) -> FakeCargo:
    """Write a recording `cargo` launcher for one test and return its paths.

    The executable is created per test, so one contract cannot see another's
    invocations. This fixture neither changes this process's `PATH` nor creates
    either log: `run_policy_target` puts the launcher first on the child's
    `PATH`, and the stand-in appends to its argument and environment logs as
    each run happens.

    Returns
    -------
    FakeCargo
        The directory holding the fake executable and the paths of its logs.
    """
    return write_fake_cargo(tmp_path)


@pytest.fixture(autouse=True)
def _clean_logging_manager() -> cabc.Generator[None, None, None]:
    """Reset global logger manager before and after each test."""
    femtologging.reset_manager()
    try:
        yield
    finally:
        femtologging.reset_manager()


# --- Benchmark harness: the femtobench subprocess contract -----------------

REPOSITORY_ROOT = Path(__file__).resolve().parents[1]
BENCHMARKS_SOURCE = REPOSITORY_ROOT / "benchmarks"

#: The one line a successful smoke run writes, exactly as the plan accepts it.
SMOKE_SUCCESS_LINE = "femtobench smoke: stub passed (no measurements)"

RUNNER_ARGV: tuple[str, ...] = ("-m", "benchmarks.femtobench.runner")

#: Seconds the child may run; environment preparation is outside this budget.
CHILD_TIMEOUT_SECONDS = 10

#: Directories a checkout may hold but the benchmark sources do not own.
_GENERATED_DIRECTORIES = (".venv", "__pycache__", ".ruff_cache", ".pytest_cache")

_RESULTS_DIRECTORY = "results"

_GITKEEP = ".gitkeep"

#: What the stub recorder observed, one entry per invocation.
type StubRecorder = list[str]


def checkout_with_benchmarks(destination: Path) -> Path:
    """Copy the benchmark sources into *destination* and return the checkout."""
    checkout = destination / "checkout"
    shutil.copytree(
        BENCHMARKS_SOURCE,
        checkout / "benchmarks",
        ignore=shutil.ignore_patterns(
            *_GENERATED_DIRECTORIES, "*.pyc", _RESULTS_DIRECTORY
        ),
    )
    results = checkout / "benchmarks" / _RESULTS_DIRECTORY
    results.mkdir()
    (results / _GITKEEP).write_text("", encoding="utf-8")
    return checkout


def result_artefacts(results: Path) -> tuple[str, ...]:
    """Return the results directory's contents as sorted relative paths."""
    return tuple(sorted(str(path.relative_to(results)) for path in results.rglob("*")))


# ``-S`` and ``-B`` disable site loading and bytecode writes; the child starts
# in the checkout so ``-m`` resolves the copy, and gets an explicit environment
# without ``PYTHONPATH`` so the parent's import path cannot leak in.
def run_child(checkout: Path, *arguments: str) -> subprocess.CompletedProcess[str]:
    """Run the checkout's interpreter with the isolated child configuration."""
    return subprocess.run(  # ruff: ignore[subprocess-without-shell-equals-true] - fixed argv
        [sys.executable, "-B", "-S", *arguments],
        capture_output=True,
        check=False,
        cwd=checkout,
        encoding="utf-8",
        env={
            "LC_ALL": "C.UTF-8",
            "PYTHONDONTWRITEBYTECODE": "1",
            "PYTHONIOENCODING": "utf-8",
        },
        errors="replace",
        timeout=CHILD_TIMEOUT_SECONDS,
    )


@pytest.fixture
def femtobench_checkout(tmp_path: Path) -> Path:
    """Return an isolated checkout that holds only the benchmark sources."""
    return checkout_with_benchmarks(tmp_path)


@pytest.fixture
def stub_recorder(
    monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> StubRecorder:
    """Replace the stub with a recorder; each entry is the output seen then."""
    observed: StubRecorder = []

    def record_invocation() -> None:
        """Record one invocation and the standard output visible then."""
        observed.append(capsys.readouterr().out)

    monkeypatch.setattr("benchmarks.femtobench.cases.stub.run", record_invocation)
    return observed

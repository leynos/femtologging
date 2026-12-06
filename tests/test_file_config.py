"""Tests for femtologging.fileConfig."""

from __future__ import annotations

import sys
import time
import typing as typ
from os import fsencode
from pathlib import Path
from unittest import mock

import pytest

import femtologging._placeholders as placeholders
import femtologging.config as config_module
from femtologging import fileConfig, get_logger, reset_manager
from femtologging.file_config import _MAX_HANDLER_PARAMETER_CHARS

if typ.TYPE_CHECKING:
    import collections.abc as cabc

_MAX_INI_BYTES = 1024 * 1024

_requires_posix = pytest.mark.skipif(
    sys.platform == "win32",
    reason="directory and device file semantics are POSIX-specific",
)


@pytest.fixture(autouse=True)
def reset_logger_state() -> cabc.Iterator[None]:
    """Reset the global manager around each test."""
    reset_manager()
    yield
    reset_manager()


def _write_file_handler_ini(config_path: Path, log_path: Path) -> None:
    """Write an INI config routing root logging to a FileHandler."""
    # Forward slashes keep the path free of escapes such as ``\U`` that
    # ``ast.literal_eval`` would reject on Windows, and Windows accepts them.
    args_path = log_path.as_posix()
    config_path.write_text(
        "[loggers]\nkeys = root\n\n"
        "[handlers]\nkeys = file\n\n"
        "[handler_file]\nclass = femtologging.FileHandler\n"
        f"args = ('{args_path}',)\n\n"
        "[logger_root]\nlevel = INFO\nhandlers = file\n",
        encoding="utf-8",
    )


def _oversized_ini_bytes() -> bytes:
    """Return valid INI content larger than the parser's 1 MiB source limit."""
    return (
        b"[loggers]\nkeys = root\n\n[logger_root]\nlevel = INFO\n"
        + b"#" * _MAX_INI_BYTES
    )


def _read_log_when_written(path: Path, expected: str, timeout: float = 1.5) -> str:
    """Return the log file's contents once *expected* has been flushed to it."""
    deadline = time.time() + timeout
    while time.time() < deadline:
        if path.exists():
            contents = path.read_text()
            if expected in contents:
                return contents
        time.sleep(0.01)
    msg = f"log file {path} not written in time"
    raise TimeoutError(msg)


def _assert_single_root_record(log_path: Path, message: str, context: str) -> None:
    """Assert *log_path* holds exactly one INFO record carrying *message*."""
    contents = _read_log_when_written(log_path, message)
    assert contents.splitlines() == [f"root [INFO] {message}"], (
        f"{context}: the configured file handler must receive exactly one "
        f"formatted root record, but {log_path} contains {contents!r}"
    )


def test_file_config_expands_defaults(tmp_path: Path) -> None:
    """INIs honour defaults passed to fileConfig for placeholder substitution."""
    ini_path = Path("tests/data/fileconfig_defaults.ini")
    defaults = {"logdir": str(tmp_path)}

    fileConfig(ini_path, defaults=defaults)
    get_logger("root").log("INFO", "defaults work")

    _assert_single_root_record(
        tmp_path / "app.log",
        "defaults work",
        "fileConfig should substitute the 'logdir' default into the handler args",
    )


def test_file_config_rejects_unresolved_placeholders_without_defaults(
    tmp_path: Path,
) -> None:
    """Undefined placeholders must fail even when no defaults mapping exists."""
    ini = tmp_path / "unresolved-placeholder.ini"
    ini.write_text(
        "[loggers]\nkeys = root\n\n[handlers]\nkeys = h\n\n"
        "[handler_h]\nclass = femtologging.StreamHandler\n"
        "args = ('%(missing)s',)\n\n[logger_root]\nhandlers = h\n",
        encoding="utf-8",
    )

    with pytest.raises(ValueError, match="unknown placeholder 'missing'"):
        fileConfig(ini)


def test_file_config_rejects_oversized_handler_parameters(tmp_path: Path) -> None:
    """A later handler's oversized kwargs leave live configuration unchanged."""
    good = tmp_path / "good.ini"
    good.write_text(
        "[loggers]\nkeys = root\n\n[handlers]\nkeys = first\n\n"
        "[handler_first]\nclass = femtologging.StreamHandler\nargs = ()\n\n"
        "[logger_root]\nlevel = INFO\nhandlers = first\n",
        encoding="utf-8",
    )
    fileConfig(good)
    root = get_logger("root")
    before = (root.level, tuple(root.handler_identities_for_test()))

    ini = tmp_path / "oversized-parameter.ini"
    oversized = "x" * (_MAX_HANDLER_PARAMETER_CHARS + 1)
    ini.write_text(
        "[loggers]\nkeys = root\n\n[handlers]\nkeys = first, second\n\n"
        "[handler_first]\nclass = femtologging.StreamHandler\nargs = ()\n\n"
        "[handler_second]\nclass = femtologging.StreamHandler\n"
        f"kwargs = {oversized}\n\n"
        "[logger_root]\nhandlers = first\n",
        encoding="utf-8",
    )

    with pytest.raises(
        ValueError, match="handler 'second' kwargs has 65537 characters"
    ):
        fileConfig(ini)

    after = (root.level, tuple(root.handler_identities_for_test()))
    assert after == before, (
        "a rejected fileConfig must leave the live logger configuration intact"
    )


def test_file_config_rejects_oversized_expansion_without_touching_logger_state(
    tmp_path: Path,
) -> None:
    """A large default referenced many times fails before assembly or dictConfig."""
    good = tmp_path / "good.ini"
    good.write_text(
        "[loggers]\nkeys = root\n\n[handlers]\nkeys = first\n\n"
        "[handler_first]\nclass = femtologging.StreamHandler\nargs = ()\n\n"
        "[logger_root]\nlevel = INFO\nhandlers = first\n",
        encoding="utf-8",
    )
    fileConfig(good)
    root = get_logger("root")
    before = (root.level, tuple(root.handler_identities_for_test()))

    default = "MARKER" + "x" * (65_536 - len("MARKER"))
    references = "%(d)s" * 17
    ini = tmp_path / "oversized-expansion.ini"
    ini.write_text(
        "[loggers]\nkeys = root\n\n"
        "[handlers]\nkeys = h\n\n"
        f"[DEFAULT]\nd = {default}\n\n"
        "[handler_h]\nclass = femtologging.StreamHandler\n"
        f"args = {references}\n\n"
        "[logger_root]\nlevel = INFO\nhandlers = h\n",
        encoding="utf-8",
    )

    def _fail_assembly(_parts: list[str]) -> str:
        """Fail if the expander assembles an oversized result."""
        msg = "assembly must not run for an oversized expansion"
        raise AssertionError(msg)

    def _fail_dict_config(_config: object) -> None:
        """Fail if dictConfig is reached for a rejected translation."""
        msg = "dictConfig must not run for an oversized expansion"
        raise AssertionError(msg)

    with (
        mock.patch.object(placeholders, "_assemble_parts", _fail_assembly),
        mock.patch.object(config_module, "dictConfig", _fail_dict_config),
        pytest.raises(ValueError, match="cumulative limit") as raised,
    ):
        fileConfig(ini)

    message = str(raised.value)
    assert str(17 * 65_536) in message, "the diagnostic must state the attempted total"
    assert default not in message, "the large default must not be echoed"

    after = (root.level, tuple(root.handler_identities_for_test()))
    assert after == before, (
        "a rejected fileConfig must leave the live logger configuration intact"
    )


def test_file_config_rejects_handler_level(tmp_path: Path) -> None:
    """Handler level specification should be rejected by fileConfig."""
    ini = tmp_path / "bad.ini"
    ini.write_text(
        "[loggers]\nkeys = root\n\n[handlers]\nkeys = h\n\n"
        "[handler_h]\nclass = femtologging.StreamHandler\nlevel = INFO\n\n"
        "[logger_root]\nhandlers = h\n",
        encoding="utf-8",
    )
    with pytest.raises(ValueError, match="handler level is not supported"):
        fileConfig(ini)


def test_file_config_rejects_nonempty_formatters_without_keys(tmp_path: Path) -> None:
    """A formatter entry without ``keys`` remains unsupported."""
    ini = tmp_path / "unsupported-formatter.ini"
    ini.write_text(
        "[formatters]\nunsupported = value\n\n"
        "[loggers]\nkeys = root\n\n[handlers]\nkeys = h\n\n"
        "[handler_h]\nclass = femtologging.StreamHandler\n\n"
        "[logger_root]\nhandlers = h\n",
        encoding="utf-8",
    )

    with pytest.raises(ValueError, match="formatters are not supported"):
        fileConfig(ini)


@pytest.mark.parametrize(
    "build_input",
    [
        pytest.param(str, id="str"),
        pytest.param(lambda path: path, id="path"),
        pytest.param(lambda path: fsencode(str(path)), id="bytes"),
    ],
)
def test_file_config_accepts_common_path_types(
    tmp_path: Path,
    build_input: cabc.Callable[[Path], str | Path | bytes],
) -> None:
    """FileConfig accepts str, Path, and bytes path inputs."""
    ini_path = tmp_path / "path_types.ini"
    log_path = tmp_path / "path_types.log"
    _write_file_handler_ini(ini_path, log_path)

    fileConfig(build_input(ini_path))
    get_logger("root").log("INFO", "path types work")

    _assert_single_root_record(
        log_path,
        "path types work",
        "fileConfig must load the same INI whichever path spelling is supplied",
    )


def test_file_config_rejects_oversized_source(tmp_path: Path) -> None:
    """A source larger than 1 MiB is rejected before decoding or parsing."""
    ini = tmp_path / "oversized.ini"
    ini.write_bytes(_oversized_ini_bytes())

    with pytest.raises(RuntimeError, match="exceeds the INI size limit"):
        fileConfig(ini)


@_requires_posix
def test_file_config_rejects_directory_source(tmp_path: Path) -> None:
    """A directory is not a regular file and raises OSError."""
    with pytest.raises(OSError, match="not a regular file"):
        fileConfig(tmp_path)


@_requires_posix
def test_file_config_rejects_device_source() -> None:
    """A character device such as /dev/zero raises OSError."""
    with pytest.raises(OSError, match="not a regular file"):
        fileConfig("/dev/zero")


def test_rejected_oversized_file_config_keeps_live_handler(tmp_path: Path) -> None:
    """A rejected read leaves the live logger configuration unchanged."""
    good_ini = tmp_path / "good.ini"
    log_path = tmp_path / "app.log"
    _write_file_handler_ini(good_ini, log_path)
    fileConfig(good_ini)

    oversized = tmp_path / "oversized.ini"
    oversized.write_bytes(_oversized_ini_bytes())
    with pytest.raises(RuntimeError, match="exceeds the INI size limit"):
        fileConfig(oversized)

    get_logger("root").log("INFO", "still configured")
    _assert_single_root_record(
        log_path,
        "still configured",
        "a rejected oversized fileConfig must leave the original handler attached",
    )

"""Contract tests: every build that sets ``RUSTFLAGS`` keeps the parallel frontend.

Cargo selects exactly one ``rustflags`` source and never merges them. The Linux
target table must therefore repeat the ``-Zthreads=8`` flag that ``[build]``
carries, and CI's ``setup-rust`` export, which replaces both, must restate it.
A source that forgot it would silently turn the frontend off. The coverage step
is the deliberate exception: it measures, so it keeps only ``-D warnings``.
"""

from __future__ import annotations

import tomllib
import typing as typ
from pathlib import Path

from tests.workflow_document_helpers import job_steps, load_workflow, step_using

ROOT: typ.Final[Path] = Path(__file__).resolve().parents[1]
THREADS_FLAG: typ.Final[str] = "-Zthreads=8"
LINUX_TABLE: typ.Final[str] = 'cfg(target_os = "linux")'


def test_every_rustflags_source_carries_the_parallel_frontend() -> None:
    """``[build]`` and the Linux table each carry ``-Zthreads=8``."""
    config = tomllib.loads((ROOT / ".cargo" / "config.toml").read_text("utf-8"))
    sources = {
        "[build]": config.get("build", {}).get("rustflags", []),
        f"[target.'{LINUX_TABLE}']": config
        .get("target", {})
        .get(LINUX_TABLE, {})
        .get("rustflags", []),
    }
    missing = [name for name, flags in sources.items() if THREADS_FLAG not in flags]
    assert not missing, f"these rustflags sources lack {THREADS_FLAG}: {missing}"


def test_the_ci_setup_rust_export_restates_the_frontend_and_the_linker() -> None:
    """``ci.yml``'s ``setup-rust`` ``rustflags`` input carries both flags.

    The input becomes the job's ``RUSTFLAGS``, which replaces every
    ``.cargo/config.toml`` source, so omitting a flag here drops it from every
    Rust step in the job.
    """
    document = load_workflow(ROOT / ".github" / "workflows" / "ci.yml")
    setup = step_using(job_steps(document, "build-test"), "setup-rust")
    flags = str(setup.get("with", {}).get("rustflags", "")).split()
    assert THREADS_FLAG in flags, f"setup-rust rustflags lacks {THREADS_FLAG}: {flags}"
    assert "-Clink-arg=-fuse-ld=mold" in flags, f"setup-rust rustflags: {flags}"


def test_the_coverage_step_keeps_only_the_warning_flag() -> None:
    """The measurement excludes the development standard, frontend included."""
    document = load_workflow(ROOT / ".github" / "workflows" / "ci.yml")
    steps = job_steps(document, "build-test")
    coverage = next(
        step for step in steps if "coverage" in str(step.get("name", "")).lower()
    )
    flags = coverage.get("env", {}).get("RUSTFLAGS")
    assert flags == "-D warnings", f"the coverage step must not take the flags: {flags}"


def test_every_published_artefact_build_names_stable_and_drops_the_flags() -> None:
    """Wheel and sdist steps pin stable, and none can inherit ``-Zthreads``."""
    document = load_workflow(ROOT / ".github" / "workflows" / "build-wheels.yml")
    pinned = tomllib.loads((ROOT / "rust-toolchain.toml").read_text("utf-8"))
    channel = pinned["toolchain"]["channel"]
    assert channel.startswith("nightly-"), "the repository pin is a nightly"
    seen = 0
    for job_id in document["jobs"]:
        for step in job_steps(document, job_id):
            uses = str(step.get("uses", ""))
            settings = step.get("with", {}) or {}
            if "maturin-action" in uses:
                seen += 1
                toolchain = str(settings.get("rust-toolchain", ""))
                name = step.get("name")
                assert toolchain, f"{name}: maturin-action must name a toolchain"
                assert not toolchain.startswith("nightly"), f"{name}: not stable"
                flags = (step.get("env") or {}).get("RUSTFLAGS")
                assert flags is not None, f"{step.get('name')}: RUSTFLAGS unset"
                assert not flags, f"{step.get('name')}: RUSTFLAGS must be empty"
            if "setup-rust" in uses:
                seen += 1
                toolchain = str(settings.get("toolchain", ""))
                name = step.get("name")
                assert toolchain, f"{name}: setup-rust must name a toolchain"
                assert not toolchain.startswith("nightly"), f"{name}: not stable"
    assert seen == 5, f"expected five artefact toolchain steps, saw {seen}"

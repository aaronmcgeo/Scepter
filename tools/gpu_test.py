"""The GPU back end (docs/gpu.md), against the CPU and against PyTorch.

    python tools/gpu_test.py [--quick] [--device NAME]

1. every shader the compiler can write passes `spirv-val`, if that is installed;
2. tests/gpu/*.scep: each program computes the same on both devices and prints how far apart the
   results are;
3. a program without a usable GPU says so and gives the same results on the CPU, and so does one
   whose GPU has too little memory;
4. tests/orb_vs_torch with every tensor on the GPU (not with --quick).

`--device` is a part of a device's name (it sets SCEPTER_GPU): `--device llvmpipe` takes Mesa's
software driver, which CI uses. The test fails when there is no GPU, and when the work ran on the
CPU instead.
"""

from __future__ import annotations

import argparse
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EXE = ROOT / "target" / "debug" / ("scepter.exe" if os.name == "nt" else "scepter")

# What is allowed: relative above 1, absolute below.
LIMIT = {
    "01_functions": 1e-4,
    "02_shapes": 1e-3,
    "03_order": 1e-4,
    "05_products": 1e-3,
    "06_lookups": 1e-4,
    "07_train": 1e-3,
}
# How many operations have to run on the GPU at least, so that a silent fallback is noticed.
AT_LEAST = {
    "01_functions": 23,
    "02_shapes": 110,
    "03_order": 1200,
    "04_steps": 1500,
    "05_products": 105,
    "06_lookups": 140,
    "07_train": 40000,
}
# Where nothing at all may be left to the CPU: only f64 is, and one test does that on purpose.
ALL_ON_GPU = {"01_functions", "02_shapes", "04_steps", "05_products", "06_lookups", "07_train"}

failures: list[str] = []


def fail(what: str) -> None:
    failures.append(what)
    print(f"FAIL  {what}")


def run(program: Path, device: str, **env: str) -> subprocess.CompletedProcess[str]:
    cmd = [str(EXE), "run", str(program), "--", device]
    settings = os.environ | {"SCEPTER_GPU_REPORT": "1"} | env
    return subprocess.run(
        cmd, capture_output=True, text=True, encoding="utf-8", cwd=ROOT, env=settings, timeout=900
    )


def numbers(output: str) -> list[tuple[str, list[str]]]:
    lines = [line.split() for line in output.splitlines()]
    return [(words[0], words[1:]) for words in lines if words]


def validate_shaders() -> None:
    tool = shutil.which("spirv-val")
    if tool is None:
        print("SKIP  spirv-val is not installed (CI has it)")
        return
    with tempfile.TemporaryDirectory(prefix="scepter-spirv-") as folder:
        env = os.environ | {"SCEPTER_SPIRV_OUT": folder}
        cmd = ["cargo", "test", "-q", "-p", "scepter-vizier", "modules_can_be_written_out"]
        subprocess.run(cmd, cwd=ROOT, env=env, check=True, capture_output=True)
        modules = sorted(Path(folder).glob("*.spv"))
        for m in modules:
            cmd = [tool, "--target-env", "vulkan1.2", str(m)]
            r = subprocess.run(cmd, capture_output=True, text=True)
            if r.returncode != 0:
                fail(f"spirv-val {m.name}: {r.stderr.strip()[:300]}")
        if len(modules) < 90:
            fail(f"only {len(modules)} shaders were written")
        print(f"spirv-val: {len(modules)} shaders")


def check(program: Path, flags: str = "") -> None:
    name = program.stem
    r = run(program, "gpu", SCEPTER_CFLAGS=flags)
    if r.returncode != 0:
        fail(f"{name}: exit code {r.returncode}\n{r.stderr[-1500:]}")
        return
    done = re.search(r"(\d+) operations in \d+ dispatches", r.stderr)
    copied = re.search(r"(\d+) bytes copied", r.stderr)
    if done is None or copied is None:
        fail(f"{name}: it did not use a GPU\n{r.stderr[-500:]}")
        return
    if int(done[1]) < AT_LEAST[name]:
        fail(f"{name}: only {done[1]} operations ran on the GPU")
    stayed = re.search(r"(\d+) operations stayed on the CPU", r.stderr)
    if name in ALL_ON_GPU and (stayed is None or stayed[1] != "0"):
        fail(f"{name}: some operations stayed on the CPU\n{r.stderr[-500:]}")
    if int(copied[1]) != 0:
        fail(f"{name}: {copied[1]} bytes were copied")
    worst, where = 0.0, "-"
    for what, values in numbers(r.stdout):
        for v in values:
            if v in ("True", "False"):
                if v == "False":
                    fail(f"{name}: {what} is False")
                continue
            error = abs(float(v))
            if not error <= LIMIT.get(name, 0.0):
                fail(f"{name}: {what} is off by {v}")
            elif error > worst:
                worst, where = error, what
    device = re.search(r"GPU: (.*) \(", r.stderr)
    on = device[1] if device else "?"
    print(f"{name}: {done[1]} operations on {on}, largest error {worst:.2g} ({where})")


def check_fallback(program: Path) -> None:
    """Without a GPU: one warning, and the CPU's results."""
    r = run(program, "gpu", SCEPTER_GPU="off")
    warnings = r.stderr.count("no usable GPU found")
    values = [v for _, vs in numbers(r.stdout) for v in vs]
    if r.returncode != 0 or warnings != 1 or any(abs(float(v)) > 0 for v in values):
        fail(f"without a GPU: exit code {r.returncode}, {warnings} warnings, {values[:5]}")
    else:
        print("without a GPU: one warning, the same results")


def check_full(program: Path, megabytes: int) -> None:
    """A GPU with very little memory: what does not fit is computed on the CPU, in between."""
    r = run(program, "gpu", SCEPTER_CFLAGS=f"-DSCT_GPU_LIMIT={megabytes << 20}")
    stayed = re.search(r"(\d+) operations stayed on the CPU", r.stderr)
    values = [abs(float(v)) for _, vs in numbers(r.stdout) for v in vs]
    said = r.stderr.count("memory is full")
    on_cpu = int(stayed[1]) if stayed else 0
    if r.returncode != 0 or said != 1 or on_cpu == 0 or not values or max(values) > 1e-3:
        fail(f"a full GPU: exit code {r.returncode}, {said} warnings, {on_cpu} on the CPU")
        print(r.stderr[-800:])
    else:
        print(f"a full GPU, {program.stem}: one warning, {on_cpu} on the CPU, the same results")


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--quick", action="store_true")
    ap.add_argument("--device")
    args = ap.parse_args()
    if args.device:
        os.environ["SCEPTER_GPU"] = args.device
    validate_shaders()
    programs = sorted((ROOT / "tests" / "gpu").glob("*.scep"))
    for program in programs:
        check(program)
    # As if every operation were too long for one dispatch: products and reductions in small parts.
    for name in ("02_shapes", "05_products"):
        print("in small parts: ", end="")
        check(ROOT / "tests" / "gpu" / f"{name}.scep", "-DPART_WORK=UINT64_C(2000000)")
    check_fallback(programs[2])
    for name, megabytes in (("02_shapes", 16), ("06_lookups", 3)):
        check_full(ROOT / "tests" / "gpu" / f"{name}.scep", megabytes)
    if not args.quick:
        for script in ("ops.py", "nn.py"):
            cmd = [sys.executable, str(ROOT / "tests" / "orb_vs_torch" / script), "--gpu"]
            if subprocess.run(cmd, cwd=ROOT).returncode != 0:
                fail(f"{script} --gpu")
    print(f"gpu_test: {len(failures)} failures" if failures else "gpu_test: all passed")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())

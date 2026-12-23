"""Read what `--gpu-report` prints: did the work really run on the GPU?"""

from __future__ import annotations

import re

# f64 has no shaders, so its kernels stay on the CPU, and no others.
ALLOWED = re.compile(r"f64")


def on_gpu(outputs: list[str], at_least: int) -> bool:
    """`outputs`: stderr of each program. False, with the reason, if too few operations ran on the
    GPU, or if some stayed on the CPU that have shaders."""
    done, stayed = 0, {}
    for text in outputs:
        found = re.search(r"(\d+) operations in \d+ dispatches", text)
        done += int(found[1]) if found else 0
        tail = text.partition("operations stayed on the CPU")[2]
        for times, name in re.findall(r"^ +(\d+)  (.+)$", tail, re.M):
            stayed[name] = stayed.get(name, 0) + int(times)
    wrong = {name: n for name, n in stayed.items() if not ALLOWED.search(name)}
    print(f"on the GPU: {done} operations; on the CPU: {sum(stayed.values())}")
    if done < at_least:
        print(f"at least {at_least} operations should have run on the GPU")
    if wrong:
        print("these stayed on the CPU:", wrong)
    return done >= at_least and not wrong

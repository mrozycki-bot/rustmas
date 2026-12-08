#!/usr/bin/env python3
"""Generates the 2D parity fixtures for light-detection/tests/parity.rs.

Each case is one synthetic view file (`flat_NN_front.txt`: `x,y,confidence` in pixels, row i is
light i) and the output of the OLD configurator `capture2d` subcommand on it
(`flat_NN_expected_2d.txt`: `x,y,z` points). The old subcommand is run with `--override`, which
reads the view file instead of capturing, and with `-c` pointing at an existing PNG that is never
read as a camera frame. `-l` is never passed, so no lights are used.

Modes: outlier jumps (marked by the distance outlier rule), and gaps at the start, middle and end
of the chain, alone or with a jump.

Build the old binary from the commit before the port (for example `cargo build -p
rustmas-configurator`), then run from the repository root:

    python3 -I light-detection/tests/fixtures/generate_2d.py \
        --configurator target/debug/rustmas-configurator \
        --work-dir <empty scratch dir>

Standard library only. The random seeds are fixed, so the output is reproducible.
"""

import argparse
import math
import os
import random
import subprocess
import sys

MODES = ["outlier", "gap_start", "gap_middle", "gap_end", "outlier_and_gap"]
CASES_PER_MODE = 2

HERE = os.path.dirname(os.path.abspath(__file__))
PICTURE = os.path.join(HERE, "pictures", "ring.png")


def make_rows(rng, mode, count):
    """Rows of (x, y, confidence) for one view. Lights run along a wavy vertical line."""
    hidden = set()
    if mode in ("gap_start", "outlier_and_gap"):
        hidden |= set(range(rng.randint(1, 2)))
    if mode == "gap_middle":
        start = rng.randint(count // 3, count // 2)
        hidden |= set(range(start, start + rng.randint(2, 3)))
    if mode == "gap_end":
        hidden |= set(range(count - rng.randint(1, 2), count))
    if mode == "outlier_and_gap":
        start = rng.randint(count // 2, count - 4)
        hidden |= set(range(start, start + 2))
    jumps = {}
    if mode in ("outlier", "outlier_and_gap"):
        for _ in range(rng.randint(1, 2)):
            jumps[rng.randint(count // 4, count - count // 4)] = rng.choice([-1, 1]) * rng.uniform(
                120, 200
            )

    rows = []
    for index in range(count):
        if index in hidden:
            rows.append((0, 0, round(rng.uniform(0.0, 0.25), 3)))
            continue
        t = index / max(1, count - 1)
        x = 300 + 40 * math.sin(index * 0.7) + rng.gauss(0, 1.0)
        y = 120 + 280 * t + rng.gauss(0, 1.0) + jumps.get(index, 0.0)
        rows.append((max(0, round(x)), max(0, round(y)), round(rng.uniform(0.35, 1.0), 3)))
    return rows


def write_view(path, rows):
    with open(path, "w", encoding="ascii") as handle:
        for x, y, confidence in rows:
            handle.write(f"{x},{y},{confidence}\n")


def at_least_two_confident(rows):
    return sum(1 for _, _, c in rows if c > 0.3) >= 2


def run_old_capture2d(configurator, work, rows):
    os.makedirs(work, exist_ok=True)
    view = os.path.join(work, "view.txt")
    write_view(view, rows)
    output = os.path.join(work, "expected_2d.txt")
    # Never pass -l, and never run without --override: that would open the camera.
    command = [
        configurator,
        "capture2d",
        "-c",
        PICTURE,
        "--override",
        view,
        "-o",
        output,
    ]
    result = subprocess.run(
        command, capture_output=True, text=True, check=False, cwd=work
    )
    if result.returncode != 0 or not os.path.exists(output):
        return None
    with open(output, encoding="ascii") as handle:
        return handle.read()


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--configurator", required=True, help="path to the old binary")
    parser.add_argument("--work-dir", required=True, help="empty scratch directory")
    parser.add_argument(
        "--out-dir",
        default=HERE,
        help="where the fixtures are written (default: this script's directory)",
    )
    args = parser.parse_args()

    # The work directory is never deleted: a non-empty one may hold something the user wants.
    if os.path.exists(args.work_dir):
        if not os.path.isdir(args.work_dir) or os.listdir(args.work_dir):
            print(
                f"refusing to use {args.work_dir}: it exists and is not an empty directory",
                file=sys.stderr,
            )
            return 2
    else:
        os.makedirs(args.work_dir)

    written = 0
    tried = 0
    skipped = {}
    for mode in MODES:
        accepted = 0
        seed = 0
        while accepted < CASES_PER_MODE:
            seed += 1
            tried += 1
            rng = random.Random(f"flat-{mode}-{seed}")
            count = rng.randint(12, 30)
            rows = make_rows(rng, mode, count)
            reason = None
            if not at_least_two_confident(rows):
                reason = "fewer than two confident rows"
            else:
                expected = run_old_capture2d(
                    args.configurator,
                    os.path.join(args.work_dir, f"flat-{mode}-{seed}"),
                    rows,
                )
                if expected is None:
                    reason = "old binary failed"
                elif len(expected.splitlines()) != count:
                    reason = "old output length differs from the input length"
            if reason is not None:
                skipped[reason] = skipped.get(reason, 0) + 1
                continue

            accepted += 1
            written += 1
            case = f"flat_{written:02d}"
            write_view(os.path.join(args.out_dir, f"{case}_front.txt"), rows)
            with open(
                os.path.join(args.out_dir, f"{case}_expected_2d.txt"),
                "w",
                encoding="ascii",
            ) as handle:
                handle.write(expected)
            print(f"{case}: mode={mode} seed={seed} lights={count}")

    print(f"wrote {written} cases after {tried} candidates")
    for reason, number in sorted(skipped.items()):
        print(f"skipped {number}: {reason}")
    return 0


if __name__ == "__main__":
    sys.exit(main())

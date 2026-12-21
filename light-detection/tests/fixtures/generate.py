#!/usr/bin/env python3
"""Generates the parity fixtures for light-detection/tests/parity.rs.

Each case is four synthetic view files (front, right, back, left; `x,y,confidence` in pixels,
row i is light i) and the output of the OLD configurator `merge` subcommand on them
(`x,y,z` points). Only cases on which the old binary exits cleanly and every view keeps its
length are written, so the expected output is a real output of the old code.

The expected output in the repository is no longer that of the old code: after running this, write
it again with the ignored test of parity.rs.

Build the old binary from the commit before the port (for example `cargo build -p
rustmas-configurator`), then run from the repository root:

    python3 -I light-detection/tests/fixtures/generate.py \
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

VIEWS = ["front", "right", "back", "left"]

# Scenario per case. Each one shapes which lights are visible from which side.
MODES = ["random", "sparse", "middle_gap", "start_gap", "end_gap", "outliers"]
CASES_PER_MODE = 3


def make_lights(rng, count):
    """Lights on a tapering spiral, as (x, y, z) in arbitrary units."""
    lights = []
    for i in range(count):
        t = i / max(1, count - 1)
        angle = i * 2.399963 + rng.uniform(-0.1, 0.1)
        radius = 0.9 * (1.0 - 0.6 * t) + rng.uniform(-0.03, 0.03)
        y = 1.6 * t - 0.8 + rng.uniform(-0.02, 0.02)
        lights.append((radius * math.cos(angle), y, radius * math.sin(angle)))
    return lights


def side_coordinate(view, light):
    """The horizontal axis seen by a view: front +x, right +z, back -x, left -z."""
    x, _, z = light
    return {"front": x, "right": z, "back": -x, "left": -z}[view]


def invisible_lights(rng, mode, count):
    """Indices that no view sees (per mode)."""
    if mode == "middle_gap":
        width = rng.randint(2, 4)
        start = rng.randint(count // 3, count // 2)
        return set(range(start, start + width))
    if mode == "start_gap":
        return set(range(rng.randint(1, 3)))
    if mode == "end_gap":
        return set(range(count - rng.randint(1, 3), count))
    return set()


def make_views(rng, mode, count):
    lights = make_lights(rng, count)
    hidden = invisible_lights(rng, mode, count)
    rows = {view: [] for view in VIEWS}
    visible_probability = {
        "random": 0.85,
        "sparse": 0.5,
        "middle_gap": 0.9,
        "start_gap": 0.9,
        "end_gap": 0.9,
        "outliers": 0.9,
    }[mode]
    outlier_probability = 0.12 if mode == "outliers" else 0.03

    for view in VIEWS:
        scale = rng.uniform(0.8, 1.3)
        offset_x = rng.uniform(300, 450)
        offset_y = rng.uniform(300, 450)
        for index, light in enumerate(lights):
            visible = index not in hidden and rng.random() < visible_probability
            if not visible:
                confidence = round(rng.uniform(0.0, 0.25), 3)
                rows[view].append((0, 0, confidence))
                continue
            px = scale * side_coordinate(view, light) * 100 + offset_x + rng.gauss(0, 1.0)
            py = scale * -light[1] * 100 + offset_y + rng.gauss(0, 1.0)
            if rng.random() < outlier_probability:
                jump = rng.choice([-1, 1]) * rng.uniform(120, 250)
                if rng.random() < 0.5:
                    px += jump
                else:
                    py += jump
            confidence = round(rng.uniform(0.35, 1.0), 3)
            rows[view].append((max(0, round(px)), max(0, round(py)), confidence))
    return rows


def write_view(path, rows):
    with open(path, "w", encoding="ascii") as handle:
        for x, y, confidence in rows:
            handle.write(f"{x},{y},{confidence}\n")


def every_view_has_two_confident(rows):
    return all(sum(1 for _, _, c in rows[view] if c > 0.3) >= 2 for view in VIEWS)


def run_old_merge(configurator, work, rows):
    os.makedirs(work, exist_ok=True)
    paths = {}
    for view in VIEWS:
        paths[view] = os.path.join(work, f"{view}.txt")
        write_view(paths[view], rows[view])
    output = os.path.join(work, "expected.txt")
    command = [
        configurator,
        "merge",
        "-o",
        output,
        "--front",
        paths["front"],
        "--right",
        paths["right"],
        "--back",
        paths["back"],
        "--left",
        paths["left"],
    ]
    result = subprocess.run(command, capture_output=True, text=True, check=False)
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
        default=os.path.dirname(os.path.abspath(__file__)),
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
            rng = random.Random(f"{mode}-{seed}")
            count = rng.randint(30, 90)
            rows = make_views(rng, mode, count)
            reason = None
            if not every_view_has_two_confident(rows):
                reason = "fewer than two confident rows in a view"
            else:
                expected = run_old_merge(
                    args.configurator,
                    os.path.join(args.work_dir, f"{mode}-{seed}"),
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
            case = f"merge_{written:02d}"
            for view in VIEWS:
                write_view(os.path.join(args.out_dir, f"{case}_{view}.txt"), rows[view])
            with open(
                os.path.join(args.out_dir, f"{case}_expected.txt"), "w", encoding="ascii"
            ) as handle:
                handle.write(expected)
            print(f"{case}: mode={mode} seed={seed} lights={count}")

    print(f"wrote {written} cases after {tried} candidates")
    for reason, number in sorted(skipped.items()):
        print(f"skipped {number}: {reason}")
    return 0


if __name__ == "__main__":
    sys.exit(main())

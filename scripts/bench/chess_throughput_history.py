#!/usr/bin/env python3
"""Publish same-core native chess throughput checkpoints from frozen runs."""

import argparse
import json
from datetime import datetime, timezone
from pathlib import Path
from statistics import median

from chess_throughput import POSITIONS
from match_storage import write_json
from strength import sha256


PROTOCOL = (
    "platform",
    "cpu",
    "time_ms",
    "repeats",
    "stockfish",
    "stockfish_sha256",
    "target",
)


def append_run(history, revision, report_path, worker_path):
    report = json.loads(report_path.read_text())
    protocol = {key: report[key] for key in PROTOCOL}
    if protocol != history.setdefault("protocol", protocol):
        raise ValueError("Start a separate history for a different timing protocol")
    if sha256(worker_path) != report["engine_sha256"]:
        raise ValueError("The report does not match the frozen Monumla worker")
    if any(run["revision"] == revision for run in history["runs"]):
        raise ValueError(f"{revision} already has a published checkpoint")
    if [(row["position"], row["fen"]) for row in report["results"]] != list(
        POSITIONS.items()
    ):
        raise ValueError("Require the six benchmark positions in suite order")

    positions = {}
    for row in report["results"]:
        timings = {}
        for side in ("monumla", "stockfish"):
            records = row["records"][side]
            samples = [record["nps"] for record in records if not record["warmup"]]
            if (
                len(samples) != protocol["repeats"]
                or not all(record["depth"] > 0 and record["move"] for record in records)
                or median(samples) != row["nps"][side]
            ):
                raise ValueError(
                    f"Incomplete measurement for {row['position']}, {side}"
                )
            timings[side] = dict(
                median_nps=median(samples), min_nps=min(samples), max_nps=max(samples)
            )
        ratio = timings["monumla"]["median_nps"] / timings["stockfish"]["median_nps"]
        if (
            ratio != row["ratio"]
            or (ratio >= protocol["target"]) != row["meets_target"]
        ):
            raise ValueError(f"Inconsistent target result for {row['position']}")
        positions[row["position"]] = dict(**timings, ratio=ratio)

    history["runs"].append(
        dict(
            revision=revision,
            report_written_at=datetime.fromtimestamp(
                report_path.stat().st_mtime, timezone.utc
            ).isoformat(),
            worker_sha256=report["engine_sha256"],
            report_sha256=sha256(report_path),
            positions=positions,
        )
    )


def plot(history, output):
    from matplotlib.figure import Figure
    from matplotlib.ticker import FuncFormatter, PercentFormatter

    fig = Figure(figsize=(13, 6), layout="constrained")
    native, comparison = fig.subplots(1, 2)
    runs = history["runs"]
    indices = range(len(runs))
    for position in POSITIONS:
        rows = [run["positions"][position] for run in runs]
        native.plot(indices, [row["monumla"]["median_nps"] for row in rows], marker="o")
        comparison.plot(
            indices,
            [row["ratio"] for row in rows],
            marker="o",
            label=position.replace("-", " "),
        )
    native.set_title("Monumla node rate")
    native.yaxis.set_major_formatter(
        FuncFormatter(lambda value, _: f"{value / 1000:g}k")
    )
    native.set_ylabel("Nodes per second")
    protocol = history["protocol"]
    comparison.set_title(f"Same-core {protocol['stockfish']} comparison")
    comparison.yaxis.set_major_formatter(PercentFormatter(1))
    comparison.set_ylabel("Monumla NPS / Stockfish 19 NPS")
    target = protocol["target"]
    comparison.axhline(target, color="#555555", linestyle="--", linewidth=1)
    comparison.text(
        0,
        target,
        f"{target:.0%} target on every position",
        va="bottom",
        color="#555555",
    )
    for ax in (native, comparison):
        ax.set_ylim(bottom=0)
        ax.set_xticks(
            indices, [run["revision"][:7] for run in runs], rotation=50, ha="right"
        )
        ax.set_xlabel("Monumla source revision")
        ax.spines[["top", "right"]].set_visible(False)
        ax.grid(axis="y", alpha=0.25)
    native.legend(*comparison.get_legend_handles_labels(), ncols=2)
    fig.suptitle("Monumla · shared chess search throughput", fontsize=17)
    fig.supxlabel(
        f"One thread on CPU {protocol['cpu']} · {protocol['time_ms'] / 1000:g} s per search · "
        f"median of {protocol['repeats']} searches per engine and position. Timings vary with host load.",
        fontsize=9,
    )
    fig.savefig(output, dpi=150)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--run",
        nargs=3,
        action="append",
        metavar=("REVISION", "REPORT", "WORKER"),
        default=[],
    )
    parser.add_argument(
        "--out", type=Path, default=Path("benchmarks/chess-throughput.json")
    )
    parser.add_argument(
        "--image", type=Path, default=Path("benchmarks/chess-throughput.png")
    )
    args = parser.parse_args()
    history = (
        json.loads(args.out.read_text())
        if args.out.exists()
        else dict(schema=1, runs=[])
    )
    for revision, report, worker in args.run:
        append_run(history, revision, Path(report), Path(worker))
    if not history["runs"]:
        parser.error("Provide at least one benchmark run")
    plot(history, args.image)
    if args.run:
        write_json(args.out, history)


if __name__ == "__main__":
    main()

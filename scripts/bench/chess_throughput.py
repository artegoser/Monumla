#!/usr/bin/env python3
"""Compare native Monumla and Stockfish throughput on the same chess roots."""

import argparse
import json
import platform
import subprocess
from pathlib import Path
from queue import Queue
from statistics import median
from threading import Thread
from time import perf_counter

from strength import Worker, sha256


POSITIONS = {
    "initial": "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
    "italian": "r1bqk1nr/pppp1p1p/2n5/2b1p1p1/2B1P1Q1/2N2N2/PPPP1PPP/R1B1K2R b KQkq - 1 5",
    "central-knights": "r1bqkb1r/pppppppp/8/3PnP2/3Qn3/8/PPP3PP/RNB1KBNR b KQkq - 1 7",
    "queenside": "r1b1k2r/1pp2ppp/p1nb1n2/3q4/P2pp2P/3N4/1PPPPPP1/RNBQKB1R w KQkq - 0 10",
    "kiwipete": "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
    "rook-endgame": "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 11",
}
TARGET = 0.5


class Stockfish:
    def __init__(self, path, cpu):
        self.process = subprocess.Popen(
            ["taskset", "-c", str(cpu), str(path.resolve())],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            text=True,
            bufsize=1,
        )
        self.lines = Queue()

        def read():
            for line in self.process.stdout:
                self.lines.put(line.strip())
            self.lines.put(None)

        Thread(target=read, daemon=True).start()

    def send(self, command):
        self.process.stdin.write(command + "\n")
        self.process.stdin.flush()

    def until(self, prefix, timeout=30):
        lines = []
        while True:
            line = self.lines.get(timeout=timeout)
            if line is None:
                raise RuntimeError(f"Stockfish exited while awaiting {prefix}")
            if line.startswith(prefix):
                return lines, line
            lines.append(line)

    def configure(self):
        self.send("uci")
        lines, _ = self.until("uciok")
        name = next(
            line.removeprefix("id name ")
            for line in lines
            if line.startswith("id name ")
        )
        for option in (
            "Threads value 1",
            "Hash value 16",
            "MultiPV value 1",
            "UCI_LimitStrength value false",
        ):
            self.send(f"setoption name {option}")
        return name

    def measure(self, fen, time_ms):
        self.send("ucinewgame")
        self.send("isready")
        self.until("readyok")
        self.send(f"position fen {fen}")
        start = perf_counter()
        self.send(f"go movetime {time_ms}")
        lines, best = self.until("bestmove ", timeout=time_ms / 1000 + 30)
        elapsed = perf_counter() - start
        stats = next(
            line.split()
            for line in reversed(lines)
            if line.startswith("info depth ") and " nodes " in line
        )
        depth = int(stats[stats.index("depth") + 1])
        nodes = int(stats[stats.index("nodes") + 1])
        return dict(
            depth=depth,
            nodes=nodes,
            wall_ms=elapsed * 1000,
            nps=nodes / elapsed,
            move=best.split()[1],
        )

    def close(self):
        try:
            if self.process.poll() is None:
                self.send("quit")
            self.process.wait(timeout=5)
        except (BrokenPipeError, subprocess.TimeoutExpired):
            self.process.kill()
            self.process.wait()


def measure_monumla(worker, fen, time_ms):
    pgn = f'[SetUp "1"]\n[FEN "{fen}"]\n\n*'
    worker.call("init", ruleset="chess", pgn=pgn)
    start = perf_counter()
    report = worker.call(
        "analyze", depth=32, nodes=50_000_000, time_ms=time_ms, play=True
    )
    elapsed = perf_counter() - start
    return dict(
        depth=report["depth"],
        nodes=report["nodes"],
        wall_ms=elapsed * 1000,
        nps=report["nodes"] / elapsed,
        move=next(iter(report["principal_variation"]), None),
        stop_reason=report["stop_reason"],
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--engine", required=True, type=Path)
    parser.add_argument("--stockfish", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--cpu", type=int, default=5)
    parser.add_argument("--time-ms", type=int, default=1000)
    parser.add_argument("--repeats", type=int, default=5)
    args = parser.parse_args()
    if args.repeats < 3 or args.time_ms < 100:
        parser.error(
            "Require at least three measured pairs and at least 100 ms per search"
        )
    if args.out.exists():
        parser.error("Choose a new report path to preserve previous results")

    engine = Worker(args.engine, args.cpu)
    stockfish = Stockfish(args.stockfish, args.cpu)
    try:
        results = []
        name = stockfish.configure()
        for position, fen in POSITIONS.items():
            measurements = {"monumla": [], "stockfish": []}
            for attempt in range(args.repeats + 1):
                order = list(measurements)
                if attempt % 2:
                    order.reverse()
                for side in order:
                    record = (
                        measure_monumla(engine, fen, args.time_ms)
                        if side == "monumla"
                        else stockfish.measure(fen, args.time_ms)
                    )
                    measurements[side].append(record | {"warmup": attempt == 0})
            nps = {
                side: median(row["nps"] for row in rows if not row["warmup"])
                for side, rows in measurements.items()
            }
            valid = all(
                row["depth"] > 0 and row["move"]
                for rows in measurements.values()
                for row in rows
            )
            ratio = nps["monumla"] / nps["stockfish"]
            meets_target = valid and ratio >= TARGET
            results.append(
                dict(
                    position=position,
                    fen=fen,
                    ratio=ratio,
                    nps=nps,
                    meets_target=meets_target,
                    records=measurements,
                )
            )
            print(
                f"{position}: {nps['monumla']:,.0f} / {nps['stockfish']:,.0f} NPS ({ratio:.2%})",
                flush=True,
            )
    finally:
        stockfish.close()
        engine.close()
    args.out.parent.mkdir(parents=True, exist_ok=True)
    with args.out.open("x") as output:
        json.dump(
            dict(
                platform=platform.platform(),
                cpu=args.cpu,
                time_ms=args.time_ms,
                repeats=args.repeats,
                stockfish=name,
                stockfish_sha256=sha256(args.stockfish),
                engine_sha256=sha256(args.engine),
                target=TARGET,
                results=results,
            ),
            output,
            indent=2,
        )
    if not all(row["meets_target"] for row in results):
        raise SystemExit(
            "The 50% Stockfish throughput target was not reached on every position"
        )


if __name__ == "__main__":
    main()

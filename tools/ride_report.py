#!/usr/bin/env python3
"""What the ride logs (*.ride.log, see src/ride_log.rs) say of each track.

    tools/ride_report.py [LOG or FOLDER]... [--track NAME] [--last]

With nothing said, the logs in the game's own folder (on macOS,
~/Library/Application Support/motorust/logs). For each track ridden: how
fast its laps were, the places where the riders fall, hit, ride off, run out
of steering or crawl, the bends that cost most speed, the flights, the
frames that came late, and each moment the player marked (B, or the right
stick pressed in) with how the bike was ridden and what was going on in the
seconds before it.
"""

import argparse
import os
import shlex
import sys
from collections import defaultdict
from pathlib import Path

# Places this near one another along the lap are one (m).
SPOT = 60.0
# How much before a mark is told of, and how it was ridden how often (s).
BEFORE = 5.0
RIDDEN_EVERY = 0.5


def folder():
    home = Path.home()
    if sys.platform == "darwin":
        base = home / "Library/Application Support"
    elif os.name == "nt":
        base = Path(os.environ.get("APPDATA", home))
    else:
        base = Path(os.environ.get("XDG_CONFIG_HOME", home / ".config"))
    return base / "motorust/logs"


def value(text):
    try:
        return float(text.rstrip("%"))
    except ValueError:
        return {"true": True, "false": False}.get(text, text)


def read(path):
    """The rides in a log: each a dict with its heading and its lines."""
    rides, under_way = [], {}
    for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
        if not line or line.startswith("#"):
            continue
        try:
            kind, *pairs = shlex.split(line)
        except ValueError:
            continue  # cut short: the game was closed as it was written
        said = {k: value(v) for k, _, v in (pair.partition("=") for pair in pairs)}
        player = said.get("p", 1.0)
        if kind == "ride":
            under_way[player] = {"log": path.name, "ride": said, "lines": []}
            rides.append(under_way[player])
        elif player in under_way:
            under_way[player]["lines"].append((kind, said))
    return rides


def spots(found, lap):
    """Groups (along, note) into places along the lap, the most first."""
    places = []
    for along, note in sorted(found, key=lambda pair: pair[0]):
        if (places and along - places[-1][-1][0] < SPOT
                and along - places[-1][0][0] < 2 * SPOT):
            places[-1].append((along, note))
        else:
            places.append([(along, note)])
    # The first and the last, either side of the line, are one.
    if len(places) > 1 and places[0][0][0] + lap - places[-1][-1][0] < SPOT:
        places[0] = places.pop() + places[0]
    return sorted(places, key=len, reverse=True)


def mean(values):
    values = list(values)
    return sum(values) / len(values) if values else 0.0


def show_spots(title, found, lap, most=6):
    if not found:
        return
    print(f"  {title}: {len(found)}")
    for place in spots(found, lap)[:most]:
        at = place[len(place) // 2][0]
        notes = sorted({note for _, note in place if note})
        print(f"    {at:6.0f} m  x{len(place)}  {'; '.join(notes[:3])}")


def before_a_mark(lines, mark):
    """What went on before `mark`, of the `lines` up to it: how the bike was
    ridden every so often, each event, and the late frames in one line."""
    late, told_at = [], -BEFORE
    for kind, said in lines:
        ago = said.get("t", 0) - mark["t"]
        if ago < -BEFORE or kind == "mark":
            continue
        if kind == "late":
            late.append(said["ms"])
        elif kind == "at":
            if ago < told_at:
                continue
            told_at = ago + RIDDEN_EVERY - 0.05
            state = "".join(f", {word}" for word, is_so in [
                (f"{said['air']:.1f} m up", said["air"] > 0.1),
                ("on rough ground", said["rough"]), ("down", said["down"])] if is_so)
            print(f"      {ago:+.1f} s  {said['along']:.0f} m, {said['lateral']:+.1f} m across, "
                  f"{said['speed'] * 3.6:.0f} km/h, throttle {said['throttle']:.1f}, "
                  f"brake {said['brake']:.1f}, steering {said['steer']:+.2f} "
                  f"(asked {said['asked']:+.2f}){state}")
        else:
            told = " ".join(f"{k}={v}" for k, v in said.items() if k not in ("t", "p"))
            print(f"      {ago:+.1f} s  {kind.upper()} {told}")
    if late:
        print(f"      {len(late)} late frames in those {BEFORE:.0f} s, the worst {max(late):.0f} ms")


def report(track, rides):
    heading = rides[-1]["ride"]
    lap, top = heading["lap"], heading["top"]
    lines = [(kind, said) for ride in rides for kind, said in ride["lines"]]
    of = lambda kind: [said for k, said in lines if k == kind]
    laps = of("lap")
    print(f"\n=== {track} ({heading['machines']}, {lap:.0f} m, top {top * 3.6:.0f} km/h): "
          f"{len(rides)} rides, {len(laps)} laps ===")
    ridden = laps or of("end")
    if ridden:
        best = min(laps, key=lambda said: said["secs"]) if laps else None
        if best:
            print(f"  best lap {best['secs']:.1f} s, mean {mean(l['secs'] for l in laps):.1f} s")
        share = lambda key: mean(said[key] for said in ridden)
        print(f"  mean speed {share('mean') * 3.6:.0f} km/h ({share('mean_share'):.0f} % of top); "
              f"fast {share('fast'):.0f} % of the time, slow {share('slow'):.0f} %, "
              f"braking {share('braking'):.0f} %, steering at its stop {share('at_stop'):.0f} %, "
              f"in the air {share('air'):.0f} %")
        print(f"  the walls go by at {share('flow'):.1f} widths a second; "
              f"longest with nothing to do {share('idle'):.1f} s")
    show_spots("falls", [
        (s["along"], f"at {s['speed'] * 3.6:.0f} km/h on a {s['on']}"
         + (", landing" if s["landing"] else "")
         + (", steering at its stop" if s["at_stop"] else "")) for s in of("fall")], lap)
    show_spots("hits", [(s["along"], f"{s['on']}") for s in of("hit")], lap)
    show_spots("off the road", [
        (s["from"], f"{s['secs']:.1f} s, {s['in'] * 3.6:.0f} to {s['out'] * 3.6:.0f} km/h")
        for s in of("off")], lap)
    show_spots("crawling", [
        (s["from"], f"{s['secs']:.1f} s down to {s['min'] * 3.6:.0f} km/h") for s in of("slow")], lap)
    bends = of("bend")
    show_spots("bends with the steering at its stop over half of them", [
        (s["from"], f"radius {abs(s['radius']):.0f} m, in at {s['in'] * 3.6:.0f} km/h")
        for s in bends if s["at_stop"] > 0.5 * s["secs"]], lap)
    costly = spots([(s["from"], "") for s in bends], lap)
    lost = []
    for place in costly:
        here = [s for s in bends if place[0][0] <= s["from"] <= place[-1][0]]
        if here:
            lost.append((mean(s["in"] - s["min"] for s in here), here))
    lost.sort(key=lambda pair: pair[0], reverse=True)
    if lost and lost[0][0] > 1:
        print("  the bends that cost most speed:")
        for loss, here in lost[:5]:
            print(f"    {here[0]['from']:6.0f} m  radius {mean(abs(s['radius']) for s in here):.0f} m: "
                  f"{mean(s['in'] for s in here) * 3.6:.0f} to {mean(s['min'] for s in here) * 3.6:.0f} km/h, "
                  f"braking {mean(s['braking'] for s in here):.1f} s")
    show_spots("flights", [
        (s["from"], f"{s['secs']:.1f} s, {s['to'] - s['from']:.0f} m, {s['height']:.1f} m up")
        for s in of("flight")], lap, 8)
    show_spots("late frames", [(s["along"], f"{s['ms']:.0f} ms") for s in of("late")], lap)
    for ride in rides:
        for number, (kind, mark) in enumerate(ride["lines"]):
            if kind != "mark":
                continue
            print(f"  MARK {mark['n']:.0f} at {mark['along']:.0f} m ({ride['log']}, t={mark['t']:.1f}): "
                  f"{mark['speed'] * 3.6:.0f} km/h, {mark['lateral']:+.1f} m from the middle, "
                  f"steering {mark['steer']:+.2f}")
            before_a_mark(ride["lines"][:number], mark)


def main():
    said = argparse.ArgumentParser(description=__doc__,
                                   formatter_class=argparse.RawDescriptionHelpFormatter)
    said.add_argument("logs", nargs="*", type=Path)
    said.add_argument("--track", default="", help="only the tracks whose name has this in it")
    said.add_argument("--last", action="store_true", help="only the latest log")
    asked = said.parse_args()
    paths = []
    for path in asked.logs or [folder()]:
        paths += sorted(path.glob("*.ride.log")) if path.is_dir() else [path]
    if asked.last:
        paths = sorted(paths, key=lambda path: path.stat().st_mtime)[-1:]
    if not paths:
        sys.exit("no ride logs found")
    tracks = defaultdict(list)
    for path in paths:
        for ride in read(path):
            if asked.track.lower() in str(ride["ride"]["track"]).lower():
                tracks[ride["ride"]["track"]].append(ride)
    for track, rides in tracks.items():
        report(track, rides)


if __name__ == "__main__":
    main()

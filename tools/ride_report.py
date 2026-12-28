#!/usr/bin/env python3
"""What the ride logs (*.ride.log, see src/ride_log.rs) say of each track.

    tools/ride_report.py [LOG or FOLDER]... [--track NAME] [--last]

With nothing said, the logs in the game's own folder (on macOS,
~/Library/Application Support/motorust/logs). For each track ridden: how
fast its laps were, the places where the riders fall, hit, ride off, run out
of steering or crawl, the bends that cost most speed, the flights, the
margins to the rivals in each race, the frames that came late, how evenly the frames came, how the keys and the
stick steered (what was done with them, how soon the bike answered, how the
bends were ridden with each), and each moment the player marked (B, or the right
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
# A bend's grip: 1 is all of it with the steering short of its stop, and
# this, about, with it at its stop, fast.
GRIP_AT_STOP = 2.4
# Pressed no longer than this, a key is dabbed at (s).
DAB = 0.15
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
        if ago < -BEFORE or kind in ("mark", "hand", "controls"):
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


def presses(hands):
    """Each time a key was pressed: how long (s), and how long until the
    steering was half over to its side (None: it was let go before)."""
    found, since, half = [], None, None
    last = None
    for said in hands:
        key = said["keys"]
        if last and (key != last["keys"] or said["t"] - last["t"] > 0.2):
            if since is not None:
                found.append((last["t"] - since + 0.025, half))
            since = half = None
        if key and since is None:
            # Already over to that side, how soon it answers is not told.
            since, fresh = said["t"], said["steer"] * key < 0.2
        if key and half is None and fresh and said["steer"] * key > 0.5:
            half = said["t"] - since
        last = said
    return found


def lag(hands, longest=0.4, step=0.025):
    """How far behind the stick the steering comes (s): the wait that sets
    the two nearest one another. None without enough to tell."""
    at = {round(said["t"] / step): said for said in hands}
    best = None
    for wait in range(int(longest / step) + 1):
        pairs = [(said["asked"], at[k + wait]["steer"]) for k, said in at.items() if k + wait in at]
        if len(pairs) < 200:
            return None
        apart = mean((a - b) ** 2 for a, b in pairs)
        if best is None or apart < best[0]:
            best = (apart, wait * step)
    return best[1]


def middling(values):
    values = sorted(values)
    return values[len(values) // 2] if values else 0.0


def show_controls(rides, bends):
    """What was done with the keys and the stick, and what came of it."""
    pressed, keyed, stuck, lags = [], 0, [], []
    for ride in rides:
        hands = [said for kind, said in ride["lines"] if kind == "hand"]
        pressed += presses(hands)
        keyed += sum(said["keys"] != 0 for said in hands)
        pushed = [said for said in hands if said["stick"] != 0]
        stuck += pushed
        if len(pushed) > sum(said["keys"] != 0 for said in hands):
            lags.append(lag(hands))
    if pressed:
        halves = [half for _, half in pressed if half is not None]
        held = [secs for secs, _ in pressed]
        print(f"  keys: {len(pressed)} presses, {middling(held):.2f} s the middling one, "
              f"{100 * mean(secs < DAB for secs in held):.0f} % of them dabs (under {DAB} s); "
              + (f"half the steering {middling(halves):.2f} s after pressing" if halves
                 else "never as far as half the steering"))
    if stuck:
        far = [abs(said["stick"]) for said in stuck]
        lags = [wait for wait in lags if wait is not None]
        print(f"  stick: pushed {len(stuck) * 0.025:.0f} s, {100 * mean(x > 0.97 for x in far):.0f} % "
              f"of it all the way, {100 * mean(x < 0.3 for x in far):.0f} % under a third"
              + (f"; the steering {mean(lags) * 1000:.0f} ms behind what is asked" if lags else ""))
    for by in ("keys", "stick"):
        here = [s for s in bends if s.get("by") == by]
        if here:
            print(f"  bends with the {by}: {len(here)}, the steering going back on itself "
                  f"{mean(s['swings'] for s in here):.1f} times in each, at its stop "
                  f"{100 * sum(s['at_stop'] for s in here) / max(sum(s['secs'] for s in here), 0.01):.0f} % "
                  f"of the time; {100 * mean(s['wide'] > 0.8 for s in here):.0f} % of them run wide")


def show_frames(paces):
    if paces:
        count = sum(s["count"] for s in paces)
        print(f"  frames: {mean(s['ms'] for s in paces):.1f} ms the middling one, "
              f"{max(s['slow'] for s in paces):.1f} ms the slowest 1 % at worst, "
              f"{mean(s['jitter'] for s in paces):.2f} ms from one to the next, "
              f"{sum(s['hitches'] for s in paces):.0f} hitches in {count:.0f}")


def went(pack):
    """Each bike's race from its `pack` lines: how far it had gone when, when
    it finished (or None) and how many times it fell."""
    bikes = {}
    for said in pack:
        for one in str(said["bikes"]).split(","):
            rider, _, rest = one.partition(":")
            rest, _, done = rest.partition("@")
            down = rest.endswith("!")
            bike = bikes.setdefault(int(rider), {"at": [], "done": None, "falls": 0, "down": False})
            bike["falls"] += down and not bike["down"]
            bike["down"] = down
            if bike["done"] is None:  # past the line it only rolls on
                bike["at"].append((said["t"], float(rest.rstrip("!"))))
                bike["done"] = float(done) if done else None
    return bikes


def when(bike, far):
    """When `bike` had gone `far` m (s), or None if it had not yet."""
    for (t0, d0), (t1, d1) in zip(bike["at"], bike["at"][1:]):
        if d0 <= far <= d1 and d1 > d0:
            return t0 + (t1 - t0) * (far - d0) / (d1 - d0)
    return None


def lead(me, other, t):
    """How far ahead of `other` (s) `me` is at `t`: how long ago it went by
    where the other one is, or, behind it, less how long ago the other did."""
    here = dict(me["at"]).get(t)
    there = dict(other["at"]).get(t)
    if here is None or there is None:
        return None
    if here >= there:
        since = when(me, there)
        return t - since if since is not None else None
    since = when(other, here)
    return since - t if since is not None else None


def show_race(ride, every=15.0):
    """The player's place and margins in a race, as it went and at its end."""
    pack = [said for kind, said in ride["lines"] if kind == "pack"]
    if not pack:
        return  # a log of before, or no rivals
    heading, bikes = ride["ride"], went(pack)
    me = bikes.get(int(heading["bike"]))
    rivals = {rider: bike for rider, bike in bikes.items() if bike is not me}
    if me is None or not rivals:
        return
    print(f"  race ({ride['log']}): {heading['difficulty']}, {len(rivals)} rivals, "
          f"{heading['laps']:.0f} laps; the player fell {me['falls']} times")
    print("     time  place  the best rival (s, + the player ahead)  the nearest one behind")
    due = 0.0
    for t, far in me["at"]:
        last = t == me["at"][-1][0]
        if t < due and not last:
            continue
        due = t + every
        place = 1 + sum(dict(bike["at"]).get(t, float("inf")) > far for bike in rivals.values())
        leads = [found for found in (lead(me, bike, t) for bike in rivals.values())
                 if found is not None]
        behind = [found for found in leads if found >= 0]
        print(f"    {t:5.0f}  {place:5d}  {f'{min(leads):+.1f}' if leads else '?':>38}  "
              f"{f'{min(behind):.1f}' if behind else '-':>22}")
    done = sorted((bike["done"], rider) for rider, bike in bikes.items() if bike["done"])
    if me["done"]:
        said = ", ".join(f"{'player' if bikes[rider] is me else f'rival {rider}'} "
                         f"{time:.1f} s ({time - me['done']:+.1f})" for time, rider in done)
        print(f"    over the line: {said}")
    else:
        print("    the player did not finish it")
    print("    falls of the rivals: " + ", ".join(
        f"{rider}: {bike['falls']}" for rider, bike in sorted(rivals.items())))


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
    if any(ride["ride"].get("build") == "debug" for ride in rides):
        print("  (some with a debug build: its frames are not the game's)")
    for ride in rides:
        show_race(ride)
    show_frames(of("frames"))
    show_controls(rides, of("bend"))
    show_spots("falls", [
        (s["along"], f"at {s['speed'] * 3.6:.0f} km/h on a {s['on']}"
         + (", landing" if s["landing"] else "")
         + (", steering at its stop" if s["at_stop"] else "")) for s in of("fall")], lap)
    show_spots("hits", [(s["along"], f"{s['on']}") for s in of("hit")], lap)
    show_spots("ridden through another bike", [
        (s["along"], "it would have fallen" if s["falls"] else "") for s in of("touch")], lap)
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
    # (Logs of before have neither.)
    hard = [(s["from"], f"radius {abs(s['radius']):.0f} m at {s['min'] * 3.6:.0f} km/h: "
             f"asked for {s['need']:.1f}, turned with {s['used']:.1f}")
            for s in bends if s.get("need", 0) > 0.8 * GRIP_AT_STOP]
    show_spots(f"bends that asked for most of the grip there is (1 short of the steering's stop, "
               f"{GRIP_AT_STOP} at it)", hard, lap)
    show_spots("bends run wide", [
        (s["from"], f"radius {abs(s['radius']):.0f} m, in at {s['in'] * 3.6:.0f} km/h, with the {s['by']}")
        for s in bends if s.get("wide", 0) > 0.8], lap)
    show_spots("bends steered back and forth", [
        (s["from"], f"{s['swings']:.0f} times in {s['secs']:.1f} s, with the {s['by']}")
        for s in bends if s.get("swings", 0) > 2], lap)
    show_spots("landings near a wall or off the road", [
        (s["to"], f"{s['wall_gap']:.1f} m from it, after {s['secs']:.1f} s, steering {s['asked']:+.1f}")
        for s in of("flight") if s.get("wall_gap", 9) < 2], lap)
    show_spots("flights", [
        (s["from"], f"{s['secs']:.1f} s, {s['to'] - s['from']:.0f} m, {s['height']:.1f} m up")
        for s in of("flight")], lap, 8)
    show_spots("late frames", [(s["along"], f"{s['ms']:.0f} ms") for s in of("late")], lap)
    for ride in rides:
        for kind, said in ride["lines"]:
            if kind == "controls":
                told = ", ".join(f"{k} {v}" for k, v in said.items()
                                 if k not in ("t", "p") and not k.endswith("_shapes"))
                print(f"  controls ({ride['log']}, t={said['t']:.0f}): {told}")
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

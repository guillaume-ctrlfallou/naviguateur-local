#!/usr/bin/env python3
"""Sums up why ninja would run its steps, from the messages of `ninja -d explain`.

    ninja-explain.py <explain.txt> [<summary.md>]

Prints how many times ninja gave each reason, and the inputs that make the most
steps out of date: the sources that changed, or that ninja sees as changed.
With <summary.md> (the job's summary), appends the shortest part.

Ninja gives one reason for a step whose inputs are all up to date (the first
output it finds older, missing...), and "an input is out of date" for each of
its inputs that another step makes: those steps come after one with a reason of
its own. Used by scripts/cef-build.sh (fetch), after the dry run that counts
the steps.
"""

import collections
import re
import sys

PREFIX = "ninja explain: "
OLDER = re.compile(r"^output (.+) older than most recent input (.+) \(-?\d+ vs -?\d+\)$")
REASONS = [
    (re.compile(r"^command line changed for (.+)$"), "its command line changed"),
    (re.compile(r"^command line not found in log for (.+)$"), "not in the build log"),
    (re.compile(r"^output (.+) doesn't exist$"), "it does not exist"),
    (re.compile(r"^output (.+) of phony edge with no inputs doesn't exist$"), "it does not exist"),
    (re.compile(r"^(.+) is dirty$"), "an input is out of date"),
    (re.compile(r"^deps for '(.+)' are missing$"), "its dependencies are not known"),
    (re.compile(r"^depfile '(.+)' is missing$"), "its dependencies are not known"),
    (re.compile(r"^stored deps info out of date for '(.+)'"), "its dependencies are out of date"),
]
TOP = 25


def area(path):
    """The directory that path is in, cut to "v8/src" or "third_party/blink/renderer"."""
    parts = path.replace("\\", "/").split("/")[:-1]
    while parts and parts[0] == "..":
        parts.pop(0)
    depth = 3 if parts and parts[0] in ("third_party", "gen", "obj") else 2
    return "/".join(parts[:depth]) or "."


def table(counter, limit):
    return ["%9d  %s" % (n, key) for key, n in counter.most_common(limit)]


def main(argv):
    if len(argv) not in (2, 3):
        sys.exit("usage: ninja-explain.py <explain.txt> [<summary.md>]")
    sys.stdout.reconfigure(errors="replace")  # paths that the console's encoding lacks
    reasons = collections.Counter()
    inputs = collections.Counter()
    commands = collections.Counter()
    rebuilt = collections.Counter()
    with open(argv[1], encoding="utf-8", errors="replace") as f:
        for line in f:
            if not line.startswith(PREFIX):
                continue
            message = line[len(PREFIX):].rstrip("\r\n")
            match = OLDER.match(message)
            if match:
                reasons["an output is older than an input"] += 1
                inputs[match.group(2)] += 1
                continue
            for pattern, reason in REASONS:
                match = pattern.match(message)
                if match:
                    reasons[reason] += 1
                    if reason == "its command line changed":
                        commands[area(match.group(1))] += 1
                    elif reason == "an input is out of date":
                        rebuilt[match.group(1)] += 1
                    break
            else:
                reasons["other: " + message[:120]] += 1

    lines = ["Why ninja runs its steps, as many times as it gives each reason:"] + table(reasons, TOP)
    if inputs:
        lines += ["", "The inputs that make the most steps out of date (newer than their outputs):"] + table(inputs, TOP)
        areas = collections.Counter()
        for path, n in inputs.items():
            areas[area(path)] += n
        lines += ["", "The same, by part of the tree:"] + table(areas, TOP)
    if rebuilt:
        lines += ["", "The inputs that other steps make, by how many steps wait for them:"] + table(rebuilt, TOP)
    if commands:
        lines += ["", "The steps whose command line changed, by part of the tree:"] + table(commands, TOP)
    print("\n".join(lines))

    if len(argv) == 3:
        with open(argv[2], "a", encoding="utf-8") as summary:
            summary.write("\n| Times | Ninja runs a step because |\n|---:|---|\n")
            for reason, n in reasons.most_common(10):
                summary.write("| %d | %s |\n" % (n, reason))
            if inputs:
                summary.write("\n| Steps | Their input that is newer than their outputs |\n|---:|---|\n")
                for path, n in inputs.most_common(10):
                    summary.write("| %d | `%s` |\n" % (n, path))
            summary.write("\n")


if __name__ == "__main__":
    main(sys.argv)

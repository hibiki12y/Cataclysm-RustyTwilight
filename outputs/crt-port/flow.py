#!/usr/bin/env python3
"""State of the wide port run. This is a stub: only the interface that lane.py imports."""
import json, os, pathlib, sys

HERE = pathlib.Path(__file__).resolve().parent
ROOT = pathlib.Path(os.environ.get("CRT_FLOW_ROOT") or json.loads((HERE / "packages.json").read_text())["policy"]["root"])


def lease(token):
    """The task that the token stands for; marks it as alive. SystemExit when the token is not valid any more.

    {token, run, place, role, ids: [..],
     lane:   absolute path of the checkout (ROOT/lanes/ID, ROOT/trunk for a train, ROOT/lanes/release-3-tests for a check),
     branch: branch to create or use there; "" means: detached at base,
     base:   commit from which the branch starts, and against which a review compares,
     cut:    only for a train that must first cut a release: {release: 3, version: "0.210.0", branch: "crt-port/release-3",
             gates: ["SM_DIET", ..] constants of gates.rs that belong to the release}}
    """
    sys.exit(f"stub: no lease {token}")

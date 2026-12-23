"""Helpers for every scenario."""

import hashlib
import json
from pathlib import Path


ROOT = Path(__file__).resolve().parents[3]
STATUS = {"yet_to_start": "offered", "in_progress": "active", "success": "completed"}


def check(condition, message):
    if not condition:
        raise RuntimeError(message)


def records(db):
    digest = hashlib.sha256()
    for row in db.execute(
        "SELECT path,parent,compression,data FROM files ORDER BY path"
    ):
        for value in row:
            part = value if isinstance(value, bytes) else repr(value).encode()
            digest.update(len(part).to_bytes(8, "little"))
            digest.update(part)
    return digest.digest()


def unpack(data):
    return json.loads(data.split(b"\n", 1)[1] if data.startswith(b"#") else data)


def bn_effect(robot, effect):
    """The single num_bp row of a BN effect, which BN keys by the token 12."""
    rows = robot.get("effects", {}).get(effect)
    if not rows:
        return None
    check(
        list(rows) == ["12"] and rows["12"]["bp"] == "num_bp",
        f"{effect} body-part key {list(rows)}",
    )
    return rows["12"]

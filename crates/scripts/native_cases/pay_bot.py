"""A grocery bot follows for as long as it was paid."""

import json

from native_shared.common import bn_effect, check
from native_shared.items import bn_ground, crt_ground, ground_ids
from native_shared.robots import bn_allegiance, bn_robot, robot_actor

NUMPAD = {(-1, 1): "1", (0, 1): "2", (1, 1): "3", (-1, 0): "4"}
NUMPAD |= {(1, 0): "6", (-1, -1): "7", (0, -1): "8", (1, -1): "9"}
STAGES = (
    "neutral",
    "paid",
    "paid_later",
    "extended",
    "last_turn",
    "expired",
    "bag_paid",
    "bag_last",
    "bag_expired",
)
GFX = True


def cash(report):
    """Cash-card charges in physical id order, which is BN's carried order."""
    return [
        i["tool_charges"]
        for i in sorted(report["item_instances"], key=lambda i: i["instance"])
        if i["id"] == "cash_card"
    ]


def bn_cash(source):
    return [
        row.get("charges", 0)
        for row in source["player"]["inv"]
        if row["typeid"] == "cash_card"
    ]


def neighbor_key(report, actor):
    """The numpad key that selects the robot from the survivor's square."""
    x, y = report["player"]
    dx, dy = actor["position"][0] - x, actor["position"][1] - y
    check((dx, dy) in NUMPAD, f"robot not adjacent: {dx},{dy}")
    return NUMPAD[(dx, dy)]


def bn_neighbor_key(source):
    """The numpad key for BN's robot, or None when it is not adjacent."""
    robot = bn_robot(source)
    x, y, z = source["player"]["abs_pos"]
    rx, ry, rz = robot["pos_abs"]
    return NUMPAD.get((rx - x, ry - y)) if rz == z else None


def native_pay_bot(stage, report, source, cells):
    robot = bn_robot(source)
    actor = robot_actor(report)
    clock = robot["special_attacks"]["PAID_BOT"]
    x, y = report["player"]
    bx, by, _ = source["player"]["abs_pos"]
    check(
        actor["id"] == robot["typeid"]
        and actor["position"]
        == [robot["pos_abs"][0] - bx + x, robot["pos_abs"][1] - by + y]
        and actor["robot"] == bn_allegiance(robot)
        # check_money_left resets the cooldown only when friendship ends.
        # CRT keeps an imported clock but never needs it after a lapse,
        # because a new payment lasts at least one minute.
        and clock == {"cooldown": int(stage.endswith("expired")), "enabled": True},
        f"{stage} paid friendship, position or PAID_BOT clock",
    )
    check(cash(report) == bn_cash(source), f"{stage} cash-card debit order")
    bag = robot.get("storage_item")
    contents = sorted(it["typeid"] for it in robot.get("inv", []))
    # CRT reports a bag only for a pet. The floor check below shows that
    # only the contents dropped; continue_pay_bot checks the kept bag.
    check(("bag" in actor) == actor["robot"]["friendly"], f"{stage} bag report")
    if bag and "bag" in actor:
        state = actor["bag"]
        check(
            state["kind"] == bag["typeid"]
            and sorted(it["kind"] for it in state["contents"]) == contents
            and state["native_bag"] == ("has_bag" in robot["effects"]),
            f"{stage} bag, contents or has_bag",
        )
    check(
        ground_ids(crt_ground(report)) == ground_ids(bn_ground(source, cells)),
        f"{stage} floor items",
    )
    # compare() selects BN's robot wherever it stands next to the survivor.
    # The bot has not moved yet before the first turns run.
    preview = report["mobility"].get("bot_payment")
    adjacent = bn_neighbor_key(source) is not None
    check(
        adjacent == (preview is not None)
        and (adjacent or stage not in ("neutral", "paid", "bag_paid")),
        f"{stage} payment preview offered",
    )
    # BN keeps a `paid` effect at 0 for one turn. That friendly save has
    # no paid time left, so bn_allegiance reports it like a missing effect.
    paid = bn_effect(robot, "paid")
    seconds = paid and paid["duration"]
    check(
        seconds is None
        if stage == "neutral" or stage.endswith("expired")
        else seconds == 0
        if stage in ("last_turn", "bag_last")
        else seconds > 0,
        f"{stage} BN paid effect {seconds}",
    )
    if preview:
        cents = sum(bn_cash(source))
        check(
            preview["cents"] == cents
            and preview["max_minutes"] == cents // 10
            and preview["pet_seconds"] == actor["robot"]["pet_seconds"]
            and preview["paid_seconds"] == actor["robot"]["paid_seconds"],
            f"{stage} payment preview",
        )
    return {"paid_seconds": seconds, "preview": preview is not None}


def checkpoint_bot(folder, slot):
    """The grocery bot's imported record and its runtime state in a checkpoint."""
    game = json.loads((folder / slot).read_bytes())["game"]
    (record,) = game["compatibility"]["imported"]["nearby"]["actors"]["states"]
    (live,) = [
        m
        for zone in game["state"]["world"]["zones"]
        for m in zone.get("monsters", [])
        if m["kind"]["id"] == "mon_grocerybot"
    ]
    return record, live


def continue_pay_bot(play, initial, expected, folder, say):
    def state(report):
        actor = robot_actor(report)
        bag = actor.get("bag")
        return (
            actor["robot"],
            cash(report),
            bag and (bag["kind"], bag["native_bag"], len(bag["contents"])),
        )

    def dropped(report):
        """Floor items relative to the bot, which wanders in both engines."""
        actor = robot_actor(report)
        x, y = actor["position"]
        return sorted(
            (i["id"], i["position"][0] - x, i["position"][1] - y)
            for i in report["item_instances"]
            if i["position"] is not None
        )

    def wait(turns):
        return "_" + "." * turns

    for begin, keys, end in (
        ("neutral", "-2.", "paid"),
        ("paid", wait(30), "paid_later"),
        ("paid_later", None, "extended"),
        ("extended", wait(150), "last_turn"),
        ("last_turn", wait(1), "expired"),
        ("extended", wait(151), "expired"),
        ("bag_paid", wait(60), "bag_last"),
        ("bag_last", wait(1), "bag_expired"),
        ("bag_paid", wait(61), "bag_expired"),
    ):
        if keys is None:
            # BN's bot wandered off the east square, so select it where it is.
            keys = neighbor_key(initial[begin], robot_actor(initial[begin])) + "-1."
        after = play("action", ["--load", begin], keys)
        target = initial[end]
        # A payment takes no time. Each wait is one 100-move turn.
        turns = keys.count(".") if keys.startswith("_") else 0
        check(
            state(after) == state(target)
            and after["elapsed_moves"] - initial[begin]["elapsed_moves"] == 100 * turns
            and dropped(after) == dropped(target),
            f"{begin} {keys!r} did not match {end}",
        )
        if end in ("last_turn", "bag_last"):
            # The paid time ends on this very move, yet the bot stays
            # friendly until its next turn, as with BN's 0-second effect.
            record, live = checkpoint_bot(folder, "action")
            allegiance = live.get("timers", {}).get("allegiance")
            until = (
                allegiance["paid_until"]
                if allegiance
                else 100 * record["paid_duration"]
            )
            check(until == after["elapsed_moves"], f"{begin} paid time left {until}")
        if end == "bag_expired":
            # The lapse empties the bag and clears has_bag, but the bag
            # itself stays attached to the bot, as in BN.
            _, live = checkpoint_bot(folder, "action")
            check(
                live["timers"]["bag"]
                == {
                    "fitted": None,
                    "removed": False,
                    "taken": [0, 1],
                    "unflagged": True,
                },
                f"{begin} lapse detached the bag or kept its contents",
            )
        check(
            after == play("again", ["--load", "action"], ""),
            f"{end} changed on restore",
        )
    for stage in initial:
        # BN resets the PAID_BOT cooldown to one turn when friendship ends.
        # CRT keeps that imported clock and the native bag of a lapsed bot.
        record, _ = checkpoint_bot(folder, stage)
        lapsed = stage.endswith("expired")
        check(
            record.get("paid_bot")
            == ({"cooldown": 1, "enabled": True} if lapsed else None)
            and bool(record["items"]) == stage.startswith("bag_")
            # CRT skips every 0-second monster effect on import. BN removes
            # such a `paid` row before the bot's next PAID_BOT check, so
            # both engines end the friendship on that turn.
            and record.get("paid_duration")
            == (expected[stage]["paid_seconds"] or None),
            f"{stage} imported PAID_BOT clock, bag or paid time",
        )
    checked = [stage for stage in initial if expected[stage]["preview"]]
    say(f"Verified the payment preview at {', '.join(checked)}")


def keys(stage, source):
    """Select the bot's square so the report holds BN's previews. The bot moves."""
    return "_" + (bn_neighbor_key(source) or "")


def verify(stage):
    return native_pay_bot(stage.name, stage.report, stage.source, stage.cells)


def resume(run):
    continue_pay_bot(run.play, run.initial, run.expected, run.folder, run.say)

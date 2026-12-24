"""Paused BN work activities: reading, repair, mending, disassembly, butchery and build."""

from native_shared.common import check

STAGES = (
    "reading",
    "repairing",
    "mending",
    "dismantling",
    "butchering",
    "building",
    "lost",
)
GFX = True


def warnings_of(report):
    return report["bn_import"]["warnings"]


def verify(stage):
    report = stage.report
    player = stage.player
    activity = player["activity"]
    pending = report.get("pending_work")
    if stage.name == "reading":
        check(pending is not None, f"{stage.name}: missing pending_work")
        check(
            pending["action"] == "study"
            and pending["remaining"] == activity["moves_left"],
            f"{stage.name}: {pending} vs {activity['moves_left']}",
        )
    elif stage.name == "repairing":
        check(pending is not None, f"{stage.name}: missing pending_work")
        check(
            pending["action"] == "repair"
            and pending["remaining"] == activity["moves_left"],
            f"{stage.name}: {pending} vs {activity['moves_left']}",
        )
    elif stage.name == "mending":
        # activity_test.cpp spawns glock_19 with fault_gun_dirt and no solvent or
        # mechanics skill, so CRT's trial import omits it with a single notice.
        check(pending is None, f"{stage.name}: unexpected pending_work {pending}")
        check(
            any("mending" in w for w in warnings_of(report)),
            f"{stage.name}: missing mending warning in {warnings_of(report)}",
        )
    elif stage.name == "dismantling":
        check(pending is not None, f"{stage.name}: missing pending_work")
        left = activity["actor"]["actor_data"]["progress"]["targets"][0]["moves_left"]
        check(
            pending["action"] == "dismantle" and pending["remaining"] == left,
            f"{stage.name}: {pending} vs {left}",
        )
    elif stage.name == "butchering":
        check(pending is None, f"{stage.name}: unexpected item pending_work {pending}")
        check(
            not any("butchering" in w for w in warnings_of(report)),
            f"{stage.name}: unexpected butchery warning {warnings_of(report)}",
        )
    elif stage.name == "building":
        check(pending is None, f"{stage.name}: unexpected pending_work {pending}")
        check(
            not any("constructing" in w for w in warnings_of(report)),
            f"{stage.name}: unexpected build warning {warnings_of(report)}",
        )
    elif stage.name == "lost":
        check(pending is None, f"{stage.name}: unexpected pending_work {pending}")
        check(
            sum("reading" in w for w in warnings_of(report)) == 1,
            f"{stage.name}: expected 1 reading warning in {warnings_of(report)}",
        )


def resume(run):
    """Finish imported reading and dismantling using their usual keys."""
    reading = run.initial["reading"]["pending_work"]
    book = reading["item"]
    after = run.play("read_done", ["--load", "reading"], f";{book}B")
    check(
        after.get("pending_work") is None,
        f"reading still pending: {after.get('pending_work')}",
    )
    dismantle = run.initial["dismantling"]["pending_work"]
    helmet = dismantle["item"]
    after = run.play("dismantle_done", ["--load", "dismantling"], f",{helmet}Z")
    check(
        after.get("pending_work") is None,
        f"dismantling still pending: {after.get('pending_work')}",
    )
    check(
        not any(i["instance"] == helmet for i in after["item_instances"]),
        "dismantled pot_helmet still exists",
    )
    run.say("Finished imported BN reading and dismantling activities")

"""The results of spells that BN cast."""

import json

from native_shared.blasts import native_burst, omits, saved_fields
from native_shared.common import bn_effect, check
from native_shared.spells import spellbook

# The BN test casts without a spell book. For CRT these stages teach the spell
# whose effect the next stage shows, with the keys that cast it. The shaman's
# and the trap spells have no range and flamebreath needs a component, so the
# script compares only their results. The Rust tests in spell_rules.rs cast them.
SPELLS = {
    "grasp_before": ("druid_veggrasp", "0s;.", "grasp_hit"),
    "roots_before": ("druid_rootstrike", "0s;.", "roots_hit"),
    "blast_before": ("acid_bomb", "0slll.", "blast_after"),
    "cone_before": ("cone_cold", "0slll.", "cone_after"),
    "line_before": ("lightning_bolt", "0slll.", "line_after"),
    "hostile_before": ("druid_veggrasp", "0s;;.", "hostile_after"),
    "everyone_before": ("gravity_well", "0s;;.", "everyone_after"),
    "others_before": ("jolt", "0s;;.", "others_after"),
    "mend_before": ("druidic_healing", "0s;.", "mend_allies"),
    "mend_allies": ("light_healing", "0s;.", "mend_all"),
    "conjure_before": ("vicious_tentacle", "0s.", "conjure_held"),
    "conjure_held": ("stonefist", "0s.", "conjure_bag"),
}
STAGES = (
    *(
        f"{spell}_{time}"
        for spell in ("grasp", "roots", "flame")
        for time in ("before", "hit", "later")
    ),
    "acid_before",
    "acid_hit",
    "acid_out",
    "shock_before",
    "shock_hit",
    "wonder_before",
    "wonder_grasp",
    "wonder_heal",
    "wonder_beast",
    *(
        f"{shape}_{time}"
        for shape in ("blast", "cone", "line", "hostile", "everyone", "others")
        for time in ("before", "after")
    ),
    "mend_before",
    "mend_allies",
    "mend_all",
    "conjure_before",
    "conjure_held",
    "conjure_bag",
    "conjure_last",
    "conjure_gone",
    "conjure_after",
)
GFX = True
MAGICAL_NIGHTS = True


def conjured(slot):
    """The turns that are left for each conjured item when BN is imported."""
    world = json.loads(slot.read_bytes())["game"]["state"]["world"]
    return {
        row["object"]["kind"]: row["object"]["native"]["conjured"]
        for row in world["inventory"]["carried"]
        if "conjured" in row["object"].get("native", {})
    }


def created(report):
    """The seconds left of each item that a spell made in CRT."""
    creations = report["powers"]["magic"]["arcana"]["creations"]
    items = {it["instance"]: it["id"] for it in report["item_instances"]}
    return {items[row["instance"]]: row["effect"]["seconds"] for row in creations}


def teach(path, spell):
    """Give the survivor of a copied save one spell and the wits to cast it.

    Intelligence raises the damage, but not the reach or the time. The spells
    of the druid keep the average intelligence of the BN test, so that their
    damage compares.
    """
    head, text = path.read_text(encoding="utf-8").split("\n", 1)
    save = json.loads(text)
    player = save["player"]
    check(head.startswith("#") and not spellbook(player), f"{path} knows a spell")
    if not spell.startswith("druid_"):
        player["int_max"] = player["int_cur"] = 20
    player["magic"].update(mana=2200, spellbook=[dict(id=spell, xp=0)])
    player["skills"]["spellcraft"].update(level=10, highestlevel=10)
    path.write_text(f"{head}\n{json.dumps(save)}", encoding="utf-8")


def corroding(report):
    """Each monster that the acid eats, with the moves left and the intensity."""
    return [
        (m, (state["remaining_moves"], state["level"]))
        for m in report["monsters"]
        for state in m.get("conditions", ())
        if state["kind"] == "corroding"
    ]


def native_spell_rules(stage, report, source, cells, slot):
    """Compare what a spell did to its targets, the ground and the hands.

    Return the turns that BN has left for each binding and conjured item.
    """
    native_burst(stage, report, source, cells, slot)
    ox, oy, z = report["bn_import"]["world"]["origin"]
    player = source["player"]
    pets = [m["pos_abs"] for m in source["active_monsters"] if m["friendly"] < 0]
    friends = [
        [ox + m["position"][0], oy + m["position"][1], z]
        for m in report["monsters"]
        if m["attitude"] == "friend"
    ]
    weapon = [player["weapon"]] if "typeid" in player.get("weapon", {}) else []
    items = [*weapon, *player["worn"], *player["inv"]]
    lasting = {
        it["typeid"]: int(it["item_vars"]["ethereal"])
        for it in items
        if "ethereal" in it.get("item_vars", {})
    }
    effects = {name for m in source["active_monsters"] for name in m["effects"]}
    # A monster has no body parts: bn_effect requires BN's num_bp row.
    acid = {
        tuple(m["pos_abs"]): (100 * effect["duration"], effect["intensity"])
        for m in source["active_monsters"]
        if (effect := bn_effect(m, "corroding"))
    }
    kept = {
        (ox + m["position"][0], oy + m["position"][1], z): state
        for m, state in corroding(report)
    }
    check(kept == acid, f"{stage} acid on monsters {kept}, BN {acid}")
    check(
        friends == pets
        and report["inventory"] == {it["typeid"]: 1 for it in items}
        and report["equipment"]["weapon"] == (weapon[0]["typeid"] if weapon else None)
        and conjured(slot) == lasting,
        f"{stage} changed a pet or a conjured item during import",
    )
    # CRT keeps these monster effects as records without their behaviour.
    check(
        omits(
            report,
            "Some unsupported monster effects are kept without their behaviour.",
        )
        == bool(effects & {"entangled", "root_impale", "zapped"})
        and not omits(report, "Unsupported monster effects were omitted.")
        and effects
        <= {"entangled", "root_impale", "corroding", "zapped", "stunned", "pet"},
        f"{stage} lost {effects} in silence",
    )
    return lasting | {
        name: effect["duration"]
        for m in source["active_monsters"]
        for name in ("entangled", "root_impale")
        if (effect := bn_effect(m, name))
    }


def continue_casts(play, initial, expected, folder, say):
    """Cast in CRT what the BN test cast and compare who and what it reached."""

    def health(report):
        found = {m["id"]: m["hp"] for m in report["monsters"]}
        return found | {"player": sum(wounds(report).values())}

    def wounds(report):
        return {name: part["hp"] for name, part in report["injuries"]["parts"].items()}

    def strengths(slot, report):
        return {key: field[0] for key, field in saved_fields(slot, report).items()}

    def held(report):
        (row,) = report["powers"]["magic"]["affected"]
        (effect,) = row["effects"]
        return effect["seconds"]

    for stage, (spell, keys, after) in SPELLS.items():
        # Even a master can fail. Then the same keys try again.
        for tries in range(1, 7):
            result = play("cast", ["--load", stage], keys * tries)
            if result["powers"]["report"]["complete"]:
                break
        else:
            raise RuntimeError(f"{spell} failed {tries} times")
        before, native = initial[stage], initial[after]
        rule = stage.split("_")[0]
        if rule in ("grasp", "roots"):
            later = play("later", ["--load", "cast"], "." * 10)
            (target,) = before["monsters"]
            (hurt,), (rested,) = result["monsters"], later["monsters"]
            # The limits of the BN test, which are 90% to 110% behind armor.
            least, most = {"grasp": (7, 8), "roots": (0, 3)}[rule]
            binding = {"grasp": "entangled", "roots": "root_impale"}[rule]
            ok = (
                least <= target["hp"] - hurt["hp"] <= most
                and rested["hp"] == hurt["hp"]
                # The cast itself takes up to two of the turns that BN has left.
                and 0 <= expected[after][binding] - held(result) <= 2
                and held(result) - held(later)
                == expected[after][binding] - expected[f"{rule}_later"][binding]
            )
        elif rule in ("blast", "cone", "line"):
            ok = strengths(folder / "cast", result) == strengths(folder / after, native)
        elif rule == "mend":
            # The dog and the zombie may bite each other in the meantime, but
            # nothing heals the zombie.
            now, then = health(result), health(native)
            gain = then["mon_dog"] - health(before)["mon_dog"]
            ok = (
                result["powers"]["report"]["healed"] == gain
                and now["mon_dog"] <= then["mon_dog"]
                and now["mon_zombie"] <= then["mon_zombie"]
            )
        elif rule == "conjure":
            weapon = result["equipment"]["weapon"]
            made = expected[after].items() - expected[stage].items()
            ok = weapon == "tentacle_whip" and created(result) == dict(made)
        else:
            hit = [
                {name for name, hp in health(before).items() if now.get(name, 0) < hp}
                for now in (health(result), health(native))
            ]
            # The dog and the zombie also bite each other, so count the hits of
            # the spell.
            struck = len(hit[1] - {"player"})
            ok = (
                hit[1] <= hit[0] <= hit[1] | {"mon_dog", "mon_zombie"}
                and result["powers"]["report"]["hits"] == struck
            )
        check(ok, f"{spell} did not do in CRT what {after} shows in BN")
        resumed = play("reopened", ["--load", "cast"], "")
        check(
            (folder / "reopened").read_bytes() == (folder / "cast").read_bytes()
            and resumed["monsters"] == result["monsters"],
            f"{spell} changed on reload",
        )
    say(f"Verified {len(SPELLS)} spells against BN")


def continue_acid(play, initial, say):
    """Let the imported acid run out, as it has in BN's acid_out."""
    (row,) = corroding(initial["acid_hit"])
    turns = row[1][0] // 100
    # The acid still acts in the turn in which its time runs out.
    last = play("acid_last", ["--load", "acid_hit"], "." * turns)
    over = play("acid_over", ["--load", "acid_last"], "..")
    left = [state[0] for _, state in corroding(last)]
    check(
        last["elapsed_moves"] == 100 * turns
        and left == [0]
        and 100 * (turns + 2) <= over["elapsed_moves"] <= 100 * (turns + 2) + 20
        and corroding(over) == corroding(initial["acid_out"]) == [],
        f"acid of {turns} turns left {left}, moves {last['elapsed_moves']}->{over['elapsed_moves']}, then {corroding(over)}",
    )
    say("Verified the end of an imported acid")


def continue_spell_rules(play, initial, say):
    """Hold the conjured weapons of BN until their last turn."""

    def hands(report):
        return report["inventory"], report["equipment"]["weapon"]

    for start, keys, end in (
        ("conjure_last", ".", "conjure_gone"),
        ("conjure_gone", "~1" * 58, "conjure_gone"),
        ("conjure_wait", "~1", "conjure_after"),
    ):
        after = play("conjure_wait", ["--load", start], keys)
        check(
            hands(after) == hands(initial[end]),
            f"{start} left {hands(after)}, BN {hands(initial[end])}",
        )
    check(after["elapsed_moves"] == 354_000, "the conjured whip was not waited out")
    say("Verified the last turn of two conjured weapons")


def prepare(stage, avatar):
    """Teach the spell that this stage casts. The BN test has no spell book."""
    if stage in SPELLS:
        teach(avatar, SPELLS[stage][0])


def verify(stage):
    return native_spell_rules(
        stage.name, stage.report, stage.source, stage.cells, stage.slot
    )


def resume(run):
    continue_casts(run.play, run.initial, run.expected, run.folder, run.say)
    continue_acid(run.play, run.initial, run.say)
    continue_spell_rules(run.play, run.initial, run.say)

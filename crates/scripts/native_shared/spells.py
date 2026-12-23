"""The spell book of a survivor."""


def spellbook(actor):
    return {s["id"]: s["xp"] for s in actor["magic"]["spellbook"]}

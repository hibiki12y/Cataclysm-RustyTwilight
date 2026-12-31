# Initial state of the simulation at b9754b55f3. The live plan has since finished.
# Keep the original dependencies, role definitions and write sets from packages.json.
WAVE_2 = """
animal-menu b-corpses b-live-explosives b-map-foundation b-stat-range combat-attack-registry-contract
f-client-status f-native-cases f-planned-modules f-site-work-contract f-targets-reports f-world-table
items-craft-outcome items-map-loot items-use-core npc-dialogue-engine sm-morale-ledger sm-timed-effects
ui-messages ui-zones veh-foundation w-events w-mapgen-notes w-smash
""".split()
HELD = """
b-old-versions b-unsaved-areas combat-offscreen-floors items-ownership items-relic-active misc-tutorial
npc-direct-control npc-random ui-translation-apply w-mapgen-levels w-open-view
""".split()


def restore_pending_work(plan):
    """Use the former package states in a test copy, leaving the completed plan untouched."""
    for name in [*plan["policy"]["order"], *WAVE_2]:
        plan["packages"][name]["status"] = "todo"
    for name in HELD:
        plan["packages"][name]["status"] = "hold"

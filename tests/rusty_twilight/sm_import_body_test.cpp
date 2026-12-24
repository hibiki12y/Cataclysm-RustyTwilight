#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "bionics.h"
#    include "calendar.h"
#    include "game.h"
#    include "item.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "mutation.h"
#    include "native_saves.h"
#    include "type_id.h"
#    include "units_energy.h"

#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

auto power() -> int { return units::to_joule(get_avatar().get_power_level()); }

/// Update the survivor in the order of game::do_turn.
auto pass_turn() -> void {
    auto& who = get_avatar();
    calendar::turn += 1_turns;
    who.update_body();
    who.process_turn();
    who.set_moves(0);
}

/// Power, needs, and the powered flag and timer of every listed device and mutation.
auto report(
    const std::string& what, const std::vector<std::string>& devices,
    const std::vector<std::string>& traits) -> void {
    auto& who = get_avatar();
    auto line =
        what + " turn " + std::to_string(to_turn<int>(calendar::turn)) + " power "
        + std::to_string(power()) + " J thirst " + std::to_string(who.get_thirst()) + " fatigue "
        + std::to_string(who.get_fatigue()) + " kcal " + std::to_string(who.get_stored_kcal())
        + " |";
    for (const auto& name : devices) {
        if (!who.has_bionic(bionic_id(name))) { continue; }
        const auto& b = who.get_bionic_state(bionic_id(name));
        line += " " + name + " " + std::to_string(b.powered) + "/" + std::to_string(b.charge_timer);
        if (b.ammo_count > 0) {
            line += " ammo " + b.ammo_loaded.str() + " x" + std::to_string(b.ammo_count);
        }
    }
    line += " |";
    for (const auto& name : traits) {
        const auto& t = who.my_mutations[trait_id(name)];
        line += " " + name + " " + std::to_string(t.powered) + "/" + std::to_string(t.charge);
    }
    WARN(line);
}

/// Switch on many devices and mutations, let their timers run, save, and record
/// every later turn so that an import can be compared turn by turn.
TEST_CASE_METHOD(native_saves, "rusty_twilight_import_body", "[.][crt_native_import_body]") {
    prepare("CRT Wired", point(8, 8));
    set_time(calendar::turn_zero + 2_days + 12_hours + 100_turns);
    use_real_mapgen();
    auto& who = get_avatar();
    const auto roll = rng_scope{2654435761U};
    who.clear_bionics();
    who.clear_effects();
    who.clear_morale();
    who.set_thirst(0);
    who.set_fatigue(0);
    who.set_stored_kcal(who.max_stored_kcal() - 1000);
    who.set_stamina(who.get_stamina_max());

    const auto devices = std::vector<std::string>{
        "bio_night",
        "bio_flashlight",
        "bio_ads",
        "bio_hydraulics",
        "bio_nanobots",
        "bio_painkiller",
        "bio_uncanny_dodge",
        "bio_night_vision",
        "bio_leukocyte",
        "bio_ground_sonar",
        "bio_heatsink",
        "bio_memory",
        "bio_alarm",
        "bio_scent_mask",
        "bio_synaptic_regen",
        "bio_cloak",
        "bio_faraday",
        "bio_climate",
        "bio_evap",
        "bio_radscrubber",
        "bio_purifier_active",
        "bio_electrosense",
        "bio_heat_absorb",
        "bio_shock",
        "bio_gills",
        "bio_jointservo",
        "bio_earplugs",
        "bio_taste_blocker",
        "bio_soporific",
        "bio_shock_absorber",
        "bio_ups",
        "bio_ethanol",
        "bio_batteries",
        "bio_shotgun",
        "bio_tools",
        "bio_ears",
        "bio_tattoo_led",
        "afs_bio_dopamine_stimulators"};
    for (const auto& name : devices) {
        // bio_ears installs the earplugs itself.
        if (name != "bio_earplugs" && !who.has_bionic(bionic_id(name))) {
            who.add_bionic(bionic_id(name));
        }
    }
    for (auto n = 0; n < 8; ++n) { who.add_bionic(bionic_id("bio_power_storage_mkII")); }
    who.set_power_level(who.get_max_power_level());
    WARN("capacity " << units::to_joule(who.get_max_power_level()) << " J");
    who.set_value("chem_ethanol", "5");
    who.set_value("battery", "20");

    for (const auto& name : devices) {
        if (name == "bio_shotgun") { continue; }
        auto& state = who.get_bionic_state(bionic_id(name));
        const auto before = power();
        const auto was = state.powered;
        const auto ok = was || who.activate_bionic(state);
        const auto& now = who.get_bionic_state(bionic_id(name));
        WARN("activate " << name << " already " << was << " ok " << ok << " cost "
                         << before - power() << " J powered " << now.powered << " timer "
                         << now.charge_timer << " info charge_time " << now.info().charge_time);
    }
    // Load one shell into the arm shotgun and put it away, so that the device keeps the ammunition.
    {
        auto& gun = who.get_bionic_state(bionic_id("bio_shotgun"));
        if (who.is_armed()) { who.remove_primary_weapon(); }
        REQUIRE(who.activate_bionic(gun));
        who.primary_weapon().ammo_set(itype_id("shot_00"), 1);
        REQUIRE(who.deactivate_bionic(who.get_bionic_state(bionic_id("bio_shotgun"))));
    }

    const auto traits = std::vector<
        std::string>{"BIOLUM1", "WEB_WEAVER", "BARBS", "M_FERTILE", "SLIMESPAWNER", "NIGHTVISION3"};
    for (const auto& name : traits) {
        who.set_mutation(trait_id(name));
        const auto& data = trait_id(name).obj();
        who.activate_mutation(trait_id(name));
        WARN("mutation " << name << " active " << data.activated << " cooldown " << data.cooldown
                         << " cost " << data.cost << " hunger " << data.hunger << " thirst "
                         << data.thirst << " fatigue " << data.fatigue);
    }
    report("switched on", devices, traits);
    const auto timer = [&](const std::string& name) {
        return who.get_bionic_state(bionic_id(name)).charge_timer;
    };
    CHECK(timer("bio_scent_mask") == 60);
    CHECK(timer("bio_synaptic_regen") == 100);
    CHECK(who.my_mutations[trait_id("WEB_WEAVER")].charge == 99);
    const auto switched_on = power();
    capture("body_on");

    for (auto turn = 1; turn <= 12; ++turn) {
        pass_turn();
        report("after " + std::to_string(turn), devices, traits);
        // The first turn takes less than each later one.
        if (turn == 1) { CHECK(switched_on - power() == 10000); }
        CHECK(timer("bio_scent_mask") == 60 - turn);
        CHECK(who.my_mutations[trait_id("WEB_WEAVER")].charge == 99 - turn);
        if (turn == 3) { capture("body_3"); }
    }
    capture("body_12");
    for (auto turn = 13; turn <= 110; ++turn) {
        pass_turn();
        if (turn == 24 || turn == 25 || turn == 26 || turn == 41 || turn == 42 || turn == 60
            || turn == 61 || turn == 62 || turn == 100 || turn == 101 || turn == 102) {
            report("after " + std::to_string(turn), devices, traits);
        }
    }
    report("end", devices, traits);
    capture("body_110");
}

} // namespace
#endif

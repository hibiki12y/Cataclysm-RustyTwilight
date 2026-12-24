#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "effect.h"
#    include "game.h"
#    include "item.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "native_saves.h"
#    include "type_id.h"

#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

const auto asthma = efftype_id("asthma");
const auto smoke = efftype_id("smoke");

auto worn_tank() -> item* {
    for (auto* const worn : get_avatar().worn) {
        if (worn->typeId().str().starts_with("small_scuba_tank")) { return worn; }
    }
    return nullptr;
}

auto tell(const std::string& stage) -> void {
    auto& who = get_avatar();
    auto* const tank = worn_tank();
    WARN(
        stage << " underwater " << who.is_underwater() << " oxygen " << who.oxygen << " torso hp "
              << who.get_part_hp_cur(bodypart_id("torso")) << " str " << who.get_str() << " tank "
              << (tank ? tank->typeId().str() : "none") << " charges "
              << (tank ? tank->charges : -1) << " active " << (tank ? tank->is_active() : false)
              << " turns_active " << (tank ? tank->turns_active : -1) << " stim " << who.get_stim()
              << " painkiller " << who.get_painkiller());
}

/// Update the survivor in the order of game::do_turn, with the items that they carry.
auto pass_turns(const int turns) -> void {
    auto& who = get_avatar();
    for (auto turn = 0; turn < turns; ++turn) {
        calendar::turn += 1_turns;
        who.update_body();
        who.process_turn();
        who.process_items();
        who.set_moves(0);
    }
}

/// Dive with the real BN code without and with a scuba tank, let the tank run out, and use an
/// oxygen tank against asthma, smoke and nothing. Saves the states for the CRT import.
TEST_CASE_METHOD(native_saves, "rusty_twilight_sm_diving", "[.][crt_native_sm_diving]") {
    prepare("CRT Diver");
    set_time(calendar::turn_zero + 10_days + 12_hours + 100_turns);
    use_real_mapgen();
    auto& here = get_map();
    auto& who = get_avatar();
    who.unset_mutation(trait_id("DEBUG_STORAGE"));
    const auto roll = rng_scope{2654435761U};
    const auto step = [&](const std::string& stage) {
        tell(stage);
        capture(stage);
    };
    for (const auto& p : here.points_in_radius(who.bub_pos(), 1)) {
        here.ter_set(p, ter_id("t_water_dp"));
    }
    here.invalidate_map_cache(0);
    here.build_map_cache(0);
    REQUIRE_FALSE(who.wear_item(item::spawn("small_scuba_tank"), false));
    // BN gives this breath at the start of a dive.
    const auto dive = [&]() {
        who.set_underwater(true);
        who.oxygen = 30 + 2 * who.get_str();
        who.set_all_parts_hp_to_max();
    };

    dive();
    step("breath_start");
    for (auto turn = 1; turn <= 60; ++turn) {
        pass_turns(1);
        tell("breath_turn_" + std::to_string(turn));
        if (turn == 20) { step("breath_20"); }
    }
    step("breath_60");

    dive();
    pass_turns(30);
    step("tank_off");
    // The tank that is off uses no charge to switch on, so invoke_item reports false.
    who.invoke_item(worn_tank(), "DIVE_TANK");
    REQUIRE(worn_tank()->is_active());
    step("tank_switched_on");
    for (auto turn = 1; turn <= 130; ++turn) {
        pass_turns(1);
        if (turn <= 5 || turn % 30 <= 2) { tell("tank_turn_" + std::to_string(turn)); }
    }
    step("tank_on_130");
    worn_tank()->charges = 1;
    step("tank_last_charge");
    for (auto turn = 1; turn <= 90; ++turn) {
        pass_turns(1);
        tell("empty_turn_" + std::to_string(turn));
    }
    step("tank_empty");

    who.set_underwater(false);
    who.oxygen = 0;
    who.clear_effects();
    who.process_effects();
    who.set_all_parts_hp_to_max();
    for (const auto& p : here.points_in_radius(who.bub_pos(), 1)) {
        here.ter_set(p, ter_id("t_floor"));
    }
    auto bottle = item::spawn("oxygen_tank");
    auto* const held = &*bottle;
    who.i_add(std::move(bottle));
    const auto breathe = [&](const std::string& stage) {
        who.set_moves(1000);
        step(stage + "_before");
        const auto used = who.invoke_item(held, "OXYGEN_BOTTLE");
        WARN(
            stage << " used " << used << " moves " << 1000 - who.get_moves() << " charges "
                  << held->charges << " asthma " << who.has_effect(asthma) << " smoke "
                  << who.has_effect(smoke));
        step(stage);
    };
    who.set_stim(0);
    who.set_painkiller(0);
    who.add_effect(asthma, 10_minutes);
    breathe("bottle_asthma");
    who.add_effect(smoke, 10_minutes, bodypart_str_id("mouth"));
    who.add_effect(asthma, 10_minutes);
    breathe("bottle_smoke");
    who.clear_effects();
    who.process_effects();
    who.set_stim(0);
    who.set_painkiller(0);
    breathe("bottle_tired");
    breathe("bottle_again");
    breathe("bottle_full");
}

} // namespace
#endif

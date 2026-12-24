#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "character_turn.h"
#    include "creature.h"
#    include "game/damage.h"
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

const auto onfire = efftype_id("onfire");
const auto downed = efftype_id("downed");

auto tell(const std::string& stage) -> void {
    auto& who = get_avatar();
    for (const auto* const part : {"head", "torso", "arm_l", "arm_r", "leg_l", "leg_r"}) {
        const auto id = bodypart_str_id(part);
        const auto burning = who.has_effect(onfire, id);
        WARN(
            stage << " " << part << " hp " << who.get_part_hp_cur(id.id()) << " onfire turns "
                  << (burning ? to_turns<int>(who.get_effect_dur(onfire, id)) : -1) << " intensity "
                  << (burning ? who.get_effect_int(onfire, id) : 0));
    }
    for (const auto* const worn : who.worn) {
        WARN(
            stage << " worn " << worn->typeId().str() << " damage " << worn->damage() << " burnt "
                  << worn->burnt);
    }
    WARN(stage << " downed " << who.has_effect(downed));
}

auto strip() -> void {
    get_avatar().remove_worn_items_with([](detached_ptr<item>&&) { return detached_ptr<item>(); });
    REQUIRE(get_avatar().worn.empty());
}

auto rest() -> void {
    auto& who = get_avatar();
    // Removed effects stay in the map until the next pass, and has_effect can then miss others.
    who.clear_effects();
    who.process_effects();
    who.clear_morale();
    who.set_pain(0);
    who.set_all_parts_hp_to_max();
    who.set_stamina(who.get_stamina_max());
    who.set_moves(0);
    strip();
    REQUIRE_FALSE(who.wear_item(item::spawn("jacket_leather"), false));
}

/// Update the survivor in the order of game::do_turn.
auto pass_turns(const int turns) -> void {
    auto& who = get_avatar();
    for (auto turn = 0; turn < turns; ++turn) {
        calendar::turn += 1_turns;
        who.update_body();
        who.process_turn();
        who.set_moves(0);
    }
}

auto ignite(const std::string& part, const time_duration& span) -> void {
    get_avatar().add_effect(onfire, span, bodypart_str_id(part));
}

/// Set the survivor on fire and measure with the real BN code how long it lasts, what waiting
/// and water do, and how heat burns the outer clothes. Saves before and after for CRT.
TEST_CASE_METHOD(native_saves, "rusty_twilight_sm_ablaze", "[.][crt_native_sm_ablaze]") {
    prepare("CRT Ablaze");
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

    rest();
    ignite("torso", 10_turns);
    ignite("arm_l", 30_turns);
    ignite("leg_r", 4_turns);
    ignite("head", 60_turns);
    step("fire_start");
    for (auto turn = 1; turn <= 5; ++turn) {
        pass_turns(1);
        tell("fire_turn_" + std::to_string(turn));
    }
    step("fire_later");

    // Waiting beats the flames: first standing, which drops the survivor to the ground.
    rest();
    ignite("torso", 30_turns);
    ignite("arm_l", 12_turns);
    step("pat_before");
    who.set_moves(100);
    character_funcs::do_pause(who);
    step("pat_standing");
    REQUIRE(who.has_effect(downed));
    who.set_moves(100);
    character_funcs::do_pause(who);
    step("pat_rolling");

    // A walk into shallow water puts all flames out.
    rest();
    ignite("torso", 30_turns);
    here.ter_set(who.bub_pos() + point_east, ter_id("t_water_sh"));
    here.invalidate_map_cache(0);
    here.build_map_cache(0);
    step("water_before");
    who.set_moves(1000);
    REQUIRE(g->walk_move(who.bub_pos() + point_east));
    CHECK_FALSE(who.has_effect(onfire));
    step("water_after");
    who.setpos(who.bub_pos() + point_west);
    here.ter_set(who.bub_pos() + point_east, ter_id("t_floor"));

    // Heat on the torso: the outer clothing burns and feeds the flames.
    for (const auto amount : {1, 5, 20, 50}) {
        for (const auto* const clothes : {"jacket_leather", "tshirt"}) {
            rest();
            strip();
            REQUIRE_FALSE(who.wear_item(item::spawn(clothes), false));
            const auto stage = std::string("heat_") + std::to_string(amount) + "_" + clothes;
            step(stage + "_before");
            const auto dealt = who.deal_damage(
                nullptr, bodypart_id("torso"),
                damage_instance(DT_HEAT, static_cast<float>(amount)));
            WARN(stage << " dealt " << dealt.total_damage());
            step(stage);
        }
    }

    // How often a bare torso catches fire from heat of each size.
    for (const auto amount : {1, 5, 10, 20, 40}) {
        auto caught = 0;
        auto shortest = 1000;
        auto longest = 0;
        for (auto trial = 0; trial < 1000; ++trial) {
            who.clear_effects();
            who.process_effects();
            who.set_all_parts_hp_to_max();
            strip();
            const auto dealt = who.deal_damage(
                nullptr, bodypart_id("torso"),
                damage_instance(DT_HEAT, static_cast<float>(amount)));
            if (who.has_effect(onfire, bodypart_str_id("torso"))) {
                const auto turns =
                    to_turns<int>(who.get_effect_dur(onfire, bodypart_str_id("torso")));
                caught++;
                shortest = std::min(shortest, turns);
                longest = std::max(longest, turns);
            }
            if (trial == 0) { WARN("bare heat " << amount << " dealt " << dealt.total_damage()); }
        }
        WARN(
            "bare heat " << amount << " caught " << caught << " of 1000, turns " << shortest
                         << " to " << longest);
    }
}

} // namespace
#endif

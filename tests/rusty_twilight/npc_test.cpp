#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "auto_pickup.h"
#    include "avatar.h"
#    include "bionics.h"
#    include "calendar.h"
#    include "effect.h"
#    include "game.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "native_saves.h"
#    include "npc.h"
#    include "npctalk.h"
#    include "type_id.h"

#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

const auto bandaged = efftype_id("bandaged");
const auto disabled = efftype_id("disabled");
const auto infected = efftype_id("infected");
const auto shakes = efftype_id("shakes");

/// Give a resident the body that the import must read. The health comes last, because a change
/// of mutations calculates the maximum again.
auto equip(npc& guy) -> void {
    guy.set_mutation(trait_id("HORNS"));
    guy.add_bionic(bionic_id("bio_power_storage"));
    guy.add_bionic(bionic_id("bio_power_storage"));
    guy.add_bionic(bionic_id("bio_laser"));
    guy.set_max_power_level(200_kJ);
    guy.set_power_level(500_J);
}

auto tell(const npc& guy) -> void {
    for (const auto* const part : {"head", "torso", "arm_l", "arm_r", "leg_l", "leg_r"}) {
        const auto id = bodypart_id(part);
        WARN(guy.name << " " << part << " hp " << guy.get_part_hp_cur(id) << "/"
                      << guy.get_part_hp_max(id));
    }
    WARN(
        guy.name << " power " << units::to_joule(guy.get_power_level()) << " J of "
                 << units::to_joule(guy.get_max_power_level()) << " J");
}

/// Save a follower and a guard with damaged body parts, effects, bionics with power, a mutation,
/// rules, a guard post, a restock time and a companion errand, then the same world one hour
/// later without a turn of the residents, so that the import must take the missed time off.
TEST_CASE_METHOD(native_saves, "rusty_twilight_resident_saves", "[.][crt_native_residents]") {
    prepare("CRT Host");
    set_time(calendar::turn_zero + 10_days + 12_hours);
    use_real_mapgen();
    auto& here = get_map();
    auto& who = get_avatar();
    const auto roll = rng_scope{2654435761U};
    const auto spawn = [&](const point& offset, const std::string& name) -> npc& {
        const auto id = here.place_npc(
            who.bub_pos() + offset, string_id<npc_template>("NPC_evac_shelter_survivor"), true);
        g->load_npcs();
        auto* const guy = g->find_npc(id);
        REQUIRE(guy != nullptr);
        guy->name = name;
        guy->chatbin.missions.clear();
        guy->chatbin.missions_assigned.clear();
        return *guy;
    };
    auto& follower = spawn(point_west, "CRT Follower");
    auto& guard = spawn(point_east, "CRT Guard");
    equip(follower);
    equip(guard);

    follower.set_attitude(NPCATT_FOLLOW);
    follower.set_fac(faction_id("your_followers"));
    follower.set_part_hp_cur(bodypart_id("torso"), 43);
    follower.set_part_hp_cur(bodypart_id("leg_l"), 12);
    follower.set_part_hp_cur(bodypart_id("arm_l"), 0);
    follower.add_effect(disabled, 1_turns, bodypart_str_id("arm_l"), 0, true);
    follower.add_effect(bandaged, 24_hours, bodypart_str_id("leg_l"), 0, true);
    follower.add_effect(infected, 1_hours, bodypart_str_id("arm_l"), 0, true);
    follower.add_effect(shakes, 30_minutes, bodypart_str_id::NULL_ID(), 0, true);
    auto& laser = follower.get_bionic_state(bionic_id("bio_laser"));
    laser.powered = true;
    laser.incapacitated_time = 30_turns;
    laser.set_auto_start_thresh(0.25);
    follower.rules.engagement = combat_engagement::ALL;
    follower.rules.aim = aim_rule::PRECISE;
    follower.rules.set_flag(ally_rule::use_silent);
    follower.rules.clear_flag(ally_rule::allow_sleep);
    follower.rules.enable_override(ally_rule::allow_sleep);
    follower.rules.clear_override(ally_rule::allow_sleep);

    talk_function::assign_guard(guard);
    guard.guard_pos = guard.abs_pos();
    guard.restock = calendar::turn + 3_days;
    guard.set_companion_mission(who.abs_omt_pos(), "scout", "_old_job");
    const auto head = bodypart_id("head");
    guard.set_part_hp_cur(head, guard.get_part_hp_max(head) / 2);

    const auto report = [&](const std::string& stage) {
        WARN(stage << " turn " << to_turn<int>(calendar::turn));
        tell(follower);
        tell(guard);
        const auto effect = [&](const efftype_id& id, const bodypart_str_id& part) {
            if (!follower.has_effect(id, part)) { return; }
            WARN(
                stage << " " << id.str() << " " << part.str() << " turns "
                      << to_turns<int>(follower.get_effect_dur(id, part)) << " intensity "
                      << follower.get_effect_int(id, part));
        };
        effect(disabled, bodypart_str_id("arm_l"));
        effect(bandaged, bodypart_str_id("leg_l"));
        effect(infected, bodypart_str_id("arm_l"));
        effect(shakes, bodypart_str_id::NULL_ID());
        const auto post = guard.guard_pos;
        WARN(
            stage << " post " << post.x() << "," << post.y() << "," << post.z() << " restock "
                  << to_turn<int>(guard.restock));
        capture(stage);
    };
    report("now");
    calendar::turn += 1_hours;
    report("later");
}

} // namespace
#endif

#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "game.h"
#    include "item.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "monster.h"
#    include "native_saves.h"
#    include "type_id.h"

#    include <algorithm>
#    include <vector>

namespace {

using crt_test::native_saves;

/// Compare an actual EMP death with controlled killing blows. Suppressing
/// the optional loot group isolates the wreck and the remaining ammunition.
TEST_CASE_METHOD(native_saves, "rusty_twilight_robot_salvage", "[.][crt_native_robot_salvage]") {
    prepare("CRT Salvage", point(6, 6));
    set_time(calendar::turn_zero + 12_hours);
    disable_mapgen = false;
    auto& who = get_avatar();
    const auto origin = who.bub_pos();
    const auto at = origin + point_east;
    auto& here = get_map();
    const auto place = [&](const char* id) -> monster& {
        auto* const m = g->place_critter_at(mtype_id(id), at);
        REQUIRE(m != nullptr);
        m->set_moves(0);
        m->no_extra_death_drops = true;
        return *m;
    };
    const auto check_wreck = [&](const char* id, const int damage) -> void {
        REQUIRE(g->critter_at<monster>(at) == nullptr);
        const auto stack = here.i_at(at);
        const auto wreck = std::ranges::find_if(stack, [&](const auto* it) {
            return it->typeId() == itype_id(id);
        });
        REQUIRE(wreck != stack.end());
        REQUIRE((*wreck)->damage() == damage);
        REQUIRE(std::ranges::none_of(stack, [](const auto* it) { return it->is_corpse(); }));
    };
    const auto destroy = [&](monster& target, const int excess) -> void {
        target.set_hp(-excess);
        target.die(&who);
        g->cleanup_dead();
    };

    auto& turret = place("mon_turret_light");
    turret.set_hp(15);
    turret.ammo[itype_id("9mmfmj")] = 17;
    turret.set_special_attack_enabled("gun", false);
    auto& grenade = who.i_add(item::spawn("grenade_emp"));
    here.build_map_cache(0);
    capture("emp_ready");
    auto live = grenade.detach();
    live->convert(itype_id("grenade_emp_act"));
    live->charges = 3;
    live->activate();
    {
        const auto roll = rng_scope{2654435761U};
        for (auto n = 0; n < 4; ++n) {
            REQUIRE(live);
            set_time(calendar::turn + 1_turns);
            live = item::process(std::move(live), nullptr, origin + point_north, false, 1);
        }
        REQUIRE_FALSE(live);
        g->cleanup_dead();
    }
    check_wreck("broken_turret_light", 4000);
    const auto rounds = here.i_at(at);
    REQUIRE(std::ranges::any_of(rounds, [](const auto* it) {
        return it->typeId() == itype_id("9mmfmj") && it->charges == 17;
    }));
    capture("emp_destroyed");
    here.i_clear(at);

    auto& light = place("mon_turret_light");
    light.ammo[itype_id("9mmfmj")] = 13;
    destroy(light, 7);
    check_wreck("broken_turret_light", 583);
    capture("loose");
    here.i_clear(at);

    auto& security = place("mon_secubot");
    security.ammo[itype_id("556")] = 61;
    destroy(security, 7);
    check_wreck("broken_secubot", 218);
    auto loads = std::vector<int>{};
    for (const auto* const it : here.i_at(at)) {
        if (it->typeId() == itype_id("stanag30")) {
            REQUIRE(it->ammo_current() == itype_id("556"));
            loads.push_back(it->ammo_remaining());
        }
    }
    std::ranges::sort(loads);
    REQUIRE(loads == std::vector<int>{1, 30, 30});
    capture("magazines");
    here.i_clear(at);

    auto& empty = place("mon_secubot");
    empty.ammo.clear();
    destroy(empty, 0);
    check_wreck("broken_secubot", 0);
    REQUIRE(here.i_at(at).size() == 1);
    capture("empty");
    here.i_clear(at);

    auto& drone = place("mon_grenade_hack");
    REQUIRE(drone.ammo.at(itype_id("grenade")) == 1);
    destroy(drone, 7);
    check_wreck("broken_grenade_hack", 1750);
    REQUIRE(here.i_at(at).size() == 1);
    capture("sealed");
    here.i_clear(at);

    auto& carrier = place("mon_science_bot");
    carrier.ammo[itype_id("bot_manhack")] = 3;
    destroy(carrier, 7);
    check_wreck("broken_science_bot", 218);
    const auto tools = here.i_at(at);
    REQUIRE(
        std::ranges::
            count_if(tools, [](const auto* it) { return it->typeId() == itype_id("bot_manhack"); })
        == 3);
    capture("tools");
}

} // namespace
#endif

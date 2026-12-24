#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "character_id.h"
#    include "effect.h"
#    include "game.h"
#    include "map/map.h"
#    include "memory_fast.h"
#    include "monster.h"
#    include "native_saves.h"
#    include "type_id.h"

#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

const auto dragging = efftype_id("dragging");

auto place(const std::string& id, const tripoint_bub_ms& p) -> monster& {
    auto* const m = g->place_critter_at(mtype_id(id), p);
    REQUIRE(m != nullptr);
    m->set_moves(0);
    return *m;
}

/// Clear the field, so that no case sees the monsters of the case before it.
auto reset_room() -> void {
    auto& here = get_map();
    const auto origin = get_avatar().bub_pos();
    g->clear_zombies();
    g->coming_to_stairs.clear();
    for (const auto& p : here.points_in_radius(origin, 14)) {
        here.ter_set(p, ter_id("t_dirt"));
        here.furn_set(p, furn_id("f_null"));
        here.i_clear(p);
    }
    here.invalidate_map_cache(0);
    here.build_map_cache(0);
}

/// Save a monster's wander goal, a drag target, a summon limit and the queue of the stairs with
/// the real BN code. Each case saves the world for the CRT import.
TEST_CASE_METHOD(native_saves, "rusty_twilight_pursuit", "[.][crt_native_pursuit]") {
    prepare("CRT Pursuit", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& who = get_avatar();
    const auto origin = who.bub_pos();
    const auto at = [&](const int x, const int y) { return origin + point(x, y); };
    const auto save_stage = [&](const std::string& stage) {
        for (auto& m : g->all_monsters()) {
            WARN(
                stage << " " << m.type->id.str() << " at " << (m.bub_pos() - origin).x() << ","
                      << (m.bub_pos() - origin).y() << " wandf " << m.wandf << " wander "
                      << (m.wander_pos - origin).x() << "," << (m.wander_pos - origin).y()
                      << " drag " << m.dragged_foe_id.get_value());
        }
        capture(stage);
    };

    {
        // A monster with a goal and 40 turns of urge, one without any, and one whose urge is gone.
        reset_room();
        auto& goes = place("mon_zombie", at(-3, 0));
        goes.wander_pos = at(2, -3);
        goes.wandf = 40;
        auto& done = place("mon_zombie", at(-3, 2));
        done.wander_pos = at(2, 2);
        done.wandf = 0;
        place("mon_zombie", at(-3, -2));
        save_stage("wander");
    }
    {
        // A summon with 3 turns left, and a creature that was never summoned.
        reset_room();
        auto& summon = place("mon_zombie", at(-3, 0));
        summon.set_summon_time(3_turns);
        place("mon_zombie", at(-3, 2));
        save_stage("summon");
    }
    {
        // One monster drags the survivor, one drags somebody who is not in the world, and one
        // holds an id without the effect.
        reset_room();
        auto& known = place("mon_zombie", at(-3, 0));
        known.add_effect(dragging, 1_turns);
        known.dragged_foe_id = who.getID();
        auto& lost = place("mon_zombie", at(-3, 2));
        lost.add_effect(dragging, 1_turns);
        lost.dragged_foe_id = character_id(987654);
        auto& idle = place("mon_zombie", at(-3, -2));
        idle.dragged_foe_id = who.getID();
        save_stage("drag");
    }
    {
        // BN never fills the queue itself on a map with z-levels. Put the follower where
        // game::serialize would find it right after the survivor changed the floor.
        reset_room();
        auto follower = make_shared_fast<monster>(mtype_id("mon_zombie"));
        follower->spawn(at(-2, 0));
        follower->staircount = 5;
        g->coming_to_stairs.push_back(follower);
        place("mon_zombie", at(-2, 0 + 2));
        save_stage("stairs");
        g->coming_to_stairs.clear();
    }
}

} // namespace
#endif

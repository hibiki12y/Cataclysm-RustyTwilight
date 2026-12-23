#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "game.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "monster.h"
#    include "native_saves.h"
#    include "type_id.h"

#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// One situation: positions on the east-west line through the survivor at 0.
struct row {
    std::string name;
    std::string actor;
    std::string other;
    int actor_x;
    int other_x;
    /// Where BN puts the goal square, east of the survivor.
    int goal_x;
};

auto at(const tripoint_bub_ms& p) -> std::string {
    const auto d = p - get_avatar().bub_pos();
    return "(" + std::to_string(d.x()) + "," + std::to_string(d.y()) + ")";
}

auto reset_room() -> void {
    auto& here = get_map();
    const auto origin = get_avatar().bub_pos();
    g->clear_zombies();
    for (const auto& p : here.points_in_radius(origin, 20)) {
        here.ter_set(p, ter_id("t_dirt"));
        here.furn_set(p, furn_id("f_null"));
        here.i_clear(p);
    }
    here.invalidate_map_cache(0);
    here.build_map_cache(0);
    get_avatar().set_all_parts_hp_to_max();
}

auto place(const std::string& id, const int x) -> monster& {
    auto* const m = g->place_critter_at(mtype_id(id), get_avatar().bub_pos() + point(x, 0));
    REQUIRE(m != nullptr);
    for (const auto& attack : m->type->special_attacks) {
        m->set_special_attack_enabled(attack.first, false);
    }
    m->set_moves(0);
    return *m;
}

auto tell(const std::string& stage, const monster& m) -> void {
    WARN(stage << " " << m.type->id.str() << " " << at(m.bub_pos()) << " hp " << m.get_hp()
               << " anger " << m.anger << " morale " << m.morale << " moves " << m.get_moves());
}

/// Let one monster plan and act once beside the survivor and one other monster, and record which
/// creature BN aims at. The stages hold the positions before and after that turn.
TEST_CASE_METHOD(
    native_saves, "rusty_twilight_monster_targets", "[.][crt_native_monster_targets]") {
    prepare("CRT Targets", point(8, 8));
    set_time(calendar::turn_zero + 100_days + 12_hours);
    use_real_mapgen();
    const auto roll = rng_scope{2654435761U};
    auto& who = get_avatar();
    who.unset_mutation(trait_id("DEBUG_STORAGE"));
    const auto rows = {
        row{.name = "nearer",
            .actor = "mon_zombie",
            .other = "mon_giant_cockroach",
            .actor_x = 8,
            .other_x = 14,
            .goal_x = 14},
        row{.name = "farther",
            .actor = "mon_zombie",
            .other = "mon_giant_cockroach",
            .actor_x = 6,
            .other_x = 14,
            .goal_x = 0},
        row{.name = "hate",
            .actor = "mon_wasp",
            .other = "mon_bee",
            .actor_x = 10,
            .other_x = 16,
            .goal_x = 16},
        row{.name = "ignored",
            .actor = "mon_wasp",
            .other = "mon_bee",
            .actor_x = 3,
            .other_x = 9,
            .goal_x = 3},
        row{.name = "clever",
            .actor = "mon_copbot",
            .other = "mon_zombie",
            .actor_x = 10,
            .other_x = 19,
            .goal_x = 19},
        row{.name = "fungus",
            .actor = "mon_zombie_fungus",
            .other = "mon_zombie",
            .actor_x = 5,
            .other_x = 9,
            .goal_x = 9},
        row{.name = "flight",
            .actor = "mon_rabbit",
            .other = "mon_zombie",
            .actor_x = 12,
            .other_x = 17,
            .goal_x = 7},
    };
    for (const auto& r : rows) {
        reset_room();
        auto& actor = place(r.actor, r.actor_x);
        auto& other = place(r.other, r.other_x);
        get_map().build_map_cache(0);
        tell(r.name + " before", actor);
        tell(r.name + " before", other);
        capture(r.name + "_before");
        actor.process_turn();
        actor.plan();
        const auto* const target = actor.attack_target();
        WARN(
            r.name << " goal " << at(actor.move_target()) << " target "
                   << (target == &who      ? "survivor"
                       : target == &other  ? "other"
                       : target == nullptr ? "none"
                                           : "something else")
                   << " sees survivor " << actor.sees(who) << " sees other " << actor.sees(other));
        CHECK(actor.move_target() == who.bub_pos() + point(r.goal_x, 0));
        actor.move();
        g->cleanup_dead();
        tell(r.name + " after", actor);
        tell(r.name + " after", other);
        capture(r.name + "_after");
    }
}

} // namespace
#endif

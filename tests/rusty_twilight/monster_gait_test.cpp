#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "effect.h"
#    include "game.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "monster.h"
#    include "native_saves.h"
#    include "type_id.h"

#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

const auto run_effect = efftype_id("run");
const auto pushed_effect = efftype_id("pushed");
const auto downed_effect = efftype_id("downed");
const auto stunned_effect = efftype_id("stunned");

auto place(const std::string& id, const tripoint_bub_ms& p) -> monster& {
    auto* const m = g->place_critter_at(mtype_id(id), p);
    REQUIRE(m != nullptr);
    m->set_moves(0);
    return *m;
}

/// Run the real monster::move_to for each step with 1000 moves and log what each step cost.
auto walk(monster& m, const std::vector<tripoint_bub_ms>& path) -> std::vector<int> {
    auto costs = std::vector<int>{};
    for (const auto& next : path) {
        const auto from = m.bub_pos();
        m.set_moves(1000);
        const auto done = m.move_to(next);
        costs.push_back(1000 - m.get_moves());
        WARN(m.type->id.str() << " from " << from.x() << "," << from.y() << " to " << next.x()
                              << "," << next.y() << " terrain " << get_map().ter(next).id().str()
                              << " done " << done << " cost " << costs.back() << " underwater "
                              << m.is_underwater() << " left terrain "
                              << get_map().ter(from).id().str() << " hp " << m.get_hp());
    }
    m.set_moves(0);
    return costs;
}

/// Put monsters with different movement flags before fences, doors, a corridor and an enemy,
/// let the real BN functions move them and check the squares and moves. Each monster has a lane
/// of its own, so the saves before and after hold all cases for the CRT import.
TEST_CASE_METHOD(native_saves, "rusty_twilight_monster_gait", "[.][crt_native_monster_gait]") {
    prepare("CRT Gait", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& here = get_map();
    auto& who = get_avatar();
    const auto origin = who.bub_pos();
    for (const auto& p : here.points_in_radius(origin, 14)) {
        here.ter_set(p, ter_id("t_dirt"));
        here.furn_set(p, furn_id("f_null"));
        here.i_clear(p);
    }
    const auto at = [&](const int x, const int y) { return origin + point(x, y); };
    const auto roll = rng_scope{2654435761U};

    // Fence lanes: start, fence, far side.
    struct lane {
        std::string id;
        int y;
        std::vector<int> costs;
    };
    const auto lanes = std::vector<lane>{
        {.id = "mon_ant", .y = -10, .costs = {150, 125}},
        {.id = "mon_zombie_hunter", .y = -8, .costs = {150, 50}},
        {.id = "mon_wasp", .y = -6, .costs = {100, 100}},
        {.id = "mon_zombie_soldier", .y = -4, .costs = {0}},
        {.id = "mon_halfworm", .y = -2, .costs = {50, 100}}};
    auto walkers = std::vector<monster*>{};
    for (const auto& row : lanes) {
        here.ter_set(at(3, row.y), ter_id("t_chainfence"));
        walkers.push_back(&place(row.id, at(2, row.y)));
    }
    // CAN_DIG acts only for a monster that can be underground. A yugg can, the second one finds a
    // mound on its second square. A molebot is ELECTRONIC, so it never burrows.
    auto& mole = place("mon_yugg", at(1, 2));
    auto& mound_mole = place("mon_yugg", at(1, 4));
    auto& machine = place("mon_molebot", at(1, 6));
    here.ter_set(at(3, 2), ter_id("t_chainfence"));
    here.ter_set(at(3, 4), ter_id("t_chainfence"));
    here.ter_set(at(3, 6), ter_id("t_chainfence"));

    // Doors: one plain closed door and three locked doors under different amounts of roof.
    auto& opener = place("mon_feral_human_pipe", at(-6, -10));
    here.ter_set(at(-5, -10), ter_id("t_door_c"));
    // Walls on both sides and behind, so that the door is the only way towards the goal.
    for (auto x = -7; x <= -3; ++x) {
        here.ter_set(at(x, -11), ter_id("t_wall"));
        here.ter_set(at(x, -9), ter_id("t_wall"));
    }
    here.ter_set(at(-7, -10), ter_id("t_wall"));
    struct locked {
        int y;
        int roof;
        bool opens;
    };
    // roof 0: none; 1: only the square of the monster; 2: all nine squares over it.
    const auto doors = std::vector<locked>{
        {.y = -6, .roof = 0, .opens = false},
        {.y = -1, .roof = 1, .opens = false},
        {.y = 4, .roof = 2, .opens = true}};
    auto keyed = std::vector<monster*>{};
    for (const auto& d : doors) {
        here.ter_set(at(-5, d.y), ter_id("t_door_locked"));
        if (d.roof == 1) { here.ter_set(at(-6, d.y) + tripoint_above, ter_id("t_flat_roof")); }
        if (d.roof == 2) {
            for (const auto& p : here.points_in_radius(at(-6, d.y), 1)) {
                here.ter_set(p + tripoint_above, ter_id("t_flat_roof"));
            }
        }
        keyed.push_back(&place("mon_feral_human_pipe", at(-6, d.y)));
    }

    // Corridor: a brute behind a soldier.
    for (auto x = -2; x <= 8; ++x) {
        here.ter_set(at(x, 8), ter_id("t_wall"));
        here.ter_set(at(x, 10), ter_id("t_wall"));
    }
    auto& brute = place("mon_zombie_brute", at(1, 9));
    auto& pushed = place("mon_zombie_soldier", at(2, 9));
    // A hit and run attacker beside the survivor, one with a run of 0 turns and a climber that
    // stays on a fence with a debt of moves.
    auto& winged = place("mon_zombie_winged", at(0, 1));
    auto& spent = place("mon_zombie_winged", at(-9, 6));
    here.ter_set(at(10, 0), ter_id("t_chainfence"));
    auto& sitter = place("mon_zombie_hunter", at(10, 0));
    auto& debtor = place("mon_zombie_soldier", at(10, 2));
    here.invalidate_map_cache(0);
    here.build_map_cache(0);
    capture("gait_before");

    for (auto i = size_t{0}; i < lanes.size(); ++i) {
        const auto& row = lanes[i];
        CAPTURE(row.id);
        auto path = std::vector<tripoint_bub_ms>{at(3, row.y)};
        if (row.costs.size() > 1) { path.push_back(at(4, row.y)); }
        CHECK(walk(*walkers[i], path) == row.costs);
    }
    const auto dig = [&](monster& m, const int y, const bool mound) {
        CHECK(walk(m, {at(2, y)}) == std::vector<int>{100});
        CHECK(m.is_underwater());
        here.ter_set(at(2, y), ter_id(mound ? "t_dirtmound" : "t_dirt"));
        CHECK(walk(m, {at(3, y)}) == std::vector<int>{mound ? 75 : 50});
        CHECK(walk(m, {at(4, y)}) == std::vector<int>{50});
    };
    dig(mole, 2, false);
    dig(mound_mole, 4, true);
    walk(machine, {at(2, 6)});
    CHECK_FALSE(machine.is_underwater());
    CHECK(walk(machine, {at(3, 6)}) == std::vector<int>{0});

    WARN("door outside " << here.is_outside(opener.bub_pos()) << " can_move_to "
                         << opener.can_move_to(at(-5, -10)));
    // The first action opens the door for free, the second one steps into the doorway.
    for (auto action = 0; action < 2; ++action) {
        opener.set_dest(at(-4, -10));
        opener.set_moves(1000);
        opener.move();
        WARN("door action " << action << " cost " << 1000 - opener.get_moves() << " at "
                            << opener.bub_pos().x() << "," << opener.bub_pos().y() << " terrain "
                            << here.ter(at(-5, -10)).id().str());
    }
    CHECK(opener.bub_pos() == at(-5, -10));
    opener.set_moves(0);
    for (auto i = size_t{0}; i < doors.size(); ++i) {
        const auto& d = doors[i];
        CAPTURE(d.y, d.roof);
        const auto outside = here.is_outside(keyed[i]->bub_pos());
        const auto opened = here.can_open_door(keyed[i], at(-5, d.y), !outside);
        if (opened) { here.open_door(keyed[i], at(-5, d.y), !outside); }
        WARN("locked door roof " << d.roof << " outside " << outside << " opened " << opened
                                 << " terrain " << here.ter(at(-5, d.y)).id().str());
        CHECK(opened == d.opens);
    }

    // A push can fail on its six random tries. Repeat it with the next seed until one succeeds.
    auto success = false;
    for (auto seed = 1U; seed <= 40U && !success; ++seed) {
        const auto push_roll = rng_scope{seed};
        brute.remove_effect(pushed_effect);
        brute.process_effects();
        brute.set_moves(1000);
        pushed.set_moves(1000);
        success = brute.push_to(at(2, 9), 0, 0);
        WARN(
            "push seed "
            << seed << " success " << success << " brute at " << brute.bub_pos().x() << ","
            << brute.bub_pos().y() << " cost " << 1000 - brute.get_moves() << " pushed effect "
            << brute.has_effect(pushed_effect) << " soldier at " << pushed.bub_pos().x() << ","
            << pushed.bub_pos().y() << " cost " << 1000 - pushed.get_moves() << " downed "
            << (pushed.has_effect(downed_effect)
                    ? to_turns<int>(pushed.get_effect_dur(downed_effect))
                    : -1)
            << " stunned "
            << (pushed.has_effect(stunned_effect)
                    ? to_turns<int>(pushed.get_effect_dur(stunned_effect))
                    : -1));
    }
    CHECK(success);
    CHECK(brute.get_moves() == 800);
    CHECK(pushed.get_moves() == 1000);
    brute.set_moves(0);
    pushed.set_moves(0);

    who.set_all_parts_hp_to_max();
    winged.set_moves(100);
    winged.melee_attack(who);
    REQUIRE(winged.has_effect(run_effect));
    CHECK(winged.get_effect_dur(run_effect) == 4_turns);
    CHECK(winged.attitude(&who) == MATT_FLEE);
    WARN("strike cost " << 100 - winged.get_moves());
    for (auto turn = 1; turn <= 6; ++turn) {
        calendar::turn += 1_turns;
        winged.process_turn();
        WARN("after turn end " << turn << " run "
                               << (winged.has_effect(run_effect)
                                       ? to_turns<int>(winged.get_effect_dur(run_effect))
                                       : -1)
                               << " flees " << (winged.attitude(&who) == MATT_FLEE));
    }
    winged.set_moves(0);
    spent.add_effect(run_effect, 4_turns);
    for (auto turn = 0; turn < 4; ++turn) { spent.process_turn(); }
    REQUIRE(spent.has_effect(run_effect));
    CHECK(spent.get_effect_dur(run_effect) == 0_turns);
    spent.set_moves(0);
    debtor.set_moves(-150);
    CHECK(sitter.bub_pos() == at(10, 0));
    here.invalidate_map_cache(0);
    here.build_map_cache(0);
    capture("gait_after");
}

} // namespace
#endif

#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "effect.h"
#    include "game.h"
#    include "json.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "monster.h"
#    include "mtype.h"
#    include "native_saves.h"
#    include "type_id.h"

#    include <array>
#    include <iostream>
#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// A hostile zombie without a gun starts 350 moves in debt. BN saves the debt, and the zombie
/// pays it with 70 moves each turn before it can act again. Save before and after the turns.
TEST_CASE_METHOD(native_saves, "rusty_twilight_move_debt", "[.][crt_native_move_debt]") {
    prepare("CRT Debt", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& who = get_avatar();
    const auto at = who.bub_pos() + point(3, 0);
    auto* const z = g->place_critter_at(mtype_id("mon_zombie"), at);
    REQUIRE(z != nullptr);
    z->set_moves(-350);
    get_map().build_map_cache(0);
    std::cout << "debt start | moves " << z->get_moves() << " speed " << z->get_speed() << "\n";
    capture("debt");
    auto copy = monster{};
    ::deserialize(copy, ::serialize(*z));
    CHECK(copy.get_moves() == -350);
    const auto roll = rng_scope{2654435761U};
    auto first_move = 0;
    for (auto turn = 1; turn <= 8; ++turn) {
        calendar::turn += 1_turns;
        z->process_turn();
        const auto before = z->get_moves();
        while (z->get_moves() > 0 && !z->is_dead()) { z->move(); }
        if (first_move == 0 && before > 0) { first_move = turn; }
        std::cout << "debt turn " << turn << " | after_process " << before << " after_move "
                  << z->get_moves() << " offset " << z->bub_pos().x() - who.bub_pos().x() << ","
                  << z->bub_pos().y() - who.bub_pos().y() << "\n";
        if (turn == 3) { capture("debt_3"); }
    }
    CHECK(first_move == 6);
    capture("paid");
}

/// BN saves every effect with its identifier and time left, and every special attack with its
/// cooldown. Give a zombie effects and cooldowns, save, run 10 turns without moving it and
/// save again, so that CRT can check the time left of each one.
TEST_CASE_METHOD(native_saves, "rusty_twilight_monster_timers", "[.][crt_native_monster_timers]") {
    prepare("CRT Timers", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& who = get_avatar();
    auto* const z = g->place_critter_at(mtype_id("mon_zombie"), who.bub_pos() + point(3, 0));
    REQUIRE(z != nullptr);
    struct row {
        std::string id;
        int turns = 0;
    };
    // BN cuts "emp" and "zapped" to the longest time of their type when it adds them.
    const auto rows = std::array{
        row{"stunned", 30},  row{"downed", 20},    row{"dazed", 40},      row{"webbed", 50},
        row{"beartrap", 60}, row{"lightsnare", 8}, row{"heavysnare", 25}, row{"in_pit", 15},
        row{"emp", 45},      row{"zapped", 9},     row{"pacified", 100},  row{"docile", 70},
        row{"run", 6},       row{"bouldering", 5}, row{"narcosis", 300},  row{"pet", 1}};
    for (const auto& r : rows) {
        const auto id = efftype_id(r.id);
        REQUIRE(id.is_valid());
        z->add_effect(id, 1_turns * r.turns);
    }
    z->set_moves(-120);
    for (const auto& [name, attack] : z->type->special_attacks) {
        z->set_special_attack_cooldown(name, name == "scratch" ? 13 : 5);
    }
    const auto record = [&](const std::string& stage) {
        for (const auto& r : rows) {
            const auto id = efftype_id(r.id);
            if (z->has_effect(id)) {
                const auto& e = z->get_effect(id);
                std::cout << "timers " << stage << " | " << r.id << " asked " << r.turns << " left "
                          << to_turns<int>(e.get_duration()) << " intensity " << e.get_intensity()
                          << " permanent " << e.is_permanent() << "\n";
            } else {
                std::cout << "timers " << stage << " | " << r.id << " absent\n";
            }
        }
        std::cout << "timers " << stage << " | moves " << z->get_moves() << " speed "
                  << z->get_speed() << " hp " << z->get_hp() << "\n";
        std::cout << "timers " << stage << " | json " << ::serialize(*z) << "\n";
        capture(stage);
    };
    const auto roll = rng_scope{2654435761U};
    record("timed");
    for (auto turn = 1; turn <= 10; ++turn) {
        calendar::turn += 1_turns;
        z->process_turn();
        z->set_moves(-120);
    }
    CHECK(z->get_effect_dur(efftype_id("stunned")) == 20_turns);
    CHECK(z->get_effect_dur(efftype_id("emp")) == 20_turns);
    CHECK_FALSE(z->has_effect(efftype_id("zapped")));
    CHECK(z->get_effect_dur(efftype_id("beartrap")) == 60_turns);
    record("ticked");
}

} // namespace
#endif

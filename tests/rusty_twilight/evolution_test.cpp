#include "../catch/catch.hpp"
#include "../map_helpers.h"
#include "../options_helpers.h"
#include "../state_helpers.h"
#include "calendar.h"
#include "cata_utility.h"
#include "game.h"
#include "monster.h"
#include "monster_evolution/monster_evolution.h"
#include "mtype.h"
#include "type_id.h"

namespace {
const auto puppy = mtype_id("mon_dog_pup");
const auto labrador = mtype_id("mon_dog");
const auto nurse = mtype_id("mon_zombie_nurse");
const auto surgeon = mtype_id("mon_zombie_surgeon");

/// Compare normal age growth, percentage rounding and the well-fed deadline using the same puppy.
TEST_CASE("crt age growth and effects", "[.][crt][crt_special_evolution]") {
    const auto reset = restore_on_out_of_scope<time_point>(calendar::turn);
    clear_all_state();
    const auto seasons = to_days<int>(calendar::season_length());
    const auto restore_seasons = on_out_of_scope([seasons]() {
        calendar::set_season_length(seasons);
    });
    const auto previous_offset = monster_evolution::day_offset();
    const auto restore_shift = on_out_of_scope([previous_offset]() {
        monster_evolution::set_day_offset(previous_offset);
    });
    const auto multiplier = override_option("MONSTER_UPGRADE_FACTOR", "1.00");
    calendar::set_season_length(30);
    calendar::turn = calendar::turn_zero + 100_days + 12_hours;
    monster_evolution::set_day_offset(365);
    {
        const auto scaled = override_option("ANIMAL_LIFE_CYCLE_SCALING", "0");
        auto pup = monster{puppy};
        pup.set_upgrade_time(-1);
        CHECK(monster_evolution::today() == 465);
        CHECK(monster_evolution::upgrade_day(*pup.type) == 100);
        CHECK(pup.can_upgrade());
        CHECK(pup.get_upgrade_time() == 190);
    }
    const auto scaled = override_option("ANIMAL_LIFE_CYCLE_SCALING", "125");
    auto pup = monster{puppy};
    pup.set_hp(3);
    pup.set_upgrade_time(-1);
    CHECK(pup.get_hp() == 3);
    REQUIRE(pup.get_upgrade_time() == 153);
    pup.add_effect(efftype_id("well_fed"), 24_hours);
    calendar::turn = calendar::turn_zero + 137_days - 1_turns;
    pup.try_upgrade(false);
    CHECK(pup.get_upgrade_time() == 153);
    CHECK(pup.get_hp() == 3);
    CHECK(pup.type->id == puppy);
    calendar::turn += 1_turns;
    pup.try_upgrade(false);
    CHECK(monster_evolution::today() == 502);
    CHECK(pup.get_upgrade_time() == 518);
    CHECK_FALSE(pup.can_upgrade());
    CHECK(pup.type->id == labrador);
    CHECK(pup.get_hp() == 11);
}

/// The zero-turn load is inert. One turn activates an overdue actor and preserves its saved day.
TEST_CASE("crt delayed evolution and disabled cases", "[.][crt][crt_special_evolution]") {
    const auto reset = restore_on_out_of_scope<time_point>(calendar::turn);
    clear_all_state();
    const auto previous_offset = monster_evolution::day_offset();
    const auto restore_shift = on_out_of_scope([previous_offset]() {
        monster_evolution::set_day_offset(previous_offset);
    });
    const auto multiplier = override_option("MONSTER_UPGRADE_FACTOR", "0.01");
    const auto iterations = override_option("EVOLVE_MAX_ITERS", "0");
    calendar::turn = calendar::turn_zero + 100_days;
    monster_evolution::set_day_offset(5);
    auto mon = monster{nurse};
    mon.set_upgrade_time(105);
    mon.batch_turns(0);
    CHECK(mon.get_upgrade_time() == 105);
    CHECK(mon.can_upgrade());
    CHECK(mon.type->id == nurse);
    mon.batch_turns(1);
    CHECK(mon.get_upgrade_time() == 105);
    CHECK(mon.get_hp() == 150);
    CHECK_FALSE(mon.can_upgrade());
    CHECK(mon.type->id == surgeon);
    auto frozen = monster{nurse};
    frozen.set_upgrade_time(0);
    frozen.set_upgrades_enabled(false);
    frozen.try_upgrade(false);
    CHECK_FALSE(frozen.can_upgrade());
    CHECK(frozen.get_upgrade_time() == 0);
    CHECK(frozen.type->id == nurse);
    {
        const auto always = override_option("ALWAYS_EVOLVE", "false");
        auto stopped = monster{nurse};
        stopped.try_upgrade(false);
        CHECK(stopped.get_upgrade_time() == -1);
        CHECK_FALSE(stopped.can_upgrade());
    }
    {
        const auto always = override_option("ALWAYS_EVOLVE", "true");
        auto pinned = monster{nurse};
        pinned.try_upgrade(true);
        CHECK(pinned.type->id == nurse);
        CHECK(pinned.can_upgrade());
        CHECK(pinned.get_upgrade_time() == 106);
        auto late = monster{nurse};
        late.try_upgrade(false);
        CHECK_FALSE(late.can_upgrade());
        // The surgeon has its own half-life group. A late load can cross both dates.
        const auto terminal =
            late.type->id == mtype_id("mon_zombie_vivisector")
            || late.type->id == mtype_id("mon_zombie_conjoiner");
        CHECK(terminal);
        const auto start = to_days<int>(calendar::start_of_cataclysm - calendar::turn_zero);
        CHECK(late.get_upgrade_time() == start + 2);
        const auto disabled = override_option("MONSTER_UPGRADE_FACTOR", "0.00");
        auto no_change = monster{nurse};
        no_change.set_upgrade_time(0);
        no_change.try_upgrade(false);
        CHECK(no_change.get_upgrade_time() == 0);
        CHECK_FALSE(no_change.can_upgrade());
        CHECK(no_change.type->id == nurse);
    }
}

/// Follow the calendar-to-evolution clock switch using a deterministic one-day next stage.
TEST_CASE("crt mixed growth offset", "[.][crt][crt_special_evolution]") {
    const auto reset = restore_on_out_of_scope<time_point>(calendar::turn);
    clear_all_state();
    const auto previous_offset = monster_evolution::day_offset();
    const auto restore_shift = on_out_of_scope([previous_offset]() {
        monster_evolution::set_day_offset(previous_offset);
    });
    const auto multiplier = override_option("MONSTER_UPGRADE_FACTOR", "1.00");
    const auto iterations = override_option("EVOLVE_MAX_ITERS", "0");
    const auto always = override_option("ALWAYS_EVOLVE", "true");
    calendar::turn = calendar::turn_zero + 100_days + 12_hours;
    monster_evolution::set_day_offset(365);
    auto cub = monster{mtype_id("mon_bear_cub")};
    cub.set_upgrade_time(100);
    cub.try_upgrade(false);
    CHECK(monster_evolution::today() == 465);
    CHECK(cub.get_hp() == 100);
    CHECK(cub.type->id == mtype_id("mon_bear"));
    CHECK(cub.get_upgrade_time() == 466);
    calendar::turn += 12_hours;
    cub.try_upgrade(false);
    CHECK(monster_evolution::today() == 466);
    CHECK(cub.get_upgrade_time() == 467);
    CHECK(cub.get_hp() == 200);
    CHECK(cub.type->id == mtype_id("mon_bear_armored"));
}

/// A friendly animal without effect_pet must wait for a load. A pet checks on process_turn.
TEST_CASE("crt pet effect at midnight", "[.][crt][crt_special_evolution]") {
    const auto reset = restore_on_out_of_scope<time_point>(calendar::turn);
    clear_all_state();
    const auto multiplier = override_option("MONSTER_UPGRADE_FACTOR", "1.00");
    const auto previous_offset = monster_evolution::day_offset();
    const auto restore_shift = on_out_of_scope([previous_offset]() {
        monster_evolution::set_day_offset(previous_offset);
    });
    monster_evolution::set_day_offset(0);
    calendar::turn = calendar::turn_zero + 100_days - 1_turns;
    auto& pup = spawn_test_monster(puppy.str(), tripoint_bub_ms{70, 70, 0});
    pup.friendly = -1;
    pup.set_upgrade_time(100);
    pup.process_turn();
    calendar::turn += 1_turns;
    pup.process_turn();
    CHECK_FALSE(pup.is_pet());
    CHECK(pup.get_upgrade_time() == 100);
    CHECK(pup.can_upgrade());
    CHECK(pup.type->id == puppy);
    pup.add_effect(efftype_id("pet"), 1_turns);
    REQUIRE(pup.is_pet());
    pup.process_turn();
    CHECK(pup.is_pet());
    CHECK_FALSE(pup.can_upgrade());
    CHECK(pup.get_hp() == 30);
    CHECK(pup.type->id == labrador);
}
} // namespace

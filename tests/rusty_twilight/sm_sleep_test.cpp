#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "avatar_functions.h"
#    include "calendar.h"
#    include "effect.h"
#    include "game.h"
#    include "math/rng_scope.h"
#    include "native_saves.h"
#    include "player_activity.h"
#    include "type_id.h"
#    include "units_temperature.h"
#    include "weather/weather.h"

#    include <array>
#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

const auto debt_effect = efftype_id("sleep_deprived");
const auto lack_sleep = efftype_id("lack_sleep");
const auto meth = efftype_id("meth");
const auto sleep_effect = efftype_id("sleep");
const auto coughed = efftype_id("recently_coughed");
const auto torso = bodypart_str_id("torso");

/// A time of day, some days after the start, so that no clock value is near zero.
auto at(const time_duration& time_of_day) -> time_point {
    return calendar::turn_zero + 2_days + time_of_day;
}

/// Remove all effects and needs, so that no case changes the next one, and set the clock.
auto rest(const time_point& now) -> void {
    auto& who = get_avatar();
    calendar::turn = now;
    who.cancel_activity();
    for (auto pass = 0; pass < 2; ++pass) {
        who.clear_effects();
        who.process_effects();
    }
    who.clear_morale();
    who.set_pain(0);
    who.set_painkiller(0);
    who.set_stim(0);
    who.set_thirst(0);
    who.set_fatigue(0);
    who.set_sleep_deprivation(0);
    who.set_healthy(0);
    who.set_healthy_mod(0);
    who.set_stored_kcal(who.max_stored_kcal());
    who.set_all_parts_hp_to_max();
    who.set_stamina(who.get_stamina_max());
    who.set_moves(0);
    who.last_sleep_check = calendar::turn_zero;
    who.reset();
}

/// Update the survivor in the order of game::do_turn.
auto pass_turns(const int turns, const bool warm = false) -> void {
    auto& who = get_avatar();
    for (auto turn = 0; turn < turns; ++turn) {
        calendar::turn += 1_turns;
        who.update_body();
        if (warm) { who.update_bodytemp(get_map(), get_weather()); }
        who.process_turn();
        who.set_moves(0);
    }
}

auto state() -> std::string {
    auto& who = get_avatar();
    who.reset();
    auto out =
        "fatigue " + std::to_string(who.get_fatigue()) + " debt "
        + std::to_string(who.get_sleep_deprivation()) + " speed_bonus "
        + std::to_string(who.get_speed_bonus()) + " str " + std::to_string(who.get_str_bonus())
        + " dex " + std::to_string(who.get_dex_bonus()) + " int "
        + std::to_string(who.get_int_bonus()) + " per " + std::to_string(who.get_per_bonus());
    if (who.has_effect(debt_effect)) {
        out += " sleep_deprived level " + std::to_string(who.get_effect_int(debt_effect))
             + " turns " + std::to_string(to_turns<int>(who.get_effect_dur(debt_effect)));
    }
    if (who.has_effect(lack_sleep)) {
        out += " lack_sleep turns " + std::to_string(to_turns<int>(who.get_effect_dur(lack_sleep)));
    }
    if (who.has_effect(sleep_effect)) {
        out += " sleep turns " + std::to_string(to_turns<int>(who.get_effect_dur(sleep_effect)));
    }
    return out;
}

auto furnish(const std::string& furn) -> void {
    get_map().furn_set(get_avatar().bub_pos(), furn_id(furn));
    get_map().build_map_cache(0);
}

/// The five stages of sleep debt, without and with meth, which halves the penalties.
auto deprivation(const native_saves& saves) -> void {
    auto& who = get_avatar();
    for (const auto debt : {0, 2880, 4320, 5760, 7200, 8640}) {
        for (const auto drugged : {false, true}) {
            // 100 turns after noon no periodic sleep rule runs.
            rest(at(12_hours + 100_turns));
            who.set_sleep_deprivation(debt);
            if (drugged) { who.add_effect(meth, 1_hours); }
            const auto roll = rng_scope{2654435761U};
            pass_turns(1);
            const auto stage =
                "debt_" + std::to_string(debt) + (drugged ? std::string("_meth") : "");
            WARN(stage << " " << state());
            saves.capture(stage);
        }
    }
}

/// From fatigue 383 the half hour gives lack_sleep.
auto tired(const native_saves& saves) -> void {
    auto& who = get_avatar();
    for (const auto fatigue : {382, 383, 575, 700}) {
        rest(at(12_hours + 30_minutes - 2_turns));
        who.set_fatigue(fatigue);
        const auto roll = rng_scope{2654435761U};
        const auto stage = "tired_" + std::to_string(fatigue);
        saves.capture(stage + "_before");
        pass_turns(2);
        WARN(stage << " at the half hour: " << state());
        CHECK(who.has_effect(lack_sleep) == (fatigue >= 383));
        saves.capture(stage);
    }
}

/// Sleep from fatigue 192 in a dark night on a bed, a makeshift bed and the floor.
auto beds(const native_saves& saves) -> void {
    auto& who = get_avatar();
    for (const std::string furn : {"f_bed", "f_makeshift_bed", "f_null"}) {
        rest(at(0_hours));
        furnish(furn);
        who.set_fatigue(192);
        who.set_sleep_deprivation(2000);
        const auto roll = rng_scope{2654435761U};
        const auto stage = "rest_" + (furn == "f_null" ? std::string("floor") : furn.substr(2));
        who.fall_asleep();
        // The second in which the sleep starts, as in the turn that ends the attempt.
        who.process_turn();
        who.set_moves(0);
        saves.capture(stage + "_start");
        pass_turns(3599);
        WARN(stage << " after 1 h: " << state());
        saves.capture(stage + "_hour");
        auto turns = 3599;
        while (who.has_effect(sleep_effect) && turns < 40'000) {
            pass_turns(1);
            ++turns;
        }
        WARN(stage << " awake after " << turns << " turns: " << state());
        saves.capture(stage + "_woke");
        furnish("f_null");
    }
}

/// A 30 second nap ends after 29 seconds when the starting turn was processed, else after 30.
auto naps() -> void {
    auto& who = get_avatar();
    for (const auto processed : {false, true}) {
        rest(at(0_hours + 100_turns));
        who.set_fatigue(192);
        const auto roll = rng_scope{2654435761U};
        who.fall_asleep(30_seconds);
        if (processed) { who.process_turn(); }
        who.set_moves(0);
        auto turns = 0;
        while (who.has_effect(sleep_effect) && turns < 100) {
            pass_turns(1);
            ++turns;
        }
        WARN("nap of 30 s, starting turn processed " << processed << ": awake in turn " << turns);
    }
}

/// Body temperature of a sleeper after ten minutes, from the same start on three places.
auto warmth() -> void {
    auto& who = get_avatar();
    for (const std::string furn : {"f_bed", "f_makeshift_bed", "f_null"}) {
        rest(at(0_hours + 100_turns));
        furnish(furn);
        who.set_fatigue(192);
        who.set_temp_cur(units::from_celsius(36));
        const auto roll = rng_scope{2654435761U};
        const auto start = to_millidegree_celsius(who.get_part_temp_cur(torso.id()));
        who.fall_asleep();
        pass_turns(600, true);
        WARN("warmth " << furn << " torso " << start << " -> "
                       << to_millidegree_celsius(who.get_part_temp_cur(torso.id()))
                       << " mC after 600 s, air "
                       << to_millidegree_celsius(get_weather().get_temperature(who.abs_pos()))
                       << " mC " << state());
        furnish("f_null");
    }
    who.set_temp_cur(units::from_celsius(37));
}

/// The calorie limit of the two mutations that change it, and of both together.
auto calories(const native_saves& saves) -> void {
    auto& who = get_avatar();
    const auto eatdead = trait_id("EATDEAD");
    const auto eathealth = trait_id("EATHEALTH");
    struct sample {
        std::string stage;
        bool dead = false;
        bool health = false;
        int limit = 17'500;
    };
    const auto cases = std::array{
        sample{.stage = "kcal_none"},
        sample{.stage = "kcal_eatdead", .dead = true, .limit = 20'125},
        sample{.stage = "kcal_eathealth", .health = true, .limit = 22'750},
        sample{.stage = "kcal_both", .dead = true, .health = true, .limit = 22'750}};
    for (const auto& row : cases) {
        if (row.dead) { who.set_mutation(eatdead); }
        if (row.health) { who.set_mutation(eathealth); }
        rest(at(12_hours + 100_turns));
        who.set_stored_kcal(100'000);
        WARN(row.stage << " limit " << who.max_stored_kcal() << " stored " << who.get_stored_kcal()
                       << " ratio " << who.get_kcal_percent());
        CHECK(who.max_stored_kcal() == row.limit);
        CHECK(who.get_stored_kcal() == row.limit);
        saves.capture(row.stage);
        if (row.dead) { who.unset_mutation(eatdead); }
        if (row.health) { who.unset_mutation(eathealth); }
    }
    who.set_stored_kcal(17'500);
}

/// Saves in the middle of an attempt to sleep, in sleep and after two coughs.
auto unfinished(const native_saves& saves) -> void {
    auto& who = get_avatar();
    {
        rest(at(22_hours + 100_turns));
        who.set_fatigue(100);
        const auto roll = rng_scope{2654435761U};
        avatar_funcs::try_to_sleep(who, 24_hours);
        REQUIRE(who.activity);
        for (auto n = 0; n < 60; ++n) {
            pass_turns(1);
            who.set_moves(100);
            who.activity->do_turn(who);
        }
        REQUIRE_FALSE(who.has_effect(sleep_effect));
        WARN("try_sleep: activity "
             << who.activity->id().str() << " moves_left " << who.activity->moves_left
             << " last_sleep_check " << to_turn<int>(who.last_sleep_check) << " now "
             << to_turn<int>(calendar::turn) << " " << state());
        saves.capture("try_sleep");
    }
    {
        rest(at(0_hours + 100_turns));
        who.set_fatigue(300);
        const auto roll = rng_scope{2654435761U};
        who.fall_asleep();
        who.process_turn();
        who.set_moves(0);
        pass_turns(599);
        WARN("asleep: " << state());
        saves.capture("asleep");
    }
    {
        rest(at(12_hours + 100_turns));
        const auto roll = rng_scope{2654435761U};
        who.cough(true);
        who.cough(true);
        WARN("coughed: recently_coughed turns "
             << to_turns<int>(who.get_effect_dur(coughed)) << " stamina " << who.get_stamina()
             << "/" << who.get_stamina_max() << " " << state());
        saves.capture("coughed");
    }
}

/// Run BN's own needs and sleep rules from fixed states: sleep debt, fatigue, rest on beds, the
/// length of a nap, the calorie limit, and the values that a save must keep.
TEST_CASE_METHOD(native_saves, "rusty_twilight_sleep", "[.][crt_native_sleep]") {
    prepare("CRT Sleeper");
    set_time(at(12_hours));
    use_real_mapgen();
    get_avatar().unset_mutation(trait_id("DEBUG_STORAGE"));
    deprivation(*this);
    tired(*this);
    beds(*this);
    naps();
    warmth();
    calories(*this);
    unfinished(*this);
}

} // namespace
#endif

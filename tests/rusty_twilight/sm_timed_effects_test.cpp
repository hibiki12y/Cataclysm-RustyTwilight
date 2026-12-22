#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "effect.h"
#    include "game.h"
#    include "math/rng_scope.h"
#    include "native_saves.h"
#    include "type_id.h"

#    include <array>
#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

const auto adrenaline = efftype_id("adrenaline");
const auto antitoxin = efftype_id("antitoxin");
const auto badpoison = efftype_id("badpoison");
const auto comedown = efftype_id("adrenaline_comedown");
const auto drunk = efftype_id("drunk");
const auto jetinjector = efftype_id("jetinjector");
const auto lack_sleep = efftype_id("lack_sleep");
const auto meth = efftype_id("meth");
const auto paralyzepoison = efftype_id("paralyzepoison");
const auto poison = efftype_id("poison");
const auto relax_gas = efftype_id("relax_gas");
const auto stimpack = efftype_id("stimpack");

auto midday() -> time_point { return calendar::turn_zero + 12_hours; }
/// Saves at steps of ten minutes from here are never on the turn of a periodic change.
auto usual_start() -> time_point { return midday() + 100_turns; }

/// The sum of all changes to the attributes and to speed.
struct bonus {
    int str = 0;
    int dex = 0;
    int per = 0;
    int intel = 0;
    int speed = 0;
};

auto check_bonus(const bonus& expected) -> void {
    auto& who = get_avatar();
    who.reset();
    CHECK(who.get_str_bonus() == expected.str);
    CHECK(who.get_dex_bonus() == expected.dex);
    CHECK(who.get_per_bonus() == expected.per);
    CHECK(who.get_int_bonus() == expected.intel);
    CHECK(who.get_speed_bonus() == expected.speed);
}

auto check_effect(const efftype_id& id, const time_duration& left, const int intensity) -> void {
    const auto& who = get_avatar();
    CAPTURE(id.str());
    CHECK(who.has_effect(id));
    CHECK(who.get_effect_dur(id) == left);
    CHECK(who.get_effect_int(id) == intensity);
}

auto give(const efftype_id& id, const time_duration& duration, const int level = 0) -> void {
    get_avatar().add_effect(id, duration, bodypart_str_id::NULL_ID(), level);
}

/// Save the world with the attributes that belong to the current effects.
auto record(const native_saves& saves, const std::string& stage) -> void {
    get_avatar().reset();
    saves.capture(stage);
}

/// Remove all effects and needs, so that no case changes the next one, and set the clock.
auto rest(const time_point& now = usual_start()) -> void {
    auto& who = get_avatar();
    calendar::turn = now;
    // The removal of adrenaline starts a comedown, which the second pass removes.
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
    who.set_healthy(0);
    who.set_healthy_mod(0);
    who.set_all_parts_hp_to_max();
    who.set_stamina(who.get_stamina_max());
    who.set_moves(0);
    check_bonus({});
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

/// Take the same effect again. BN adds the durations, up to the limit of the effect. The
/// intensity then comes from the duration, from the level of the dose or from a fixed step.
auto repeat_doses(const native_saves& saves) -> void {
    struct dose {
        time_duration duration;
        int level = 0;
        time_duration left;
        int intensity = 1;
    };
    struct sample {
        std::string stage;
        std::string id;
        std::vector<dose> doses;
        bonus total;
    };
    const auto cases = std::array{
        // Each dose adds one level. -0.34 dexterity for each level is cut off only in the sum.
        sample{.stage = "step",
               .id = "paralyzepoison",
               .doses = {{.duration = 5_minutes, .left = 5_minutes, .intensity = 1},
                         {.duration = 5_minutes, .left = 10_minutes, .intensity = 2},
                         {.duration = 5_minutes, .left = 15_minutes, .intensity = 3}},
               .total = {.dex = -1, .speed = -15}},
        // Each dose adds two levels, and the duration stops at 10 minutes.
        sample{.stage = "double",
               .id = "dazed",
               .doses = {{.duration = 4_minutes, .left = 4_minutes, .intensity = 1},
                         {.duration = 4_minutes, .left = 8_minutes, .intensity = 3},
                         {.duration = 4_minutes, .left = 10_minutes, .intensity = 5}},
               .total = {.dex = -2, .per = -5, .speed = -12}},
        // A dose with a level sets that level, also when it is lower.
        sample{.stage = "level",
               .id = "paralyzepoison",
               .doses = {{.duration = 5_minutes, .level = 8, .left = 5_minutes, .intensity = 8},
                         {.duration = 5_minutes, .level = 3, .left = 10_minutes, .intensity = 3},
                         {.duration = 5_minutes, .left = 15_minutes, .intensity = 4}},
               .total = {.dex = -1, .speed = -20}},
        sample{.stage = "highest",
               .id = "paralyzepoison",
               .doses = {{.duration = 2_minutes, .level = 19, .left = 2_minutes, .intensity = 19},
                         {.duration = 2_minutes, .left = 4_minutes, .intensity = 20},
                         {.duration = 40_minutes, .left = 30_minutes, .intensity = 20}},
               .total = {.dex = -6, .speed = -100}},
        // An effect without levels only gets longer.
        sample{.stage = "longest",
               .id = "relax_gas",
               .doses = {{.duration = 20_minutes, .left = 20_minutes, .intensity = 1},
                         {.duration = 20_minutes, .left = 30_minutes, .intensity = 1}},
               .total = {.str = -3, .dex = -3, .per = -4, .intel = -2}},
        // Only 20% of a further shock counts, and the fraction of a turn is lost.
        sample{.stage = "percent",
               .id = "zapped",
               .doses = {{.duration = 1_turns, .left = 1_turns, .intensity = 1},
                         {.duration = 2_turns, .left = 1_turns, .intensity = 1},
                         {.duration = 5_turns, .left = 2_turns, .intensity = 1}},
               .total = {.dex = -100, .speed = -1000}},
        // One level for each 100 minutes.
        sample{.stage = "drinks",
               .id = "drunk",
               .doses = {{.duration = 90_minutes, .left = 90_minutes, .intensity = 1},
                         {.duration = 90_minutes, .left = 180_minutes, .intensity = 2}},
               .total = {.dex = -1, .per = -1, .intel = -1}}};
    for (const auto& row : cases) {
        CAPTURE(row.stage);
        rest();
        for (auto i = size_t{0}; i < row.doses.size(); ++i) {
            const auto& next = row.doses[i];
            CAPTURE(i);
            give(efftype_id(row.id), next.duration, next.level);
            check_effect(efftype_id(row.id), next.left, next.intensity);
            if (i == 0) { record(saves, row.stage + "_first"); }
        }
        check_bonus(row.total);
        record(saves, row.stage + "_last");
    }
    // Only a new effect gives its immediate amount of painkiller, not the second drink.
    CHECK(get_avatar().get_painkiller() == 3);
}

/// Each body part has its own entry, and a hand counts as its arm. All entries add up.
auto separate_parts(const native_saves& saves) -> void {
    auto& who = get_avatar();
    const auto arm = bodypart_str_id("arm_l");
    const auto hand = bodypart_str_id("hand_l");
    const auto torso = bodypart_str_id("torso");
    rest();
    who.add_effect(poison, 5_minutes, hand);
    CHECK_FALSE(who.has_effect(poison, hand));
    CHECK(who.get_effect_dur(poison, arm) == 5_minutes);
    check_bonus({.str = -2, .dex = -1, .per = -2});
    record(saves, "parts_one");
    who.add_effect(poison, 5_minutes, arm);
    who.add_effect(poison, 5_minutes, torso);
    CHECK(who.get_effect_dur(poison, arm) == 10_minutes);
    CHECK(who.get_effect_dur(poison, torso) == 5_minutes);
    check_bonus({.str = -4, .dex = -2, .per = -4});
    record(saves, "parts_two");
}

/// A trait or another effect weakens a poison, but does not change its duration or intensity.
auto resistance(const native_saves& saves) -> void {
    auto& who = get_avatar();
    const auto trait = trait_id("POISRESIST");
    const auto weakened = bonus{.dex = -2, .per = -1, .speed = -24};
    const auto take_poison = [&]() {
        rest();
        who.add_effect(poison, 5_minutes, bodypart_str_id("torso"));
        give(paralyzepoison, 5_minutes, 8);
    };
    take_poison();
    check_bonus({.str = -2, .dex = -3, .per = -2, .speed = -40});
    record(saves, "resist_none");
    REQUIRE_FALSE(who.has_trait(trait));
    who.set_mutation(trait);
    take_poison();
    check_effect(paralyzepoison, 5_minutes, 8);
    check_bonus(weakened);
    record(saves, "resist_trait");
    who.unset_mutation(trait);
    REQUIRE_FALSE(who.has_trait(trait));
    take_poison();
    give(antitoxin, 5_minutes);
    check_effect(paralyzepoison, 5_minutes, 8);
    check_bonus(weakened);
    record(saves, "resist_effect");
}

/// Save one survivor with five effects every ten minutes until all of them have ended.
/// Every 10 minutes of the clock the paralysis loses a level. The end of the antitoxin makes the
/// paralysis stronger again. The drink keeps the painkiller at 3, and then it falls by one
/// every 5 minutes. No effect here depends on a random draw.
auto long_course(const native_saves& saves) -> void {
    struct row {
        efftype_id id;
        time_duration duration;
        int level;
    };
    const auto effects = std::array{
        row{.id = paralyzepoison, .duration = 25_minutes, .level = 8},
        row{.id = antitoxin, .duration = 15_minutes, .level = 1},
        row{.id = relax_gas, .duration = 26_minutes, .level = 1},
        row{.id = lack_sleep, .duration = 45_minutes, .level = 1},
        row{.id = drunk, .duration = 35_minutes, .level = 1}};
    struct sample {
        int paralysis;
        int painkiller;
        bonus total;
    };
    const auto samples = std::array{
        sample{.paralysis = 8,
               .painkiller = 3,
               .total = {.str = -3, .dex = -5, .per = -6, .intel = -4, .speed = -29}},
        sample{.paralysis = 7,
               .painkiller = 3,
               .total = {.str = -3, .dex = -5, .per = -6, .intel = -4, .speed = -26}},
        sample{.paralysis = 6,
               .painkiller = 3,
               .total = {.str = -3, .dex = -6, .per = -6, .intel = -4, .speed = -35}},
        sample{.paralysis = 0,
               .painkiller = 3,
               .total = {.str = 0, .dex = -1, .per = -2, .intel = -2, .speed = -5}},
        sample{.paralysis = 0,
               .painkiller = 2,
               .total = {.str = -1, .dex = -1, .per = -2, .intel = -2, .speed = -5}},
        sample{.paralysis = 0, .painkiller = 0, .total = {}}};
    auto& who = get_avatar();
    rest();
    record(saves, "rested");
    for (const auto& e : effects) { give(e.id, e.duration, e.level); }
    for (auto i = size_t{0}; i < samples.size(); ++i) {
        const auto age = 10_minutes * static_cast<int>(i);
        CAPTURE(i);
        if (i > 0) { pass_turns(600); }
        for (const auto& e : effects) {
            if (e.duration > age) {
                check_effect(e.id, e.duration - age,
                             e.id == paralyzepoison ? samples[i].paralysis : 1);
            } else {
                CHECK_FALSE(who.has_effect(e.id));
            }
        }
        CHECK(who.get_painkiller() == samples[i].painkiller);
        CHECK(who.get_pain() == 0);
        check_bonus(samples[i].total);
        record(saves, "course_" + std::to_string(i) + "0");
    }
}

/// The level falls on the clock, not after a time since the dose. It does not fall while the
/// duration is still at its limit.
auto full_timer(const native_saves& saves) -> void {
    rest(midday() - 1_turns);
    give(paralyzepoison, 30_minutes, 5);
    record(saves, "limit_before");
    pass_turns(1);
    check_effect(paralyzepoison, 30_minutes - 1_turns, 5);
    record(saves, "limit_after");
    rest(midday() - 1_turns);
    give(paralyzepoison, 30_minutes - 1_turns, 5);
    record(saves, "below_before");
    pass_turns(1);
    check_effect(paralyzepoison, 30_minutes - 2_turns, 4);
    record(saves, "below_after");
}

/// The first level of a stimpack is a penalty. The second one starts at 50 seconds.
auto stimulant(const native_saves& saves) -> void {
    const auto weak = bonus{.dex = -2, .per = -1, .intel = -2, .speed = -5};
    const auto strong = bonus{.str = 1, .dex = 2, .per = 3, .intel = -3, .speed = 10};
    rest();
    give(stimpack, 40_turns);
    check_effect(stimpack, 40_turns, 1);
    check_bonus(weak);
    record(saves, "stim_one");
    give(stimpack, 40_turns);
    check_effect(stimpack, 80_turns, 2);
    check_bonus(strong);
    record(saves, "stim_two");
    pass_turns(30);
    check_effect(stimpack, 50_turns, 2);
    check_bonus(strong);
    pass_turns(1);
    check_effect(stimpack, 49_turns, 1);
    check_bonus(weak);
    record(saves, "stim_fade");
    pass_turns(50);
    CHECK_FALSE(get_avatar().has_effect(stimpack));
    check_bonus({});
    record(saves, "stim_over");
}

/// An effect acts for one more turn at duration 0. The end of adrenaline then starts a comedown
/// of one minute, also when something removes the adrenaline early. A second comedown adds its
/// time to the first one.
auto follow_up(const native_saves& saves) -> void {
    auto& who = get_avatar();
    const auto rush = bonus{.str = 2, .dex = 2, .per = 1, .intel = -8, .speed = 20};
    const auto crash = bonus{.str = -2, .dex = -2, .per = -1, .intel = -1, .speed = -10};
    rest();
    give(adrenaline, 3_minutes);
    give(adrenaline, 3_minutes);
    check_effect(adrenaline, 5_minutes, 1);
    check_bonus(rush);
    record(saves, "rush_on");
    pass_turns(300);
    check_effect(adrenaline, 0_turns, 1);
    CHECK_FALSE(who.has_effect(comedown));
    check_bonus(rush);
    record(saves, "rush_zero");
    pass_turns(1);
    CHECK_FALSE(who.has_effect(adrenaline));
    check_effect(comedown, 1_minutes, 1);
    check_bonus(crash);
    record(saves, "rush_crash");
    pass_turns(30);
    give(adrenaline, 10_turns);
    check_effect(comedown, 30_turns, 1);
    check_bonus({.intel = -9, .speed = 10});
    record(saves, "rush_again");
    pass_turns(11);
    CHECK_FALSE(who.has_effect(adrenaline));
    check_effect(comedown, 79_turns, 1);
    check_bonus(crash);
    record(saves, "rush_longer");
    pass_turns(80);
    CHECK_FALSE(who.has_effect(comedown));
    check_bonus({});
    record(saves, "rush_over");

    rest();
    give(adrenaline, 3_minutes);
    record(saves, "rush_cut_before");
    who.remove_effect(adrenaline);
    CHECK_FALSE(who.has_effect(comedown));
    pass_turns(1);
    CHECK_FALSE(who.has_effect(adrenaline));
    check_effect(comedown, 1_minutes, 1);
    check_bonus(crash);
    record(saves, "rush_cut_after");
}

/// A jet injector removes poison on the next turn and blocks new poison while it lasts.
auto antidote(const native_saves& saves) -> void {
    auto& who = get_avatar();
    const auto torso = bodypart_str_id("torso");
    rest();
    who.add_effect(badpoison, 10_minutes, torso);
    give(jetinjector, 40_turns);
    check_effect(jetinjector, 40_turns, 1);
    CHECK(who.get_effect_dur(badpoison, torso) == 10_minutes);
    check_bonus({.str = -4, .dex = -4, .per = -4, .intel = -1, .speed = -10});
    record(saves, "antidote_before");
    pass_turns(1);
    // The poison can hurt once more on this turn.
    who.set_pain(0);
    who.set_all_parts_hp_to_max();
    CHECK_FALSE(who.has_effect(badpoison));
    who.add_effect(badpoison, 10_minutes, torso);
    CHECK_FALSE(who.has_effect(badpoison));
    check_effect(jetinjector, 39_turns, 1);
    check_bonus({.str = -1, .dex = -2, .per = -2, .intel = -1});
    record(saves, "antidote_after");
    pass_turns(40);
    CHECK_FALSE(who.has_effect(jetinjector));
    who.add_effect(badpoison, 10_minutes, torso);
    CHECK(who.get_effect_dur(badpoison, torso) == 10_minutes);
    check_bonus({.str = -3, .dex = -2, .per = -2, .speed = -10});
    record(saves, "antidote_over");
}

/// Meth lowers the health target every 12 minutes and health every 2 hours of the clock. Noon is
/// on both, and also on the half hour in which health moves to its target and the target falls.
auto health_target(const native_saves& saves) -> void {
    auto& who = get_avatar();
    const auto high = bonus{.per = 1, .speed = 5};
    const auto check_health = [&](const double health, const double target) {
        CHECK(who.get_healthy() == Approx(health).margin(0.001));
        CHECK(who.get_healthy_mod() == Approx(target).margin(0.001));
    };
    rest(midday() - 100_turns);
    who.set_healthy(10);
    who.set_healthy_mod(20);
    give(meth, 15_minutes);
    check_effect(meth, 15_minutes, 1);
    check_health(10, 20);
    check_bonus(high);
    record(saves, "health_00");
    pass_turns(600);
    check_effect(meth, 5_minutes, 1);
    // 10 + (20 - 10) * 0.0029 - 1 and 20 * 0.9955 - 1.
    check_health(9.029, 18.91);
    check_bonus(high);
    record(saves, "health_10");
    pass_turns(600);
    CHECK_FALSE(who.has_effect(meth));
    check_health(9.029, 17.91);
    check_bonus({});
    record(saves, "health_20");
}

/// Give a survivor timed effects with the real Creature::add_effect, pass turns and compare the
/// durations, the intensities and the changes to the attributes and to speed. Each case saves
/// the world before and after, so CRT can import a state, continue it and get the same numbers.
/// Pain, stamina and needs use random draws. No check depends on them, and the seed is fixed.
TEST_CASE_METHOD(native_saves, "rusty_twilight_timed_effects", "[.][crt_native_timed_effects]") {
    prepare("CRT Doses");
    set_time(midday());
    use_real_mapgen();
    get_avatar().unset_mutation(trait_id("DEBUG_STORAGE"));
    const auto roll = rng_scope{2654435761U};
    long_course(*this);
    repeat_doses(*this);
    separate_parts(*this);
    resistance(*this);
    full_timer(*this);
    stimulant(*this);
    follow_up(*this);
    antidote(*this);
    health_target(*this);
}

} // namespace
#endif

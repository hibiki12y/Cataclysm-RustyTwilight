#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "addiction.h"
#    include "avatar.h"
#    include "calendar.h"
#    include "game.h"
#    include "item.h"
#    include "item_factory.h"
#    include "itype.h"
#    include "math/rng_scope.h"
#    include "morale.h"
#    include "native_saves.h"
#    include "type_id.h"

#    include <algorithm>
#    include <map>
#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

const auto kinds = std::vector<std::string>{
    "caffeine", "alcohol", "sleeping pill", "opiate",    "amphetamine", "nicotine", "cocaine",
    "crack",    "mutagen", "diazepam",      "marloss_r", "marloss_b",   "marloss_y"};

auto midday() -> time_point { return calendar::turn_zero + 100_days + 12_hours; }

auto seconds(const time_duration& t) -> int { return to_seconds<int>(t); }

auto describe() -> std::string {
    auto text = std::string{};
    for (const auto& a : get_avatar().addictions) {
        text += "[" + a.type.str() + " intensity " + std::to_string(a.intensity) + " sated "
              + std::to_string(seconds(a.sated)) + " s] ";
    }
    return text.empty() ? "none" : text;
}

/// How often one dose of each strength starts an addiction.
auto acquisition() -> void {
    auto& who = get_avatar();
    for (const auto strength : {0, 1, 5, 10, 20, 50, 100, 101}) {
        auto got = 0;
        const auto trials = 20000;
        for (auto i = 0; i < trials; ++i) {
            who.addictions.clear();
            who.add_addiction(addiction_type_id("caffeine"), strength);
            got += who.addictions.empty() ? 0 : 1;
        }
        WARN("new addiction strength " << strength << " got " << got << "/" << trials);
    }
    who.addictions.clear();
}

/// The sated time and the intensity gain of a repeated dose, with and without the two traits.
auto doses() -> void {
    auto& who = get_avatar();
    for (const auto* trait : {"", "ADDICTIVE", "NONADDICTIVE"}) {
        if (*trait) { who.set_mutation(trait_id(trait)); }
        who.reset();
        for (const auto* kind : {"caffeine", "nicotine"}) {
            const auto id = addiction_type_id(kind);
            who.addictions.clear();
            for (auto i = 0; i < 2000 && who.addictions.empty(); ++i) { who.add_addiction(id, 50); }
            REQUIRE(who.addictions.size() == 1);
            WARN(trait << " " << kind << " sated_time " << seconds(id->sated_time) << " new "
                       << describe());
            for (const auto before : {-3600, 0, 300, 599, 600, 3600}) {
                who.addictions = {addiction(id, 3)};
                who.addictions.front().sated = 1_seconds * before;
                who.add_addiction(id, 0);
                WARN(trait << " " << kind << " sated " << before << " then dose " << describe());
            }
            for (const auto intensity : {1, 3, 5, 10, 19, 20}) {
                for (const auto strength : {3, 10, 20, 50}) {
                    auto gained = 0;
                    for (auto i = 0; i < 4000; ++i) {
                        who.addictions = {addiction(id, intensity)};
                        who.add_addiction(id, strength);
                        gained += who.addictions.front().intensity - intensity;
                    }
                    WARN(trait << " " << kind << " intensity " << intensity << " strength "
                               << strength << " gained " << gained << "/4000");
                }
            }
        }
        // The rate at which new addictions start, which the traits also change.
        for (const auto strength : {10, 50}) {
            auto got = 0;
            for (auto i = 0; i < 20000; ++i) {
                who.addictions.clear();
                who.add_addiction(addiction_type_id("caffeine"), strength);
                got += who.addictions.empty() ? 0 : 1;
            }
            WARN(trait << " new strength " << strength << " got " << got << "/20000");
        }
        if (*trait) { who.unset_mutation(trait_id(trait)); }
    }
    who.addictions.clear();
    who.reset();
}

/// The turns on which each level is lost, with no further dose. The times come from
/// Character::suffer, with only one addiction and no withdrawal random draw that changes them
/// except for the sleeping pill, which can stretch its own time.
auto recovery() -> void {
    auto& who = get_avatar();
    for (const auto* kind : {"caffeine", "nicotine", "sleeping pill"}) {
        for (const auto start : {1, 2, 3, 5}) {
            who.addictions = {addiction(addiction_type_id(kind), start)};
            who.addictions.front().sated = 0_turns;
            calendar::turn = midday();
            auto level = start;
            auto text = std::string{};
            auto turn = 0;
            while (!who.addictions.empty() && turn < 400000) {
                ++turn;
                calendar::turn += 1_turns;
                who.suffer();
                who.set_moves(0);
                const auto now = who.addictions.empty() ? 0 : who.addictions.front().intensity;
                if (now != level) {
                    text += std::to_string(level) + "->" + std::to_string(now) + " at turn "
                          + std::to_string(turn) + "; ";
                    level = now;
                }
            }
            WARN("recovery " << kind << " from " << start << " sated 0: " << text);
            who.set_all_parts_hp_to_max();
        }
    }
    who.addictions.clear();
    who.clear_morale();
    who.clear_effects();
    calendar::turn = midday();
}

/// The attribute changes of each withdrawal, and the largest craving morale that it gives.
auto withdrawal() -> void {
    auto& who = get_avatar();
    for (const auto& kind : kinds) {
        for (const auto intensity : {2, 3, 10, 20}) {
            who.addictions.clear();
            who.clear_morale();
            who.clear_effects();
            who.set_pain(0);
            who.set_painkiller(0);
            who.set_stim(0);
            who.set_healthy_mod(0);
            who.reset();
            const auto str = who.get_str_bonus();
            const auto dex = who.get_dex_bonus();
            const auto per = who.get_per_bonus();
            const auto intel = who.get_int_bonus();
            auto add = addiction(addiction_type_id(kind), intensity);
            add.sated = 0_turns;
            calendar::turn = midday() + 1_turns;
            process_withdrawal_tick(who, add);
            WARN("withdrawal " << kind << " " << intensity << " one tick str "
                               << who.get_str_bonus() - str << " dex " << who.get_dex_bonus() - dex
                               << " per " << who.get_per_bonus() - per << " int "
                               << who.get_int_bonus() - intel << " pain " << who.get_pain()
                               << " sated after " << seconds(add.sated));
            const auto craving = addiction_craving(add.type);
            if (intensity < 3 || craving == morale_type()) { continue; }
            auto first = 0;
            for (auto i = 1; i <= 400000 && first == 0; ++i) {
                calendar::turn = midday() + 1_turns * i;
                process_withdrawal_tick(who, add);
                add.sated = 0_turns;
                if (who.has_morale(craving)) { first = i; }
            }
            WARN("craving " << kind << " " << intensity << " morale " << who.get_morale_level()
                            << " first after " << first << " ticks");
        }
    }
    who.addictions.clear();
    who.clear_morale();
    who.clear_effects();
    who.set_pain(0);
    who.set_stim(0);
    who.set_healthy_mod(0);
    who.set_moves(0);
    who.reset();
    calendar::turn = midday();
}

/// The core comestibles that can cause an addiction.
auto foods() -> void {
    auto counts = std::map<std::string, int>{};
    auto positive = std::map<std::string, std::string>{};
    auto total = 0;
    auto with_potential = 0;
    for (const auto* type : item_controller->all()) {
        if (!type->comestible || type->comestible->add.is_empty()) { continue; }
        ++total;
        if (type->comestible->addict <= 0) { continue; }
        ++with_potential;
        const auto kind = type->comestible->add.str();
        ++counts[kind];
        positive[kind] +=
            type->get_id().str() + ":" + std::to_string(type->comestible->addict) + " ";
    }
    WARN("comestibles with a type " << total << " with potential above 0 " << with_potential);
    for (const auto& [kind, count] : counts) {
        WARN(kind << " " << count << ": " << positive[kind]);
    }
}

auto report(const std::string& stage) -> void {
    auto& who = get_avatar();
    who.reset();
    WARN(stage << " turn " << to_turn<int>(calendar::turn) << " " << describe() << " str "
               << who.get_str_bonus() << " dex " << who.get_dex_bonus() << " per "
               << who.get_per_bonus() << " int " << who.get_int_bonus() << " speed "
               << who.get_speed_bonus() << " morale " << who.get_morale_level() << " stim "
               << who.get_stim() << " pain " << who.get_pain());
}

/// Measure how BN starts, deepens, shows and loses addictions. The saves hold a survivor with
/// several addictions of different intensity and remaining time, and the same survivor after one
/// more day of Character::suffer, so CRT can continue the imported list. A pinned seed fixes the
/// frequencies.
TEST_CASE_METHOD(native_saves, "rusty_twilight_sm_addiction", "[.][crt_native_sm_addiction]") {
    prepare("CRT Craving");
    set_time(midday());
    use_real_mapgen();
    auto& who = get_avatar();
    who.unset_mutation(trait_id("DEBUG_STORAGE"));
    const auto roll = rng_scope{2654435761U};
    foods();
    acquisition();
    doses();
    withdrawal();
    recovery();

    const auto put =
        [&](const std::string& kind, const int intensity, const int sated, const int timer) {
            auto add = addiction(addiction_type_id(kind), intensity);
            add.sated = 1_seconds * sated;
            add.withdrawal_timer = 1_seconds * timer;
            who.addictions.push_back(add);
        };
    put("caffeine", 3, 1800, 0);
    put("nicotine", 8, 0, 0);
    put("alcohol", 5, -7200, 0);
    put("opiate", 2, -20000, 0);
    put("cocaine", 12, 3600, 0);
    put("amphetamine", 1, 600, 0);
    report("addicted");
    capture("addicted");
    for (auto turn = 0; turn < 86400; ++turn) {
        calendar::turn += 1_turns;
        who.suffer();
        who.set_moves(0);
    }
    report("day_later");
    who.set_all_parts_hp_to_max();
    capture("day_later");
}

} // namespace
#endif

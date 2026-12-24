#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "../options_helpers.h"
#    include "avatar.h"
#    include "calendar.h"
#    include "effect.h"
#    include "game.h"
#    include "item.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "mutation.h"
#    include "native_saves.h"
#    include "options.h"
#    include "type_id.h"

#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

auto midday() -> time_point { return calendar::turn_zero + 100_days + 12_hours; }

auto hp_sum() -> int {
    auto sum = 0;
    for (const auto& bp : get_avatar().get_all_body_parts()) {
        sum += get_avatar().get_part_hp_cur(bp);
    }
    return sum;
}

auto room(const native_saves& saves, const std::string& name) -> void {
    disable_mapgen = true;
    saves.prepare(name);
    set_time(midday());
    use_real_mapgen();
    get_avatar().unset_mutation(trait_id("DEBUG_STORAGE"));
}

auto badge_total(std::string* list = nullptr) -> int {
    auto total = 0;
    for (auto* it : get_avatar().inv_dump()) {
        if (it->typeId() != itype_id("rad_badge")) { continue; }
        total += it->irradiation;
        if (list) { *list += std::to_string(it->irradiation) + " "; }
    }
    return total;
}

/// Attribute and speed changes that each amount of absorbed radiation gives.
auto penalties() -> void {
    auto& who = get_avatar();
    for (const auto rad : {0, 1, 10, 11, 50, 100, 200, 500, 1000, 2000}) {
        who.set_rad(rad);
        who.reset();
        WARN("rad " << rad << " str " << who.get_str_bonus() << " dex " << who.get_dex_bonus()
                    << " per " << who.get_per_bonus() << " int " << who.get_int_bonus() << " speed "
                    << who.get_speed_bonus() << " irradiated intensity "
                    << who.get_effect_int(efftype_id("irradiated")));
    }
    who.set_rad(0);
    who.reset();
}

/// Mean absorbed radiation of many exposures of 10 rad, with each protection.
auto absorption() -> void {
    auto& who = get_avatar();
    const auto trials = 20000;
    const auto measure = [&](const std::string& label, const float rads) {
        who.set_rad(0);
        auto badge = item::spawn("rad_badge", calendar::turn);
        auto& held = who.i_add(std::move(badge), false);
        auto absorbed = 0;
        auto positive = 0;
        for (auto i = 0; i < trials; ++i) {
            who.set_rad(0);
            positive += who.irradiate(rads) ? 1 : 0;
            absorbed += who.get_rad();
        }
        WARN(label << " irradiate(" << rads << ") mean survivor " << double(absorbed) / trials
                   << " mean badge " << double(held.irradiation) / trials << " returned true "
                   << positive);
        held.detach();
        who.set_rad(0);
    };
    measure("plain", 10.0f);
    measure("fraction", 0.5f);
    who.add_effect(efftype_id("iodine"), 2_hours);
    measure("iodine", 10.0f);
    for (const auto* id : {"RADIOACTIVE1", "RADIOACTIVE2", "RADIOACTIVE3"}) {
        who.set_mutation(trait_id(id));
        measure(std::string("iodine ") + id, 10.0f);
        who.unset_mutation(trait_id(id));
    }
    who.remove_effect(efftype_id("iodine"));
    for (const auto* id : {"hazmat_suit", "cleansuit", "anbc_suit"}) {
        auto suit = item::spawn(id, calendar::turn);
        WARN(id << " RAD_PROOF " << suit->has_flag(flag_id("RAD_PROOF")) << " RAD_RESIST "
                << suit->has_flag(flag_id("RAD_RESIST")));
        const auto proof = suit->has_flag(flag_id("RAD_PROOF"));
        const auto resist = suit->has_flag(flag_id("RAD_RESIST"));
        if (!proof && !resist) { continue; }
        who.worn.clear();
        REQUIRE_FALSE(who.wear_item(std::move(suit), false));
        measure(id, 10.0f);
        who.worn.clear();
    }
}

/// Call Character::suffer on many turns of one kind, each time with the same amount of
/// radiation, and count what it does.
auto periodic(const std::string& label, const int rad, const int offset, const int trials) -> void {
    auto& who = get_avatar();
    auto hurts = 0;
    auto lost = 0;
    auto heals = 0;
    auto changes = std::map<int, int>{};
    for (auto i = 0; i < trials; ++i) {
        calendar::turn = calendar::turn_zero + 1_turns * (3600 * (i % 24 + 2400) + offset);
        who.set_all_parts_hp_to_max();
        if (label == "radiogenic") {
            for (const auto& bp : who.get_all_body_parts()) { who.set_part_hp_cur(bp, 10); }
        }
        who.set_rad(rad);
        who.set_moves(0);
        const auto before = hp_sum();
        who.suffer();
        const auto delta = hp_sum() - before;
        if (delta < 0) {
            ++hurts;
            lost = -delta;
        }
        if (delta > 0) {
            ++heals;
            lost = delta;
        }
        changes[who.get_rad() - rad]++;
        who.clear_effects();
    }
    auto text = std::string{};
    for (const auto& [change, count] : changes) {
        text += std::to_string(change) + ":" + std::to_string(count) + " ";
    }
    WARN(label << " rad " << rad << " turn%3600=" << offset << " trials " << trials << " hurt "
               << hurts << " healed " << heals << " hp total change " << lost << " rad changes "
               << text);
    who.set_rad(0);
    who.set_all_parts_hp_to_max();
    calendar::turn = midday();
}

auto report(const std::string& stage) -> void {
    auto& who = get_avatar();
    who.reset();
    auto badges = std::string{};
    badge_total(&badges);
    auto traits = std::string{};
    for (const auto& t : who.get_mutations()) { traits += t.str() + " "; }
    WARN(stage << " turn " << to_turn<int>(calendar::turn) << " rad " << who.get_rad() << " hp "
               << hp_sum() << " healthy " << who.get_healthy() << " mod " << who.get_healthy_mod()
               << " str " << who.get_str_bonus() << " dex " << who.get_dex_bonus() << " per "
               << who.get_per_bonus() << " int " << who.get_int_bonus() << " speed "
               << who.get_speed_bonus() << " badges " << badges << "traits " << traits);
}

auto pass_turns(const int turns) -> void {
    auto& who = get_avatar();
    for (auto turn = 0; turn < turns; ++turn) {
        calendar::turn += 1_turns;
        who.update_body();
        who.process_turn();
        who.set_moves(0);
    }
}

/// Measure radiation sickness of BN: attribute penalties, absorption with iodine and suits, the
/// damage, vomiting and RADIOGENIC healing on their periods, the health target, and badges. The
/// saves hold survivors who start at 100, 200 and 500 and live for six hours, one with badges of
/// every color, and one on a radioactive tile. Frequencies come from a pinned seed.
TEST_CASE_METHOD(native_saves, "rusty_twilight_sm_radiation", "[.][crt_native_sm_radiation]") {
    room(*this, "CRT Dosimeter");
    const auto roll = rng_scope{2654435761U};
    auto& who = get_avatar();
    WARN("RAD_MUTATION default " << get_option<bool>("RAD_MUTATION"));
    penalties();
    absorption();
    // 600 is a ten-minute turn, 900 a quarter hour, 1800 a half hour.
    for (const auto rad : {100, 200, 201, 300, 500, 1000}) {
        periodic("ten_minutes", rad, 600, 4000);
    }
    {
        const auto off = override_option("RAD_MUTATION", "false");
        for (const auto rad : {50, 51, 100, 500, 2000, 2500}) {
            periodic("quarter_no_mutation", rad, 900, 4000);
        }
    }
    {
        const auto on = override_option("RAD_MUTATION", "true");
        for (const auto rad : {100, 500, 2000}) { periodic("quarter_mutation", rad, 900, 2000); }
        room(*this, "CRT Dosimeter");
    }
    {
        const auto off = override_option("RAD_MUTATION", "false");
        who.set_mutation(trait_id("RADIOGENIC"));
        for (const auto rad : {50, 100, 200}) { periodic("radiogenic", rad, 1800, 2000); }
        who.unset_mutation(trait_id("RADIOGENIC"));
    }
    for (const auto rad : {50, 100, 150, 250, 500}) {
        calendar::turn = midday() + 1_turns;
        who.set_rad(rad);
        who.set_healthy_mod(150);
        who.suffer();
        WARN("healthy_mod 150 at rad " << rad << " becomes " << who.get_healthy_mod());
    }

    for (const auto rad : {100, 200, 500}) {
        room(*this, "CRT Dosimeter");
        who.i_add(item::spawn("rad_badge", calendar::turn), false);
        who.set_rad(rad);
        const auto stem = "rad" + std::to_string(rad);
        report(stem + "_start");
        capture(stem + "_start");
        auto passed = 0;
        for (const auto hours : {1, 3, 6}) {
            pass_turns(3600 * (hours - passed));
            passed = hours;
            const auto stage = stem + "_h" + std::to_string(hours);
            report(stage);
            capture(stage);
        }
    }

    room(*this, "CRT Badges");
    for (const auto dose : {0, 30, 31, 60, 61, 120, 121, 240, 241, 500, 501}) {
        auto badge = item::spawn("rad_badge", calendar::turn);
        badge->irradiation = dose;
        WARN("badge " << dose << " is " << rad_badge_color(dose));
        who.i_add(std::move(badge), false);
    }
    who.add_effect(efftype_id("iodine"), 7200_turns);
    report("badges");
    capture("badges");

    room(*this, "CRT Fallout");
    who.i_add(item::spawn("rad_badge", calendar::turn), false);
    get_map().set_radiation(who.bub_pos(), 100);
    report("tile_before");
    capture("tile_before");
    pass_turns(600);
    report("tile_after_10min");
    capture("tile_after_10min");
}

} // namespace
#endif

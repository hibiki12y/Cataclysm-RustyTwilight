#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "effect.h"
#    include "game.h"
#    include "item.h"
#    include "math/rng_scope.h"
#    include "native_saves.h"
#    include "type_id.h"

#    include <iostream>
#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// One line with every number that a dose can change.
auto print_drug_state(const std::string& stage) -> void {
    auto& who = get_avatar();
    who.reset();
    std::cout << "MEASURE drug " << stage << " turn " << to_turn<int>(calendar::turn) << " stim "
              << who.get_stim() << " pkill " << who.get_painkiller() << " fatigue "
              << who.get_fatigue() << " health " << who.get_healthy() << " health_mod "
              << who.get_healthy_mod() << " thirst " << who.get_thirst() << " kcal "
              << who.get_stored_kcal() << " stamina " << who.get_stamina() << " speed_bonus "
              << who.get_speed_bonus() << " str " << who.get_str_bonus() << " dex "
              << who.get_dex_bonus() << " per " << who.get_per_bonus() << " int "
              << who.get_int_bonus() << " effects";
    for (const auto& [id, parts] : who.get_effects()) {
        for (const auto& [bp, e] : parts) {
            if (e.is_removed()) { continue; }
            std::cout << " " << id.str() << "(" << to_turns<int>(e.get_duration()) << "s,"
                      << e.get_intensity() << ")";
        }
    }
    std::cout << std::endl;
}

/// Update the survivor in the order of game::do_turn.
auto pass_drug_turns(const int turns) -> void {
    auto& who = get_avatar();
    for (auto turn = 0; turn < turns; ++turn) {
        calendar::turn += 1_turns;
        who.update_body();
        who.process_turn();
        who.process_items();
        who.set_moves(0);
    }
}

/// Give the survivor the same plain body before each scene.
auto fresh_body(const time_point& now) -> void {
    auto& who = get_avatar();
    calendar::turn = now;
    for (auto pass = 0; pass < 2; ++pass) {
        who.clear_effects();
        who.process_effects();
    }
    who.clear_mutations();
    who.clear_morale();
    who.set_pain(0);
    who.set_painkiller(0);
    who.set_stim(0);
    who.set_thirst(0);
    who.set_fatigue(0);
    who.set_healthy(0);
    who.set_healthy_mod(0);
    who.set_stored_kcal(who.max_stored_kcal() / 2);
    who.stomach.empty();
    who.set_all_parts_hp_to_max();
    who.set_stamina(who.get_stamina_max());
    who.inv_clear();
}

/// Take the item as the player does and print the moves that it cost.
auto take(item& dose, const std::string& stage) -> void {
    auto& who = get_avatar();
    who.set_moves(1000);
    const auto name = dose.typeId().str();
    if (dose.is_comestible()) {
        who.consume(dose);
    } else {
        who.invoke_item(&dose);
    }
    std::cout << "MEASURE drug " << stage << " took " << name << " moves "
              << 1000 - who.get_moves() << std::endl;
    print_drug_state(stage);
}

/// Take painkillers, stimulants, alcohol, mood drugs, a stimpack and a
/// cigarette in fixed numbers. Save right after the doses and 1, 3 and 8 hours
/// later, so CRT can import the first save and pass the same time.
TEST_CASE_METHOD(native_saves, "rusty_twilight_sm_drugs", "[.][crt_native_sm_drugs]") {
    prepare("CRT Dose", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& who = get_avatar();
    const auto start = calendar::turn_zero + 12_hours + 100_turns;
    const auto roll = rng_scope{2654435761U};

    const auto later = [&](const std::string& scene) {
        print_drug_state(scene + "_0h");
        capture(scene + "_0h");
        auto done = 0;
        for (const auto hour : {1, 3, 8}) {
            pass_drug_turns((hour - done) * 3600);
            done = hour;
            const auto stage = scene + "_" + std::to_string(hour) + "h";
            print_drug_state(stage);
            REQUIRE_FALSE(who.is_dead_state());
            capture(stage);
        }
    };
    const auto one = [&](const std::string& id, const std::string& stage) {
        take(who.i_add(item::spawn(id)), stage);
    };

    fresh_body(start);
    who.set_pain(60);
    one("oxycodone", "painkiller_oxy1");
    one("oxycodone", "painkiller_oxy2");
    one("aspirin", "painkiller_aspirin");
    later("painkiller");

    fresh_body(start);
    who.set_stamina(who.get_stamina_max() / 2);
    for (auto n = 1; n <= 4; ++n) { one("caffeine", "stimulant_caffeine" + std::to_string(n)); }
    capture("stimulant_caffeine");
    who.i_add(item::spawn("crackpipe"));
    who.i_add(item::spawn("lighter", calendar::turn, 25));
    for (auto n = 1; n <= 3; ++n) { one("crack", "stimulant_crack" + std::to_string(n)); }
    REQUIRE(who.has_effect(efftype_id("cocaine_high")));
    CHECK(who.get_stim() == 120);
    later("stimulant");

    for (const auto* const trait : {"ALCMET", "TOLERANCE", "LIGHTWEIGHT"}) {
        fresh_body(start);
        who.set_mutation(trait_id(trait));
        for (auto n = 1; n <= 5; ++n) { one("vodka", std::string("vodka_") + trait); }
    }
    fresh_body(start);
    for (auto n = 1; n <= 5; ++n) { one("vodka", "vodka_dose" + std::to_string(n)); }
    later("vodka");

    fresh_body(start);
    one("prozac", "pills_prozac1");
    one("prozac", "pills_prozac2");
    one("xanax", "pills_xanax1");
    one("xanax", "pills_xanax2");
    one("inhaler", "pills_inhaler");
    later("pills");

    fresh_body(start);
    who.set_pain(40);
    who.set_fatigue(200);
    who.set_stamina(who.get_stamina_max() / 4);
    REQUIRE_FALSE(who.wear_item(item::spawn("rx11_stimpack"), false));
    item* pack = nullptr;
    who.visit_items([&](item* it) {
        if (it->typeId() == itype_id("rx11_stimpack")) { pack = it; }
        return VisitResponse::NEXT;
    });
    REQUIRE(pack != nullptr);
    print_drug_state("stimpack_before");
    take(*pack, "stimpack_use1");
    std::cout << "MEASURE drug stimpack charges " << pack->charges << std::endl;
    later("rx11_stimpack");

    // A lit cigarette burns as an active item until it leaves a butt.
    fresh_body(start);
    who.i_add(item::spawn("lighter", calendar::turn, 25));
    one("cig", "smoke_lit");
    REQUIRE(who.has_amount(itype_id("cig_lit"), 1));
    capture("smoke_lit");
    auto seconds = 0;
    auto saved_mid = false;
    while (who.has_amount(itype_id("cig_lit"), 1) && seconds < 1200) {
        pass_drug_turns(1);
        ++seconds;
        if (seconds % 30 == 0) { print_drug_state("smoke_" + std::to_string(seconds) + "s"); }
        if (seconds == 120) {
            saved_mid = true;
            capture("smoke_mid");
        }
    }
    CHECK(saved_mid);
    std::cout << "MEASURE drug smoke ends after_s " << seconds << " butts "
              << who.amount_of(itype_id("cig_butt")) << std::endl;
    print_drug_state("smoke_done");
    capture("smoke_done");
}

} // namespace
#endif

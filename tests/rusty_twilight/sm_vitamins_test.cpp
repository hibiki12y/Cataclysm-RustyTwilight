#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "../options_helpers.h"
#    include "avatar.h"
#    include "calendar.h"
#    include "effect.h"
#    include "game.h"
#    include "item.h"
#    include "item/vitamin.h"
#    include "math/rng_scope.h"
#    include "native_saves.h"
#    include "type_id.h"

#    include <iostream>
#    include <string>
#    include <utility>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

const auto vitamin_names = std::vector<std::string>{
    "calcium",        "iron",           "vitA",           "vitB",
    "vitC",           "mutant_toxin",   "bad_food",       "human_flesh_vitamin",
    "meat_allergen",  "veggy_allergen", "wheat_allergen", "egg_allergen",
    "fruit_allergen", "junk_allergen",  "nut_allergen",   "bread_allergen",
    "milk_allergen"};

/// The stored level. vitamin_get gives 0 for vitamins under NO_VITAMINS, a change of 0 does not.
auto stored(const std::string& id) -> int { return get_avatar().vitamin_mod(vitamin_id(id), 0); }

auto put(const std::string& id, const int level) -> void {
    get_avatar().vitamin_mod(vitamin_id(id), level - stored(id), false);
}

auto show(const std::string& stage) -> void {
    auto& who = get_avatar();
    std::cout << "MEASURE vit " << stage << " turn " << to_turn<int>(calendar::turn) << " levels";
    for (const auto& id : vitamin_names) { std::cout << " " << id << "=" << stored(id); }
    std::cout << " effects";
    for (const auto& [id, parts] : who.get_effects()) {
        for (const auto& [bp, e] : parts) {
            if (e.is_removed()) { continue; }
            std::cout << " " << id.str() << "(int " << e.get_intensity() << ", dur "
                      << to_turns<int>(e.get_duration()) << ")";
        }
    }
    std::cout << std::endl;
}

auto plain_body() -> void {
    auto& who = get_avatar();
    who.clear_effects();
    who.process_effects();
    who.clear_mutations();
    for (const auto& id : vitamin_names) { put(id, 0); }
    who.clear_effects();
    who.process_effects();
    who.stomach.empty();
    who.set_thirst(0);
    who.set_fatigue(0);
    who.set_stored_kcal(who.max_stored_kcal() / 2);
    who.set_all_parts_hp_to_max();
}

/// Let the body clock of BN pass, in one call, as for an absent time.
auto pass(const time_duration& duration) -> void {
    calendar::turn += duration;
    get_avatar().update_body(duration);
}

/// Vitamin limits and rates, the stage of every boundary, the daily change, drugs, food, the
/// traits that change them and NO_VITAMINS. Saves deficiency and excess stages for the import.
TEST_CASE_METHOD(native_saves, "rusty_twilight_sm_vitamins", "[.][crt_native_sm_vitamins]") {
    prepare("CRT Vitamins", point(8, 8));
    set_time(calendar::turn_zero + 10_days);
    use_real_mapgen();
    const auto roll = rng_scope{2654435761U};
    auto& who = get_avatar();
    const auto start = calendar::turn_zero + 10_days;
    plain_body();

    for (const auto& id : vitamin_names) {
        const auto& v = vitamin_id(id).obj();
        std::cout << "MEASURE vit def " << id << " min " << v.min() << " max " << v.max()
                  << " rate_s " << to_seconds<int>(v.rate()) << " deficiency '"
                  << v.deficiency().str() << "' excess '" << v.excess().str() << "'" << std::endl;
    }

    // Every level at which the stage of a vitamin changes.
    for (const auto& id : vitamin_names) {
        const auto& v = vitamin_id(id).obj();
        auto last = v.severity(v.min());
        std::cout << "MEASURE vit stages " << id << " at " << v.min() << " stage " << last;
        for (auto level = v.min() + 1; level <= std::max(v.max(), 0); ++level) {
            const auto now = v.severity(level);
            if (now != last) { std::cout << "; from " << level << " stage " << now; }
            last = now;
        }
        std::cout << std::endl;
    }

    // Limits: a change stops at the minimum; a capped gain stops at 0, an uncapped one at max.
    for (const auto* id : {"calcium", "iron", "vitA", "vitB", "vitC", "mutant_toxin"}) {
        put(id, 0);
        const auto low = who.vitamin_mod(vitamin_id(id), -100000, false);
        const auto high = who.vitamin_mod(vitamin_id(id), 200000, false);
        put(id, -100);
        const auto capped = who.vitamin_mod(vitamin_id(id), 500, true);
        std::cout << "MEASURE vit limits " << id << " low " << low << " high " << high
                  << " capped from -100 +500 gives " << capped << std::endl;
    }

    // The top stage of the toxin is used up at once: BN empties the level and starts a mutation.
    for (const auto level : {1000, 1001}) {
        plain_body();
        put("mutant_toxin", level);
        show("toxin set to " + std::to_string(level));
        who.process_effects();
        show("toxin " + std::to_string(level) + " after an effect turn");
    }

    plain_body();
    put("calcium", -5700);
    put("iron", -4800);
    put("vitA", -6000);
    put("vitB", -3000);
    put("vitC", -4500);
    put("mutant_toxin", 600);
    put("bad_food", 25);
    show("levels");
    for (auto n = 0; n < 5; ++n) { who.process_effects(); }
    show("levels after 5 effect turns");
    capture("levels");
    pass(1_days);
    show("levels plus 1 day");
    capture("levels_day");

    // A stage goes away when the level leaves it.
    put("calcium", -4799);
    put("mutant_toxin", 250);
    show("calcium -4799 toxin 250");
    put("calcium", -4800);
    put("mutant_toxin", 251);
    show("calcium -4800 toxin 251");
    put("iron", 3600);
    put("vitA", 3600);
    show("iron 3600 vitA 3600");
    capture("boundaries");

    // Loss over one day and over single ticks, for a plain body and for each rate trait.
    for (const auto* trait : {"", "CARNIVORE"}) {
        plain_body();
        calendar::turn = start;
        if (*trait) { who.set_mutation(trait_id(trait)); }
        for (const auto& id : vitamin_names) {
            const auto rate = to_seconds<int>(who.vitamin_rate(vitamin_id(id)));
            if (rate != to_seconds<int>(vitamin_id(id)->rate())) {
                std::cout << "MEASURE vit trait " << trait << " rate_s " << id << " " << rate
                          << std::endl;
            }
        }
        for (const auto* id : {"calcium", "iron", "vitA", "vitB", "vitC"}) { put(id, -1000); }
        put("mutant_toxin", 500);
        put("bad_food", 20);
        put("human_flesh_vitamin", 100);
        show(std::string("rate before ") + trait);
        pass(1_days);
        show(std::string("rate after 1 day ") + trait);
        put("vitC", -100);
        pass(2_days);
        show(std::string("rate 2 more days from vitC -100 ") + trait);
    }

    // Each drug once from level 0, with the pinned seed, then five times in a row.
    for (const auto* id :
         {"vitamins", "gummy_vitamins", "calcium_tablet", "bonemeal_tablet",
          "flavored_bonemeal_tablet", "inj_vitb", "inj_iron"}) {
        for (const auto* trait : {"", "CARNIVORE"}) {
            plain_body();
            calendar::turn = start;
            if (*trait) { who.set_mutation(trait_id(trait)); }
            who.inv_clear();
            who.i_add(item::spawn("syringe"));
            // Vitamins without an excess limit stop at 0, so start below it to see the amount.
            for (const auto* v : {"calcium", "iron", "vitA", "vitB", "vitC"}) { put(v, -1000); }
            show(std::string("drug ") + id + " before " + trait);
            for (auto n = 1; n <= 3; ++n) {
                auto& dose = who.i_add(item::spawn(id));
                who.set_moves(1000);
                who.consume(dose);
                show(std::string("drug ") + id + " dose " + std::to_string(n) + " " + trait);
            }
        }
    }

    // Food: what BN gives this body, and the levels after digestion.
    const auto foods = std::vector<
        std::string>{"orange", "broccoli", "meat_cooked", "milk", "bread", "apple", "candy"};
    for (const auto* trait :
         {"", "VEGETARIAN", "MEATARIAN", "LACTOSE", "ANTIFRUIT", "ANTIJUNK", "ANTIWHEAT"}) {
        plain_body();
        if (*trait) { who.set_mutation(trait_id(trait)); }
        for (const auto& id : foods) {
            const auto food = item::spawn(id, calendar::turn);
            std::cout << "MEASURE vit food " << id << " trait '" << trait << "' kcal "
                      << who.compute_effective_nutrients(*food).kcal << " vitamins";
            for (const auto& [v, n] : who.compute_effective_nutrients(*food).vitamins) {
                std::cout << " " << v.str() << "=" << n;
            }
            std::cout << std::endl;
        }
    }
    for (const auto* id : {"orange", "broccoli"}) {
        plain_body();
        calendar::turn = start;
        put("vitC", -3000);
        who.inv_clear();
        auto& food = who.i_add(item::spawn(id));
        // A question about wasted food cannot be answered, so leave room for it.
        who.set_thirst(100);
        who.consume(food);
        show(std::string("ate ") + id + " at once");
        for (auto n = 1; n <= 24; ++n) {
            pass(30_minutes);
            show(std::string("ate ") + id + " after " + std::to_string(n * 30) + " min");
        }
    }

    // NO_VITAMINS set in a running game. BN zeroes the food data only when it loads the data.
    plain_body();
    calendar::turn = start;
    const auto option = override_option("NO_VITAMINS", "true");
    put("calcium", -5700);
    put("mutant_toxin", 600);
    show("NO_VITAMINS put calcium -5700 toxin 600");
    std::cout << "MEASURE vit NO_VITAMINS vitamin_get calcium "
              << who.vitamin_get(vitamin_id("calcium")) << " toxin "
              << who.vitamin_get(vitamin_id("mutant_toxin")) << std::endl;
    pass(1_days);
    show("NO_VITAMINS after 1 day");
    auto& tablet = who.i_add(item::spawn("calcium_tablet"));
    who.consume(tablet);
    show("NO_VITAMINS after calcium_tablet");
}

} // namespace
#endif

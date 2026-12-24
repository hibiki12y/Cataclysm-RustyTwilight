#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "consumption.h"
#    include "effect.h"
#    include "game.h"
#    include "item.h"
#    include "math/rng_scope.h"
#    include "morale_types.h"
#    include "native_saves.h"
#    include "type_id.h"

#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

const auto foodpoison = efftype_id("foodpoison");

/// Log the taste of a fresh sample and each food mood of the survivor.
auto tell(const std::string& stage) -> void {
    auto& who = get_avatar();
    for (const auto* const id : {"pizza_meat", "apple", "cookies", "human_cooked"}) {
        const auto sample = item::spawn(id);
        const auto fun = who.fun_for(*sample);
        WARN(stage << " fun_for " << id << " " << fun.first << " max " << fun.second);
    }
    for (const auto* const type :
         {"morale_food_good",
          "morale_food_bad",
          "morale_food_hot",
          "morale_food_very_cold",
          "morale_food_cold",
          "morale_cannibal",
          "morale_vegetarian",
          "morale_meatarian",
          "morale_antijunk",
          "morale_antifruit",
          "morale_antiwheat",
          "morale_no_digest",
          "morale_sweettooth"}) {
        if (who.has_morale(morale_type(type))) {
            WARN(stage << " " << type << " " << who.get_morale(morale_type(type)));
        }
    }
    auto meals = std::string{};
    for (const auto& e : who.consumption_history->elems) {
        meals += e.type_id.str() + "@" + std::to_string(to_turns<int>(calendar::turn - e.time))
                 + " ";
    }
    WARN(
        stage << " meals " << who.consumption_history->elems.size() << " " << meals
              << "healthy_mod " << who.get_healthy_mod() << " stored_kcal "
              << who.get_stored_kcal() << " foodpoison "
              << (who.has_effect(foodpoison)
                      ? to_turns<int>(who.get_effect_dur(foodpoison))
                      : 0));
}

/// Remove hunger, mood and the record of meals, so that no case changes the next one.
auto rest() -> void {
    auto& who = get_avatar();
    who.clear_morale();
    who.clear_effects();
    who.consumption_history->elems.clear();
    who.stomach.empty();
    who.set_thirst(100);
    who.set_healthy(0);
    who.set_healthy_mod(0);
    who.set_stored_kcal(who.max_stored_kcal() / 2);
}

/// Eat one whole portion with the real Character::eat and without any question.
auto meal(const std::string& id, const double rot = 0.0) -> void {
    auto& who = get_avatar();
    auto food = item::spawn(id);
    if (rot > 0.0) { food->set_relative_rot(rot); }
    who.stomach.empty();
    who.set_thirst(100);
    who.set_moves(1000);
    const auto before = who.fun_for(*food);
    const auto done = who.eat(*food, true);
    WARN(
        "eat " << id << " rot " << rot << " taste " << before.first << " max " << before.second
               << " done " << done << " moves " << 1000 - who.get_moves());
    REQUIRE(done);
}

/// Eat meals with the real BN code: boring repeats, an old and a too old meal, foods against a
/// diet trait, human flesh and rotten food. Each case logs taste, mood and the record of meals
/// and saves the world, so that CRT can import the record with the mood.
TEST_CASE_METHOD(native_saves, "rusty_twilight_sm_diet", "[.][crt_native_sm_diet]") {
    prepare("CRT Meals");
    set_time(calendar::turn_zero + 10_days + 12_hours);
    use_real_mapgen();
    auto& who = get_avatar();
    who.unset_mutation(trait_id("DEBUG_STORAGE"));
    const auto roll = rng_scope{2654435761U};
    const auto step = [&](const std::string& stage) {
        tell(stage);
        capture(stage);
    };

    rest();
    step("diet_empty");

    for (const auto* const id :
         {"pizza_meat", "pizza_meat", "pizza_meat", "apple", "apple", "cookies", "cookies"}) {
        meal(id);
        tell(std::string("after ") + id);
    }
    // BN trims the record only at the front, so an old meal behind a newer one stays.
    auto& record = who.consumption_history->elems;
    const auto old_meal = [&](const std::string& id, const time_duration& age) {
        const auto food = item::spawn(id);
        auto event = consumption_event(*food);
        event.time = calendar::turn - age;
        return event;
    };
    record.push_front(old_meal("apple", 47_hours));
    auto after_front = std::next(record.begin());
    record.insert(after_front, old_meal("apple", 49_hours));
    step("diet_bored");

    rest();
    who.set_mutation(trait_id("VEGETARIAN"));
    meal("human_cooked");
    step("diet_vegetarian");
    rest();
    who.unset_mutation(trait_id("VEGETARIAN"));
    who.set_mutation(trait_id("CANNIBAL"));
    meal("human_cooked");
    step("diet_cannibal");
    who.unset_mutation(trait_id("CANNIBAL"));

    rest();
    meal("apple", 1.5);
    step("diet_rotten");
    rest();
    who.set_mutation(trait_id("SAPROPHAGE"));
    meal("apple", 1.5);
    step("diet_saprophage_rotten");
    rest();
    meal("apple");
    step("diet_saprophage_fresh");
    who.unset_mutation(trait_id("SAPROPHAGE"));
}

} // namespace
#endif

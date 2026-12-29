#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "game.h"
#    include "item.h"
#    include "json.h"
#    include "map/map.h"
#    include "native_saves.h"
#    include "player_activity.h"
#    include "recipe.h"
#    include "type_id.h"

#    include <iostream>
#    include <sstream>
#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// Print the craft on the survivor's tile, its progress and the running activity.
auto print_craft(const std::string& stage) -> void {
    auto& who = get_avatar();
    auto& here = get_map();
    std::cout << "MEASURE craft " << stage << " turn " << to_turn<int>(calendar::turn) << " floor";
    for (const auto* const it : here.i_at(who.bub_pos())) {
        std::ostringstream out;
        JsonOut json(out);
        it->serialize(json);
        std::cout << " " << out.str();
    }
    std::cout << std::endl;
    if (who.activity && !who.activity->is_null()) {
        std::ostringstream out;
        JsonOut json(out);
        who.activity->serialize(json);
        std::cout << "MEASURE craft " << stage << " activity " << out.str() << std::endl;
    }
}

/// Craft a pot helmet half way and save the running work, stop and save the
/// paused item on the floor, save it a second time, then finish it. CRT must
/// keep the recipe, the progress and the consumed parts, and make one helmet.
TEST_CASE_METHOD(native_saves, "rusty_twilight_crafting", "[.][crt_native_crafting]") {
    prepare("Mina", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& here = get_map();
    auto& who = get_avatar();
    who.set_stamina(who.get_stamina_max());
    // The test reset gives a mutation with huge storage. Without it the jacket
    // is too small and the unfinished helmet has to lie on the floor.
    who.clear_mutations();
    const auto at = who.bub_pos();
    for (auto n = 0; n < 4; ++n) { here.add_item(at, item::spawn("rag")); }
    here.add_item(at, item::spawn("pot"));
    who.learn_recipe(&recipe_id("pot_helmet").obj());
    who.invalidate_crafting_inventory();
    here.build_map_cache(0);
    who.make_craft(recipe_id("pot_helmet"), 1);
    REQUIRE(who.activity);
    REQUIRE(who.activity->id() == activity_id("ACT_CRAFT"));

    const auto find_craft = [&]() -> item* {
        for (auto* const it : here.i_at(at)) {
            if (it->is_craft()) { return it; }
        }
        return nullptr;
    };
    auto* craft = find_craft();
    who.visit_items([](item* it) {
        if (it->is_craft()) {
            std::cout << "MEASURE craft carried " << it->typeId().str() << std::endl;
        }
        return VisitResponse::NEXT;
    });
    std::cout << "MEASURE craft placed_on_floor " << (craft != nullptr) << std::endl;
    REQUIRE(craft != nullptr);
    auto turns = 0;
    while (craft->get_counter() < 5'000'000 && turns < 600) {
        calendar::turn += 1_turns;
        who.set_moves(100);
        who.activity->do_turn(who);
        ++turns;
    }
    std::cout << "MEASURE craft half turns " << turns << " counter " << craft->get_counter()
              << std::endl;
    who.set_moves(0);
    // Print after the save: writing JSON can give an item its reference number.
    capture("crafting_running");
    print_craft("crafting_running");

    who.cancel_activity();
    // Print after the save: writing JSON can give an item its reference number.
    capture("crafting_queued");
    print_craft("crafting_queued");
    capture("crafting_queued_again");
    print_craft("crafting_queued_again");

    craft = find_craft();
    REQUIRE(craft != nullptr);
    who.set_moves(100);
    who.invoke_item(craft);
    REQUIRE(who.activity);
    REQUIRE(who.activity->id() == activity_id("ACT_CRAFT"));
    print_craft("crafting_resumed");
    auto rest_turns = 0;
    while (who.activity && who.activity->id() == activity_id("ACT_CRAFT") && rest_turns < 600) {
        calendar::turn += 1_turns;
        who.set_moves(100);
        who.activity->do_turn(who);
        ++rest_turns;
    }
    std::cout << "MEASURE craft done turns " << rest_turns << " helmets "
              << who.amount_of(itype_id("pot_helmet")) << std::endl;
    auto on_floor = 0;
    for (const auto* const it : here.i_at(at)) {
        on_floor += it->typeId() == itype_id("pot_helmet");
    }
    CHECK(who.amount_of(itype_id("pot_helmet")) + on_floor == 1);
    CHECK(find_craft() == nullptr);
    who.set_moves(0);
    // Print after the save: writing JSON can give an item its reference number.
    capture("crafting_done");
    print_craft("crafting_done");

    // With more storage the same craft is carried, so BN saves it with the survivor.
    who.set_mutation(trait_id("DEBUG_STORAGE"));
    who.inv_clear();
    here.i_clear(at);
    for (auto n = 0; n < 4; ++n) { here.add_item(at, item::spawn("rag")); }
    here.add_item(at, item::spawn("pot"));
    who.invalidate_crafting_inventory();
    who.make_craft(recipe_id("pot_helmet"), 1);
    REQUIRE(who.activity);
    REQUIRE(who.activity->id() == activity_id("ACT_CRAFT"));
    REQUIRE(find_craft() == nullptr);
    for (auto n = 0; n < 60; ++n) {
        calendar::turn += 1_turns;
        who.set_moves(100);
        who.activity->do_turn(who);
    }
    who.set_moves(0);
    const auto held = [&](const std::string& stage) {
        who.visit_items([&](item* it) {
            if (it->is_craft()) {
                std::ostringstream out;
                JsonOut json(out);
                it->serialize(json);
                std::cout << "MEASURE craft " << stage << " held " << out.str() << std::endl;
            }
            return VisitResponse::NEXT;
        });
        print_craft(stage);
    };
    capture("crafting_carried");
    held("crafting_carried");
}

} // namespace
#endif

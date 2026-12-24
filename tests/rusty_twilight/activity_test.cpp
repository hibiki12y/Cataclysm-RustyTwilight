#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "../options_helpers.h"
#    include "activity_actor_definitions.h"
#    include "avatar.h"
#    include "calendar.h"
#    include "construction.h"
#    include "construction_partial.h"
#    include "crafting.h"
#    include "game.h"
#    include "item.h"
#    include "item/fault.h"
#    include "json.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "native_saves.h"
#    include "player_activity.h"
#    include "type_id.h"

#    include <functional>
#    include <iostream>
#    include <memory>
#    include <sstream>
#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

auto print_activity(const std::string& stage) -> void {
    auto& who = get_avatar();
    std::ostringstream out;
    JsonOut json(out);
    who.activity->serialize(json);
    std::cout << "MEASURE work " << stage << " turn " << to_turn<int>(calendar::turn) << " int "
              << who.get_int() << " activity " << out.str() << std::endl;
}

/// Let the running activity act for some turns with 100 moves each.
auto work_turns(const int turns) -> void {
    auto& who = get_avatar();
    for (auto n = 0; n < turns && who.activity && !who.activity->is_null(); ++n) {
        calendar::turn += 1_turns;
        who.set_moves(100);
        who.activity->do_turn(who);
    }
    who.set_moves(0);
}

/// Put the survivor back into the same empty room at noon.
auto fresh_room() -> void {
    auto& who = get_avatar();
    auto& here = get_map();
    who.cancel_activity();
    who.backlog.clear();
    who.inv_clear();
    who.remove_primary_weapon();
    for (auto y = -3; y <= 3; ++y) {
        for (auto x = -3; x <= 3; ++x) {
            const auto p = who.bub_pos() + point(x, y);
            here.partial_con_remove(p);
            here.i_clear(p);
            here.ter_set(p, ter_id("t_floor"));
            here.furn_set(p, furn_id("f_null"));
            here.remove_trap(p);
        }
    }
    who.set_stamina(who.get_stamina_max());
    calendar::turn = calendar::turn_zero + 12_hours;
    here.build_map_cache(0);
}

/// Start reading, repair, mending, disassembly, butchery and construction, let
/// each run for part of its time and save it. CRT goes on from the saved rest.
/// The last stage loses its book after the reading began.
TEST_CASE_METHOD(native_saves, "rusty_twilight_work", "[.][crt_native_work]") {
    prepare("CRT Work", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    const auto ask = override_option("QUERY_DISASSEMBLE", "false");
    auto& here = get_map();
    auto& who = get_avatar();
    const auto roll = rng_scope{2654435761U};
    const auto save = [&](const std::string& stage) {
        REQUIRE(who.activity);
        REQUIRE_FALSE(who.activity->is_null());
        // Print after the save: writing JSON can give an item its reference number.
        capture(stage);
        print_activity(stage);
    };

    fresh_room();
    auto& book = who.i_add(item::spawn("manual_mechanics"));
    who.do_read(&book);
    fresh_room();
    auto& manual = who.i_add(item::spawn("manual_mechanics"));
    std::cout << "MEASURE work reading time_to_read " << who.time_to_read(manual, who)
              << std::endl;
    REQUIRE(who.read(&manual, true));
    work_turns(100);
    save("reading");

    fresh_room();
    auto& kit = who.i_add(item::spawn("sewing_kit"));
    kit.ammo_set(itype_id("thread"), 100);
    auto& shirt = who.i_add(item::spawn("tshirt"));
    shirt.set_damage(2000);
    for (auto n = 0; n < 5; ++n) { who.i_add(item::spawn("rag")); }
    who.invoke_item(&kit, "repair_fabric");
    REQUIRE(who.activity);
    REQUIRE(who.activity->id() == activity_id("ACT_REPAIR_ITEM"));
    who.activity->targets.emplace_back(&shirt);
    who.activity->values = {2};
    who.activity->moves_left = 1000;
    work_turns(4);
    std::cout << "MEASURE work repairing shirt_damage " << shirt.damage() << " thread "
              << kit.ammo_remaining() << std::endl;
    save("repairing");

    fresh_room();
    auto& gun = who.i_add(item::spawn("glock_19"));
    gun.faults.insert(fault_id("fault_gun_dirt"));
    const auto* const method =
        fault_id("fault_gun_dirt")->find_mending_method("mend_fault_gun_dirt_clean");
    REQUIRE(method != nullptr);
    who.assign_activity(activity_id("ACT_MEND_ITEM"), to_moves<int>(method->time));
    who.activity->name = "fault_gun_dirt";
    who.activity->str_values.emplace_back("mend_fault_gun_dirt_clean");
    who.activity->targets.emplace_back(&gun);
    work_turns(3);
    save("mending");

    fresh_room();
    here.add_item(who.bub_pos(), item::spawn("pot_helmet"));
    here.add_item(who.bub_pos(), item::spawn("pot_helmet"));
    who.invalidate_crafting_inventory();
    REQUIRE(crafting::disassemble_all(who, false));
    REQUIRE(who.activity);
    work_turns(20);
    save("dismantling");

    fresh_room();
    who.i_add(item::spawn("knife_butcher"));
    here.add_item(who.bub_pos(), item::make_corpse(mtype_id("mon_deer"), calendar::turn));
    auto* const body = *here.i_at(who.bub_pos()).begin();
    who.invalidate_crafting_inventory();
    who.assign_activity(activity_id("ACT_BUTCHER"), 0, true);
    who.activity->targets.emplace_back(body);
    work_turns(1);
    std::cout << "MEASURE work butchering set_up total " << who.activity->moves_total << " left "
              << who.activity->moves_left << std::endl;
    work_turns(30);
    save("butchering");

    fresh_room();
    const auto site = who.bub_pos() + point_east;
    const auto bench = construction_str_id("constr_bench");
    who.set_skill_level(skill_id("fabrication"), 3);
    who.i_add(item::spawn("hammer"));
    auto partial = std::make_unique<partial_con>(site, here.get_bound_dimension());
    partial->id = bench.id();
    partial->counter = 0;
    for (auto n = 0; n < 4; ++n) { partial->components.push_back(item::spawn("2x4")); }
    partial->components.push_back(item::spawn("nail", calendar::turn, 10));
    here.trap_set(site, trap_str_id("tr_unfinished_construction").id());
    here.partial_con_set(site, std::move(partial));
    who.assign_activity(std::make_unique<player_activity>(
        std::make_unique<construction_activity_actor>(bub_to_abs(site))));
    work_turns(100);
    REQUIRE(here.partial_con_at(site) != nullptr);
    std::cout << "MEASURE work building counter " << here.partial_con_at(site)->counter
              << " time " << to_moves<int>(bench->time) << std::endl;
    save("building");

    fresh_room();
    auto& doomed = who.i_add(item::spawn("manual_mechanics"));
    who.do_read(&doomed);
    REQUIRE(who.read(&doomed, true));
    work_turns(50);
    doomed.detach();
    save("lost");
}

} // namespace
#endif

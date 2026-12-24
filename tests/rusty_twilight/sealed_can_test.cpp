#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "avatar_functions.h"
#    include "calendar.h"
#    include "game.h"
#    include "item.h"
#    include "map/map.h"
#    include "native_saves.h"
#    include "type_id.h"

#    include <iostream>
#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// Print one can: its type, and the type, charges and rot of each thing inside it.
auto print_can(const std::string& stage, const std::string& where, const item& can) -> void {
    std::cout << "MEASURE can " << stage << " " << where << " " << can.typeId().str()
              << " turn " << to_turn<int>(calendar::turn);
    for (const auto* const it : can.contents.all_items_top()) {
        std::cout << " | " << it->typeId().str() << " charges " << it->charges << " rot_s "
                  << to_turns<int>(it->get_rot()) << " bday " << to_turn<int>(it->birthday());
    }
    std::cout << std::endl;
}

/// A tin can with solid food stays one closed item. Thirty days pass with one
/// can carried and two on the floor, and nothing inside rots. Loose beans from
/// the same day rot away. Then one can is emptied by hand and one portion is
/// eaten from another: each leaves one opened can and the food once.
TEST_CASE_METHOD(native_saves, "rusty_twilight_sealed_can", "[.][crt_native_sealed_can]") {
    prepare("CRT Tin", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& here = get_map();
    auto& who = get_avatar();
    const auto floor = who.bub_pos() + point_east;
    const auto loose = who.bub_pos() + point_west;
    const auto make_can = [](const std::string& food) {
        return item::in_its_container(item::spawn(food));
    };
    auto& carried = who.i_add(make_can("can_beans"));
    auto& second = who.i_add(make_can("dogfood"));
    here.add_item(floor, make_can("can_beans"));
    here.add_item(floor, make_can("dogfood"));
    here.add_item(loose, item::spawn("can_beans"));
    REQUIRE(carried.typeId() == itype_id("can_medium"));
    REQUIRE(carried.contents.all_items_top().size() == 1);
    REQUIRE(second.typeId() == itype_id("can_medium"));
    const auto report = [&](const std::string& stage) {
        print_can(stage, "carried_beans", carried);
        print_can(stage, "carried_dogfood", second);
        for (const auto* const it : here.i_at(floor)) { print_can(stage, "floor", *it); }
        std::cout << "MEASURE can " << stage << " loose_on_floor " << here.i_at(loose).size();
        for (auto* const it : here.i_at(loose)) {
            std::cout << " " << it->typeId().str() << " rot_s " << to_turns<int>(it->get_rot());
        }
        std::cout << std::endl;
    };
    report("sealed");
    capture("sealed");

    calendar::turn += 30_days;
    here.process_items();
    who.process_items();
    report("aged");
    CHECK(carried.typeId() == itype_id("can_medium"));
    CHECK(here.i_at(floor).size() == 2);
    CHECK(here.i_at(loose).empty());
    capture("aged");

    // Unload the carried beans, then eat one portion of the dog food can.
    who.set_moves(1000);
    REQUIRE(avatar_funcs::unload_item(who, carried));
    std::cout << "MEASURE can unload moves " << 1000 - who.get_moves() << std::endl;
    print_can("opened", "carried_beans", carried);
    CHECK(carried.typeId() == itype_id("can_medium_unsealed"));
    CHECK(carried.contents.empty());
    const auto report_loose_food = [&](const std::string& stage) {
        const auto visit = [&](item* it) {
            if (it->typeId() == itype_id("can_beans") && !it->is_in_container()) {
                std::cout << "MEASURE can " << stage << " carried_food " << it->typeId().str()
                          << " charges " << it->charges << " rot_s " << to_turns<int>(it->get_rot())
                          << std::endl;
            }
            return VisitResponse::NEXT;
        };
        who.visit_items(visit);
    };
    report_loose_food("opened");
    CHECK(who.charges_of(itype_id("can_beans")) == 2);
    CHECK(who.amount_of(itype_id("can_medium_unsealed")) == 1);
    capture("opened");

    calendar::turn += 1_days;
    who.process_items();
    here.process_items();
    report_loose_food("opened_day");
    capture("opened_day");

    who.set_moves(1000);
    who.stomach.empty();
    who.set_stored_kcal(who.max_stored_kcal() / 2);
    who.set_thirst(100);
    auto& third = who.i_add(make_can("can_beans"));
    who.consume(third);
    std::cout << "MEASURE can eat moves " << 1000 - who.get_moves() << std::endl;
    print_can("eaten", "third", third);
    std::cout << "MEASURE can eaten all_beans " << who.charges_of(itype_id("can_beans"))
              << " opened_cans " << who.amount_of(itype_id("can_medium_unsealed")) << std::endl;
    CHECK(third.typeId() == itype_id("can_medium_unsealed"));
    // BN takes the second portion out of the opened can.
    CHECK(third.contents.empty());
    CHECK(who.charges_of(itype_id("can_beans")) == 3);
    who.visit_items([](item* it) {
        if (it->typeId() == itype_id("can_beans")) {
            std::cout << "MEASURE can eaten beans charges " << it->charges << " rot_s "
                      << to_turns<int>(it->get_rot()) << " in_container " << it->is_in_container()
                      << std::endl;
        }
        return VisitResponse::NEXT;
    });
    capture("eaten");
}

} // namespace
#endif

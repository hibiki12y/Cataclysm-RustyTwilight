#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "coordinates.h"
#    include "flag.h"
#    include "item.h"
#    include "item_contents.h"
#    include "map/map.h"
#    include "native_saves.h"
#    include "type_id.h"
#    include "units.h"
#    include "vehicle/vehicle.h"
#    include "vehicle/vpart_position.h"

#    include <iostream>
#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

auto make(const std::string& id) -> detached_ptr<item> { return item::spawn(id, calendar::turn); }

auto stack(const std::string& id, const int charges) -> detached_ptr<item> {
    return item::spawn(id, calendar::turn, charges);
}

/// bag_canvas[ hammer, box_small[ bottle_plastic[water_clean x2], bag_plastic[rock] ] ]
auto tree() -> detached_ptr<item> {
    auto bottle = make("bottle_plastic");
    bottle->put_in(stack("water_clean", 2));
    auto sack = make("bag_plastic");
    sack->put_in(make("rock"));
    auto box = make("box_small");
    box->put_in(std::move(bottle));
    box->put_in(std::move(sack));
    auto bag = make("bag_canvas");
    bag->put_in(make("hammer"));
    bag->put_in(std::move(box));
    return bag;
}

/// The whole tree of an item with the weight and volume that BN computes for each node.
auto describe(const item& it) -> std::string {
    auto text =
        it.typeId().str() + " x" + std::to_string(it.charges) + " "
        + std::to_string(units::to_gram(it.weight())) + "g "
        + std::to_string(units::to_milliliter(it.volume())) + "ml";
    if (it.contents.empty()) { return text; }
    text += " [";
    auto first = true;
    for (const auto* const child : it.contents.all_items_top()) {
        text += (first ? " " : ", ") + describe(*child);
        first = false;
    }
    return text + " ]";
}

/// BN keeps whole trees of items inside items. Save containers in containers, a sheath, a lit
/// tool's cell, a filled sealed package, casings in a gun, an overfull bottle and the same tree
/// carried, on the ground and in the cargo of a wheelbarrow, so CRT can keep every level.
TEST_CASE_METHOD(
    native_saves, "rusty_twilight_nested_contents", "[.][crt_native_nested_contents]") {
    prepare("CRT Packer", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& here = get_map();
    auto& who = get_avatar();
    const auto origin = who.bub_pos();
    REQUIRE_FALSE(who.wear_item(make("backpack"), false));

    auto carried = tree();
    auto& bag = *carried;
    who.i_add(std::move(carried));

    auto sheath = make("sheath");
    sheath->put_in(make("knife_combat"));
    auto& knife_case = *sheath;
    REQUIRE_FALSE(who.wear_item(std::move(sheath), false));

    auto cell = make("light_battery_cell");
    cell->ammo_set(itype_id("battery"), 40);
    auto light = make("flashlight");
    light->put_in(std::move(cell));
    auto& torch = *light;
    who.i_add(std::move(light));

    auto jar = make("jar_glass_sealed");
    jar->contents.clear_items();
    jar->put_in(stack("aspirin", 7));
    auto& package = *jar;
    who.i_add(std::move(jar));

    auto gun = make("sw_610");
    for (auto n = 0; n < 2; ++n) {
        auto casing = make("40_casing");
        casing->set_flag(flag_id("CASING"));
        gun->put_in(std::move(casing));
    }
    auto& revolver = *gun;
    who.i_add(std::move(gun));

    const auto yard = origin + point(2, 0);
    auto full = make("bottle_plastic");
    for (auto n = 0; n < 3; ++n) { full->put_in(make("hammer")); }
    CHECK(full->weight() == 1711_gram);
    here.add_item(yard, std::move(full));
    auto one = make("bottle_plastic");
    one->put_in(stack("water_clean", 1));
    here.add_item(yard, std::move(one));

    const auto parked = origin + point(0, 2);
    auto* const barrow = here.add_vehicle(vproto_id("wheelbarrow"), parked, 0_degrees, 0, 0, false);
    REQUIRE(barrow != nullptr);
    const auto cargo = here.veh_at(parked).part_with_feature("CARGO", true);
    REQUIRE(cargo);
    const auto slot = static_cast<int>(cargo->part_index());
    for (auto* const old : barrow->get_items(slot)) { barrow->remove_item(slot, old); }
    auto rest = barrow->add_item(slot, tree());
    REQUIRE_FALSE(rest);

    CHECK(bag.weight() == 2135_gram);
    CHECK(bag.volume() == 2350_ml);
    std::cout << "nested carried | " << describe(bag) << "\n";
    std::cout << "nested worn | " << describe(knife_case) << "\n";
    std::cout << "nested carried | " << describe(torch) << "\n";
    std::cout << "nested carried | " << describe(package) << "\n";
    std::cout << "nested carried | " << describe(revolver) << "\n";
    for (const auto* const it : here.i_at(yard)) {
        std::cout << "nested ground | " << describe(*it) << "\n";
    }
    for (const auto* const it : barrow->get_items(slot)) {
        std::cout << "nested cargo | " << describe(*it) << "\n";
        CHECK(it->weight() == 2135_gram);
    }
    REQUIRE(barrow->get_items(slot).size() == 1);
    capture("nested_contents");
}

} // namespace
#endif

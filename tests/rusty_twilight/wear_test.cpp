#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "game.h"
#    include "item.h"
#    include "item_contents.h"
#    include "itype.h"
#    include "iuse.h"
#    include "iuse_actor.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "native_saves.h"
#    include "skill.h"
#    include "type_id.h"

#    include <iostream>
#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

auto show(const std::string& stage, const std::string& what, const item& it) -> void {
    std::cout << "wear " << stage << " | " << what << " " << it.typeId().str() << " damaged "
              << it.damage() << " level " << it.damage_level(4) << " charges " << it.charges << "\n";
}

/// BN stores wear as an integer in thousandths of one damage step. Put values that are not
/// whole steps on a gun, on the magazine inside it, on a bottle with water and on armor. Then
/// remove the magazine and the water, add damage and repair, and save after each step.
TEST_CASE_METHOD(native_saves, "rusty_twilight_partial_wear", "[.][crt_native_wear]") {
    prepare("CRT Wear", point(8, 8));
    use_real_mapgen();
    set_time(calendar::turn_zero + 12_hours);
    auto& here = get_map();
    auto& who = get_avatar();
    REQUIRE_FALSE(who.wear_item(item::spawn("backpack"), false));
    auto magazine = item::spawn("glockmag");
    magazine->ammo_set(itype_id("9mm"), 15);
    magazine->set_damage(1500);
    auto pistol = item::spawn("glock_19");
    pistol->put_in(std::move(magazine));
    pistol->set_damage(500);
    auto& gun = *pistol;
    who.wield(std::move(pistol));
    auto spare = item::spawn("glockmag");
    spare->set_damage(2500);
    auto& spare_ref = who.i_add(std::move(spare));
    auto flask = item::spawn("bottle_plastic");
    flask->put_in(item::spawn("water_clean", calendar::turn, 2));
    flask->set_damage(1234);
    auto& bottle = who.i_add(std::move(flask));
    auto coat = item::spawn("jacket_leather");
    coat->set_damage(1750);
    auto& jacket = who.i_add(std::move(coat));
    auto ground = item::spawn("knife_combat");
    ground->set_damage(1);
    const auto at = who.bub_pos() + point_east;
    here.add_item(at, std::move(ground));
    auto worst = item::spawn("knife_combat");
    worst->set_damage(3999);
    here.add_item(at, std::move(worst));
    auto reinforced = item::spawn("knife_combat");
    reinforced->set_damage(-500);
    here.add_item(at, std::move(reinforced));
    const auto record = [&](const std::string& stage) {
        show(stage, "wielded", who.primary_weapon());
        if (const auto* m = who.primary_weapon().magazine_current()) {
            show(stage, "loaded_magazine", *m);
        }
        show(stage, "spare", spare_ref);
        show(stage, "bottle", bottle);
        if (!bottle.contents.empty()) { show(stage, "liquid", bottle.contents.front()); }
        show(stage, "jacket", jacket);
        for (const auto* it : here.i_at(at)) { show(stage, "ground", *it); }
        capture(stage);
    };
    REQUIRE(gun.magazine_current() != nullptr);
    REQUIRE(gun.damage() == 500);
    REQUIRE(gun.magazine_current()->damage() == 1500);
    REQUIRE(bottle.damage() == 1234);
    record("partial");

    auto removed = gun.contents.remove_top(gun.magazine_current());
    CHECK(removed->damage() == 1500);
    auto& loose = who.i_add(std::move(removed));
    auto water = bottle.contents.remove_top(&bottle.contents.front());
    CHECK(bottle.contents.empty());
    CHECK(bottle.damage() == 1234);
    CHECK(gun.damage() == 500);
    show("separated", "loose_magazine", loose);
    record("separated");

    CHECK_FALSE(gun.mod_damage(1000));
    CHECK(gun.damage() == 1500);
    CHECK_FALSE(loose.mod_damage(1000));
    CHECK(loose.damage() == 2500);
    CHECK_FALSE(bottle.mod_damage(1000));
    CHECK(bottle.damage() == 2234);
    CHECK_FALSE(spare_ref.mod_damage(1500));
    CHECK(spare_ref.damage() == 4000);
    auto* last = *here.i_at(at).begin();
    for (auto* it : here.i_at(at)) {
        if (it->damage() == 3999) { last = it; }
    }
    CHECK(last->mod_damage(1000));
    CHECK(last->damage() == 4000);
    record("damaged");

    // The sewing kit action of BN. It fails at random, so try again until it works.
    who.set_skill_level(skill_id("tailor"), 10);
    who.i_add(item::spawn("leather", calendar::turn, 200));
    auto& kit = who.i_add(item::spawn("sewing_kit"));
    kit.ammo_set(itype_id("thread"), 100);
    const auto* const use =
        kit.get_use("repair_fabric") != nullptr
            ? kit.get_use("repair_fabric")
            : kit.get_use("repair_item");
    REQUIRE(use != nullptr);
    const auto* const actor = dynamic_cast<const repair_item_actor*>(use->get_actor_ptr());
    REQUIRE(actor != nullptr);
    const auto roll = rng_scope{2654435761U};
    const auto repair_once = [&](const int from, const int to) {
        CAPTURE(from, to);
        jacket.set_damage(from);
        for (auto n = 0; n < 200 && jacket.damage() == from; ++n) {
            actor->repair(*who.as_player(), kit, jacket);
        }
        std::cout << "wear repair | jacket " << from << " -> " << jacket.damage() << "\n";
        CHECK(jacket.damage() == to);
    };
    repair_once(1750, 750);
    repair_once(750, 0);
    repair_once(2234, 1234);
    jacket.set_damage(750);
    record("repaired");
}

} // namespace
#endif

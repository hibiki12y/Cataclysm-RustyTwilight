#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "game.h"
#    include "item.h"
#    include "item_contents.h"
#    include "itype.h"
#    include "iuse.h"
#    include "json.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "monster.h"
#    include "native_saves.h"
#    include "type_id.h"

#    include <array>
#    include <iostream>
#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// Put a named, hurt pet with armor and a bag into each of the three carriers of BN with the
/// use action of the carrier. Keep one carrier in the backpack, one on the ground and one in
/// the hand, save, release all three and save again.
TEST_CASE_METHOD(native_saves, "rusty_twilight_carriers", "[.][crt_native_carriers]") {
    prepare("CRT Courier", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& here = get_map();
    auto& who = get_avatar();
    REQUIRE_FALSE(who.wear_item(item::spawn("backpack"), false));
    const auto at = who.bub_pos() + point_east;
    const auto roll = rng_scope{2654435761U};
    const auto show = [&](const std::string& stage, const item& it) {
        std::cout << "carrier " << stage << " | " << it.typeId().str() << " weight_g "
                  << to_gram(it.weight()) << " volume_ml " << to_milliliter(it.volume())
                  << " name '" << it.get_var("name", "") << "' contained_name '"
                  << it.get_var("contained_name", "") << "'\n";
        std::cout << "carrier " << stage << " | contained_json " << it.get_var("contained_json", "")
                  << "\n";
    };
    const auto fill = [&](item& carrier, const std::string& species, const std::string& name) {
        auto* const m = g->place_critter_at(mtype_id(species), at);
        REQUIRE(m != nullptr);
        m->make_pet();
        m->unique_name = name;
        m->set_hp(m->get_hp_max() - 3);
        m->set_moves(-40);
        m->set_armor_item(item::spawn("kevlar_armor_medium_quadruped"));
        auto bag = item::spawn("backpack");
        m->set_storage_item(std::move(bag));
        m->add_item(item::spawn("rock"));
        const auto* const use = carrier.type->get_use("CAPTURE_MONSTER_ACT");
        REQUIRE(use != nullptr);
        const auto empty = to_gram(carrier.weight());
        use->call(*who.as_player(), carrier, false, who.bub_pos());
        CHECK(g->critter_at<monster>(at) == nullptr);
        CHECK(carrier.has_var("contained_json"));
        std::cout << "carrier fill | " << carrier.typeId().str() << " holds " << species
                  << " empty_g " << empty << " full_g " << to_gram(carrier.weight()) << "\n";
    };
    auto& cage = who.i_add(item::spawn("chicken_cage"));
    fill(cage, "mon_chicken", "Nugget");
    auto ground = item::spawn("pet_carrier");
    auto& crate = *ground;
    here.add_item(who.bub_pos() + point_south, std::move(ground));
    fill(crate, "mon_cat", "Whiskers");
    auto held = item::spawn("petpack");
    auto& pack = *held;
    who.wield(std::move(held));
    fill(pack, "mon_rabbit", "Clover");
    show("carried cage", cage);
    show("carried crate", crate);
    show("carried pack", pack);
    capture("carried");

    struct sample {
        item* carrier = nullptr;
        point offset;
        std::string name;
    };
    const auto cases = std::array{
        sample{.carrier = &cage, .offset = point_east, .name = "Nugget"},
        sample{.carrier = &crate, .offset = point_west, .name = "Whiskers"},
        sample{.carrier = &pack, .offset = point_north, .name = "Clover"}};
    for (const auto& row : cases) {
        const auto p = who.bub_pos() + row.offset;
        REQUIRE(row.carrier->release_monster(p, 0));
        const auto* const m = g->critter_at<monster>(p);
        REQUIRE(m != nullptr);
        CHECK(m->unique_name == row.name);
        CHECK(m->friendly == -1);
        CHECK(m->get_moves() == -40);
        CHECK(m->get_hp_max() - m->get_hp() == 3);
        CHECK(m->get_armor_item() != nullptr);
        CHECK(m->get_storage_item() != nullptr);
        CHECK(m->get_items().size() == 1);
        std::cout << "carrier released | " << row.name << " " << m->type->id.str() << " hp "
                  << m->get_hp() << "/" << m->get_hp_max() << " friendly " << m->friendly
                  << " moves " << m->get_moves() << " items " << m->get_items().size() << "\n";
        std::cout << "carrier released | json " << ::serialize(*m) << "\n";
        show("released", *row.carrier);
    }
    capture("released");
}

} // namespace
#endif

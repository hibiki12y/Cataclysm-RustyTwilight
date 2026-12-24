#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "effect.h"
#    include "game.h"
#    include "item.h"
#    include "json.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "native_saves.h"
#    include "skill.h"
#    include "type_id.h"
#    include "vehicle/vehicle.h"
#    include "vehicle/vehicle_part.h"

#    include <sstream>
#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

auto describe(const std::string& what, const item& it) -> void {
    auto flags = std::string{};
    for (const auto& f : it.get_flags()) { flags += f.str() + " "; }
    WARN(
        what << ": " << it.typeId().str() << " charges " << it.charges << " poison " << it.poison
             << " flags " << flags << " name '" << it.tname() << "'");
}

/// Forget what the last meal did, so each meal is measured alone.
auto reset_body() -> void {
    auto& who = get_avatar();
    who.clear_effects();
    who.clear_morale();
    who.set_stored_kcal(who.max_stored_kcal() / 2);
    who.set_thirst(300);
    who.stomach.empty();
}

auto report_meal(const std::string& what) -> void {
    auto& who = get_avatar();
    for (const auto* id : {"poison", "foodpoison", "hallu"}) {
        const auto type = efftype_id(id);
        if (who.has_effect(type)) {
            WARN(
                what << " effect " << id << " seconds "
                     << to_seconds<int>(who.get_effect_dur(type)) << " intensity "
                     << who.get_effect_int(type));
        } else {
            WARN(what << " effect " << id << " absent");
        }
    }
    WARN(what << " radiation " << who.get_rad() << " morale " << who.get_morale_level());
}

/// Save food that carries each taint flag and a vehicle with tainted tanks,
/// then eat one portion of each and save again. Also measure what splitting,
/// merging and filling a tank do to the taint.
TEST_CASE_METHOD(native_saves, "rusty_twilight_tainted_food", "[.][crt_native_tainted_food]") {
    prepare("CRT Taint");
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    const auto roll = rng_scope{2654435761U};
    auto& who = get_avatar();
    auto& here = get_map();
    who.set_skill_level(skill_id("survival"), 0);
    REQUIRE_FALSE(who.wear_item(item::spawn("backpack"), false));

    struct meal {
        std::string key;
        std::string id;
        std::string flag;
        int poison = 0;
    };
    const auto meals = std::array{
        meal{.key = "poison4", .id = "mushroom", .flag = "HIDDEN_POISON", .poison = 4},
        meal{.key = "poison1", .id = "blueberries", .flag = "HIDDEN_POISON", .poison = 1},
        meal{.key = "hallu", .id = "dry_mushroom", .flag = "HIDDEN_HALLU"},
        meal{.key = "radio", .id = "apple", .flag = "RADIOACTIVE"},
        meal{.key = "dirty", .id = "meat_cooked", .flag = "DIRTY"}};
    auto held = std::vector<item*>{};
    for (const auto& m : meals) {
        auto food = item::spawn(m.id, calendar::turn);
        food->set_flag(flag_id(m.flag));
        food->poison = m.poison;
        food->charges = food->count_by_charges() ? 3 : food->charges;
        auto& kept = who.i_add(std::move(food), false);
        kept.is_favorite = true;
        held.push_back(&kept);
        describe(m.key, kept);
        WARN(
            m.key << " has_flag " << kept.has_flag(flag_id(m.flag)) << " can_eat "
                  << who.can_eat(kept).success() << " reason '" << who.can_eat(kept).str()
                  << "'");
    }
    // The BN code that read FILTHY is gone. A save that still has the flag
    // loads without it.
    auto text = std::istringstream(R"({"typeid":"cracklins","charges":3,"item_tags":["FILTHY"]})");
    auto jsin = JsonIn(text);
    auto filthy = item::spawn(jsin);
    REQUIRE(filthy);
    describe("filthy after load", *filthy);
    CHECK_FALSE(filthy->has_flag(flag_id("DIRTY")));
    CHECK(filthy->get_flags().empty());

    for (const auto skill : {0, 2, 3, 4, 5}) {
        who.set_skill_level(skill_id("survival"), skill);
        const auto poison_text =
            held[0]->info_string().find("On closer inspection") != std::string::npos;
        const auto hallu_text =
            held[2]->info_string().find("On closer inspection") != std::string::npos;
        WARN(
            "survival " << skill << " shows poisonous " << poison_text << " hallucinogenic "
                        << hallu_text);
        CHECK(poison_text == (skill >= 3));
        CHECK(hallu_text == (skill >= 5));
    }
    who.set_skill_level(skill_id("survival"), 0);

    auto water = item::spawn("water_clean", calendar::turn);
    water->charges = 2;
    water->poison = 5;
    water->set_flag(flag_id("DIRTY"));
    auto bottle = item::spawn("bottle_plastic", calendar::turn);
    bottle->put_in(std::move(water));
    auto& carried = who.i_add(std::move(bottle), false);
    describe("bottle water", carried.contents.front());

    const auto spot = who.bub_pos() + point(2, 2);
    for (const auto& p : here.points_in_radius(spot, 3)) {
        if (p != who.bub_pos()) {
            here.ter_set(p, ter_id("t_dirt"));
            here.furn_set(p, furn_id("f_null"));
        }
    }
    auto* const veh = here.add_vehicle(vproto_id("none"), spot, 0_degrees, 0, 0);
    REQUIRE(veh != nullptr);
    const auto add_tank = [&](int x) -> int {
        veh->install_part(tripoint_mnt_veh(x, 0, 0), vpart_id("frame_vertical"), true);
        const auto index = veh->install_part(
            tripoint_mnt_veh(x, 0, 0), vpart_id("tank_medium"), true);
        REQUIRE(index >= 0);
        return index;
    };
    struct pour {
        std::string key;
        int first_poison = 0;
        bool first_dirty = false;
        int second_poison = 0;
        bool second_dirty = false;
    };
    const auto pours = std::array{
        pour{.key = "tainted_only", .first_poison = 5, .first_dirty = true},
        pour{.key = "clean_into_tainted", .first_poison = 5, .first_dirty = true},
        pour{.key = "tainted_into_clean", .second_poison = 5, .second_dirty = true}};
    auto x = 0;
    const auto make_water = [](int charges, int poison, bool dirty) {
        auto w = item::spawn("water", calendar::turn);
        w->charges = charges;
        w->poison = poison;
        if (dirty) { w->set_flag(flag_id("DIRTY")); }
        return w;
    };
    for (const auto& row : pours) {
        const auto index = add_tank(x++);
        auto& tank = veh->part(index);
        tank.fill_with(make_water(10, row.first_poison, row.first_dirty));
        if (row.key != "tainted_only") {
            tank.fill_with(make_water(10, row.second_poison, row.second_dirty));
        }
        REQUIRE_FALSE(tank.get_base().contents.empty());
        describe("tank " + row.key, tank.get_base().contents.front());
    }
    capture("tainted");

    // Split and merge: stacks_with compares flags, not the poison number.
    {
        auto a = make_water(10, 5, true);
        auto part = a->split(4);
        describe("split part", *part);
        describe("split rest", *a);
        const auto flag_differs = make_water(10, 0, false);
        WARN("stacks tainted flag with clean " << a->stacks_with(*flag_differs));
        const auto same_flags = make_water(10, 0, true);
        WARN("stacks poison 5 with poison 0, same flags " << a->stacks_with(*same_flags));
        a->merge_charges(make_water(6, 0, true));
        describe("merge poison0 into poison5", *a);
        auto b = make_water(6, 0, true);
        b->merge_charges(make_water(6, 5, true));
        describe("merge poison5 into poison0", *b);
    }

    for (auto i = size_t{0}; i < meals.size(); ++i) {
        reset_body();
        const auto meal_roll = rng_scope{2654435761U};
        const auto before = held[i]->charges;
        const auto ate = who.eat(*held[i], true);
        WARN(
            meals[i].key << " eaten " << ate << " charges " << before << " -> "
                         << held[i]->charges);
        report_meal(meals[i].key);
    }
    // The last meal's effects go in the second save: eat the strongest poison again.
    reset_body();
    {
        const auto meal_roll = rng_scope{2654435761U};
        who.eat(*held[0], true);
        who.eat(*held[2], true);
    }
    report_meal("saved");
    capture("eaten");
}

} // namespace
#endif

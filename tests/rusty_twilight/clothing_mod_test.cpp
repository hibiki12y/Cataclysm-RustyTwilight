#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "game.h"
#    include "item.h"
#    include "item/clothing_mod.h"
#    include "iuse.h"
#    include "iuse_actor.h"
#    include "itype.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "native_saves.h"
#    include "skill.h"
#    include "type_id.h"

#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

auto stats(const std::string& what, const item& it) -> void {
    const auto& who = get_avatar();
    WARN(
        what << ": " << it.typeId().str() << " damage " << it.damage() << " bash "
             << it.bash_resist() << " cut " << it.cut_resist() << " bullet " << it.bullet_resist()
             << " acid " << it.acid_resist() << " fire " << it.fire_resist() << " warmth "
             << it.get_warmth() << " encumber " << it.get_avg_encumber(who) << " storage_ml "
             << to_milliliter(it.get_storage()));
}

/// Give a garment a mod the way the sewing menu does after a good roll: set the
/// flag of the mod and compute the values that the item keeps.
auto add_mod(item& it, const clothing_mod& mod) -> void {
    it.set_flag(mod.flag);
    it.update_clothing_mod_val();
}

/// Measure every clothing mod on several garments, reinforce a garment below
/// zero damage, train on a garment that needs nothing, and save both the plain
/// and the changed clothes.
TEST_CASE_METHOD(native_saves, "rusty_twilight_clothing_mods", "[.][crt_native_clothing_mods]") {
    prepare("CRT Tailor");
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    const auto roll = rng_scope{2654435761U};
    auto& who = get_avatar();
    auto& here = get_map();
    who.set_skill_level(skill_id("tailor"), 10);

    const auto garments = {"tshirt", "jeans", "jacket_leather", "kevlar", "bunker_pants",
                           "backpack"};
    for (const auto* id : garments) {
        auto base = item::spawn(id, calendar::turn);
        base->set_flag(flag_id("FIT"));
        auto materials = std::string{};
        for (const auto& m : base->made_of()) { materials += m.str() + " "; }
        WARN(
            id << " thickness " << base->get_thickness() << " coverage "
               << base->get_avg_coverage() << " volume_ml " << to_milliliter(base->volume())
               << " base_volume_ml " << to_milliliter(base->base_volume()) << " materials "
               << materials << "items_needed " << base->volume() / 750_ml + 1 << " thread_needed "
               << base->volume() / 125_ml + 10);
        stats("plain", *base);
        for (const auto& mod : clothing_mods::get_all()) {
            auto* const copy = item::spawn_temporary(*base);
            add_mod(*copy, mod);
            stats("with " + mod.flag.str(), *copy);
        }
    }
    for (const auto* tool_id : {"needle_curved", "sewing_kit", "tailors_kit", "sewing_machine"}) {
        const auto* const use = itype_id(tool_id)->get_use("sew_advanced");
        if (use == nullptr) { continue; }
        const auto* const actor = dynamic_cast<const sew_advanced_actor*>(use->get_actor_ptr());
        REQUIRE(actor != nullptr);
        auto text = std::string{};
        for (const auto& m : actor->materials) { text += m.str() + " "; }
        auto mods = std::string{};
        for (const auto& m : actor->clothing_mods) { mods += m.str() + " "; }
        WARN(tool_id << " skill " << actor->used_skill.str() << " materials " << text
                     << "mods " << mods);
    }

    const auto wear = [&](const std::string& id) -> item& {
        auto it = item::spawn(id, calendar::turn);
        it->set_flag(flag_id("FIT"));
        return who.i_add(std::move(it), false);
    };
    auto& padded = wear("jeans");
    auto& warm = wear("jacket_leather");
    auto& sturdy = wear("tshirt");
    auto& worn_out = wear("trenchcoat");
    capture("plain");

    for (const auto& mod : clothing_mods::get_all()) {
        if (mod.flag.str() == "leather_padded" || mod.flag.str() == "steel_padded") {
            add_mod(padded, mod);
        }
        if (mod.flag.str() == "furred" || mod.flag.str() == "pocketed"
            || mod.flag.str() == "kevlar_padded") {
            add_mod(warm, mod);
        }
    }
    stats("jeans leather+steel", padded);
    stats("leather jacket furred+kevlar+pocketed", warm);
    worn_out.set_damage(2000);
    stats("trenchcoat damaged", worn_out);

    // Supplies on the floor count for the repair.
    for (const auto* id : {"rag", "leather", "thread"}) {
        auto stock = item::spawn(id, calendar::turn);
        stock->charges = stock->count_by_charges() ? 500 : stock->charges;
        here.add_item(who.bub_pos() + point_south, std::move(stock));
    }
    for (auto i = 0; i < 40; ++i) {
        here.add_item(who.bub_pos() + point_south, item::spawn("rag", calendar::turn));
    }
    auto& kit = wear("tailors_kit");
    kit.ammo_set(itype_id("thread"), 500);
    who.wield(kit);
    who.invalidate_crafting_inventory();
    const auto* const repair_use = kit.type->get_use("repair_fabric");
    REQUIRE(repair_use != nullptr);
    const auto* const repair =
        dynamic_cast<const repair_item_actor*>(repair_use->get_actor_ptr());
    REQUIRE(repair != nullptr);
    WARN(
        "kit tool_quality " << repair->tool_quality << " trains_skill_to "
                            << repair->trains_skill_to << " cost_scaling "
                            << repair->cost_scaling);

    auto attempts = 0;
    while (sturdy.damage() > sturdy.min_damage() && attempts < 100) {
        const auto before = sturdy.damage();
        const auto hint = repair->repair(who, kit, sturdy);
        ++attempts;
        if (sturdy.damage() != before) {
            WARN("reinforce damage " << before << " -> " << sturdy.damage() << " hint " << hint);
        }
    }
    WARN(
        "reinforce attempts " << attempts << " damage " << sturdy.damage() << " min_damage "
                              << sturdy.min_damage());
    stats("tshirt reinforced", sturdy);
    CHECK(sturdy.damage() == -1000);

    // A garment at full reinforcement is refused. A garment with no damage is
    // the one to train on: each try trains, whatever its result.
    who.set_skill_level(skill_id("tailor"), 0);
    who.focus_pool = 100;
    auto& full = wear("jacket_leather");
    full.set_damage(full.min_damage());
    who.invalidate_crafting_inventory();
    const auto refused = repair->repair(who, kit, full);
    WARN("practice on a fully reinforced garment: hint " << refused);
    CHECK(refused == repair_item_actor::AS_CANT);
    auto& drill = wear("jacket_leather");
    const auto exercise = [&]() {
        return who.get_skill_level_object(skill_id("tailor")).exercise(true);
    };
    auto tries = 0;
    while (tries < 3000) {
        who.focus_pool = 100;
        kit.ammo_set(itype_id("thread"), 500);
        drill.set_damage(0);
        const auto before = exercise();
        const auto level = who.get_skill_level(skill_id("tailor"));
        const auto hint = repair->repair(who, kit, drill);
        ++tries;
        if (tries <= 3) {
            WARN(
                "train try " << tries << " hint " << hint << " level " << level << " exercise "
                             << before << " -> " << exercise() << " damage " << drill.damage()
                             << " recipe difficulty "
                             << repair->repair_recipe_difficulty(who, drill));
        }
    }
    WARN(
        "after " << tries << " tries tailor level " << who.get_skill_level(skill_id("tailor"))
                 << " exercise " << exercise());
    drill.set_damage(0);
    capture("changed");
}

} // namespace
#endif

#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "craft/recipe_dictionary.h"
#    include "game.h"
#    include "item.h"
#    include "item/digital_media.h"
#    include "item/digital_recipes.h"
#    include "math/rng_scope.h"
#    include "native_saves.h"
#    include "recipe.h"
#    include "type_id.h"

#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// Save items with a label, a note and unknown variables, and devices that hold recipes, so that
/// CRT can import them. The devices are a charged and a flat e-ink tablet with digital files,
/// and a tablet with the old EIPC_RECIPES variable.
TEST_CASE_METHOD(native_saves, "rusty_twilight_item_vars", "[.][crt_native_item_vars]") {
    prepare("CRT Labels");
    set_time(calendar::turn_zero + 12_hours + 100_turns);
    use_real_mapgen();
    const auto roll = rng_scope{2654435761U};
    auto& who = get_avatar();
    who.unset_mutation(trait_id("DEBUG_STORAGE"));
    capture("plain");

    auto knife = item::spawn("knife_combat");
    knife->set_var("item_label", std::string("Old Faithful"));
    knife->set_var("item_note", std::string("Taken from the armory"));
    knife->set_var("item_note_tool", std::string("permanent_marker"));
    knife->set_var("crt_probe_text", std::string("keep \"me\" \\ 그대로"));
    knife->set_var("crt_probe_number", 42);
    knife->set_var("crt_probe_fraction", 2.5);
    auto& kept = who.i_add(std::move(knife));
    WARN("knife tname " << kept.tname());
    WARN("knife number " << kept.get_var("crt_probe_number"));
    WARN("knife fraction " << kept.get_var("crt_probe_fraction"));
    CHECK(kept.has_label());
    CHECK(kept.get_var("crt_probe_number") == "42");
    CHECK(kept.label(1).starts_with("Old Faithful"));

    auto plain_label = item::spawn("rock");
    plain_label->set_var("item_label", std::string("Lucky stone"));
    auto& stone = who.i_add(std::move(plain_label));
    WARN("stone tname " << stone.tname());

    const auto attach = [&](const std::string& file_id, item& device) -> item& {
        auto file = item::spawn(file_id);
        auto& ref = *file;
        device.put_in(std::move(file));
        return ref;
    };
    auto tablet = item::spawn("eink_tablet_pc");
    tablet->ammo_set(itype_id("battery"), 100);
    tablet->set_var("item_label", std::string("Workshop tablet"));
    auto& charged = who.i_add(std::move(tablet), false);
    auto& fixed = attach("digital_3d_printing_guide", charged);
    auto& random = attach("digital_science_recipe_archive", charged);
    auto flat_tablet = item::spawn("eink_tablet_pc");
    flat_tablet->ammo_set(itype_id("battery"), 0);
    flat_tablet->charges = 0;
    auto& flat = who.i_add(std::move(flat_tablet), false);
    attach("digital_3d_printing_guide", flat);

    for (const auto* file : {&fixed, &random}) {
        WARN(file->typeId().str() << " DIGITAL_RECIPES " << file->get_var("DIGITAL_RECIPES"));
        WARN(file->typeId().str() << " digital_recipes " << file->get_var("digital_recipes"));
        WARN(file->typeId().str() << " random " << file->get_var("digital_random_recipes"));
        for (const auto& entry : digital_file_recipes(*file)) {
            WARN(file->typeId().str() << " recipe " << entry.recipe.str() << " level "
                                      << entry.skill_level << " skill "
                                      << entry.recipe->skill_used.str());
        }
    }
    const auto count = [&](const item& device) {
        auto n = 0;
        for (const auto* r : digital_recipe_references(device, who)) {
            WARN("available " << r->ident().str());
            ++n;
        }
        return n;
    };
    WARN("no skill: charged " << count(charged) << " flat " << count(flat));
    for (const auto& file : digital_file_recipes(fixed)) {
        who.set_skill_level(file.recipe->skill_used, 10);
    }
    for (const auto& file : digital_file_recipes(random)) {
        who.set_skill_level(file.recipe->skill_used, 10);
    }
    CHECK(count(charged) >= 1);
    CHECK(count(flat) == 0);
    capture("devices");

    auto old_tablet = item::spawn("eink_tablet_pc");
    old_tablet->ammo_set(itype_id("battery"), 100);
    old_tablet->set_var("EIPC_RECIPES", std::string(",brew_mead,"));
    auto& old = who.i_add(std::move(old_tablet), false);
    REQUIRE(recipe_id("brew_mead").is_valid());
    who.set_skill_level(recipe_id("brew_mead")->skill_used, 10);
    const auto legacy = old.get_available_recipes(who);
    WARN("legacy available " << legacy.size());
    CHECK(legacy.size() == 1);
    capture("legacy");
}

} // namespace
#endif

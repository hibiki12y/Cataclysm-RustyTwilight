#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "craft/recipe_dictionary.h"
#    include "crafting.h"
#    include "game/damage.h"
#    include "game.h"
#    include "item.h"
#    include "item_handling_util.h"
#    include "json.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "native_saves.h"
#    include "recipe.h"
#    include "skill.h"
#    include "type_id.h"

#    include <sstream>
#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

auto weapon(const std::string& what, const item& it) -> void {
    const auto& who = get_avatar();
    WARN(
        what << " " << it.typeId().str() << " melee bash " << it.damage_melee(DT_BASH) << " cut "
             << it.damage_melee(DT_CUT) << " stab " << it.damage_melee(DT_STAB));
    if (!it.is_gun()) { return; }
    WARN(
        what << " gun damage " << it.gun_damage().total_damage() << " range " << it.gun_range(&who)
             << " dispersion " << it.gun_dispersion() << " recoil " << it.gun_recoil());
}

/// Save items that carry the state which CRT does not keep yet: components,
/// burning, a label, extra techniques, damage and range bonuses, written paper,
/// a radio frequency, radiation and a light. Measure what the bonuses change and
/// what one disassembly returns.
TEST_CASE_METHOD(native_saves, "rusty_twilight_import_state", "[.][crt_native_import_state]") {
    prepare("CRT Keeper");
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    const auto roll = rng_scope{2654435761U};
    auto& who = get_avatar();
    auto& here = get_map();
    const auto add = [&](detached_ptr<item> it) -> item& {
        return who.i_add(std::move(it), false);
    };

    // A crafted item remembers parts that its recipe does not name.
    auto crafted = item::spawn("sheet", calendar::turn);
    crafted->remove_components();
    for (auto i = 0; i < 3; ++i) { crafted->add_component(item::spawn("rag", calendar::turn)); }
    crafted->add_component(item::spawn("felt_patch", calendar::turn));
    auto& sheet = add(std::move(crafted));

    auto named = item::spawn("knife_combat", calendar::turn);
    named->set_var("item_label", std::string("Old Faithful"));
    auto& label = add(std::move(named));
    WARN("label tname '" << label.tname() << "'");

    auto scorched = item::spawn("jeans", calendar::turn);
    scorched->burnt = 3;
    auto& burnt = add(std::move(scorched));
    WARN("burnt tname '" << burnt.tname() << "'");

    auto blade = item::spawn("knife_combat", calendar::turn);
    weapon("knife plain", *blade);
    blade->add_technique(matec_id("RAPID"));
    blade->add_technique(matec_id("WBLOCK_1"));
    auto melee = damage_instance();
    melee.add_damage(DT_BASH, 2.0f);
    melee.add_damage(DT_CUT, 5.0f);
    melee.add_damage(DT_STAB, 4.0f);
    blade->set_melee_damage_bonus(melee);
    weapon("knife bonus", *blade);
    for (const auto& t : blade->get_techniques()) { WARN("knife technique " << t.str()); }
    auto& knife = add(std::move(blade));

    auto gun = item::spawn("glock_19", calendar::turn);
    gun->ammo_set(itype_id("9mm"), 10);
    weapon("pistol plain", *gun);
    auto ranged = damage_instance();
    ranged.add_damage(DT_BULLET, 7.0f);
    gun->set_ranged_damage_bonus(ranged);
    weapon("pistol damage+7", *gun);
    gun->set_range_bonus(3);
    gun->set_dispersion_bonus(-50);
    gun->set_recoil_bonus(-100);
    weapon("pistol range+3 dispersion-50 recoil-100", *gun);
    auto& pistol = add(std::move(gun));

    auto paper = item::spawn("flyer", calendar::turn);
    WARN("flyer rolled snippet " << paper->snip_id.str());
    auto written = item::spawn("survnote", calendar::turn);
    WARN(
        "survnote rolled snippet " << written->snip_id.str() << " name '" << written->tname() << "'");
    add(std::move(paper));
    add(std::move(written));

    auto radio = item::spawn("radio_on", calendar::turn);
    radio->frequency = 7;
    radio->ammo_set(itype_id("battery"), 50);
    add(std::move(radio));

    auto badge = item::spawn("rad_badge", calendar::turn);
    badge->irradiation = 45;
    auto& worn_badge = add(std::move(badge));
    WARN("badge tname '" << worn_badge.tname() << "'");

    // Light is a field that BN only fills from a save.
    auto text = std::istringstream(
        R"({"typeid":"rock","light":300,"light_width":30,"light_dir":90,"burnt":1})");
    auto jsin = JsonIn(text);
    auto glow = item::spawn(jsin);
    REQUIRE(glow);
    WARN("glow rock tname '" << glow->tname() << "'");
    add(std::move(glow));

    CHECK(label.tname().find("Old Faithful") != std::string::npos);
    CHECK(sheet.get_components().size() == 4);
    CHECK(knife.get_melee_damage_bonus().total_damage() == 11.0f);
    CHECK(pistol.get_range_bonus() == 3);
    CHECK(burnt.burnt == 3);
    capture("kept");

    who.set_skill_level(skill_id("tailor"), 10);
    who.set_skill_level(skill_id("fabrication"), 10);
    for (const auto* id : {"scissors", "sewing_kit"}) {
        auto tool = item::spawn(id, calendar::turn);
        if (tool->typeId() == itype_id("sewing_kit")) {
            tool->ammo_set(itype_id("thread"), 100);
        }
        add(std::move(tool));
    }
    here.i_clear(who.bub_pos() + point_south);
    crafting::complete_disassemble(who, iuse_location(sheet, 1), who.bub_pos());
    for (const auto& p : here.points_in_radius(who.bub_pos(), 1)) {
        for (const auto* it : here.i_at(p)) {
            WARN("disassembled on floor " << it->typeId().str() << " x" << it->charges);
        }
    }
    for (const auto* it : who.inv_dump()) {
        WARN("carried after " << it->typeId().str() << " x" << it->charges);
    }
    capture("disassembled");
}

} // namespace
#endif

#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "activity_handlers.h"
#    include "avatar.h"
#    include "calendar.h"
#    include "game.h"
#    include "item.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "native_saves.h"
#    include "player_activity.h"
#    include "type_id.h"
#    include "units_angle.h"
#    include "vehicle/vehicle.h"
#    include "vehicle/vpart_position.h"

#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// Everything that a fitted mod changes on a tool, in one line.
auto describe(const item& tool) -> std::string {
    auto out = tool.typeId().str() + " \"" + tool.tname() + "\" mods";
    for (const auto* const mod : tool.toolmods()) {
        out += " " + mod->typeId().str()
             + (mod->has_flag(flag_id("IRREMOVABLE")) ? "(IRREMOVABLE)" : "");
    }
    out += " cell ";
    out += tool.magazine_current() ? tool.magazine_current()->typeId().str() : "none";
    out += " charges " + std::to_string(tool.ammo_remaining()) + "/"
         + std::to_string(tool.ammo_capacity()) + " integral "
         + std::to_string(tool.magazine_integral()) + " reloadable "
         + std::to_string(tool.is_reloadable()) + " weight_g "
         + std::to_string(units::to_gram(tool.weight())) + " volume_ml "
         + std::to_string(units::to_milliliter(tool.volume())) + " accepts";
    for (const auto& magazine : tool.magazine_compatible()) { out += " " + magazine.str(); }
    return out;
}

/// Run BN's own activity, whose end fits the mod and sets the tag.
auto fit(item& tool, item& mod) -> void {
    auto& who = get_avatar();
    who.assign_activity(activity_id("ACT_TOOLMOD_ADD"), 1, -1);
    who.activity->add_tool(&tool);
    who.activity->targets.emplace_back(&mod);
    activity_handlers::toolmod_add_finish(&*who.activity, &who);
    who.cancel_activity();
}

auto loaded_cell(const std::string& id, const int charges) -> detached_ptr<item> {
    auto cell = item::spawn(id);
    cell->ammo_set(itype_id("battery"), charges);
    return cell;
}

/// Fit tool modifications with BN and save tools that are carried, on the ground and in the
/// cargo of a vehicle, so CRT can import them with their mods, cells and tags.
TEST_CASE_METHOD(native_saves, "rusty_twilight_toolmods", "[.][crt_native_toolmods]") {
    prepare("CRT Tinker");
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& who = get_avatar();
    who.unset_mutation(trait_id("DEBUG_STORAGE"));
    auto& here = get_map();
    const auto roll = rng_scope{2654435761U};
    REQUIRE_FALSE(who.wear_item(item::spawn("backpack"), false));
    const auto carry = [&](const std::string& id) -> item& {
        return who.i_add(item::spawn(id), false);
    };

    auto& flashlight = carry("flashlight");
    WARN("before " << describe(flashlight));
    CHECK(flashlight.is_reloadable_with(itype_id("light_plus_battery_cell")));
    fit(flashlight, carry("magazine_battery_medium_mod"));
    flashlight.put_in(loaded_cell("medium_battery_cell", 40));
    WARN("after " << describe(flashlight));
    CHECK(flashlight.ammo_capacity() == 500);
    CHECK(flashlight.ammo_remaining() == 40);
    CHECK(flashlight.is_reloadable_with(itype_id("medium_plus_battery_cell")));
    CHECK_FALSE(flashlight.is_reloadable_with(itype_id("light_battery_cell")));

    // The only mod of the data that is fitted without the tag, as a new character gets it.
    auto& radio = carry("two_way_radio");
    WARN("before " << describe(radio));
    radio.put_in(item::spawn("battery_ups"));
    WARN("after " << describe(radio));

    auto& shears = carry("elec_shears");
    shears.charges = 0;
    WARN("before " << describe(shears));
    fit(shears, carry("magazine_battery_medium_mod"));
    WARN("after " << describe(shears));
    CHECK_FALSE(shears.magazine_integral());

    auto& hotplate = carry("hotplate");
    WARN("before " << describe(hotplate));
    REQUIRE(hotplate.magazine_current() == nullptr);
    fit(hotplate, carry("battery_ups"));
    WARN("after " << describe(hotplate));
    CHECK_FALSE(hotplate.is_reloadable());

    const auto ground = who.bub_pos() + point(2, 0);
    auto placed = item::spawn("flashlight");
    auto& lamp = *placed;
    here.add_item(ground, std::move(placed));
    fit(lamp, carry("magazine_battery_heavy_mod"));
    WARN("ground " << describe(lamp));

    const auto cart = who.bub_pos() + point(-2, 0);
    auto* const veh = here.add_vehicle(vproto_id("none"), cart, 0_degrees, 0, 0, false);
    REQUIRE(veh != nullptr);
    REQUIRE(veh->install_part(tripoint_mnt_veh{}, vpart_id("frame_vertical"), true) >= 0);
    const auto trunk = veh->install_part(tripoint_mnt_veh{}, vpart_id("trunk"), true);
    REQUIRE(trunk >= 0);
    here.add_vehicle_to_cache(veh);
    auto iron = item::spawn("soldering_iron");
    auto& stored = *iron;
    REQUIRE_FALSE(veh->add_item(trunk, std::move(iron)));
    fit(stored, carry("magazine_battery_mod"));
    WARN("cargo " << describe(stored));

    for (const auto* const tool : {&flashlight, &radio, &shears, &hotplate}) {
        WARN("saved carried " << describe(*tool));
    }
    who.set_moves(0);
    capture("toolmods");
}

} // namespace
#endif

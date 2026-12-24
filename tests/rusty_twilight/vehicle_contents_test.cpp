#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "coordinates.h"
#    include "game.h"
#    include "item.h"
#    include "json.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "native_saves.h"
#    include "type_id.h"
#    include "vehicle/veh_type.h"
#    include "vehicle/vehicle.h"
#    include "vehicle/vehicle_part.h"

#    include <iostream>
#    include <sstream>
#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

auto describe(const item& it) -> std::string {
    auto out = std::ostringstream{};
    out << it.typeId().str() << " charges " << it.charges << " ammo_current "
        << it.ammo_current().str() << " ammo_remaining " << it.ammo_remaining();
    if (it.magazine_current() != nullptr) {
        out << " magazine " << it.magazine_current()->typeId().str();
    }
    out << " contents [";
    for (const auto* const inside : it.contents.all_items_top()) {
        out << inside->typeId().str() << " x" << inside->charges << "; ";
    }
    auto json_text = std::ostringstream{};
    JsonOut json(json_text);
    it.serialize(json);
    out << "] json " << json_text.str();
    return out.str();
}

/// Turrets with loose ammunition, a belt, a tank and a battery, and three fuel cell parts with
/// fuel. Save the vehicle, print the saved part records and the item that the removal of each
/// part gives.
TEST_CASE_METHOD(
    native_saves, "rusty_twilight_vehicle_contents", "[.][crt_native_b_vehicle_contents]") {
    prepare("CRT Gunner", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    const auto roll = rng_scope{2654435761U};
    auto& here = get_map();
    const auto base = get_avatar().bub_pos() + point(7, 0);
    for (const auto& p : here.points_in_radius(base, 6)) {
        here.ter_set(p, ter_id("t_dirt"));
        here.furn_set(p, furn_id("f_null"));
        here.i_clear(p);
    }
    auto* const v = here.add_vehicle(vproto_id("none"), base, 0_degrees, 0, 0, false);
    REQUIRE(v != nullptr);
    v->name = "CRT Gun Cart";
    const auto add = [&](const int x, const int y, const std::string& id) -> int {
        const auto mount = tripoint_mnt_veh(x, y, 0);
        REQUIRE(v->install_part(mount, vpart_id("frame_vertical"), true) >= 0);
        const auto part = v->install_part(mount, vpart_id(id), true);
        REQUIRE(part >= 0);
        return part;
    };
    const auto rifle = add(0, 0, "m249");
    const auto m240 = add(1, 0, "mounted_m240");
    const auto browning = add(2, 0, "mounted_browning");
    const auto launcher = add(-1, 0, "mounted_mk19");
    const auto flamer = add(0, 1, "flamethrower");
    const auto laser = add(1, 1, "laser_rifle");
    const auto empty_gun = add(2, 1, "mounted_m134");
    const auto reactor = add(0, -1, "minireactor");
    const auto hydrogen = add(1, -1, "hydrogen_cell_part");
    const auto generator = add(2, -1, "vp_plut_generator");
    add(-1, -1, "storage_battery");
    add(-1, 1, "tank_medium");
    here.add_vehicle_to_cache(v);

    const auto load = [&](const int part, const int count) {
        const auto ammo = v->part(part).get_base().ammo_default();
        const auto set = v->part(part).ammo_set(ammo, count);
        std::cout << "MEASURE contents ammo_set " << v->part(part).info().get_id().str() << " "
                  << ammo.str() << " asked " << count << " got " << set << std::endl;
    };
    load(rifle, 137);
    load(m240, 61);
    load(browning, 23);
    load(launcher, 7);
    load(laser, -1);
    load(reactor, 1234);
    load(hydrogen, 250);
    load(generator, 17);
    const auto tank = v->part_count() - 1;
    REQUIRE(v->part(tank).ammo_set(itype_id("napalm"), 300) == 300);

    const auto record = [&](const std::string& stage) {
        for (const auto part :
             {rifle, m240, browning, launcher, flamer, laser, empty_gun, reactor, hydrogen,
              generator, tank}) {
            auto& vp = v->part(part);
            const auto id = vp.info().get_id().str();
            std::cout << "MEASURE contents " << stage << " part " << id << " mount " << vp.mount.x()
                      << "," << vp.mount.y() << " turret " << vp.is_turret() << " reactor "
                      << vp.is_reactor() << " fuel_store " << vp.is_fuel_store() << " use_tanks "
                      << vp.info().has_flag("USE_TANKS") << " ammo_current "
                      << vp.ammo_current().str() << " ammo_remaining " << vp.ammo_remaining()
                      << std::endl;
            std::cout << "MEASURE contents " << stage << " base " << id << " : "
                      << describe(vp.get_base()) << std::endl;
        }
        capture(stage);
    };
    record("loaded");
    for (const auto part :
         {rifle, m240, browning, launcher, flamer, laser, empty_gun, reactor, hydrogen,
          generator}) {
        const auto removed = v->part(part).properties_to_item();
        std::cout << "MEASURE contents removal " << v->part(part).info().get_id().str() << " gives "
                  << describe(*removed) << std::endl;
    }
}

} // namespace
#endif

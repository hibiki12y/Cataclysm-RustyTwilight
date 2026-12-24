#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "coordinates.h"
#    include "game.h"
#    include "item.h"
#    include "map/map.h"
#    include "native_saves.h"
#    include "type_id.h"
#    include "vehicle/veh_type.h"
#    include "vehicle/vehicle.h"
#    include "vehicle/vehicle_part.h"
#    include "vehicle/vpart_position.h"

#    include <array>
#    include <iostream>
#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// BN saves for each vehicle part whether it is open, switched on and how bloody it is, and
/// for each mount a label. Lamps draw power and go out with the battery, the atomic lamp does
/// not. Save one vehicle lit, drained by 40 turns, with an empty battery, after the blackout
/// of the next turn and with everything off again.
TEST_CASE_METHOD(native_saves, "rusty_twilight_vehicle_parts", "[.][crt_native_vehicle_parts]") {
    prepare("CRT Electrician", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& here = get_map();
    const auto origin = get_avatar().bub_pos();
    const auto base = origin + point(7, 0);
    for (const auto& p : here.points_in_radius(base, 5)) {
        here.ter_set(p, ter_id("t_dirt"));
        here.furn_set(p, furn_id("f_null"));
        here.i_clear(p);
    }
    auto* const v = here.add_vehicle(vproto_id("none"), base, 0_degrees, 0, 0, false);
    REQUIRE(v != nullptr);
    v->name = "CRT Lamp Cart";
    const auto add = [&](const int x, const int y, const std::string& id) -> int {
        const auto mount = tripoint_mnt_veh(x, y, 0);
        REQUIRE(v->install_part(mount, vpart_id("frame_vertical"), true) >= 0);
        const auto part = v->install_part(mount, vpart_id(id), true);
        REQUIRE(part >= 0);
        return part;
    };
    const auto battery = add(0, 0, "storage_battery");
    const auto headlight = add(1, 0, "headlight");
    const auto dashboard = add(2, 0, "dashboard");
    const auto aisle = add(0, 1, "aisle_lights");
    const auto atomic = add(1, 1, "atomic_lamp");
    const auto door = add(2, 1, "door_opaque");
    const auto curtain = add(0, -1, "v_curtain");
    here.add_vehicle_to_cache(v);
    const auto bat = itype_id("battery");
    v->part(battery).ammo_set(bat, 500);
    REQUIRE(v->fuel_left(bat, false) == 500);
    const auto switches = std::array{headlight, dashboard, aisle, atomic};

    const auto label_at = [&](const int part) { return vpart_position(*v, part); };
    const auto record = [&](const std::string& stage) {
        for (auto i = 0; i < v->part_count(); ++i) {
            const auto& part = v->part(i);
            std::cout << "parts " << stage << " | mount " << part.mount.x() << "," << part.mount.y()
                      << " " << part.info().get_id().str() << " enabled " << part.enabled
                      << " open " << part.open << " blood " << part.blood << "\n";
        }
        std::cout << "parts " << stage << " | charges " << v->fuel_left(bat, false) << " label '"
                  << label_at(headlight).get_label().value_or("") << "' door label '"
                  << label_at(door).get_label().value_or("") << "'\n";
        capture(stage);
    };

    v->open(door);
    v->part(headlight).enabled = true;
    v->part(dashboard).enabled = true;
    v->part(atomic).enabled = true;
    v->part(aisle).enabled = false;
    v->part(curtain).enabled = false;
    v->part(headlight).blood = 250;
    v->part(door).blood = 150;
    label_at(headlight).set_label("CRT <color_red>gas</color> label");
    label_at(door).set_label("Front door");
    REQUIRE(v->part(door).open);
    REQUIRE(v->part(headlight).blood == 250);
    record("lit");

    v->power_parts(40);
    REQUIRE(v->fuel_left(bat, false) == 495);
    CHECK(v->part(headlight).enabled);
    record("drained");

    v->part(battery).ammo_set(bat, 0);
    REQUIRE(v->fuel_left(bat, false) == 0);
    REQUIRE(v->part(headlight).enabled);
    record("dead");

    v->power_parts(1);
    CHECK_FALSE(v->part(headlight).enabled);
    CHECK_FALSE(v->part(dashboard).enabled);
    CHECK(v->part(atomic).enabled);
    record("dark");

    for (const auto part : switches) { v->part(part).enabled = false; }
    v->close(door);
    label_at(headlight).set_label("");
    label_at(door).set_label("");
    v->part(headlight).blood = 0;
    v->part(door).blood = 0;
    REQUIRE_FALSE(v->part(door).open);
    record("closed");
}

} // namespace
#endif

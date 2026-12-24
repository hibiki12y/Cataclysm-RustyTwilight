#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "bionics.h"
#    include "game.h"
#    include "item.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "native_saves.h"
#    include "ranged.h"
#    include "skill.h"
#    include "type_id.h"
#    include "units_energy.h"

#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// The battery charges of every UPS that the survivor carries, in visit order.
auto ups_state() -> std::string {
    auto out = std::string();
    get_avatar().visit_items([&](const item* it) {
        if (it->has_flag(flag_id("IS_UPS"))) {
            out += it->typeId().str() + "=" + std::to_string(it->ammo_remaining()) + " ";
        }
        return VisitResponse::NEXT;
    });
    return out;
}

auto drop_ups() -> void {
    get_avatar().remove_items_with([](detached_ptr<item>&& it) {
        if (it->has_flag(flag_id("IS_UPS"))) {
            const auto gone = std::move(it);
            return VisitResponse::SKIP;
        }
        return VisitResponse::NEXT;
    });
}

auto make_ups(const int charges) -> detached_ptr<item> {
    auto ups = item::spawn("UPS_off", calendar::turn);
    auto cell = item::spawn("heavy_battery_cell", calendar::turn);
    cell->ammo_set(itype_id("battery"), charges);
    ups->put_in(std::move(cell));
    return ups;
}

auto make_adv_ups(const int charges) -> detached_ptr<item> {
    auto ups = item::spawn("adv_UPS_off", calendar::turn);
    ups->ammo_set(itype_id("battery"), charges);
    return ups;
}

/// Save a rifle with a loaded underbarrel shotgun in its own fire mode together with
/// UPS guns, then fire them and record how much power each shot takes.
TEST_CASE_METHOD(native_saves, "rusty_twilight_gun_ups", "[.][crt_native_gun_ups]") {
    prepare("CRT Gunner", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& who = get_avatar();
    auto& here = get_map();
    const auto roll = rng_scope{2654435761U};
    const auto target = who.bub_pos() + point(3, 0);
    who.set_skill_level(skill_id("gun"), 10);
    who.set_skill_level(skill_id("rifle"), 10);
    who.str_max = 14;
    who.str_cur = 14;
    REQUIRE(who.wear_item(item::spawn("backpack"), false) == nullptr);
    REQUIRE(who.wear_item(item::spawn("backpack_hiking"), false) == nullptr);

    auto rifle = item::spawn("m4a1", calendar::turn);
    auto mag = item::spawn("stanag30", calendar::turn);
    mag->ammo_set(itype_id("556"), 20);
    rifle->put_in(std::move(mag));
    auto under = item::spawn("masterkey", calendar::turn);
    under->ammo_set(itype_id("shot_00"), 3);
    rifle->put_in(std::move(under));
    auto& m4 = *rifle;
    REQUIRE_FALSE(who.wield(std::move(rifle)));
    for (const auto& [id, mode] : m4.gun_all_modes()) {
        WARN("m4a1 mode " << id.str() << " name " << mode.name() << " qty " << mode.qty
                          << " target " << mode.target->typeId().str());
    }
    REQUIRE(m4.gun_set_mode(gun_mode_id("MASTERKEY_DEFAULT")));

    auto laser = item::spawn("laser_rifle", calendar::turn);
    REQUIRE(laser->gun_set_mode(gun_mode_id("AUTO")));
    auto& a7 = who.i_add(std::move(laser), false);
    auto& v29 = who.i_add(item::spawn("v29", calendar::turn), false);
    auto boosted = item::spawn("laser_rifle", calendar::turn);
    boosted->put_in(item::spawn("high_density_capacitor", calendar::turn));
    auto& strong = who.i_add(std::move(boosted), false);
    auto saving = item::spawn("laser_rifle", calendar::turn);
    saving->put_in(item::spawn("mod_makeshift_capacitor", calendar::turn));
    auto& weak = who.i_add(std::move(saving), false);
    for (const auto* const gun : {&a7, &v29, &strong, &weak}) {
        WARN("drain " << gun->typeId().str() << " mods " << gun->gunmods().size() << " = "
                      << gun->get_gun_ups_drain() << " ammo_required " << gun->ammo_required());
    }
    for (const auto* const id : {"emp_gun", "laser_cannon", "laser_rifle_cheap", "v29"}) {
        WARN("plain drain " << id << " = " << item::spawn(id)->get_gun_ups_drain());
    }

    who.i_add(make_ups(100), false);
    WARN("loaded: " << ups_state() << " charges_of " << who.charges_of(itype_id("UPS")));
    capture("ups_loaded");

    const auto check = [&](const std::string& what, item& gun) {
        auto messages = std::vector<std::string>();
        const auto ok = ranged::gunmode_checks_weapon(who, here, messages, gun.gun_current_mode());
        WARN(what << " may fire " << ok);
        for (const auto& m : messages) { WARN(what << " refusal: " << m); }
        return ok;
    };
    const auto fire = [&](const std::string& what, item& gun, const int shots) {
        const auto before = ups_state();
        const auto power = units::to_kilojoule(who.get_power_level());
        const auto moves = who.get_moves();
        who.set_moves(1000);
        who.recoil = 0;
        const auto fired = ranged::fire_gun(who, target, shots, gun, nullptr);
        WARN(what << ": asked " << shots << " fired " << fired << " ups " << before << "-> "
                  << ups_state() << " bionic kJ " << power << " -> "
                  << units::to_kilojoule(who.get_power_level()) << " ammo left "
                  << gun.ammo_remaining());
        who.set_moves(moves);
        return fired;
    };

    // The underbarrel fires its own shells and leaves the rifle magazine alone.
    const auto mode = m4.gun_current_mode();
    CHECK(mode.target->typeId() == itype_id("masterkey"));
    fire("masterkey", *mode.target, 1);
    CHECK(mode.target->ammo_remaining() == 2);
    CHECK(m4.ammo_remaining() == 20);

    // An AUTO burst of 4 with power for 2.5 shots stops after 2.
    CHECK(check("a7 at 100", a7));
    CHECK(fire("a7 burst", a7, a7.gun_current_mode().qty) == 2);
    CHECK_FALSE(check("a7 at 20", a7));
    CHECK(check("v29 at 20", v29));
    CHECK(fire("v29", v29, 1) == 1);
    CHECK_FALSE(check("v29 at 0", v29));
    capture("ups_fired");

    // Two UPS together pay for one shot.
    drop_ups();
    who.i_add(make_ups(30), false);
    who.i_add(make_ups(30), false);
    WARN("two: " << ups_state() << " charges_of " << who.charges_of(itype_id("UPS")));
    capture("ups_two");
    CHECK(fire("a7 from two", a7, 1) == 1);
    CHECK(ups_state() == "UPS_off=0 UPS_off=20 ");

    // One charge of an advanced UPS gives two charges of power.
    drop_ups();
    who.i_add(make_adv_ups(50), false);
    WARN("adv: " << ups_state() << " charges_of " << who.charges_of(itype_id("UPS")));
    capture("ups_advanced");
    fire("a7 from advanced", a7, 1);
    CHECK(ups_state() == "adv_UPS_off=30 ");
    fire("boosted from advanced", strong, 1);
    CHECK(ups_state() == "adv_UPS_off=0 ");
    drop_ups();
    who.i_add(make_adv_ups(50), false);
    fire("makeshift from advanced", weak, 1);
    CHECK(ups_state() == "adv_UPS_off=40 ");
    check("a7 after advanced", a7);

    // The Unified Power System bionic pays before a carried UPS.
    drop_ups();
    who.add_bionic(bionic_id("bio_ups"));
    who.set_max_power_level(500_kJ);
    who.set_power_level(50_kJ);
    REQUIRE(who.activate_bionic(who.get_bionic_state(bionic_id("bio_ups"))));
    who.i_add(make_ups(100), false);
    WARN("bio_ups: " << ups_state() << " charges_of " << who.charges_of(itype_id("UPS")));
    capture("ups_bionic");
    fire("a7 with bio_ups", a7, 1);
    CHECK(units::to_kilojoule(who.get_power_level()) == 10);
    CHECK(ups_state() == "UPS_off=100 ");
    fire("a7 with bio_ups again", a7, 1);
    CHECK(units::to_kilojoule(who.get_power_level()) == 0);
    CHECK(ups_state() == "UPS_off=70 ");
}

} // namespace
#endif

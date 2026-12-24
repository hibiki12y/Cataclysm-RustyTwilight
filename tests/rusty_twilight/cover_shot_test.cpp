#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "game.h"
#    include "game/damage.h"
#    include "item.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "native_saves.h"
#    include "projectile.h"
#    include "type_id.h"
#    include "units_angle.h"
#    include "vehicle/vehicle.h"
#    include "vehicle/vehicle_part.h"

#    include <array>
#    include <map>
#    include <string>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// The projectile of a loaded gun, built from the same item values as BN's make_gun_projectile.
auto gun_round(const std::string& gun_id, const std::string& ammo) -> projectile {
    auto gun = item::spawn(gun_id);
    gun->ammo_set(itype_id(ammo), 1);
    auto proj = projectile();
    proj.speed = gun->gun_speed();
    proj.impact = gun->gun_damage();
    proj.range = gun->gun_range();
    for (const auto& effect : gun->ammo_effects()) { proj.add_effect(effect); }
    const auto pellets = gun->ammo_effects().contains(ammo_effect_str_id("SHOT"));
    if (pellets) { proj.add_effect(ammo_effect_str_id("WIDE")); }
    return proj;
}

struct left_over {
    double damage = 0;
    double penetration = 0;
};

auto rest_of(const projectile& proj) -> left_over {
    if (proj.impact.damage_units.empty()) { return {}; }
    return {.damage = proj.impact.total_damage(),
            .penetration = proj.impact.damage_units.front().res_pen};
}

/// What stands on the tile that is shot. An empty vehicle part means no vehicle.
struct target_tile {
    std::string name;
    std::string ter = "t_floor";
    std::string furn = "f_null";
    std::string part = {};
};

/// Make the tile new: no items, no fields, no vehicle. Returns the vehicle if the tile has one.
auto build(const target_tile& t, const tripoint_bub_ms& p) -> vehicle* {
    auto& here = get_map();
    if (const auto old = here.veh_at(p)) { here.destroy_vehicle(&old->vehicle()); }
    here.i_clear(p);
    clear_fields(0);
    here.ter_set(p, ter_id(t.ter));
    here.furn_set(p, furn_id(t.furn));
    if (t.part.empty()) { return nullptr; }
    auto* const veh = here.add_vehicle(vproto_id("none"), p, 0_degrees, 0, 0, false);
    REQUIRE(veh != nullptr);
    REQUIRE(veh->install_part(tripoint_mnt_veh{}, vpart_id(t.part), true) >= 0);
    here.add_vehicle_to_cache(veh);
    REQUIRE(here.veh_at(p).has_value());
    return veh;
}

struct volley {
    projectile proj;
    int distance = 5;
    bool hit_items = false;
    int shots = 200;
    unsigned int seed = 2654435761U;
};

/// Shoot a fresh tile again and again with the same projectile and count every distinct result:
/// the damage and penetration that go on, terrain, furniture and the health of the vehicle part.
auto measure(
    const std::string& label, const target_tile& t, const tripoint_bub_ms& p, const volley& v)
    -> std::map<std::string, int> {
    auto& here = get_map();
    const auto roll = rng_scope{v.seed};
    auto seen = std::map<std::string, int>();
    for (auto n = 0; n < v.shots; ++n) {
        auto* const veh = build(t, p);
        auto proj = v.proj;
        here.shoot(p + point(-v.distance, 0), p, proj, v.hit_items);
        const auto rest = rest_of(proj);
        auto text =
            "dam " + std::to_string(rest.damage) + " pen " + std::to_string(rest.penetration)
            + " ter " + here.ter(p).id().str() + " furn " + here.furn(p).id().str();
        if (veh != nullptr) { text += " part_hp " + std::to_string(veh->part(0).hp()); }
        ++seen[text];
    }
    const auto in = rest_of(v.proj);
    for (const auto& [text, count] : seen) {
        WARN(label << " " << t.name << " in " << in.damage << "/" << in.penetration << " dist "
                   << v.distance << " aimed " << v.hit_items << " seed " << v.seed << ": " << count
                   << "/" << v.shots << " " << text);
    }
    build({.name = "clear"}, p);
    return seen;
}

/// Shoot glass, doors, a wall, furniture and a windshield with the same two 9 mm rounds through
/// the real map::shoot and record what is left of each shot and of the tile. Then save a row of
/// these tiles before and after one shot each, so CRT can import and shoot the same things.
TEST_CASE_METHOD(native_saves, "rusty_twilight_cover_shot", "[.][crt_native_cover_shot]") {
    prepare("CRT Cover", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& here = get_map();
    const auto origin = get_avatar().bub_pos();
    const auto spot = origin + point(2, 0);
    const auto tiles = std::array{
        target_tile{.name = "window", .ter = "t_window"},
        target_tile{.name = "window_domestic", .ter = "t_window_domestic"},
        target_tile{.name = "window_open", .ter = "t_window_open"},
        target_tile{.name = "door_c", .ter = "t_door_c"},
        target_tile{.name = "wall", .ter = "t_wall"},
        target_tile{.name = "table", .furn = "f_table"},
        target_tile{.name = "bookcase", .furn = "f_bookcase"},
        target_tile{.name = "windshield", .part = "windshield"},
        target_tile{.name = "chainfence", .ter = "t_chainfence"}};
    const auto rounds = std::array{
        std::pair{std::string("9mm"), gun_round("glock_19", "9mm")},
        std::pair{std::string("9mmfmj"), gun_round("glock_19", "9mmfmj")}};
    for (const auto& [ammo, proj] : rounds) {
        for (const auto& t : tiles) { measure(ammo, t, spot, {.proj = proj}); }
        // An aimed shot always meets furniture that an unaimed shot can fly over.
        measure(ammo, tiles[5], spot, {.proj = proj, .hit_items = true});
        // At distance 1 the door meets a breaching roll and no random one.
        measure(ammo, tiles[3], spot, {.proj = proj, .distance = 1});
    }
    const auto buck = gun_round("remington_870", "shot_00");
    measure("shot_00", tiles[3], spot, {.proj = buck, .distance = 1});
    measure("shot_00", tiles[3], spot, {.proj = buck, .distance = 2});
    // The values of a .308 round without the bonus of a gun.
    auto rifle = projectile();
    rifle.impact = damage_instance(DT_BULLET, 55.0F, 24.0F);
    rifle.speed = 1000;
    measure("308", tiles[3], spot, {.proj = rifle});
    measure("308", tiles[4], spot, {.proj = rifle});
    measure("308", tiles[6], spot, {.proj = rifle});
    // NO_PENETRATE_OBSTACLES stops at terrain, and BN does not apply it to vehicle parts.
    auto stopper = projectile();
    stopper.impact = damage_instance(DT_BULLET, 150.0F, 69.0F);
    stopper.speed = 1000;
    stopper.add_effect(ammo_effect_str_id("NO_PENETRATE_OBSTACLES"));
    const auto walled = measure("no_penetrate", tiles[4], spot, {.proj = stopper, .shots = 20});
    for (const auto& [text, count] : walled) { CHECK(text.starts_with("dam 0.000000")); }
    const auto shielded = measure("no_penetrate", tiles[7], spot, {.proj = stopper, .shots = 20});
    for (const auto& [text, count] : shielded) { CHECK_FALSE(text.starts_with("dam 0.000000")); }

    // One row of the same things, two squares east, one shot of 9 mm at each, from distance 5.
    const auto row = std::array<std::pair<int, size_t>, 7>{
        std::pair{-3, size_t{0}}, std::pair{-2, size_t{1}}, std::pair{-1, size_t{3}},
        std::pair{0, size_t{4}},  std::pair{1, size_t{5}},  std::pair{2, size_t{6}},
        std::pair{3, size_t{7}}};
    for (const auto& [y, index] : row) { build(tiles[index], origin + point(2, y)); }
    here.build_map_cache(0);
    capture("cover_before");
    {
        const auto roll = rng_scope{2654435761U};
        for (const auto& [y, index] : row) {
            const auto p = origin + point(2, y);
            auto proj = rounds[0].second;
            here.shoot(p + point(-5, 0), p, proj, true);
            const auto rest = rest_of(proj);
            auto text =
                std::string("row ") + tiles[index].name + " y " + std::to_string(y) + " left "
                + std::to_string(rest.damage) + "/" + std::to_string(rest.penetration) + " ter "
                + here.ter(p).id().str() + " furn " + here.furn(p).id().str();
            if (const auto part = here.veh_at(p)) {
                text += " part_hp " + std::to_string(part->vehicle().part(0).hp());
            }
            WARN(text);
        }
    }
    here.build_map_cache(0);
    capture("cover_after");
}

} // namespace
#endif

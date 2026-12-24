#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "../map_helpers.h"
#    include "avatar.h"
#    include "calendar.h"
#    include "coordinates.h"
#    include "game.h"
#    include "item.h"
#    include "map/map.h"
#    include "math/rng_scope.h"
#    include "monster.h"
#    include "native_saves.h"
#    include "type_id.h"
#    include "vehicle/veh_type.h"
#    include "vehicle/vehicle.h"
#    include "vehicle/vehicle_part.h"
#    include "vehicle/vpart_position.h"

#    include <array>
#    include <iostream>
#    include <optional>
#    include <set>
#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

/// A mount of a vehicle and a free square beside it, from which a monster can reach it.
struct approach {
    int part;
    tripoint_bub_ms square;
    tripoint_bub_ms outside;
    point outward;
};

auto part_square(const vehicle& v, const int part) -> tripoint_bub_ms {
    return v.bub_part_location(part);
}

/// The first part that `wanted` accepts and that has a square without a vehicle beside it.
template <typename F> auto find_approach(vehicle& v, F wanted) -> std::optional<approach> {
    auto& here = get_map();
    for (auto i = 0; i < v.part_count(); ++i) {
        if (!wanted(v.cpart(i))) { continue; }
        const auto square = part_square(v, i);
        for (const auto step : {point(0, -1), point(0, 1), point(-1, 0), point(1, 0)}) {
            const auto outside = square + step;
            if (!here.veh_at(outside) && g->critter_at(outside) == nullptr) {
                return approach{.part = i, .square = square, .outside = outside, .outward = step};
            }
        }
    }
    return std::nullopt;
}

/// Print each part on the mount with its remaining health and the damage of its item.
auto report_mount(const std::string& stage, vehicle& v, const int part) -> void {
    const auto mount = v.cpart(part).mount;
    for (const auto i : v.parts_at_relative(mount, true)) {
        const auto& p = v.cpart(i);
        std::cout << "monveh " << stage << " | mount " << mount.x() << "," << mount.y() << " "
                  << p.info().get_id().str() << " hp " << p.hp() << "/" << p.info().durability
                  << " item_damage " << p.damage() << "\n";
    }
}

/// The squares under the vehicle, one line for each mount.
auto report_squares(const std::string& stage, const vehicle& v) -> void {
    auto squares = std::set<std::pair<int, int>>();
    for (auto i = 0; i < v.part_count(); ++i) {
        const auto abs = v.abs_part_location(i);
        squares.emplace(abs.x(), abs.y());
    }
    for (const auto& [x, y] : squares) {
        std::cout << "monveh " << stage << " | square " << x << "," << y << "\n";
    }
}

auto report_monster(const std::string& stage, const monster& m) -> void {
    std::cout << "monveh " << stage << " | " << m.type->id.str() << " abs " << m.abs_pos().x()
              << "," << m.abs_pos().y() << " moves " << m.moves << "\n";
}

/// Empty the yard of the stage before and lay bare ground. Moving the survivor can shift the
/// loaded map, so the test keeps its own place as an absolute square.
auto clear_yard(const tripoint_abs_ms& home) -> void {
    auto& here = get_map();
    auto& who = get_avatar();
    if (who.in_vehicle) { here.unboard_vehicle(who.bub_pos()); }
    clear_creatures();
    clear_vehicles();
    who.setpos(abs_to_bub(home));
    for (const auto& p : here.points_in_radius(who.bub_pos(), 14)) {
        here.i_clear(p);
        here.ter_set(p, ter_id("t_dirt"));
        here.furn_set(p, furn_id("f_null"));
    }
}

auto place(const std::string& id, const tripoint_bub_ms& p) -> monster& {
    auto* const m = g->place_critter_at(mtype_id(id), p);
    REQUIRE(m != nullptr);
    m->no_extra_death_drops = true;
    m->set_moves(0);
    return *m;
}

auto is_door(const vehicle_part& p) -> bool {
    return p.info().has_flag("OPENABLE") && p.info().has_flag("OBSTACLE")
        && p.info().has_flag("BOARDABLE");
}

/// Monsters bash the vehicle in their way (monster::bash_at), a group adds its force, an open
/// bed lets them climb on and PUSH_VEH monsters shove a light vehicle (monster::shove_vehicle).
/// Each stage calls the BN action itself and saves directly after it, so the health of the parts,
/// the position and the move debt are those of one action. BN picks the part that a blow hits at
/// random, so the amounts matter and not which part took them.
TEST_CASE_METHOD(
    native_saves, "rusty_twilight_monster_vehicles", "[.][crt_native_monster_vehicles]") {
    prepare("CRT Passenger", point(8, 8));
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& here = get_map();
    auto& who = get_avatar();
    const auto home = who.abs_pos();
    const auto roll = rng_scope{2654435761U};

    const auto car = [&](const std::string& stage) -> std::pair<vehicle*, approach> {
        clear_yard(home);
        const auto base = abs_to_bub(home) + point(6, 0);
        auto* const v = here.add_vehicle(vproto_id("car"), base, 0_degrees, 0, 0, false);
        REQUIRE(v != nullptr);
        for (auto i = 0; i < v->part_count(); ++i) {
            if (v->cpart(i).info().has_flag("OPENABLE") && v->cpart(i).open) { v->close(i); }
        }
        auto seat = std::optional<tripoint_bub_ms>();
        for (auto i = 0; i < v->part_count() && !seat; ++i) {
            if (v->cpart(i).info().has_flag("SEAT") && v->cpart(i).info().has_flag("BOARDABLE")) {
                seat = part_square(*v, i);
            }
        }
        REQUIRE(seat);
        here.build_map_cache(0);
        here.board_vehicle(*seat, &who);
        REQUIRE(who.in_vehicle);
        here.build_map_cache(0);
        const auto door = find_approach(*v, is_door);
        REQUIRE(door);
        REQUIRE(here.veh_at(door->square).obstacle_at_part());
        std::cout << "monveh " << stage << " | door square offset from the survivor "
                  << door->square.x() - who.bub_pos().x() << ","
                  << door->square.y() - who.bub_pos().y() << " outward " << door->outward.x << ","
                  << door->outward.y << "\n";
        here.build_map_cache(0);
        return {v, *door};
    };
    const auto lost = [](vehicle& v, const int part) {
        auto sum = 0;
        for (const auto i : v.parts_at_relative(v.cpart(part).mount, true)) {
            sum += v.cpart(i).info().durability - v.cpart(i).hp();
        }
        return sum;
    };

    /// Which parts further blows hit and by how much. The save is already taken.
    const auto more_blows =
        [](const std::string& stage, vehicle& v, const int part, monster& m,
           const tripoint_bub_ms& square) {
            auto seen = std::set<std::pair<std::string, int>>();
            for (auto n = 0; n < 12; ++n) {
                const auto mounted = v.parts_at_relative(v.cpart(part).mount, true);
                auto health = std::vector<int>();
                for (const auto i : mounted) { health.push_back(v.cpart(i).hp()); }
                if (!m.bash_at(square)) { break; }
                for (auto k = size_t{0}; k < mounted.size(); ++k) {
                    const auto& hit = v.cpart(mounted[k]);
                    // Count only blows on a part that they cannot break.
                    if (hit.hp() < health[k] && hit.hp() > 0) {
                        seen.emplace(hit.info().get_id().str(), health[k] - hit.hp());
                    }
                }
            }
            for (const auto& [id, amount] : seen) {
                std::cout << "monveh " << stage << " | a blow takes " << amount << " from " << id
                          << "\n";
            }
        };

    {
        const auto [v, door] = car("closed");
        auto& hulk = place("mon_zombie_hulk", door.outside);
        report_mount("closed start", *v, door.part);
        report_monster("closed start", hulk);
        CHECK(hulk.group_bash_skill(door.square) == 80);
        REQUIRE(hulk.bash_at(door.square));
        report_mount("closed", *v, door.part);
        report_monster("closed", hulk);
        CHECK(hulk.moves == -100);
        CHECK(lost(*v, door.part) > 0);
        capture("closed");
        more_blows("closed", *v, door.part, hulk, door.square);
    }
    {
        const auto [v, door] = car("weak");
        auto& zombie = place("mon_zombie", door.outside);
        const auto before = lost(*v, door.part);
        for (auto n = 0; n < 5; ++n) { REQUIRE(zombie.bash_at(door.square)); }
        report_mount("weak", *v, door.part);
        report_monster("weak", zombie);
        CHECK(zombie.moves == -500);
        CHECK(lost(*v, door.part) == before);
        capture("weak");
    }
    {
        const auto [v, door] = car("crowd");
        const auto across = point(door.outward.y, door.outward.x);
        auto* basher = static_cast<monster*>(nullptr);
        for (auto row = 0; row < 2; ++row) {
            for (auto side = -1; side <= 1; ++side) {
                const auto p =
                    door.outside + point(door.outward.x * row, door.outward.y * row)
                    + point(across.x * side, across.y * side);
                REQUIRE_FALSE(here.veh_at(p));
                auto& m = place("mon_zombie", p);
                if (row == 0 && side == 0) { basher = &m; }
            }
        }
        REQUIRE(basher != nullptr);
        const auto force = basher->group_bash_skill(door.square);
        std::cout << "monveh crowd | group_bash_skill " << force << "\n";
        CHECK(force == 39);
        const auto before = lost(*v, door.part);
        REQUIRE(basher->bash_at(door.square));
        std::cout << "monveh crowd | mount lost " << lost(*v, door.part) - before << "\n";
        report_mount("crowd", *v, door.part);
        report_monster("crowd", *basher);
        capture("crowd");
        more_blows("crowd", *v, door.part, *basher, door.square);
    }
    {
        clear_yard(home);
        const auto base = abs_to_bub(home) + point(6, 0);
        auto* const v = here.add_vehicle(vproto_id("pickup"), base, 0_degrees, 0, 0, false);
        REQUIRE(v != nullptr);
        const auto trunk = find_approach(*v, [](const vehicle_part& p) {
            return p.info().get_id().str().find("trunk") != std::string::npos
                && p.info().has_flag("BOARDABLE") && !p.info().has_flag("OBSTACLE");
        });
        REQUIRE(trunk);
        here.build_map_cache(0);
        auto& zombie = place("mon_zombie", trunk->outside);
        report_mount("bed start", *v, trunk->part);
        report_monster("bed start", zombie);
        const auto cost = here.move_cost(trunk->square);
        REQUIRE(zombie.move_to(trunk->square));
        std::cout << "monveh bed | move_cost of the mount " << cost << "\n";
        report_monster("bed", zombie);
        CHECK(zombie.bub_pos() == trunk->square);
        CHECK(zombie.moves == -250);
        capture("bed");
    }
    {
        clear_yard(home);
        const auto parked = abs_to_bub(home) + point(5, 0);
        auto* const v = here.add_vehicle(vproto_id("motorcycle"), parked, 90_degrees, 0, 0, false);
        REQUIRE(v != nullptr);
        REQUIRE(here.veh_at(parked));
        here.build_map_cache(0);
        auto& brute = place("mon_zombie_brute", parked + point(1, 0));
        const auto origin = v->abs_ms_location();
        std::cout << "monveh shove | mass_g " << units::to_gram(v->total_mass()) << " origin "
                  << origin.x() << "," << origin.y() << "\n";
        report_squares("shove start", *v);
        report_monster("shove start", brute);
        brute.shove_vehicle(who.bub_pos(), parked);
        std::cout << "monveh shove | moves of the shove " << -brute.moves << "\n";
        const auto moved = v->abs_ms_location();
        std::cout << "monveh shove | origin " << moved.x() << "," << moved.y() << " velocity "
                  << v->velocity << "\n";
        CHECK(moved != origin);
        if (!here.veh_at(parked)) { CHECK(brute.move_to(parked)); }
        report_monster("shove", brute);
        report_squares("shove", *v);
        auto mounts = std::set<std::pair<int, int>>();
        for (auto i = 0; i < v->part_count(); ++i) {
            const auto mount = v->cpart(i).mount;
            if (mounts.emplace(mount.x(), mount.y()).second) { report_mount("shove", *v, i); }
        }
        capture("shove");
    }
}

} // namespace
#endif

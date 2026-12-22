#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "coordinates.h"
#    include "enums.h"
#    include "map/field.h"
#    include "map/field_type.h"
#    include "map/map.h"
#    include "map/mapbuffer.h"
#    include "map/submap.h"
#    include "map/submap_fields.h"
#    include "math/rng_scope.h"
#    include "native_saves.h"
#    include "type_id.h"

#    include <algorithm>
#    include <array>
#    include <cstdlib>
#    include <iterator>
#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

constexpr auto yard_width = 36;
constexpr auto yard_height = 24;
constexpr auto one_minute = 60;
constexpr auto ten_minutes = 600;

struct cloud {
    int tiles = 0;
    int total = 0;
    int peak = 0;
};

struct bounds {
    int least = 0;
    int most = 0;
};

/// Every field type of the base game except fd_null, in data order. The test mod adds
/// more types, which CRT does not have.
auto all_kinds() -> std::vector<const field_type*> {
    auto result = std::vector<const field_type*>{};
    for (const auto& type : field_types::get_all()) {
        const auto id = type.id.str();
        if (id.starts_with("fd_") && id != "fd_null") { result.push_back(&type); }
    }
    return result;
}

/// These types fill tiles around them, even through a wall, so they need their own space.
auto fills_neighbours(const field_type& type) -> bool {
    const auto id = type.id.str();
    return type.wandering_field || id == "fd_bees" || id == "fd_shock_vent";
}

auto spreads(const field_type& type) -> bool {
    return type.phase == GAS && type.percent_spread > 0;
}

/// The north-west corner of the test area. It is the corner of a submap, outside the room of the
/// survivor and inside the 5 by 5 overmap tiles that CRT imports.
auto yard_corner() -> tripoint_bub_ms {
    const auto at = get_avatar().bub_pos();
    return tripoint_bub_ms(at.x() - at.x() % SEEX - SEEX, at.y() - at.y() % SEEY + 2 * SEEY, 0);
}

/// Remove all fields and fill the test area with one terrain, below a roof or below the open sky.
auto reset_yard(const std::string& terrain, const bool roofed) -> void {
    auto& here = get_map();
    clear_fields(0);
    calendar::turn = calendar::turn_zero + 12_hours;
    const auto corner = yard_corner();
    const auto above = ter_id(roofed ? "t_flat_roof" : "t_open_air");
    for (auto y = 0; y < yard_height; ++y) {
        for (auto x = 0; x < yard_width; ++x) {
            const auto p = corner + point(x, y);
            here.ter_set(p, ter_id(terrain));
            here.furn_set(p, furn_id("f_null"));
            here.i_clear(p);
            here.set_radiation(p, 0);
            here.ter_set(p + tripoint_rel_ms::above(), above);
        }
    }
}

/// Run the field step of game::world_tick for the test area and the submaps around it.
auto pass_turns(const int turns) -> void {
    auto& here = get_map();
    auto& buffer = here.get_mapbuffer();
    const auto first = project_to<coords::sm>(map_local_to_abs(here, yard_corner()));
    for (auto turn = 0; turn < turns; ++turn) {
        calendar::turn += 1_turns;
        for (auto y = -1; y <= yard_height / SEEY; ++y) {
            for (auto x = -1; x <= yard_width / SEEX; ++x) {
                const auto at = first + point(x, y);
                auto* const sm = buffer.lookup_submap_in_memory(at);
                REQUIRE(sm != nullptr);
                process_fields_in_submap(get_avatar().get_dimension(), *sm, at, buffer);
                sm->last_touched = calendar::turn;
            }
        }
    }
}

auto place(const field_type& type, const tripoint_bub_ms& p, const int intensity) -> void {
    auto& here = get_map();
    REQUIRE(here.add_field(p, type.id.id(), intensity, 0_turns));
    REQUIRE(here.get_field_intensity(p, type.id.id()) == intensity);
}

auto measure(const field_type_id& type, const tripoint_bub_ms& center, const int radius) -> cloud {
    auto& here = get_map();
    auto result = cloud{};
    for (const auto& p : here.points_in_radius(center, radius)) {
        const auto intensity = here.get_field_intensity(p, type);
        result.tiles += intensity > 0;
        result.total += intensity;
        result.peak = std::max(result.peak, intensity);
    }
    return result;
}

/// The possible intensities of a field that cannot leave its tile. A level is lost when 2 dice
/// with as many sides as the age in turns roll more than the half-life. It thus lasts more than
/// half of the half-life. To last longer than the full half-life is possible, but not for the
/// half-lives of a minute or more: the chance is below one in 100,000. The outdoor speedup is added
/// on each attempt of a gas to spread, also when it fails and below a roof. At intensity 1 a gas
/// does not try to spread.
auto expected_in_cell(const field_type& type, const int start, const int turns) -> bounds {
    const auto id = type.id.str();
    if (id == "fd_fire_vent" || id == "fd_flame_burst") { return {}; }
    if (id == "fd_acid_vent") {
        // It loses a level each minute and goes from 1 back to 3. It never makes acid, because BN
        // looks for an acid field that has intensity 0.
        const auto left = (start == 2) == (turns == one_minute) ? 2 : 3;
        return {.least = left, .most = left};
    }
    const auto half_life = to_turns<int>(type.half_life);
    if (half_life == 0) { return {.least = start, .most = start}; }
    // No type has a half-life between 20 seconds and 2 minutes.
    if (half_life <= 20) { return {}; }
    const auto speedup = to_turns<int>(type.outdoor_age_speedup);
    const auto ages_early = spreads(type) && speedup > 0 && start > 1;
    const auto drops_at_once = ages_early && type.percent_spread >= 100 && speedup >= half_life;
    const auto most_lost = turns / (half_life / 2 + 1) + (ages_early ? start - 1 : 0);
    return {.least = std::max(0, start - most_lost),
            .most = std::max(0, (drops_at_once ? 1 : start) - turns / half_life)};
}

/// Save each field type of BN on its own tile and compare how all of them age.
/// - every: all 85 types at their highest intensity, each with a different age.
/// - cells_1 to cells_3: one intensity of each type in a closed cell below a roof, at the start,
///   after a minute and after ten minutes. Rock on all sides stops the spread, so only half-life
///   and speedup change the intensity.
/// - plume: each gas in the middle of a 3 by 3 pen below the open sky. Spread moves intensity
///   and never adds to it.
/// - sources: vents, a rift and bees, which put fields on the tiles around them.
/// The checks are limits that do not depend on the order of the rolls. The seed is fixed, because
/// a few of them have a very small chance to fail.
TEST_CASE_METHOD(native_saves, "rusty_twilight_field_kinds", "[.][crt_native_field_kinds]") {
    prepare("CRT Vapors");
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    auto& here = get_map();
    const auto corner = yard_corner();
    const auto home = project_to<coords::omt>(get_avatar().abs_pos());
    for (const auto& offset : {point(0, 0), point(yard_width - 1, yard_height - 1)}) {
        const auto omt = project_to<coords::omt>(map_local_to_abs(here, corner + offset));
        REQUIRE(std::abs(omt.x() - home.x()) <= 2);
        REQUIRE(std::abs(omt.y() - home.y()) <= 2);
    }
    const auto kinds = all_kinds();
    REQUIRE(kinds.size() == 85);
    const auto count = static_cast<int>(kinds.size());
    const auto cell = [&](const int i) {
        return corner + point(1 + 2 * (i % 10), 1 + 2 * (i / 10));
    };
    const auto build_cells = [&]() {
        reset_yard("t_rock", true);
        for (auto i = 0; i < count; ++i) { here.ter_set(cell(i), ter_id("t_thconc_floor")); }
        here.build_map_cache(0);
    };
    const auto roll = rng_scope{2654435761U};

    build_cells();
    for (auto i = 0; i < count; ++i) {
        const auto& type = *kinds[i];
        place(type, cell(i), type.get_max_intensity());
        here.set_field_age(cell(i), type.id.id(), 1_turns * i);
    }
    capture("every");
    for (auto i = 0; i < count; ++i) {
        const auto& type = *kinds[i];
        CAPTURE(type.id.str());
        CHECK(here.get_field(cell(i)).field_count() == 1);
        CHECK(here.get_field_intensity(cell(i), type.id.id()) == type.get_max_intensity());
        CHECK(here.get_field_age(cell(i), type.id.id()) == 1_turns * i);
    }

    for (auto start = 1; start <= 3; ++start) {
        CAPTURE(start);
        const auto stage = "cells_" + std::to_string(start);
        const auto placed = [&](const field_type& type) {
            return !fills_neighbours(type) && type.get_max_intensity() >= start;
        };
        const auto check = [&](const int turns) {
            for (auto i = 0; i < count; ++i) {
                const auto& type = *kinds[i];
                if (!placed(type)) { continue; }
                const auto left = here.get_field_intensity(cell(i), type.id.id());
                const auto limit = expected_in_cell(type, start, turns);
                CAPTURE(type.id.str(), turns, left);
                CHECK(left >= limit.least);
                CHECK(left <= limit.most);
            }
        };
        build_cells();
        for (auto i = 0; i < count; ++i) {
            if (placed(*kinds[i])) { place(*kinds[i], cell(i), start); }
        }
        capture(stage + "_start");
        pass_turns(one_minute);
        check(one_minute);
        capture(stage + "_minute");
        pass_turns(ten_minutes - one_minute);
        check(ten_minutes);
        capture(stage + "_ten");
    }

    auto gases = std::vector<const field_type*>{};
    std::ranges::copy_if(kinds, std::back_inserter(gases), [](const auto* type) {
        return spreads(*type);
    });
    REQUIRE(gases.size() == 29);
    const auto pen = [&](const size_t i) {
        const auto n = static_cast<int>(i);
        return corner + point(2 + 4 * (n % 6), 2 + 4 * (n / 6));
    };
    reset_yard("t_rock", false);
    for (auto i = size_t{0}; i < gases.size(); ++i) {
        for (const auto& p : here.points_in_radius(pen(i), 1)) {
            here.ter_set(p, ter_id("t_dirt"));
        }
    }
    here.build_map_cache(0);
    for (auto i = size_t{0}; i < gases.size(); ++i) {
        place(*gases[i], pen(i), gases[i]->get_max_intensity());
    }
    const auto stays_in_pens = [&]() {
        for (auto y = 0; y < yard_height; ++y) {
            for (auto x = 0; x < yard_width; ++x) {
                const auto p = corner + point(x, y);
                if (here.impassable(p)) { CHECK(here.get_field(p).field_count() == 0); }
            }
        }
    };
    capture("plume_start");
    pass_turns(one_minute);
    auto after_minute = std::vector<cloud>{};
    for (auto i = size_t{0}; i < gases.size(); ++i) {
        const auto& type = *gases[i];
        const auto now = measure(type.id.id(), pen(i), 1);
        const auto start = type.get_max_intensity();
        const auto half_life = to_turns<int>(type.half_life);
        const auto speedup = to_turns<int>(type.outdoor_age_speedup);
        CAPTURE(type.id.str(), now.tiles, now.total, now.peak);
        CHECK(now.total <= start);
        // A speedup longer than the half-life can remove the whole cloud.
        if (speedup < half_life) { CHECK(now.total >= 1); }
        // Tear gas has no speedup and is too young to lose a level. Smoke is on the limit, because
        // two parts that meet again on one tile add their ages.
        if (speedup == 0 && half_life > 4 * one_minute) { CHECK(now.total == start); }
        if (type.percent_spread >= 100 && speedup >= half_life) { CHECK(now.total < start); }
        if (type.percent_spread >= 25 && speedup < half_life / 4) { CHECK(now.tiles >= 2); }
        after_minute.push_back(now);
    }
    stays_in_pens();
    capture("plume_minute");
    pass_turns(ten_minutes - one_minute);
    for (auto i = size_t{0}; i < gases.size(); ++i) {
        const auto& type = *gases[i];
        const auto now = measure(type.id.id(), pen(i), 1);
        CAPTURE(type.id.str(), now.tiles, now.total, now.peak);
        CHECK(now.total <= after_minute[i].total);
        if (to_turns<int>(type.half_life) * type.get_max_intensity() <= ten_minutes) {
            CHECK(now.total == 0);
        }
    }
    stays_in_pens();
    capture("plume_ten");

    // Each source is in the middle of a submap. A bolt can go 12 tiles, and electricity kills
    // bees, so the shock vent is two submaps away from them.
    struct source {
        std::string id;
        std::string product;
        point offset;
    };
    const auto vents = std::array{
        source{.id = "fd_gas_vent", .product = "fd_toxic_gas", .offset = point(6, 18)},
        source{.id = "fd_smoke_vent", .product = "fd_smoke", .offset = point(18, 6)},
        source{.id = "fd_tindalos_rift", .product = "fd_tindalos_gas", .offset = point(18, 18)}};
    const auto hive = corner + point(6, 6);
    const auto shock = corner + point(30, 18);
    const auto bees = field_type_id("fd_bees");
    REQUIRE(std::ranges::count_if(kinds, [](const auto* type) { return fills_neighbours(*type); })
            == static_cast<int>(vents.size()) + 2);
    reset_yard("t_dirt", false);
    here.build_map_cache(0);
    for (const auto& vent : vents) {
        place(field_type_id(vent.id).obj(), corner + vent.offset, 3);
        CHECK(field_type_id(vent.id)->wandering_field == field_type_id(vent.product));
    }
    place(bees.obj(), hive, 3);
    place(fd_shock_vent.obj(), shock, 1);
    capture("sources_start");
    // A field does nothing on its first turn.
    pass_turns(1);
    for (const auto& vent : vents) {
        CHECK(measure(field_type_id(vent.product), corner + vent.offset, 5).tiles == 0);
    }
    CHECK(here.get_field_intensity(hive, bees) == 3);
    CHECK(measure(fd_electricity, shock, 12).tiles == 0);
    pass_turns(1);
    for (const auto& vent : vents) {
        CAPTURE(vent.id);
        // A vent of intensity 3 fills all tiles at a distance of 2 or less with gas of intensity 3.
        const auto gas = measure(field_type_id(vent.product), corner + vent.offset, 5);
        CHECK(gas.tiles == 25);
        CHECK(gas.total == 75);
        CHECK(measure(field_type_id(vent.product), corner + vent.offset, 2).tiles == 25);
    }
    // The bees move to all 8 tiles around them. The first one that BN tries gets the full swarm
    // and the others get intensity 1.
    const auto swarm = measure(bees, hive, 5);
    CHECK(here.get_field_intensity(hive, bees) == 0);
    CHECK(swarm.tiles == 8);
    CHECK(swarm.total == 10);
    CHECK(swarm.peak == 3);
    CHECK(measure(bees, hive, 1).tiles == 8);
    // A shock vent of intensity 1 goes back to 3 and throws 3 to 6 bolts of electricity.
    CHECK(here.get_field_intensity(shock, fd_shock_vent) == 3);
    CHECK(measure(fd_electricity, shock, 1).tiles >= 1);
    CHECK(measure(fd_electricity, shock, 12).tiles <= 72);
    capture("sources_burst");
    // The swarm grows by one tile in each direction on each turn and would cover the whole map.
    for (const auto& p : here.points_in_radius(hive, 5)) { here.remove_field(p, bees); }
    pass_turns(one_minute - 2);
    for (const auto& vent : vents) {
        CAPTURE(vent.id);
        const auto lasts = field_type_id(vent.id)->half_life == 0_turns;
        CHECK(here.get_field_intensity(corner + vent.offset, field_type_id(vent.id))
              == (lasts ? 3 : 0));
        CHECK(measure(field_type_id(vent.product), corner + vent.offset, 20).tiles > 25);
    }
    CHECK(here.get_field_intensity(shock, fd_shock_vent) >= 1);
    capture("sources_minute");
}

} // namespace
#endif

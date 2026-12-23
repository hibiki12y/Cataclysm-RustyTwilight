#if defined(CATA_SDL)
#    include "../catch/catch.hpp"
#    include "avatar.h"
#    include "calendar.h"
#    include "coordinates.h"
#    include "flag.h"
#    include "game.h"
#    include "item.h"
#    include "itype.h"
#    include "json.h"
#    include "map/map.h"
#    include "map/mapbuffer.h"
#    include "map/submap.h"
#    include "math/rng_scope.h"
#    include "native_saves.h"
#    include "options.h"
#    include "type_id.h"

#    include <sstream>
#    include <algorithm>
#    include <string>
#    include <vector>

namespace {

using crt_test::native_saves;
using crt_test::use_real_mapgen;

struct plot {
    std::string name;
    std::string seed;
    std::string furniture;
    point offset;
    bool from_cataclysm = false;
};

/// Sow a field, a planter and a mushroom rack, and save it four times: just sown, half grown,
/// ripe by age while BN has not updated the furniture, and updated. BN takes at most one growth
/// step for each update of a submap, so the test updates until nothing changes.
TEST_CASE_METHOD(native_saves, "rusty_twilight_crops", "[.][crt_native_crops]") {
    prepare("CRT Farmer");
    set_time(calendar::turn_zero + 12_hours);
    use_real_mapgen();
    REQUIRE(calendar::season_length() == 30_days);
    REQUIRE(get_option<int>("GROWTH_SCALING") == 0);
    auto& here = get_map();
    const auto at = get_avatar().bub_pos();
    const auto sown = calendar::turn;
    const auto plots = std::vector<plot>{
        {.name = "zucchini",
         .seed = "seed_zucchini",
         .furniture = "f_plant_seed",
         .offset = point(-2, -2)},
        {.name = "carrot",
         .seed = "seed_carrot",
         .furniture = "f_plant_seed",
         .offset = point(0, -2)},
        {.name = "planter",
         .seed = "seed_zucchini",
         .furniture = "f_planter_seed",
         .offset = point(2, -2)},
        {.name = "mushroom",
         .seed = "mushroom_culture",
         .furniture = "f_rack_mushroom_seed",
         .offset = point(-2, 2)},
        {.name = "mature",
         .seed = "seed_zucchini",
         .furniture = "f_plant_mature",
         .offset = point(0, 2)},
        {.name = "old",
         .seed = "seed_zucchini",
         .furniture = "f_plant_seed",
         .offset = point(2, 2),
         .from_cataclysm = true}};
    for (const auto& row : plots) {
        const auto p = at + row.offset;
        here.ter_set(p, ter_id("t_dirt"));
        const auto birth = row.from_cataclysm ? calendar::start_of_cataclysm : calendar::turn;
        auto seed = item::spawn(row.seed, birth, 1);
        seed->set_flag(flag_HIDDEN_ITEM);
        if (!row.from_cataclysm) { seed->set_age(0_turns); }
        WARN(
            "sow " << row.name << " bday " << to_turn<int>(seed->birthday()) << " epoch "
                   << to_turns<int>(seed->type->seed->get_plant_epoch()) << " cataclysm "
                   << to_turn<int>(calendar::start_of_cataclysm) << " now "
                   << to_turn<int>(calendar::turn));
        if (row.from_cataclysm) {
            // BN leaves out a birthday at the start of the cataclysm.
            auto out = std::ostringstream{};
            auto jsout = JsonOut(out);
            seed->serialize(jsout);
            REQUIRE(out.str().find("\"bday\"") == std::string::npos);
        }
        here.add_item(p, std::move(seed));
        here.furn_set(p, furn_id(row.furniture));
        REQUIRE(here.i_at(p).size() == 1);
    }
    const auto furn = [&](const plot& row) { return here.furn(at + row.offset).id().str(); };
    const auto report = [&](const std::string& stage) {
        for (const auto& row : plots) {
            auto seeds = std::string{};
            for (const auto* const it : here.i_at(at + row.offset)) {
                seeds += " " + it->typeId().str() + " bday "
                       + std::to_string(to_turn<int>(it->birthday()));
            }
            WARN(
                stage << " turn " << to_turn<int>(calendar::turn) << " " << row.name << " at "
                      << row.offset.x << "," << row.offset.y << " " << furn(row) << seeds);
        }
    };
    const auto update_once = [&](const plot& row) {
        const auto pos = project_to<coords::sm>(map_local_to_abs(here, at + row.offset));
        auto* const sm = here.get_mapbuffer().lookup_submap_in_memory(pos);
        REQUIRE(sm != nullptr);
        sm->last_touched = calendar::turn - 1_turns;
        here.get_mapbuffer().actualize_submap(pos);
    };
    // Plots of one submap share an update, so go round until no furniture changes.
    const auto update = [&]() {
        for (auto round = 1; round <= 16; ++round) {
            auto before = std::string{};
            for (const auto& row : plots) { before += furn(row); }
            auto seen = std::vector<tripoint_abs_sm>{};
            for (const auto& row : plots) {
                const auto pos = project_to<coords::sm>(map_local_to_abs(here, at + row.offset));
                if (std::ranges::find(seen, pos) != seen.end()) { continue; }
                seen.push_back(pos);
                update_once(row);
            }
            auto after = std::string{};
            for (const auto& row : plots) { after += furn(row); }
            if (before == after) { return; }
            report("update " + std::to_string(round));
        }
        FAIL("the plants never settle");
    };

    report("sown");
    capture("sown");
    calendar::turn = sown + 5_days + 10_turns;
    update();
    report("growing");
    capture("growing");
    calendar::turn = sown + 15_days + 10_turns;
    report("stale");
    capture("stale");
    update();
    report("ripe");
    capture("ripe");
}

} // namespace
#endif

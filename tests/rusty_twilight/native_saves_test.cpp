#include "native_saves.h"

#include "../catch/catch.hpp"
#include "../map_helpers.h"
#include "../state_helpers.h"
#include "avatar.h"
#include "calendar.h"
#include "cata_utility.h"
#include "coordinates.h"
#include "game_constants.h"
#include "map/map.h"
#include "map/mapbuffer.h"
#include "map/submap.h"
#include "map/submap_load_manager.h"
#include "overmap/overmapbuffer.h"
#include "thread_pool.h"
#include "type_id.h"

#include <algorithm>
#include <chrono>
#include <future>
#include <thread>

namespace {

/// A capture must save the plain test field around the survivor, even if a busy computer starts the
/// background jobs for the map border late. Every worker is kept busy while the border tile, a
/// forest, is queued. A helper thread frees the workers shortly after the switch to real maps
/// begins. The tile must still be all grass, because the switch waits for the queued job.
TEST_CASE("captures_keep_the_test_field_when_border_jobs_start_late", "[map][rusty_twilight]") {
    clear_all_state();
    const auto restore_mapgen = restore_on_out_of_scope(disable_mapgen);
    const auto restore_turn = restore_on_out_of_scope(calendar::turn);
    auto& buffer = MAPBUFFER;
    const auto omt = project_to<coords::omt>(get_avatar().abs_pos()) + tripoint_rel_omt(50, 50, 0);
    const auto corner = project_to<coords::sm>(omt);
    auto& overmaps = get_overmapbuffer(buffer.get_dimension_id());
    const auto old_terrain = overmaps.ter(omt);
    overmaps.ter_set(omt, oter_id("forest"));
    submap_loader.update();
    submap_loader.drain_lazy_loads();

    auto gate = std::promise<void>{};
    const auto opened = gate.get_future().share();
    auto& pool = get_thread_pool();
    for (auto i = 0U; i < pool.num_workers(); ++i) {
        pool.submit([opened]() { opened.wait(); });
    }
    const auto handle = submap_loader.request_load(
        load_request_source::lazy_border, buffer.get_dimension_id(), corner.xy(),
        corner.xy() + point_rel_sm(2, 2));
    // Each pass queues at least one of the jobs, one per z-level of the tile.
    for (auto pass = 0; pass < OVERMAP_LAYERS; ++pass) {
        calendar::turn += 1_turns;
        submap_loader.update();
    }
    const auto queued = !submap_loader.is_fully_drained();
    auto late = std::thread([&gate]() {
        std::this_thread::sleep_for(std::chrono::milliseconds(100));
        gate.set_value();
    });
    crt_test::use_real_mapgen();
    late.join();
    submap_loader.drain_lazy_loads();
    const auto cleanup = on_out_of_scope([&]() {
        submap_loader.release_load(handle);
        submap_loader.update();
        for (auto z = -OVERMAP_DEPTH; z <= OVERMAP_HEIGHT; ++z) {
            buffer.unload_omt({omt.xy(), z}, false);
        }
        overmaps.ter_set(omt, old_terrain);
    });

    CHECK_FALSE(disable_mapgen);
    CHECK(queued == (pool.num_workers() > 0));
    for (const auto offset : {point_zero, point_east, point_south, point_south_east}) {
        const auto* const sm = buffer.lookup_submap_in_memory(corner + offset);
        REQUIRE(sm != nullptr);
        CHECK(std::ranges::all_of(submap_tiles(), [&](const point_sm_ms& p) {
            return sm->get_ter(p) == ter_id("t_grass");
        }));
    }
}

} // namespace
